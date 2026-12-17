//! Family `replace` (ticket 13): Replace mode. Digraphs and literal insert are in [`super::digraphs`].
//!
//! - `R` and `gR` start it, `<Insert>` switches between it and Insert mode,
//!   `gr{char}` is Virtual Replace mode for one character.
//! - Replace mode is Insert mode in which what is typed takes the place of
//!   the text under the cursor: the session, its keys, the count and the dot
//!   command are those of [`super::insert`]. Here is what differs: how a
//!   character is put, and how `<BS>` puts back what it took the place of.
//!
//! The session remembers what was replaced as a stack with one [`Entry`] for
//! every character typed. `<BS>` takes the last one off and puts its text
//! back; where the stack is empty it only moves the cursor.

use helix_core::Selection;
use helix_view::editor::ReplaceMode;

use super::insert::{
    self, change, coords, goto, last_line, line_chars, line_ending, pos_of, prev_boundary,
    InsertSession, Opts,
};
use super::{keys, text, typeahead::Input, Arg, Bindings, Command, Cx, ESC};
use crate::events::PostInsertChar;

/// What one key of Replace mode took away.
#[derive(Debug)]
pub(super) enum Entry {
    /// A character carried to another line by a wrap, but never typed over.
    Moved,
    /// A character was typed in the place of `old`; `pad` blanks follow it
    /// that fill what is left of a wider character.
    Char { old: String, pad: usize },
    /// A line was broken, or left for the next one. `old` went with it.
    Break { old: String, kind: Break },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Break {
    /// The line was split: `<BS>` joins the two.
    Split,
    /// Virtual Replace mode went on in the line below.
    Next,
    /// Virtual Replace mode added a line after the last one.
    Appended,
}

/// The line Virtual Replace mode types over, as it was before the first
/// character was typed over it.
#[derive(Debug, Clone)]
pub(super) struct TypedOver {
    line: usize,
    before: Vec<char>,
    /// How many entries the session had before this line.
    replaced: usize,
}

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("gr", "Virtual replace character / more"),
        ("gR", "Enter Virtual Replace"),
    ]);
    bindings.normal("R", Command::change(|cx| enter(cx, ReplaceMode::Replace)));
    bindings.normal("gR", Command::change(|cx| enter(cx, ReplaceMode::Virtual)));
    bindings.normal(
        "gr",
        Command {
            arg: Arg::Literal,
            ..Command::change(replace_char)
        },
    );
    bindings.insert("<Insert>", Command::new(toggle));
}

fn enter(cx: &mut Cx, mode: ReplaceMode) {
    let pos = cx.cursor();
    insert::start(cx, pos);
    cx.helix.editor.replace = Some(mode);
    if let Some(session) = cx.state.insert.as_mut() {
        session.replace_was = mode;
    }
}

/// `<Insert>` in Insert mode: to Replace mode and back. From Insert mode it
/// goes to the Replace mode the session was in before.
fn toggle(cx: &mut Cx) {
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    match cx.helix.editor.replace.take() {
        Some(mode) => session.replace_was = mode,
        None => cx.helix.editor.replace = Some(session.replace_was),
    }
}

/// `gr{char}`: the character is typed in Virtual Replace mode, as often as
/// the count says. A key that Insert mode would not take as text is typed
/// after `CTRL-V`.
fn replace_char(cx: &mut Cx) {
    let Some(c) = cx.arg else {
        return;
    };
    // `<CR>` is the carriage return here: no line is broken
    let c = match c {
        '\n' if !cx.state.literal_arg => '\r',
        c => c,
    };
    enter(cx, ReplaceMode::Virtual);
    // the dot command repeats it as `gR` and what was typed
    if let Some(change) = cx.state.change.as_mut() {
        change.keys = keys::parse("gR");
    }
    let mut typed = Vec::new();
    if c.is_control() {
        typed.push(Input::Key(crate::ctrl!('v')));
    }
    typed.push(Input::Text(c));
    typed.push(Input::Key(ESC));
    cx.state.typeahead.replay(typed);
}

// ----- typing -------------------------------------------------------------------

/// Types `c` at the cursor in the Replace mode the editor is in. In Replace
/// mode it takes the place of the character under the cursor, in Virtual
/// Replace mode of the characters in the screen columns it fills.
pub(super) fn put(cx: &mut Cx, c: char) {
    let Some(mode) = cx.helix.editor.replace_mode() else {
        return;
    };
    let (lnum, col) = coords(cx);
    let line = line_chars(cx, lnum);
    let (end, pad) = match mode {
        ReplaceMode::Replace if col < line.len() => {
            // a character with what combines with it
            let pos = pos_of(cx, lnum, col);
            let next = cx.with_text(|text| text::next_char(text, pos));
            ((col + next - pos).min(line.len()), 0)
        }
        ReplaceMode::Replace => (col, 0),
        ReplaceMode::Virtual => {
            remember(cx);
            covered(&Opts::of(cx), &line, col, c)
        }
    };
    typed(cx, (lnum, col), end, c, pad);
}

/// Types a blank at the cursor that takes the place of nothing.
pub(super) fn fill(cx: &mut Cx) {
    let (lnum, col) = coords(cx);
    typed(cx, (lnum, col), col, ' ', 0);
}

/// In Virtual Replace mode, what `c` typed at column `col` of `line` takes
/// the place of: the column the characters end before, and how many blanks
/// fill what is left of the last of them. A tab that still reaches its tab
/// stop stays.
fn covered(opts: &Opts, line: &[char], col: usize, c: char) -> (usize, usize) {
    let start = opts.column(line, col);
    let end = start + opts.width(c, start);
    let (mut at, mut column) = (col, start);
    while at < line.len() && column < end {
        let width = opts.width(line[at], column);
        if line[at] == '\t' && column + width > end {
            return (at, 0);
        }
        column += width;
        at += 1;
    }
    (at, column.saturating_sub(end))
}

/// `c` and `pad` blanks take the place of the characters of the line from
/// the cursor to column `end`; the cursor goes after `c`.
fn typed(cx: &mut Cx, (lnum, col): (usize, usize), end: usize, c: char, pad: usize) {
    let old: String = line_chars(cx, lnum)
        .get(col..end)
        .unwrap_or_default()
        .iter()
        .collect();
    let from = pos_of(cx, lnum, col);
    let mut with = String::from(c);
    with.extend(std::iter::repeat_n(' ', pad));
    let version = helix_view::doc!(cx.helix.editor).version();
    change(cx, from, from + old.chars().count(), &with);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    if version == doc.version() {
        return;
    }
    doc.set_selection(view.id, Selection::point(from + 1));
    if let Some(session) = cx.state.insert.as_mut() {
        session.replaced.push(Entry::Char { old, pad });
    }
    helix_event::dispatch(PostInsertChar { c, cx: cx.helix });
}

/// In Virtual Replace mode, remembers the cursor line as it is before the
/// first character is typed over it.
pub(super) fn remember(cx: &mut Cx) {
    if cx.helix.editor.replace_mode() != Some(ReplaceMode::Virtual) {
        return;
    }
    let (lnum, _) = coords(cx);
    let line = line_chars(cx, lnum);
    if let Some(session) = cx.state.insert.as_mut() {
        if !matches!(&session.typed_over, Some(over) if over.line == lnum) {
            session.typed_over = Some(TypedOver {
                line: lnum,
                before: line,
                replaced: session.replaced.len(),
            });
        }
    }
}

/// In Virtual Replace mode, the indent of the cursor line changed: the
/// text after the cursor stays where it was on the screen. The line is
/// what it was before anything was typed over it, with what is before the
/// cursor now typed over it again.
pub(super) fn retype(cx: &mut Cx) {
    if cx.helix.editor.replace_mode() != Some(ReplaceMode::Virtual) {
        return;
    }
    let (lnum, col) = coords(cx);
    let typed: Vec<char> = line_chars(cx, lnum).into_iter().take(col).collect();
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let Some(over) = session.typed_over.clone().filter(|over| over.line == lnum) else {
        return;
    };
    session.replaced.truncate(over.replaced);
    let before: String = over.before.into_iter().collect();
    let (from, to) = (pos_of(cx, lnum, 0), pos_of(cx, lnum, usize::MAX));
    change(cx, from, to, &before);
    goto(cx, lnum, 0);
    for c in typed {
        put(cx, c);
    }
}

// ----- <BS> ---------------------------------------------------------------------

/// Takes the character before the cursor back: what it took the place of is
/// there again. Where nothing was typed the cursor only moves.
pub(super) fn back(cx: &mut Cx) {
    let (lnum, col) = coords(cx);
    if col == 0 {
        return;
    }
    let prev = prev_boundary(cx, lnum, col);
    let entry = cx
        .state
        .insert
        .as_mut()
        .and_then(|session| session.replaced.pop());
    let from = pos_of(cx, lnum, prev);
    match entry {
        None | Some(Entry::Moved) => {}
        Some(Entry::Char { old, pad }) => {
            let to = pos_of(cx, lnum, col + pad);
            change(cx, from, to, &old);
        }
        Some(Entry::Break { .. }) => {
            let to = pos_of(cx, lnum, col);
            change(cx, from, to, "");
        }
    }
    goto(cx, lnum, prev);
}

/// Crossed a break without removing it. What was replaced there remains
/// on the stack for the line above, last character restored first.
pub(super) fn crossed(session: &mut InsertSession) {
    if let Some(Entry::Break { old, .. }) = session.replaced.pop() {
        session.replaced.extend(old.chars().map(|c| Entry::Char {
            old: c.to_string(),
            pad: 0,
        }));
    }
}

/// `<BS>` in the first column: the cursor goes after the last character of
/// the line above. If the line break was typed, it goes and what went with
/// it is there again.
pub(super) fn join(cx: &mut Cx) {
    let (lnum, _) = coords(cx);
    let Some(above) = lnum.checked_sub(1) else {
        return;
    };
    let above_len = line_chars(cx, above).len();
    let end = pos_of(cx, above, usize::MAX);
    let stack = cx
        .state
        .insert
        .as_mut()
        .map(|session| &mut session.replaced);
    let typed = stack
        .as_ref()
        .and_then(|stack| stack.last())
        .is_some_and(|entry| match entry {
            Entry::Moved => false,
            Entry::Break { .. } => true,
            Entry::Char { old, .. } => old.is_empty(),
        });
    let entry = stack.filter(|_| typed).and_then(|stack| stack.pop());
    // putting text back is a change of the line above; a line break that
    // goes alone leaves the mark `.` where it is
    let restored = match entry {
        Some(Entry::Break {
            old,
            kind: Break::Next,
        }) => {
            if !old.is_empty() {
                change(cx, end, end, &old);
            }
            true
        }
        Some(Entry::Break {
            old,
            kind: Break::Appended,
        }) => {
            let to = pos_of(cx, lnum, usize::MAX);
            change(cx, end, to, &old);
            true
        }
        Some(Entry::Break { old, .. }) | Some(Entry::Char { old, .. }) => {
            let to = pos_of(cx, lnum, 0);
            change(cx, end, to, &old);
            !old.is_empty()
        }
        None | Some(Entry::Moved) => false,
    };
    goto(cx, above, above_len);
    if restored {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        let mark = text::coords(doc.text().slice(..), end);
        doc.marks.relocate_change(view.id, mark);
    }
}

// ----- line breaks --------------------------------------------------------------

/// Replace mode is about to break the cursor line in front of the last
/// `rest` characters typed. The line break takes `blanks` with it: the
/// blanks after it, or with `typed` those typed before it.
pub(super) fn broke(cx: &mut Cx, rest: usize, blanks: String, typed: bool) {
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let stack = &mut session.replaced;
    let line_start = stack
        .iter()
        .rposition(|entry| matches!(entry, Entry::Break { .. }))
        .map_or(0, |at| at + 1);
    let missing = rest.saturating_sub(stack.len() - line_start);
    stack.splice(
        line_start..line_start,
        std::iter::repeat_with(|| Entry::Moved).take(missing),
    );
    let at = stack.len().saturating_sub(rest);
    if typed && (at == line_start || matches!(stack[at - 1], Entry::Moved)) {
        if at != line_start {
            stack.remove(at - 1);
        }
        stack.insert(
            if at == line_start { at } else { at - 1 },
            Entry::Break {
                old: String::new(),
                kind: Break::Split,
            },
        );
        return;
    }
    // blanks that were in the text went with the line break as they were
    if !typed || at == 0 {
        let entry = Entry::Break {
            old: blanks,
            kind: Break::Split,
        };
        stack.insert(at, entry);
        return;
    }
    // The Oracle keeps what was replaced as one run of characters, each
    // typed character a mark and then what it took the place of. The
    // blanks that go with the line break are put into that run as many
    // places from its end as characters were typed after them, not as many
    // marks: where those characters had replaced text, the blanks land
    // among what they replaced. The mark that followed the last blank
    // goes, so what comes after it is put back with the line break.
    let after: Vec<Entry> = stack.drain(at..).collect();
    let mut run: Vec<Option<char>> = Vec::new();
    for entry in &after {
        let (Entry::Char { old, .. } | Entry::Break { old, .. }) = entry else {
            continue;
        };
        run.push(None);
        run.extend(old.chars().map(Some));
    }
    let place = run.len().saturating_sub(rest);
    let with = std::iter::once(None).chain(blanks.chars().map(Some));
    run.splice(place..place, with);
    run.remove(0);
    let mut groups = run.split(|item| item.is_none()).map(|group| {
        group
            .iter()
            .map(|c| c.unwrap_or_default())
            .collect::<String>()
    });
    // the last blank is the line break now, and what it had replaced is
    // put back with it
    let mut joined = match stack.pop() {
        Some(Entry::Char { old, .. } | Entry::Break { old, .. }) => old,
        None | Some(Entry::Moved) => String::new(),
    };
    joined.push_str(&groups.next().unwrap_or_default());
    stack.push(Entry::Break {
        old: joined,
        kind: Break::Split,
    });
    stack.extend(groups.map(|old| Entry::Char { old, pad: 0 }));
}

/// The line Replace mode broke got `indent` characters of indent in front
/// of the last `rest` characters typed.
pub(super) fn indented(cx: &mut Cx, rest: usize, indent: usize) {
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let stack = &mut session.replaced;
    let at = stack.len().saturating_sub(rest);
    let blanks = std::iter::repeat_with(|| Entry::Char {
        old: String::new(),
        pad: 0,
    });
    stack.splice(at..at, blanks.take(indent));
}

/// Of the last `run` characters typed, blanks, `removed` went as tabs took
/// their place: the characters left stand for what all of them replaced.
pub(super) fn joined(session: &mut InsertSession, run: usize, removed: usize) {
    let stack = &mut session.replaced;
    let run = run.min(stack.len());
    if run == 0 || removed == 0 {
        return;
    }
    let (mut all, mut pads) = (String::new(), 0);
    for entry in stack.drain(stack.len() - run..) {
        match entry {
            Entry::Char { old, pad } => {
                all.push_str(&old);
                pads += pad;
            }
            Entry::Break { old, .. } => all.push_str(&old),
            Entry::Moved => {}
        }
    }
    stack.push(Entry::Char {
        old: all,
        pad: pads,
    });
    let left = run.saturating_sub(removed).max(1);
    stack.extend((1..left).map(|_| Entry::Char {
        old: String::new(),
        pad: 0,
    }));
}

/// `<CR>` in Virtual Replace mode: the rest of the line goes and the cursor
/// goes to the line below, where typing goes on. After the last line a new
/// one is added.
pub(super) fn new_line(cx: &mut Cx, opts: &Opts) {
    let (lnum, col) = coords(cx);
    let line = line_chars(cx, lnum);
    let old: String = line[col.min(line.len())..].iter().collect();
    next_line(cx, opts, (lnum, col), old);
}

/// Virtual Replace mode breaks the cursor line as `textwidth` says, at the
/// blanks from column `found` to column `word`: the line ends there, and
/// what was typed after them is typed over the line below.
pub(super) fn wrap(cx: &mut Cx, opts: &Opts, found: usize, word: usize) {
    let (lnum, col) = coords(cx);
    let line = line_chars(cx, lnum);
    let carried: Vec<char> = line[word..col].to_vec();
    // what the blanks and the characters carried over took the place of
    let mut old = String::new();
    if let Some(session) = cx.state.insert.as_mut() {
        let stack = &mut session.replaced;
        let typed = (col - found).min(stack.len());
        for entry in stack.drain(stack.len() - typed..) {
            let (Entry::Char { old: text, .. } | Entry::Break { old: text, .. }) = entry else {
                continue;
            };
            old.push_str(&text);
        }
    }
    old.extend(&line[col..]);
    next_line(cx, opts, (lnum, found), old);
    for c in carried {
        put(cx, c);
    }
}

/// The line `lnum` ends at column `col` and the cursor goes to the start of
/// the line below, with `autoindent` after the indent of this one, typed
/// over what is there. `old` is what `<BS>` puts back at the end of the line.
fn next_line(cx: &mut Cx, opts: &Opts, (lnum, col): (usize, usize), old: String) {
    let head: Vec<char> = line_chars(cx, lnum).into_iter().take(col).collect();
    let last = lnum == last_line(cx);
    let lines = last_line(cx) + 1;
    let (from, to) = (pos_of(cx, lnum, col), pos_of(cx, lnum, usize::MAX));
    if last {
        let ending = line_ending(cx);
        change(cx, from, to, ending);
    } else if from < to {
        change(cx, from, to, "");
    }
    goto(cx, lnum + 1, 0);
    if let Some(session) = cx.state.insert.as_mut() {
        let kind = if last { Break::Appended } else { Break::Next };
        session.replaced.push(Entry::Break { old, kind });
        session.covers(lnum + 1, lines);
        if !last {
            session.typed_over(lnum + 1);
        }
    }
    if opts.autoindent {
        for c in opts.indent(opts.indent_width(&head)) {
            put(cx, c);
        }
    }
}
