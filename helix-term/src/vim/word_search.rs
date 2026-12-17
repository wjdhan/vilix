//! The searches of the current buffer for the word under the cursor
//! (ticket 62; `:help include-search`).
//!
//! - `[i` and `]i` show a line that holds the word, `[I` and `]I` list all
//!   of them.
//! - `[ CTRL-I` and `] CTRL-I` jump to such a line, as Motions.
//! - `CTRL-W i` and `CTRL-W CTRL-I` split the window and jump there in the
//!   new one.
//! - `[ CTRL-D` and `] CTRL-D` jump to the definition of the word.
//!
//! The keys with `[` look from the start of the buffer, those with `]` from
//! the line after the cursor. The word is found as a whole word, in the case
//! `ignorecase` and `smartcase` say. Without a count the lines that look like
//! a comment are not looked at; with one every line counts.
//!
//! The Oracle also looks in the files a line includes, and takes a line for
//! a definition where the `define` option matches. Its `include` and
//! `define` are empty and are no options of vilix: only the current buffer
//! is looked at, and no line is a definition.

use helix_core::RopeSlice;
use helix_view::{info::Info, input::KeyEvent, tree::Layout, Editor};

use super::{
    insert, jumps, language, motions, search, text, windows, Bindings, Command, Cx, Motion,
    MotionCx, MotionKind, Target,
};

const NO_IDENTIFIER: &str = "E349: No identifier under cursor";
const ON_CURRENT_LINE: &str = "E387: Match is on current line";
const NO_DEFINITION: &str = "E388: Couldn't find definition";
const NOT_FOUND: &str = "E389: Couldn't find pattern";

pub(super) fn register(b: &mut Bindings) {
    b.describe_normal(&[
        ("[<Tab>", "Jump to word from buffer start"),
        ("[<C-i>", "Jump to word from buffer start"),
        ("]<Tab>", "Jump to word after cursor"),
        ("]<C-i>", "Jump to word after cursor"),
        ("<C-w>i", "Split and jump to word"),
        ("<C-w><C-i>", "Split and jump to word"),
        ("<C-w><Tab>", "Split and jump to word"),
        ("[i", "Show word match from buffer start"),
        ("]i", "Show word match after cursor"),
        ("[I", "List word matches from buffer start"),
        ("]I", "List word matches after cursor"),
    ]);
    // `CTRL-I` is the key `<Tab>`
    for tab in ["<Tab>", "<C-i>"] {
        b.motion(&format!("[{tab}"), Motion::jump(|cx| jump(cx, From::Start)));
        b.motion(
            &format!("]{tab}"),
            Motion::jump(|cx| jump(cx, From::Cursor)),
        );
        let split = Command::new(split);
        b.normal(&format!("<C-w>{tab}"), split);
        b.normal_with_count("<C-w>", tab, split);
    }
    let split = Command::new(split);
    b.normal("<C-w>i", split);
    b.normal_with_count("<C-w>", "i", split);

    type Run = fn(&mut Cx);
    let commands: [(&str, Run); 4] = [
        ("[i", |cx| show(cx, From::Start)),
        ("]i", |cx| show(cx, From::Cursor)),
        ("[I", |cx| list(cx, From::Start)),
        ("]I", |cx| list(cx, From::Cursor)),
    ];
    for (keys, run) in commands {
        b.normal_for_motion(keys, Command::new(run));
        b.visual(keys, Command::new(run));
        // after an Operator the keys are a Motion that goes nowhere: the
        // engine shows what they found (see `after_operator`)
        b.motion(keys, Motion::new(nowhere));
    }

    b.motion("[<C-d>", Motion::new(definition));
    b.motion("]<C-d>", Motion::new(definition));
}

/// Where a search begins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    /// At the start of the buffer: the keys with `[`.
    Start,
    /// In the line after the cursor: the keys with `]`.
    Cursor,
}

/// A line that holds the word: its number, from 0, and the position of the
/// first match in it.
#[derive(Clone, Copy)]
struct Line {
    line: usize,
    pos: usize,
}

/// What a search for one line finds.
enum Found {
    /// A line other than that of the cursor.
    Line(Line),
    /// The line of the cursor, which is no place to go to: E387.
    Current(Line),
    /// No line: E389.
    Nothing,
}

/// The word the searches look for: the keyword under the cursor at `pos`,
/// or the first one after it in the line.
fn word(editor: &Editor, text: RopeSlice, pos: usize) -> Option<String> {
    search::identifier_at(text, pos, motions::classifier_of(editor))
        .filter(|(_, _, keyword)| *keyword)
        .map(|(_, word, _)| word)
}

/// The lines from `from` on that hold the word under or after `pos` as a
/// whole word, in the order of the buffer, with whether each one looks like
/// a comment. `Err` is the message where there is no word.
fn lines(editor: &Editor, pos: usize, from: From) -> Result<Vec<(Line, bool)>, &'static str> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let word = word(editor, text, pos).ok_or(NO_IDENTIFIER)?;
    let pattern = search::whole_word(editor, &word).map_err(|_| NOT_FOUND)?;
    let first = match from {
        From::Start => 0,
        // in the last line there is no line after the cursor
        From::Cursor => (text::line_of(text, pos) + 1).min(text::last_line(text)),
    };
    let comments = language::comments(editor);
    let mut found: Vec<(Line, bool)> = Vec::new();
    for m in pattern.matches(text, first) {
        let line = text::line_of(text, m.start);
        if found.last().is_some_and(|(last, _)| last.line == line) {
            continue;
        }
        let start = text::line_start(text, line);
        let content: Vec<char> = text
            .slice(start..text::line_end(text, line))
            .chars()
            .collect();
        let comment = in_comment(&comments, &content, m.start - start);
        found.push((Line { line, pos: m.start }, comment));
    }
    Ok(found)
}

/// The line a key that shows or jumps to one line finds: the first that
/// does not look like a comment, or with a count the `count`th of all.
/// `Err` is the message where there is no word to look for.
fn find(
    editor: &Editor,
    pos: usize,
    from: From,
    count: Option<usize>,
) -> Result<Found, &'static str> {
    let lines = lines(editor, pos, from)?;
    let found = match count {
        Some(count) => lines.get(count.saturating_sub(1)),
        None => lines.iter().find(|(_, comment)| !comment),
    };
    let Some(&(line, _)) = found else {
        return Ok(Found::Nothing);
    };
    let (_, doc) = helix_view::current_ref!(editor);
    Ok(if line.line == text::line_of(doc.text().slice(..), pos) {
        Found::Current(line)
    } else {
        Found::Line(line)
    })
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The index of the first `needle` in `line` that begins at `from` or later
/// and ends at `until` or before.
fn position(line: &[char], needle: &[char], from: usize, until: usize) -> Option<usize> {
    (from..until.min(line.len()))
        .take_while(|at| at + needle.len() <= until)
        .find(|&at| line[at..].starts_with(needle))
}

/// Whether the match at the index `at` of `line` is in what looks like a
/// comment (`:help :search-args`): the line begins with one of `comments`,
/// the comment leaders of the buffer, or the match is after `//` or between
/// `/*` and `*/`. A three-piece comment ends where its end is in the line,
/// and a line that begins with `#define` is no comment.
fn in_comment(comments: &[(&'static str, String)], line: &[char], at: usize) -> bool {
    let mut from = 0;
    let define = {
        let rest = line.strip_prefix(&['#']).map(|rest| {
            let spaces = rest.iter().take_while(|&&c| c == ' ').count();
            &rest[spaces..]
        });
        rest.is_some_and(|rest| rest.starts_with(&['d', 'e', 'f', 'i', 'n', 'e']))
    };
    if let Some(leader) = insert::leader_of(comments, line, false).filter(|_| !define) {
        let three_piece = |flags: &str| flags.contains(['s', 'm', 'e']);
        if !three_piece(comments[leader.part].0) {
            return true;
        }
        let end = comments
            .iter()
            .find(|(flags, _)| flags.contains('e'))
            .map(|(_, end)| end.chars().collect::<Vec<char>>());
        let start = line.iter().take_while(|&&c| is_blank(c)).count();
        match end.and_then(|end| Some((position(line, &end, start, at)?, end.len()))) {
            Some((found, len)) => from = found + len,
            None => return true,
        }
    }
    // comments of the C kind, wherever they begin
    loop {
        let Some(open) = (from..at.saturating_sub(1))
            .find(|&i| line[i] == '/' && matches!(line[i + 1], '/' | '*'))
        else {
            return false;
        };
        if line[open + 1] == '/' {
            return true;
        }
        match position(line, &['*', '/'], open + 2, at) {
            Some(close) => from = close + 2,
            None => return true,
        }
    }
}

/// The text of `line` as a message shows it: a tab is the blanks it is in
/// the window.
fn shown(text: RopeSlice, line: usize, tab_width: usize) -> String {
    let mut out = String::new();
    let (start, end) = (text::line_start(text, line), text::line_end(text, line));
    for c in text.slice(start..end).chars() {
        if c == '\t' {
            let width = tab_width.max(1);
            let blanks = width - out.chars().count() % width;
            out.extend(std::iter::repeat_n(' ', blanks));
        } else {
            out.push(c);
        }
    }
    out
}

// ----- the Motions ---------------------------------------------------------------

fn target(pos: usize) -> Target {
    Target {
        pos,
        kind: MotionKind::Exclusive,
        want_column: None,
        takes_line_break: false,
        failed: false,
    }
}

/// `[ CTRL-I` and `] CTRL-I`. A search that finds no line to go to is
/// still a Motion, and has a message: to the match in the line of the
/// cursor, or to where the cursor is, so that an Operator gets the text up
/// to there, which may be none. Only with no word to look for is there no
/// Motion.
fn jump(cx: &MotionCx, from: From) -> Option<Target> {
    let count = cx.has_count.then_some(cx.count);
    match find(cx.editor, cx.pos, from, count) {
        Ok(Found::Line(line)) => Some(target(line.pos)),
        Ok(Found::Current(line)) => {
            cx.error.set(Some(ON_CURRENT_LINE));
            Some(target(line.pos))
        }
        Ok(Found::Nothing) => {
            cx.error.set(Some(NOT_FOUND));
            Some(target(cx.pos))
        }
        Err(error) => {
            cx.error.set(Some(error));
            None
        }
    }
}

/// `[i`, `]i`, `[I` and `]I` after an Operator: a Motion that goes nowhere,
/// so that the Operator gets text of no characters. With no word to look
/// for there is no Motion, and the Operator is given up.
fn nowhere(cx: &MotionCx) -> Option<Target> {
    if word(cx.editor, cx.text, cx.pos).is_none() {
        cx.error.set(Some(NO_IDENTIFIER));
        return None;
    }
    Some(target(cx.pos))
}

/// `[ CTRL-D` and `] CTRL-D`: no line is a definition, so the search finds
/// none, as a search of `[ CTRL-I` that finds no line.
fn definition(cx: &MotionCx) -> Option<Target> {
    match word(cx.editor, cx.text, cx.pos) {
        Some(_) => {
            cx.error.set(Some(NO_DEFINITION));
            Some(target(cx.pos))
        }
        None => {
            cx.error.set(Some(NO_IDENTIFIER));
            None
        }
    }
}

// ----- the commands --------------------------------------------------------------

fn fail(cx: &mut Cx, error: &'static str) {
    cx.fail();
    cx.helix.editor.set_error(error);
}

/// What a key that shows or lists has to show.
pub(super) enum Shown {
    /// `[i` and `]i`: the line.
    Line(String),
    /// `[I` and `]I`: every line, with its number in the list and in the
    /// buffer, under the name of the buffer.
    List(Info),
    /// Why there is nothing to show.
    Nothing(&'static str),
}

/// What `[i` and `]i` show from the position `pos`.
fn shown_line(editor: &Editor, pos: usize, from: From, count: Option<usize>) -> Shown {
    match find(editor, pos, from, count) {
        Ok(Found::Line(line)) => {
            let (_, doc) = helix_view::current_ref!(editor);
            Shown::Line(shown(doc.text().slice(..), line.line, doc.tab_width()))
        }
        Ok(Found::Current(_)) => Shown::Nothing(ON_CURRENT_LINE),
        Ok(Found::Nothing) => Shown::Nothing(NOT_FOUND),
        Err(error) => Shown::Nothing(error),
    }
}

/// What `[I` and `]I` list from the position `pos`. A count changes
/// nothing.
fn shown_list(editor: &Editor, pos: usize, from: From) -> Shown {
    let lines = match lines(editor, pos, from) {
        Ok(lines) if lines.is_empty() => return Shown::Nothing(NOT_FOUND),
        Ok(lines) => lines,
        Err(error) => return Shown::Nothing(error),
    };
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let rows: Vec<(String, &str)> = lines
        .iter()
        .enumerate()
        .map(|(index, (line, _))| {
            let content = shown(text, line.line, doc.tab_width());
            let row = format!("{:3}: {:4} {content}", index + 1, line.line + 1);
            (row, "")
        })
        .collect();
    let mut info = Info::new(doc.display_name().into_owned(), &rows);
    info.width = info.width.min(editor.tree.area().width.saturating_sub(4));
    Shown::List(info)
}

/// Shows it: the line as the message, the list in the info box until the
/// next key is typed. False if there was only the reason why not.
pub(super) fn display(editor: &mut Editor, shown: Shown) -> bool {
    match shown {
        Shown::Line(line) => editor.set_status(line),
        Shown::List(info) => editor.show_output(info),
        Shown::Nothing(error) => {
            editor.set_error(error);
            return false;
        }
    }
    true
}

/// What the Motion `keys` typed after an Operator has to show, if it is
/// `[i`, `]i`, `[I` or `]I`. The Oracle shows there what the keys show in
/// Normal mode, and the Operator gets the text from the cursor to the
/// cursor, whatever was found: nothing is given up, not even where there is
/// only an error message. It is looked for before the Operator runs and
/// shown after it.
pub(super) fn after_operator(
    editor: &Editor,
    keys: &[KeyEvent],
    count: Option<usize>,
) -> Option<Shown> {
    let pos = super::cursor(editor);
    let (_, doc) = helix_view::current_ref!(editor);
    // with no word the Motion has said so itself
    word(editor, doc.text().slice(..), pos)?;
    let is = |name: &str| keys == super::keys::parse(name);
    if is("[i") {
        Some(shown_line(editor, pos, From::Start, count))
    } else if is("]i") {
        Some(shown_line(editor, pos, From::Cursor, count))
    } else if is("[I") {
        Some(shown_list(editor, pos, From::Start))
    } else if is("]I") {
        Some(shown_list(editor, pos, From::Cursor))
    } else {
        None
    }
}

/// `[i` and `]i`: shows the line.
fn show(cx: &mut Cx, from: From) {
    let editor = &mut *cx.helix.editor;
    let shown = shown_line(editor, super::cursor(editor), from, cx.count);
    if !display(editor, shown) {
        cx.fail();
    }
}

/// `[I` and `]I`: lists every line, until the next key is typed.
fn list(cx: &mut Cx, from: From) {
    let editor = &mut *cx.helix.editor;
    let shown = shown_list(editor, super::cursor(editor), from);
    if !display(editor, shown) {
        cx.fail();
    }
}

/// `CTRL-W i` and `CTRL-W CTRL-I`: splits the window and goes to the line
/// in the new one. Where there is no line to go to the window is not split.
fn split(cx: &mut Cx) {
    let count = windows::count(cx);
    let editor = &mut *cx.helix.editor;
    match find(editor, super::cursor(editor), From::Start, count) {
        Ok(Found::Line(line)) => {
            if let Err(error) = windows::split(editor, Layout::Horizontal, None) {
                cx.fail();
                cx.helix.editor.set_error(error);
                return;
            }
            jumps::set_pcmark(editor);
            cx.set_cursor(line.pos);
        }
        Ok(Found::Current(line)) => {
            cx.set_cursor(line.pos);
            fail(cx, ON_CURRENT_LINE);
        }
        Ok(Found::Nothing) => fail(cx, NOT_FOUND),
        Err(error) => fail(cx, error),
    }
}
