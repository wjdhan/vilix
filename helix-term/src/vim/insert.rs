//! Family `insert` (ticket 12): entering Insert mode and the keys typed in it.
//!
//! - `i` `a` `I` `A` `o` `O` `gi` `gI` and `<Insert>`, with counts.
//! - The Insert-mode keys that edit: text with `textwidth` and
//!   `formatoptions`, `<CR>`, `<Tab>`, `<BS>` `CTRL-H` `<Del>` `CTRL-W`
//!   `CTRL-U` under `backspace`, `CTRL-T` `CTRL-D`, `CTRL-R`, `CTRL-A`
//!   `CTRL-@`, `CTRL-E` `CTRL-Y`.
//! - The keys that move the cursor, which end the insert as far as undo, the
//!   dot command and the register `.` go, and `CTRL-G`.
//! - `CTRL-O`, and the keys that leave Insert mode.
//!
//! An Insert-mode session follows vim's `edit()`: it knows where the insert
//! started, whether the indent before the cursor was put there automatically,
//! and what was typed, which is what a count, the dot command, `CTRL-A` and
//! the register `.` repeat.

use helix_core::{
    auto_pairs::{hook_delete, AutoPairs},
    graphemes::next_grapheme_boundary,
    unicode::width::UnicodeWidthChar,
    DocumentText, Rope, Tendril, Transaction,
};
use helix_view::{
    document::Mode,
    editor::{ReplaceMode, SmartTabConfig},
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    marks::UndoLines,
    options::{Opt, Value},
};

use super::{
    abbrev, keys, registers, repeat::Change, text, typeahead::Input, Arg, Bindings, Command, Cx,
    State, ESC,
};
use crate::events::{EditKind, OnModeSwitch, PostCommand, PostInsertChar};

const ENTER: KeyEvent = KeyEvent {
    code: KeyCode::Enter,
    modifiers: KeyModifiers::NONE,
};

/// Whether the cursor key after `CTRL-G U` keeps the insert going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeepUndo {
    No,
    /// `CTRL-G U` was the last key.
    Next,
    /// The key that runs is the one after `CTRL-G U`.
    Now,
}

/// The lines an undo step of Insert mode covers, as vim saves them: the
/// marks `[` and `]` an undo or a redo of the step leaves.
#[derive(Debug, Clone, Copy)]
struct Step {
    /// The first line the step touched.
    top: usize,
    /// The last line the step covers, as lines were numbered when it began.
    bottom: usize,
    /// How many lines the buffer had when the step began.
    lines: usize,
    /// First and last lines saved independently when Replace mode crosses
    /// onto an existing line. These need not be in top-to-bottom order.
    over: Option<(usize, usize)>,
}

/// The window waits to follow the cursor while typed text is repeated for
/// a count.
#[derive(Debug, Clone, Copy)]
pub struct FollowHeld {
    /// How many inputs still wait when it follows again.
    pub(super) until: usize,
    /// The last line the window showed before the command.
    pub(super) bottom: usize,
}

/// The Insert-mode session in progress.
#[derive(Debug)]
pub struct InsertSession {
    /// How many times the typed text is inserted in all.
    pub(super) count: usize,
    /// What was typed: text, and the Insert-mode keys that are not text.
    pub(super) typed: Vec<Input>,
    /// False once the typed text is being repeated for the count.
    pub(super) recording: bool,
    /// Where in `typed` the keys of the command that runs begin.
    pub(super) typed_mark: usize,
    /// The character typed last, if the last key was text.
    last_text: Option<char>,
    /// Line and byte column where the insert started: the mark `[` it
    /// leaves. A key that moves the cursor starts the insert anew.
    start: (usize, usize),
    /// Where the insert started as far as `backspace` goes.
    origin: (usize, usize),
    /// Whether `origin` follows `start`.
    update_origin: bool,
    /// The screen width of the line the insert started in.
    textlen: usize,
    /// The blanks before the cursor were put there automatically, as indent
    /// or after a comment leader. If nothing is typed, they go when the
    /// session ends or the cursor leaves the line.
    pub(super) blank_indent: bool,
    /// The column the automatic indent ends in; `None` while it is that of
    /// `start`, as after `cc`.
    ai_col: Option<usize>,
    /// A key moved the cursor and nothing was typed since.
    arrow_used: bool,
    /// Nothing was changed yet since the insert started.
    need_undo: bool,
    /// The session goes on after `CTRL-O`.
    restarted: bool,
    /// The session began with `o` or `O`: a repeat begins with a new line.
    opened: bool,
    /// The last line the window showed, and the last line of the buffer,
    /// when the session began.
    shown: (usize, usize),
    /// The indent `^ CTRL-D` took away, which the next line gets back.
    old_indent: usize,
    /// A blank was typed: `<BS>` then takes one blank and not a
    /// `softtabstop`.
    inserted_space: bool,
    /// The character that ends the comment whose middle leader was put in
    /// front of the cursor.
    end_comment: Option<char>,
    keep_undo: KeepUndo,
    /// With a count, the screen column vertical Motions aimed for before
    /// the session: `<Up>` and `<Down>` still aim for it.
    sticky_want: Option<usize>,
    /// The undo step being made, if it began with a key of Insert mode.
    step: Option<Step>,
    /// The uninterrupted run of ASCII text being typed. The Oracle treats
    /// such typeahead as one edit for the mark `.` and the changelist.
    ascii_run: Option<AsciiRun>,
    /// How far the repeat of the typed text for the count is in it.
    replay_index: usize,
    /// The block whose other lines get the typed text when the session ends.
    pub(super) block: Option<super::visual_block::Insert>,
    /// What the keys of Replace mode took away, the last on top: `<BS>`
    /// puts it back.
    pub(super) replaced: Vec<super::replace::Entry>,
    /// The Replace mode `<Insert>` goes to from Insert mode.
    pub(super) replace_was: ReplaceMode,
    /// The line Virtual Replace mode types over.
    pub(super) typed_over: Option<super::replace::TypedOver>,
}

#[derive(Debug)]
struct AsciiRun {
    /// Line and byte column where the run starts.
    start: (usize, usize),
    len: usize,
    ends_in_word: bool,
}

impl InsertSession {
    /// `<CR>` in Virtual Replace mode went on to the line `line`, which was
    /// there before.
    pub(super) fn typed_over(&mut self, line: usize) {
        if let Some(step) = self.step.as_mut() {
            let first = step.over.map_or(step.top, |(first, _)| first);
            step.over = Some((first, line));
        }
    }

    fn new(count: usize, start: (usize, usize)) -> Self {
        InsertSession {
            count,
            typed: Vec::new(),
            recording: true,
            typed_mark: 0,
            last_text: None,
            start,
            origin: start,
            update_origin: true,
            textlen: 0,
            blank_indent: false,
            ai_col: None,
            arrow_used: false,
            need_undo: true,
            restarted: false,
            opened: false,
            shown: (0, 0),
            old_indent: 0,
            inserted_space: false,
            end_comment: None,
            keep_undo: KeepUndo::No,
            sticky_want: None,
            step: None,
            ascii_run: None,
            replay_index: 0,
            block: None,
            replaced: Vec::new(),
            replace_was: ReplaceMode::Replace,
            typed_over: None,
        }
    }

    /// A key that is not text ends the run of ASCII text being typed.
    pub(super) fn end_ascii_run(&mut self) {
        self.ascii_run = None;
    }

    /// The typed text is repeated for the count: each repeat is a run of
    /// its own.
    fn text_replayed(&mut self) {
        if !self.recording && !self.typed.is_empty() {
            if self.replay_index == 0 {
                self.ascii_run = None;
            }
            self.replay_index = (self.replay_index + 1) % self.typed.len();
        }
    }

    /// The text `c` is inserted at `pos`: where the run of ASCII text it
    /// belongs to starts, which is where the mark `.` goes. `word` says
    /// whether `c` is a keyword character an abbreviation could end in,
    /// `room` whether the cursor is in front of `textwidth`, if that is set.
    fn typed_at(&mut self, pos: (usize, usize), c: char, word: bool, room: bool) -> (usize, usize) {
        // `0` and `^` are on their own for `CTRL-D`
        if !(c.is_ascii_graphic() || c == ' ') || matches!(c, '0' | '^') {
            self.ascii_run = None;
            return pos;
        }
        // Vim batches at most 100 ASCII bytes, and none from `textwidth`
        // on. A non-word byte after a word is handled separately, to test
        // for abbreviations.
        if !room
            || self
                .ascii_run
                .as_ref()
                .is_some_and(|run| run.len == 100 || (run.ends_in_word && !word))
        {
            self.ascii_run = None;
        }
        let run = self.ascii_run.get_or_insert(AsciiRun {
            start: pos,
            len: 0,
            ends_in_word: false,
        });
        run.len += 1;
        run.ends_in_word = word;
        run.start
    }

    fn ai_col(&self) -> usize {
        self.ai_col
            .unwrap_or(if self.blank_indent { self.start.1 } else { 0 })
    }

    /// What is before the cursor is no longer there automatically.
    fn clear_ai(&mut self) {
        self.ai_col = Some(self.ai_col());
        self.blank_indent = false;
    }

    /// The undo step being made covers `line` too, of a buffer that has
    /// `lines` lines now.
    pub(super) fn covers(&mut self, line: usize, lines: usize) {
        if let Some(step) = self.step.as_mut() {
            if line + step.lines > step.bottom + lines {
                step.bottom += 1;
            }
        }
    }

    /// Takes the keys of the command that runs out of what was typed.
    fn unrecord(&mut self) {
        if self.recording {
            self.typed.truncate(self.typed_mark);
        }
    }
}

/// Insert mode goes on after the Normal-mode command typed after `CTRL-O`.
#[derive(Debug)]
pub(super) struct Restart {
    /// False until the key after `CTRL-O` is handled.
    pub(super) armed: bool,
    /// How many executed registers and `:normal` commands deep `CTRL-O`
    /// was typed: keys typed deeper are typed by its command.
    pub(super) depth: (usize, usize),
    /// The command typed keys that are not over yet.
    pub(super) waits_for_keys: bool,
    /// The cursor was after the last character of its line.
    at_eol: bool,
    line: usize,
    /// Where charwise text of one line that the command put ends: the
    /// cursor goes after it.
    put_end: Option<(usize, usize)>,
    /// What the dot command repeats as the command: the Change before the
    /// insert, if the insert took its place.
    redo_before: Option<Option<Change>>,
    /// The Replace mode that goes on.
    replace: Option<ReplaceMode>,
}

/// Whether the Insert mode that is on is one that went on after the command
/// typed after `CTRL-O`, with nothing typed since.
pub(super) fn went_on(state: &State) -> bool {
    let session = state.insert.as_ref();
    session.is_some_and(|session| session.restarted && session.arrow_used)
}

/// What the dot command repeats instead of the last Change, if it is the
/// command typed after Insert-mode `CTRL-O`.
pub(super) fn redo_after_ctrl_o(state: &State) -> Option<Option<Change>> {
    state.insert_restart.as_ref()?.redo_before.clone()
}

/// A put command put charwise text of one line that ends before line and
/// byte column `end`: after Insert-mode `CTRL-O`, Insert mode goes on there.
pub(super) fn put_after_ctrl_o(state: &mut State, end: (usize, usize)) {
    // only where the put is the command itself, not a key it typed
    let (executed, normal) = state.typeahead.depth();
    if let Some(restart) = state.insert_restart.as_mut() {
        if executed <= restart.depth.0 && normal <= restart.depth.1 {
            restart.put_end = Some(end);
        }
    }
}

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("gi", "Insert at last insertion"),
        ("gI", "Insert at first column"),
    ]);
    bindings.normal("i", Command::change(insert));
    bindings.normal("<Insert>", Command::change(insert));
    bindings.normal("a", Command::change(append));
    bindings.normal("I", Command::change(insert_first_nonblank));
    // the Oracle starts this one even where no change can be made: what
    // is typed then fails
    bindings.normal(
        "gI",
        Command {
            refused: None,
            ..Command::change(insert_first_column)
        },
    );
    bindings.normal("A", Command::change(append_line_end));
    // where no change can be made this one fails after the cursor moved
    bindings.normal(
        "gi",
        Command {
            refused: None,
            ..Command::change(insert_at_mark)
        },
    );
    bindings.normal("o", Command::change(|cx| open(cx, false)));
    bindings.normal("O", Command::change(|cx| open(cx, true)));

    // a line break says itself what it does where no change can be made
    for keys in ["<CR>", "<C-m>", "<C-j>", "<NL>"] {
        bindings.insert(keys, Command::new(new_line));
    }

    let mut insert = |keys: &[&str], run: fn(&mut Cx)| {
        for keys in keys {
            bindings.insert(keys, Command::new(run));
        }
    };
    insert(&["<Esc>", "<C-[>"], |cx| leave(cx, Leave::Esc));
    insert(&["<C-c>"], |cx| {
        // the other lines of a block do not get what was typed
        if let Some(session) = cx.state.insert.as_mut() {
            session.block = None;
        }
        leave(cx, Leave::NoRepeat)
    });
    insert(&["<C-o>"], |cx| leave(cx, Leave::Once));
    // Without language mappings CTRL-^ inserts nothing, but like other
    // commands it separates runs of typed text for the change mark.
    insert(&["<C-^>"], unrecord);

    insert(&["<Left>"], left);
    insert(&["<Right>"], right);
    insert(&["<Up>"], |cx| vertical(cx, false, false));
    insert(&["<Down>"], |cx| vertical(cx, true, false));
    insert(&["<S-Left>", "<C-Left>"], word_left);
    insert(&["<S-Right>", "<C-Right>"], word_right);
    insert(&["<Home>"], |cx| home(cx, false));
    insert(&["<C-Home>"], |cx| home(cx, true));
    insert(&["<End>"], |cx| end(cx, false));
    insert(&["<C-End>"], |cx| end(cx, true));
    insert(&["<PageUp>", "<S-Up>"], |cx| page(cx, false));
    insert(&["<PageDown>", "<S-Down>"], |cx| page(cx, true));

    let mut continuation = |keys: &[&str], doc, run: fn(&mut Cx)| {
        bindings.insert_continuation(keys, doc, Command::new(run))
    };
    continuation(
        &["<C-\\><C-n>", "<C-\\><C-g>"],
        "Leave Insert or Replace",
        |cx| leave(cx, Leave::NoRepeat),
    );
    continuation(&["<C-g>u"], "Start new undo step", |cx| {
        unrecord(cx);
        break_undo(cx);
    });
    continuation(&["<C-g>U"], "Keep undo step for next cursor move", |cx| {
        if let Some(session) = cx.state.insert.as_mut() {
            // it is typed again only with the cursor key it holds for
            session.unrecord();
            session.keep_undo = KeepUndo::Next;
        }
    });
    continuation(
        &["<C-g>j", "<C-g><C-j>", "<C-g><Down>"],
        "Down to starting column",
        |cx| vertical(cx, true, true),
    );
    continuation(
        &["<C-g>k", "<C-g><C-k>", "<C-g><Up>"],
        "Up to starting column",
        |cx| vertical(cx, false, true),
    );

    // the keys that change text: where no change can be made they fail
    let mut edit = |keys: &[&str], run: fn(&mut Cx)| {
        for keys in keys {
            bindings.insert(keys, Command::edit(run));
        }
    };
    edit(&["<Tab>", "<C-i>"], tab);
    edit(&["<BS>", "<C-h>"], |cx| backspace(cx, Bs::Char));
    // The Oracle maps `CTRL-W` and `CTRL-U` to themselves after `CTRL-G u`:
    // typed, they start an undo step; repeated, they do not.
    edit(&["<C-w>"], |cx| {
        if !cx.state.typeahead.replaying() {
            break_undo(cx);
        }
        backspace(cx, Bs::Word);
    });
    edit(&["<C-u>"], |cx| {
        if !cx.state.typeahead.replaying() {
            break_undo(cx);
        }
        backspace(cx, Bs::Line);
    });
    edit(&["<Del>"], delete_under);
    edit(&["<C-t>"], |cx| shift(cx, false));
    edit(&["<C-d>"], |cx| shift(cx, true));
    edit(&["<C-e>"], |cx| copy_character(cx, true));
    edit(&["<C-y>"], |cx| copy_character(cx, false));
    edit(&["<C-a>"], |cx| insert_last(cx, false));
    edit(&["<C-@>", "<C-Space>"], |cx| insert_last(cx, true));

    let register = |run: fn(&mut Cx)| Command {
        arg: Arg::Char(&[("register", "Insert register")]),
        ..Command::edit(run)
    };
    bindings.insert("<C-r>", register(|cx| insert_register(cx, false)));
    bindings.insert_continuation(
        &["<C-r><C-r>"],
        "Insert register literally",
        register(|cx| insert_register(cx, true)),
    );
    bindings.insert_continuation(
        &["<C-r><C-o>"],
        "Put register as is",
        register(|cx| put_register(cx, false)),
    );
    bindings.insert_continuation(
        &["<C-r><C-p>"],
        "Put register with indent",
        register(|cx| put_register(cx, true)),
    );
}

// ----- options ------------------------------------------------------------------

/// The options Insert mode goes by, for the current buffer.
pub(super) struct Opts {
    pub(super) autoindent: bool,
    expandtab: bool,
    smarttab: bool,
    shiftwidth: usize,
    softtabstop: usize,
    tabstop: usize,
    textwidth: usize,
    formatoptions: String,
    backspace: String,
    whichwrap: String,
}

impl Opts {
    pub(super) fn of(cx: &Cx) -> Opts {
        let editor = &*cx.helix.editor;
        let flag = |opt| editor.option(opt) == Value::Bool(true);
        let number = |opt| match editor.option(opt) {
            Value::Number(number) => number,
            _ => 0,
        };
        let string = |opt| match editor.option(opt) {
            Value::String(string) => string,
            _ => String::new(),
        };
        let tabstop = number(Opt::Tabstop).max(1) as usize;
        let shiftwidth = match number(Opt::Shiftwidth) {
            width if width <= 0 => tabstop,
            width => width as usize,
        };
        Opts {
            autoindent: flag(Opt::Autoindent),
            expandtab: flag(Opt::Expandtab),
            smarttab: flag(Opt::Smarttab),
            shiftwidth,
            softtabstop: match number(Opt::Softtabstop) {
                width if width < 0 => shiftwidth,
                width => width as usize,
            },
            tabstop,
            textwidth: number(Opt::Textwidth).max(0) as usize,
            formatoptions: string(Opt::Formatoptions),
            backspace: string(Opt::Backspace),
            whichwrap: string(Opt::Whichwrap),
        }
    }

    fn formats(&self, flag: char) -> bool {
        self.formatoptions.contains(flag)
    }

    /// Whether `backspace` lets `<BS>` go over what `what` stands for: `i`
    /// the automatic indent, `l` a line break, `s` the start of the insert,
    /// `p` the start of the insert for `CTRL-W` and `CTRL-U` too.
    fn backspaces(&self, what: char) -> bool {
        self.backspace.contains(what)
    }

    /// The blanks that make an indent of `width` screen columns.
    pub(super) fn indent(&self, width: usize) -> Vec<char> {
        let (tabs, spaces) = if self.expandtab {
            (0, width)
        } else {
            (width / self.tabstop, width % self.tabstop)
        };
        let mut indent = vec!['\t'; tabs];
        indent.resize(tabs + spaces, ' ');
        indent
    }

    /// The width of `c` in screen column `column`.
    pub(super) fn width(&self, c: char, column: usize) -> usize {
        if c == '\t' {
            self.tabstop - column % self.tabstop
        } else if c == '\0' {
            // drawn as `^@`, as the other control characters are
            2
        } else {
            c.width().unwrap_or(2)
        }
    }

    /// The screen column the character at `col` of `line` starts in.
    pub(super) fn column(&self, line: &[char], col: usize) -> usize {
        line.iter()
            .take(col)
            .fold(0, |column, &c| column + self.width(c, column))
    }

    /// The width in screen columns of the blanks `line` starts with.
    pub(super) fn indent_width(&self, line: &[char]) -> usize {
        self.column(line, first_nonblank(line))
    }

    /// The character of `line` that fills screen column `column`, or the end
    /// of the line.
    fn at_column(&self, line: &[char], column: usize) -> usize {
        let mut at = 0;
        for (col, &c) in line.iter().enumerate() {
            at += self.width(c, at);
            if at > column {
                return col;
            }
        }
        line.len()
    }
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

/// How many blanks `line` starts with.
fn first_nonblank(line: &[char]) -> usize {
    line.iter().take_while(|&&c| is_blank(c)).count()
}

// ----- the buffer ---------------------------------------------------------------

/// Line and character column of the cursor.
pub(super) fn coords(cx: &Cx) -> (usize, usize) {
    let pos = cx.cursor();
    cx.with_buffer_text(|text| {
        let line = text::line_of(text, pos);
        let start = text::line_start(text, line);
        (line, pos.clamp(start, text::line_end(text, line)) - start)
    })
}

/// The characters of `line`, without its line ending.
pub(super) fn line_chars(cx: &Cx, line: usize) -> Vec<char> {
    cx.with_buffer_text(|text| {
        text.slice(text::line_start(text, line)..text::line_end(text, line))
            .chars()
            .collect()
    })
}

pub(super) fn last_line(cx: &Cx) -> usize {
    cx.with_buffer_text(text::last_line)
}

/// The position of character column `col` of `line`, at most its end.
pub(super) fn pos_of(cx: &Cx, line: usize, col: usize) -> usize {
    cx.with_buffer_text(|text| {
        text::line_start(text, line)
            .saturating_add(col)
            .min(text::line_end(text, line))
    })
}

/// Line and byte column of character column `col` of `line`.
fn byte_coords(cx: &Cx, (line, col): (usize, usize)) -> (usize, usize) {
    let pos = pos_of(cx, line, col);
    cx.with_buffer_text(|text| text::coords(text, pos))
}

/// Line and byte column of the cursor, as vim counts columns.
fn byte_cursor(cx: &Cx) -> (usize, usize) {
    let pos = cx.cursor();
    cx.with_buffer_text(|text| text::coords(text, pos))
}

/// The byte column of character column `col` of `line`.
fn bytes(line: &[char], col: usize) -> usize {
    line.iter().take(col).map(|c| c.len_utf8()).sum()
}

/// The character column of byte column `byte` of `line`, at most its end.
fn chars_at(line: &[char], byte: usize) -> usize {
    let mut at = 0;
    line.iter()
        .take_while(|c| {
            at += c.len_utf8();
            at <= byte
        })
        .count()
}

pub(super) fn goto(cx: &mut Cx, line: usize, col: usize) {
    let pos = pos_of(cx, line, col);
    cx.set_insert_cursor(pos);
}

/// Replaces the text between two positions. The mark `.` goes there, as
/// the buffer sets it for every change.
pub(super) fn change(cx: &mut Cx, from: usize, to: usize, with: &str) {
    if super::modifiable::refuse_in_insert(cx.helix.editor) {
        return;
    }
    let transaction = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        let with = (!with.is_empty()).then(|| Tendril::from(with));
        Transaction::change(doc.text(), [(from, to, with)].into_iter())
    };
    cx.apply(&transaction);
}

/// Gives `line` the characters `new`.
fn set_line(cx: &mut Cx, line: usize, new: &[char]) {
    let old = line_chars(cx, line);
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if prefix == old.len() && prefix == new.len() {
        return;
    }
    let start = pos_of(cx, line, 0);
    let with: String = new[prefix..new.len() - suffix].iter().collect();
    change(cx, start + prefix, start + old.len() - suffix, &with);
}

/// Insert completion puts `with` in place of the text between `from` and
/// `to` and the cursor at `cursor`. The mark `.` goes on the character in
/// front of the cursor, as the Oracle sets it even where no match is found.
pub(super) fn completed(cx: &mut Cx, from: usize, to: usize, with: &str, cursor: usize) {
    if super::modifiable::refuse_in_insert(cx.helix.editor) {
        return;
    }
    let same = cx.with_buffer_text(|text| text.slice(from..to) == with);
    if !same {
        stop_arrow(cx);
        if let Some(session) = cx.state.insert.as_mut() {
            session.end_ascii_run();
            session.clear_ai();
        }
        if cx.helix.editor.replace_mode().is_some() {
            // Take back just the changed suffix, restoring the text under
            // it. Typing the new suffix saves what an eventual BS restores.
            while cx.cursor() > from {
                let before = cx.cursor();
                super::replace::back(cx);
                if cx.cursor() >= before {
                    break;
                }
            }
            for c in with.chars() {
                super::replace::put(cx, c);
            }
        } else {
            change(cx, from, to, with);
        }
    }
    cx.set_insert_cursor(cursor);
    let mark = cx.with_buffer_text(|text| {
        let start = text::line_start(text, text::line_of(text, cursor));
        (cursor > start).then(|| text::coords(text, cursor - 1))
    });
    if let Some(mark) = mark {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.relocate_change(view.id, mark);
    }
}

/// Puts the mark `.` at `pos`.
pub(super) fn changed_at(cx: &mut Cx, pos: usize) {
    let mark = cx.with_buffer_text(|text| text::coords(text, pos));
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.marks.relocate_change(view.id, mark);
}

/// Insert completion goes on in a new line, which is opened as `<CR>`
/// opens it and repeated as that key.
pub(super) fn completed_line(cx: &mut Cx) {
    if let Some(session) = cx.state.insert.as_mut() {
        session.end_ascii_run();
        if session.recording {
            session.typed.push(Input::Key(KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::NONE,
            }));
        }
    }
    new_line(cx);
}

/// Tells what follows the keys of Insert mode, as the completion popup
/// does, which kind of command ran.
fn ran(cx: &mut Cx, kind: EditKind) {
    helix_event::dispatch(PostCommand { kind, cx: cx.helix });
}

/// With auto-pairs on, the pair `<BS>` deletes with the character before
/// the cursor: from where to where.
/// Runs `f` on the auto-pairs the buffer has where the cursor is, and on
/// its text. `None` with no auto-pairs: none are configured, or the
/// language there has none.
fn with_pairs<T>(cx: &Cx, f: impl FnOnce(&AutoPairs, &Rope) -> T) -> Option<T> {
    let editor = &*cx.helix.editor;
    let (view, doc) = helix_view::current_ref!(editor);
    let loader = editor.syn_loader.load();
    let pairs = doc.auto_pairs(editor, &loader, view)?;
    Some(f(pairs, doc.text()))
}

fn pair_deletion(cx: &Cx) -> Option<(usize, usize)> {
    // typed again, the key takes one character and `<Del>` the other
    if cx.state.typeahead.replaying() {
        return None;
    }
    let (view, doc) = helix_view::current_ref!(cx.helix.editor);
    let range = doc.selection(view.id).primary();
    let deleted = with_pairs(cx, |pairs, text| hook_delete(text, &range, pairs))?;
    deleted.map(|(deletion, _)| deletion)
}

pub(super) fn line_ending(cx: &Cx) -> &'static str {
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    doc.line_ending.as_str()
}

// ----- entering Insert mode -----------------------------------------------------

/// Starts an Insert-mode session before the character at `pos`.
pub fn start(cx: &mut Cx, pos: usize) {
    let want = cx.want_column();
    // an Operator or `o` began the Change, and its undo step, before
    let begun = cx.state.change_origin.is_some();
    cx.set_insert_cursor(pos);
    cx.begin_change(pos);
    let start = byte_cursor(cx);
    let mut session = InsertSession::new(cx.count1(), start);
    session.textlen = line_width(cx, start.0);
    session.shown = {
        let (view, doc) = helix_view::current_ref!(cx.helix.editor);
        let geometry = view.viewport(doc);
        let top = text::line_of(doc.text().slice(..), doc.view_offset(view.id).anchor);
        (geometry.bottom(top), geometry.last)
    };
    if session.count > 1 {
        session.sticky_want = Some(want);
        cx.state.want_column = Some(want);
    }
    if !begun {
        session.step = Some(Step {
            top: start.0,
            bottom: start.0,
            lines: last_line(cx) + 1,
            over: None,
        });
    }
    cx.state.insert = Some(session);
    hold_line_undo(cx, true);
    cx.helix.editor.replace = None;
    cx.set_mode(Mode::Insert);
}

/// The screen width of `line`.
fn line_width(cx: &Cx, line: usize) -> usize {
    let line = line_chars(cx, line);
    Opts::of(cx).column(&line, line.len())
}

fn insert(cx: &mut Cx) {
    let pos = cx.cursor();
    let want = cx.state.want_column;
    start(cx, pos);
    if super::VirtualSpace::of(cx.helix.editor) == super::VirtualSpace::All {
        cx.state.want_column = want;
    }
}

fn append(cx: &mut Cx) {
    let pos = cx.cursor();
    let pos = cx.with_buffer_text(|text| text::next_char(text, pos));
    start(cx, pos);
}

/// `I`: inserts before the first character of the line that is not a blank.
fn insert_first_nonblank(cx: &mut Cx) {
    let (line, _) = coords(cx);
    let col = first_nonblank(&line_chars(cx, line));
    let pos = pos_of(cx, line, col);
    start(cx, pos);
}

/// `gI`: inserts in the first column.
fn insert_first_column(cx: &mut Cx) {
    let (line, _) = coords(cx);
    let pos = pos_of(cx, line, 0);
    start(cx, pos);
}

fn append_line_end(cx: &mut Cx) {
    let (line, _) = coords(cx);
    let pos = pos_of(cx, line, usize::MAX);
    start(cx, pos);
}

/// `gi`: inserts where Insert mode was left last, the mark `^`.
fn insert_at_mark(cx: &mut Cx) {
    let mark = helix_view::doc!(cx.helix.editor).marks.get('^');
    let pos = match mark {
        Some(mark) => cx.with_buffer_text(|text| text::at_coords(text, mark)),
        None => cx.cursor(),
    };
    if super::modifiable::is_off(cx.helix.editor) {
        cx.set_insert_cursor(pos);
        return super::modifiable::refuse_at(cx);
    }
    // the dot command repeats it as `i`
    if let Some(change) = cx.state.change.as_mut() {
        change.keys = keys::parse("i");
    }
    start(cx, pos);
}

/// `o` and `O`: opens a line below or above the cursor line and inserts
/// there.
fn open(cx: &mut Cx, above: bool) {
    // the line opens above or below all the lines of a closed fold
    let line = cx.with_buffer_text(|t| text::line_of(t, cx.cursor()));
    if let Some((first, last)) = super::fold::closed_at(cx.helix.editor, line) {
        let line = if above { first } else { last };
        let pos = cx.with_buffer_text(|t| text::line_start(t, line));
        super::set_cursor(cx.helix.editor, pos);
    }
    let cursor = cx.cursor();
    let want = cx.want_column();
    cx.begin_change(cursor);
    let opts = Opts::of(cx);
    let how = Open {
        above,
        split: false,
        comments: opts.formats('o'),
        delete_blanks: false,
    };
    let opened = open_line(cx, &opts, how, 0, false);
    let pos = cx.cursor();
    start(cx, pos);
    if let Some(session) = cx.state.insert.as_mut() {
        // the insert starts with the line
        session.start.1 = 0;
        session.origin.1 = 0;
        session.opened = true;
        session.blank_indent = opened.auto;
        session.ai_col = Some(opened.ai_col);
        session.end_comment = opened.end_comment;
        if session.count > 1 {
            session.sticky_want = Some(want);
            cx.state.want_column = Some(want);
        }
    }
}

// ----- the session --------------------------------------------------------------

pub(super) fn unrecord(cx: &mut Cx) {
    if let Some(session) = cx.state.insert.as_mut() {
        session.unrecord();
    }
}

/// What the engine calls after every key of Insert mode. `text` is the
/// character the key inserted, if it was text.
pub(super) fn after_key(state: &mut State, text: Option<char>) {
    if let Some(session) = state.insert.as_mut() {
        if !session.arrow_used {
            // vertical Motions aim for the column of the cursor again
            state.want_column = session.sticky_want;
        }
        session.last_text = text;
        if session.update_origin {
            session.origin = session.start;
        }
        session.keep_undo = match session.keep_undo {
            KeepUndo::Next => KeepUndo::Now,
            _ => KeepUndo::No,
        };
    }
}

/// Before a key changes the text: after a key that moved the cursor, the
/// insert starts anew here, with its own undo step, and is what the dot
/// command repeats.
fn stop_arrow(cx: &mut Cx) {
    let cursor = cx.cursor();
    let start = byte_cursor(cx);
    let textlen = line_width(cx, start.0);
    let lines = last_line(cx) + 1;
    let fresh = cx.state.change_origin.is_none();
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    if fresh {
        session.step = Some(Step {
            top: start.0,
            bottom: start.0,
            lines,
            over: None,
        });
    } else if let Some(step) = session.step.as_mut() {
        step.top = step.top.min(start.0);
    }
    let mut anew = false;
    if session.arrow_used {
        session.start = start;
        if start.1 > session.origin.1 && !session.need_undo {
            session.update_origin = false;
        }
        if session.update_origin {
            session.origin = start;
        }
        session.textlen = textlen;
        session.ai_col = Some(0);
        session.arrow_used = false;
        if session.recording {
            let mark = session.typed_mark.min(session.typed.len());
            session.typed.drain(..mark);
            session.typed_mark = 0;
            anew = true;
        }
    }
    if session.need_undo {
        // the first change since the insert began anew: `U` puts back
        // the line as it is now
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.save_line_undo(view.id, start.0);
    }
    session.need_undo = false;
    if anew {
        cx.state.change = Some(Change {
            register: None,
            count: Some(1),
            keys: keys::parse("i"),
            inserted: Vec::new(),
            visual: None,
            filter: false,
        });
    }
    cx.begin_change(cursor);
}

/// While Insert mode is on, the line `U` puts back is saved by the first
/// change of an insert and not by what is typed after it.
fn hold_line_undo(cx: &mut Cx, held: bool) {
    helix_view::doc_mut!(cx.helix.editor).line_undo_held = held;
}

/// The undo step being made ends: an undo or a redo of it leaves the marks
/// `[` and `]` on the lines vim saves for it.
fn end_step(cx: &mut Cx) {
    let lines = last_line(cx) + 1;
    let changed = !helix_view::doc!(cx.helix.editor).changes().is_empty();
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    // the step of a block covers its other lines too, which get the typed
    // text when the session ends: its marks are read off the lines
    let block = session.block.is_some();
    let Some(step) = session.step.take() else {
        return;
    };
    if changed && !block {
        let after = (step.bottom + lines).saturating_sub(step.lines);
        let (first, undo_end, redo_end) = (step.top, step.bottom, after.max(step.top));
        cx.state.undo_lines = Some(match step.over {
            Some((undo_changed, redo_changed)) => UndoLines::TypedOver {
                first,
                undo_end,
                redo_end,
                undo_changed,
                redo_changed,
            },
            None => UndoLines::Typed {
                first,
                undo_end,
                redo_end,
            },
        });
    }
}

/// A key moves the cursor away from `end`: the insert ends there.
fn start_arrow(cx: &mut Cx, end: usize) {
    ran(cx, EditKind::Other);
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    session.unrecord();
    if session.arrow_used {
        return;
    }
    stop_insert(cx, end, false);
    if let Some(session) = cx.state.insert.as_mut() {
        session.arrow_used = true;
        // `<BS>` puts nothing back that was replaced before
        session.replaced.clear();
        session.typed_over = None;
        // a count repeats nothing after the cursor was moved
        session.count = 1;
        session.sticky_want = None;
    }
    super::commit_step(cx.state, cx.helix.editor);
}

/// The text of the register `.` for what was typed.
fn text_of(typed: &[Input]) -> String {
    let mut text = String::new();
    for input in typed {
        match *input {
            Input::Text(c) => text.push(c),
            Input::Key(key) => match (key.code, key.modifiers) {
                (KeyCode::Enter, _) => text.push('\n'),
                (KeyCode::Tab, KeyModifiers::NONE) => text.push('\t'),
                (KeyCode::Char(c), KeyModifiers::NONE) => text.push(c),
                (KeyCode::Char(c), KeyModifiers::CONTROL) => text.push(match c {
                    'j' | 'm' => '\n',
                    'i' => '\t',
                    ' ' => '\0',
                    c => char::from((c.to_ascii_uppercase() as u8) & 0x1f),
                }),
                // a key with no character form, in key notation
                (code, modifiers) => {
                    let name = match code {
                        KeyCode::Backspace => "BS".into(),
                        KeyCode::Delete => "Del".into(),
                        KeyCode::Left => "Left".into(),
                        KeyCode::Right => "Right".into(),
                        KeyCode::Up => "Up".into(),
                        KeyCode::Down => "Down".into(),
                        KeyCode::Home => "Home".into(),
                        KeyCode::End => "End".into(),
                        KeyCode::PageUp => "PageUp".into(),
                        KeyCode::PageDown => "PageDown".into(),
                        code => format!("{code:?}"),
                    };
                    text.push('<');
                    if modifiers.contains(KeyModifiers::CONTROL) {
                        text.push_str("C-");
                    }
                    if modifiers.contains(KeyModifiers::SHIFT) {
                        text.push_str("S-");
                    }
                    text.push_str(&name);
                    text.push('>');
                }
            },
        }
    }
    text
}

/// The insert ends at `end`, for good (`esc`) or because the cursor moved
/// away. What was typed becomes the register `.` and what the dot command
/// repeats, blanks nothing was typed after go, and the marks `[` and `]`
/// are set.
fn stop_insert(cx: &mut Cx, end: usize, esc: bool) {
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let typed = session.typed.clone();
    let (restarted, auto, start) = (session.restarted, session.blank_indent, session.start);
    session.clear_ai();
    end_step(cx);

    if !restarted || !typed.is_empty() {
        cx.helix.editor.registers.set_last_inserted(text_of(&typed));
        cx.state.last_insert = typed.clone();
    }
    if let Some(mut change) = cx.state.change.take() {
        change.inserted = typed;
        change.inserted.push(Input::Key(ESC));
        cx.state.redo = Some(change);
    }

    let cursor = coords(cx);
    let (end_line, end_col) = cx.with_buffer_text(|text| {
        let line = text::line_of(text, end);
        (line, end - text::line_start(text, line))
    });
    let mut end_mark = byte_coords(cx, (end_line, end_col));
    if auto && (esc || cursor.0 != end_line) {
        let mut line = line_chars(cx, end_line);
        let before = end_col.min(line.len());
        let mut col = before;
        let mut under;
        loop {
            if col == line.len() && col > 0 {
                col -= 1;
            }
            under = line.get(col).copied();
            if !under.is_some_and(is_blank) {
                break;
            }
            line.remove(col);
            if col == line.len() && col > 0 {
                col -= 1;
            }
        }
        set_line(cx, end_line, &line);
        if cursor.0 != end_line {
            goto(cx, cursor.0, cursor.1);
        } else {
            if col < before && under.is_some() && col + 1 >= line.len() {
                // back after the last character
                col += 1;
            }
            goto(cx, end_line, col.min(before));
        }
        if esc {
            end_mark = byte_coords(cx, coords(cx));
        }
    }

    helix_view::doc_mut!(cx.helix.editor).change_marks = [Some(start), Some(end_mark)];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leave {
    /// `<Esc>`: the typed text is repeated for the count first.
    Esc,
    /// `CTRL-C` and `CTRL-\ CTRL-N`: no repeat.
    NoRepeat,
    /// `CTRL-O`: Insert mode goes on after one Normal-mode command.
    Once,
}

fn to_normal(cx: &mut Cx) {
    let old_mode = cx.helix.editor.mode;
    if old_mode == Mode::Normal {
        return;
    }
    // not through the editor, which would take blanks typed on a new line
    // for an indent it put there
    cx.helix.editor.mode = Mode::Normal;
    cx.helix.editor.replace = None;
    helix_event::dispatch(OnModeSwitch {
        old_mode,
        new_mode: Mode::Normal,
        cx: cx.helix,
    });
}

/// Leaves Insert mode as `CTRL-C` does, for a key that goes on in Normal
/// mode: `<F1>`.
pub(super) fn leave_without_repeat(cx: &mut Cx) {
    leave(cx, Leave::NoRepeat);
}

/// Leaves Insert mode as `CTRL-O` does, for keys that a command types in
/// Normal mode: those of `:normal`. Insert mode goes on when they are over.
pub(super) fn leave_for_keys(cx: &mut Cx) {
    if cx.state.insert.is_none() {
        return;
    }
    leave(cx, Leave::Once);
    if let Some(restart) = cx.state.insert_restart.as_mut() {
        // no key of the user's is the command: the keys that wait are
        restart.armed = true;
    }
}

/// Leaves Insert mode: the cursor goes on the last inserted character.
fn leave(cx: &mut Cx, how: Leave) {
    let Some(session) = cx.state.insert.as_mut() else {
        to_normal(cx);
        return;
    };
    session.unrecord();
    let before = cx.cursor();
    let column = cursor_column(cx);
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let arrow_used = session.arrow_used;
    let redo_before = cx.state.redo.clone();
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    if !session.arrow_used {
        if how == Leave::Esc && session.count > 1 {
            // the repeats are typed again, through the typeahead queue
            let repeats = session.count - 1;
            session.count = 1;
            session.recording = false;
            let mut replay = Vec::new();
            for _ in 0..repeats {
                if session.opened {
                    replay.push(Input::Key(ENTER));
                }
                replay.extend(&session.typed);
            }
            let one_repeat = replay.len() / repeats;
            replay.push(Input::Key(ESC));
            // the window does not follow the cursor while the text is
            // repeated: it does once before the last repeat, from what it
            // showed before the command, and then again
            if repeats > 1 {
                let (bottom, last) = session.shown;
                cx.state.follow_held = Some(FollowHeld {
                    until: cx.state.typeahead.len() + one_repeat + 1,
                    bottom: bottom.min(last.saturating_sub(usize::from(session.opened))),
                });
            }
            cx.state.typeahead.replay(replay);
            return;
        }
        let end = cx.cursor();
        stop_insert(cx, end, true);
    }
    let session = cx.state.insert.take();
    hold_line_undo(cx, false);
    // with a count, vertical Motions did not aim for the column of the
    // cursor while the text was typed
    let sticky = session
        .as_ref()
        .is_some_and(|session| session.sticky_want.is_some());
    // nothing was typed since the last `CTRL-O`: they aim where they did
    let want = session
        .as_ref()
        .filter(|session| session.restarted && session.arrow_used)
        .and(cx.state.want_column);
    let block = session.and_then(|session| session.block);

    let cursor = cx.cursor();
    let (mark, line, line_start, at_eol) = cx.with_buffer_text(|text| {
        let line = text::line_of(text, cursor);
        (
            text::coords(text, cursor),
            line,
            text::line_start(text, line),
            cursor >= text::line_end(text, line),
        )
    });
    super::marks::insert_left(cx.helix.editor, mark);
    let replace = cx.helix.editor.replace_mode();
    to_normal(cx);
    if how == Leave::Once {
        cx.state.insert_restart = Some(Restart {
            armed: false,
            depth: cx.state.typeahead.depth(),
            waits_for_keys: false,
            at_eol,
            line,
            put_end: None,
            redo_before: (!arrow_used).then_some(redo_before),
            replace,
        });
        // the cursor stays, unless it is after the end of the line
        cx.set_cursor(cursor);
        if sticky {
            // from here on they aim for the column the cursor is in now
            cx.state.want_column = Some(cursor_column(cx));
        } else if want.is_some() {
            cx.state.want_column = want;
        } else if at_eol {
            // the cursor counts as after the end of the line still
            cx.state.want_column = Some(column);
        }
    } else {
        // A nested :normal insert can leave the cursor after the end of
        // a different line than the outer insert suspended by CTRL-O.
        if at_eol {
            if let Some(restart) = cx.state.insert_restart.as_mut().filter(|r| r.at_eol) {
                restart.line = line;
            }
        }
        let pos = if cursor > line_start {
            cx.with_buffer_text(|text| text::prev_char(text, cursor))
        } else {
            cursor
        };
        cx.set_cursor(pos);
    }
    if let Some(block) = block {
        // after `CTRL-O` too: Insert mode goes on without the block
        super::visual_block::insert_ended(cx, block);
    }
    if cursor != before {
        // an indent nothing was typed after went: vertical Motions still
        // aim for the column after it
        cx.state.want_column = Some(column);
    }
}

/// Goes back to Insert mode after the Normal-mode command typed after
/// `CTRL-O`. A cursor that was after the end of its line, or that the
/// command sent to the end of a line, goes after the end of the line again.
pub(super) fn restart(cx: &mut Cx) {
    let Some(restart) = cx.state.insert_restart.take() else {
        return;
    };
    let cursor = cx.cursor();
    let want_column = cx.state.want_column;
    let pos = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        let text = doc.text().slice(..);
        let line = text::line_of(text, cursor);
        let end = text::line_end(text, line);
        let wants_more = want_column
            .is_some_and(|column| column > text::column_of(text, cursor, doc.tab_width()));
        let after = text::next_char(text, cursor);
        if let Some(put_end) = restart.put_end {
            text::at_coords(text, put_end)
        } else if ((restart.at_eol && line == restart.line) || wants_more)
            && cursor < end
            && after == end
        {
            end
        } else {
            cursor
        }
    };
    cx.count = None;
    cx.set_insert_cursor(pos);
    let start = byte_cursor(cx);
    let mut session = InsertSession::new(1, start);
    session.textlen = line_width(cx, start.0);
    session.arrow_used = true;
    session.restarted = true;
    cx.state.insert = Some(session);
    hold_line_undo(cx, true);
    // `<Up>` and `<Down>` aim for the column the command aimed for
    cx.state.want_column = want_column;
    cx.helix.editor.replace = restart.replace;
    cx.set_mode(Mode::Insert);
}

/// `CTRL-G u`: what is typed from here on is an undo step of its own.
fn break_undo(cx: &mut Cx) {
    let start = byte_cursor(cx);
    end_step(cx);
    super::commit_step(cx.state, cx.helix.editor);
    if let Some(session) = cx.state.insert.as_mut() {
        session.need_undo = true;
        session.update_origin = false;
        session.start = start;
    }
}

// ----- text ---------------------------------------------------------------------

/// A character is typed as text.
pub(super) fn text(cx: &mut Cx, c: char) {
    if cx.state.insert.is_none() {
        crate::commands::insert::insert_char(cx.helix, c);
        return;
    }
    if super::modifiable::refuse_in_insert(cx.helix.editor) {
        return;
    }
    stop_arrow(cx);
    if let Some(session) = cx.state.insert.as_mut() {
        if c == ' ' {
            session.inserted_space = true;
        }
        if session.recording {
            session.typed.push(Input::Text(c));
        }
    }
    // a pair is made for a key, not for text the engine types again
    let pair = !cx.state.typeahead.replaying();
    if let Some(paired) = insert_char(cx, c, true, pair) {
        paired.record(cx.state);
    }
    after_key(cx.state, Some(c));
    // the automatic popup of completions follows what is typed
    helix_event::dispatch(PostInsertChar { c, cx: cx.helix });
}

/// A completion put `new` where `old` was typed in front of the cursor:
/// in what the dot command, a count and the register `.` repeat, the text
/// typed gives way to the text put there. `<BS>` left `kept` characters of
/// `old` at least while the completion went on: the ones it took away are
/// typed and deleted again, as the Oracle repeats them.
pub(super) fn retyped(state: &mut State, old: &str, new: &str, kept: usize) {
    let Some(session) = state.insert.as_mut().filter(|s| s.recording) else {
        return;
    };
    let old: Vec<char> = old.chars().collect();
    // as much of the old text as was typed in this insert
    let mut typed = 0;
    while typed < old.len() {
        match session.typed.last() {
            Some(Input::Text(c)) if *c == old[old.len() - 1 - typed] => {
                session.typed.pop();
                typed += 1;
            }
            _ => break,
        }
    }
    let backspace = KeyEvent {
        code: KeyCode::Backspace,
        modifiers: KeyModifiers::NONE,
    };
    let before = &old[..old.len() - typed];
    let kept = kept.min(old.len());
    if kept < old.len() && new.chars().take(kept).eq(old[..kept].iter().copied()) {
        // the keyword as it was typed, the characters of it that went, and
        // what came after them
        session
            .typed
            .extend(old[before.len()..].iter().copied().map(Input::Text));
        let deleted = std::iter::repeat_n(Input::Key(backspace), old.len() - kept);
        session.typed.extend(deleted);
        session
            .typed
            .extend(new.chars().skip(kept).map(Input::Text));
        return;
    }
    // of the text that was there before, what is gone is deleted again
    let kept = new.chars().zip(before).take_while(|(a, b)| a == *b).count();
    let deleted = std::iter::repeat_n(Input::Key(backspace), before.len() - kept);
    session.typed.extend(deleted);
    session
        .typed
        .extend(new.chars().skip(kept).map(Input::Text));
}

/// The automatic popup of completions put `new` where `old` was in front
/// of the cursor.
pub(super) fn popup_completed(cx: &mut Cx, old: &str, new: &str) {
    stop_arrow(cx);
    if let Some(session) = cx.state.insert.as_mut() {
        session.end_ascii_run();
        session.clear_ai();
    }
    retyped(cx.state, old, new, old.chars().count());
    let cursor = cx.cursor();
    cx.set_insert_cursor(cursor);
    let mark = cx.with_buffer_text(|text| {
        let start = text::line_start(text, text::line_of(text, cursor));
        (cursor > start).then(|| text::coords(text, cursor - 1))
    });
    if let Some(mark) = mark {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.relocate_change(view.id, mark);
    }
}

/// How text that was typed specially is typed again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Special {
    /// As it is.
    Text,
    /// After `CTRL-V`.
    Verbatim,
    /// After `CTRL-V`, and a digit by its value: after `CTRL-V` it would
    /// begin a number.
    Literal,
}

/// Text typed specially is inserted: a character typed after `CTRL-V` or as
/// a digraph, or the name of a key that has no character form.
pub(super) fn special(cx: &mut Cx, text: &str, how: Special) {
    // the line feed stands for the character NUL
    let in_buffer = |c: char| if c == '\n' { '\0' } else { c };
    if cx.state.insert.is_none() {
        for c in text.chars() {
            crate::commands::insert::insert_char(cx.helix, in_buffer(c));
        }
        return;
    }
    if super::modifiable::refuse_in_insert(cx.helix.editor) {
        return;
    }
    stop_arrow(cx);
    if let Some(session) = cx.state.insert.as_mut() {
        if session.recording {
            if how != Special::Text {
                session.typed.push(Input::Key(crate::ctrl!('v')));
            }
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(digit @ '0'..='9'), None) if how == Special::Literal => {
                    let number = format!("{:03}", digit as u32);
                    session.typed.extend(number.chars().map(Input::Text));
                }
                _ => session.typed.extend(text.chars().map(Input::Text)),
            }
        }
    }
    // in Replace mode a name takes the place of one character: what
    // follows its first character is put in
    let replace = cx.helix.editor.replace;
    for (nth, c) in text.chars().enumerate() {
        // each character of a name is an edit of its own
        if let Some(session) = cx.state.insert.as_mut() {
            session.end_ascii_run();
        }
        if nth > 0 {
            cx.helix.editor.replace = None;
        }
        insert_char(cx, in_buffer(c), true, false);
    }
    cx.helix.editor.replace = replace;
    after_key(cx.state, text.chars().last());
}

/// A virtual column costs no text until a character is typed there. Use
/// the same screen cells as the Motion that put the cursor beyond the line.
fn fill_virtual_column(cx: &mut Cx) {
    let Some(want) = cx.state.want_column.filter(|&col| col != usize::MAX) else {
        return;
    };
    if super::VirtualSpace::of(cx.helix.editor) != super::VirtualSpace::All {
        return;
    }
    let pos = cx.cursor();
    let doc = helix_view::doc!(cx.helix.editor);
    let text = doc.text().slice(..);
    if pos == text::line_end(text, text::line_of(text, pos)) {
        let fill = want.saturating_sub(text::column_of(text, pos, doc.tab_width()));
        if fill > 0 {
            change(cx, pos, pos, &" ".repeat(fill));
            cx.set_insert_cursor(pos + fill);
        }
    }
}

/// What a typed character did instead of being inserted, where auto-pairs
/// are on: it brought its closer or a second blank along, or the cursor went
/// over the closer that was there.
struct Paired {
    /// What was inserted where the cursor was.
    inserted: Vec<char>,
    /// How many of those characters the cursor is in front of.
    left: usize,
    /// The cursor went over a character that was there.
    over: bool,
}

impl Paired {
    /// What was typed holds the character as a key: in its place go the
    /// keys that do the same with no pairs, so that the dot command, a
    /// count and `CTRL-A` insert again what the insert left.
    fn record(self, state: &mut State) {
        let Some(session) = state.insert.as_mut().filter(|s| s.recording) else {
            return;
        };
        session.typed.pop();
        session
            .typed
            .extend(self.inserted.into_iter().map(Input::Text));
        // the cursor moves in its line without ending the insert
        let left = std::iter::repeat_n("<C-g>U<Left>", self.left);
        let over = self.over.then_some("<C-g>U<Right>");
        for moved in left.chain(over) {
            session
                .typed
                .extend(keys::parse(moved).into_iter().map(Input::Key));
        }
    }
}

/// Inserts `c` at the cursor. With `format`, a line that gets longer than
/// `textwidth` is broken first; a character that ends a comment replaces
/// the middle leader put in front of it. With `pair`, the auto-pairs of the
/// buffer apply to it: returns what they did, if that was anything else
/// than inserting `c`.
fn insert_char(cx: &mut Cx, c: char, format: bool, pair: bool) -> Option<Paired> {
    fill_virtual_column(cx);
    let opts = Opts::of(cx);
    let (line, col) = coords(cx);
    let chars = line_chars(cx, line);
    let room = opts.textwidth == 0 || opts.column(&chars, col) < opts.textwidth;
    // Replace mode breaks a line only where it makes the line longer
    let replace = cx.helix.editor.replace_mode();
    let replaces = replace == Some(ReplaceMode::Replace) && col < chars.len();
    let session = cx.state.insert.as_mut()?;
    if format {
        session.text_replayed();
    }
    let fits_before = !opts.formats('l') || session.textlen <= opts.textwidth;
    if format
        && opts.textwidth > 0
        && !is_blank(c)
        && !replaces
        && (line != session.start.0 || fits_before)
    {
        wrap(cx, &opts, c);
    }

    let (line, col) = coords(cx);
    let session = cx.state.insert.as_mut()?;
    let ends_comment = session.blank_indent && session.end_comment == Some(c);
    session.end_comment = None;
    session.clear_ai();
    if ends_comment {
        end_comment(cx, line, col, c);
    }
    let (line, col) = coords(cx);
    let pos = byte_coords(cx, (line, col));
    // the mark `.` stays where the run of ASCII text `c` belongs to starts
    let editor = &*cx.helix.editor;
    let word = editor.mappings.check_abbreviation_boundaries
        && abbrev::is_keyword(c, &abbrev::keyword_option(editor));
    let run_start = cx.state.insert.as_mut().map(|session| {
        if replace.is_some() {
            // every character typed in Replace mode is an edit of its own
            session.end_ascii_run();
            pos
        } else {
            session.typed_at(pos, c, word, room)
        }
    });
    let version = helix_view::doc!(cx.helix.editor).version();
    let mut paired = None;
    if replace.is_some() {
        super::replace::put(cx, c);
    } else if pair && with_pairs(cx, |_, _| ()).is_some() {
        let at = cx.cursor();
        let len = cx.with_text(|text| text.len_chars());
        crate::commands::insert::insert_char(cx.helix, c);
        let cursor = cx.cursor();
        let inserted: Vec<char> = cx.with_text(|text| {
            let end = at + text.len_chars().saturating_sub(len);
            text.slice(at..end).chars().collect()
        });
        let left = (at + inserted.len()).saturating_sub(cursor);
        let over = inserted.is_empty() && cursor > at;
        if over || left > 0 || inserted != [c] {
            paired = Some(Paired {
                inserted,
                left,
                over,
            });
        }
    } else {
        crate::commands::insert::insert_literal_char(cx.helix, c);
    }
    let (view, doc) = helix_view::current!(cx.helix.editor);
    if let Some(start) = run_start.filter(|_| version != doc.version()) {
        doc.marks.relocate_change(view.id, start);
    }
    paired
}

/// The middle leader of a comment was put in front of the cursor and the
/// last character of its end is typed: the end takes the place of the
/// middle leader, as `/` after ` * ` gives ` */`.
fn end_comment(cx: &mut Cx, line: usize, col: usize, c: char) {
    let mut chars = line_chars(cx, line);
    let comments = super::language::comments(cx.helix.editor);
    let Some(leader) = leader_of(&comments, &chars, false) else {
        return;
    };
    let (flags, middle) = (comments[leader.part].0, comments[leader.part].1.as_str());
    if leader.len == 0 || !flags.contains('m') {
        return;
    }
    let end = comments[leader.part + 1].1.as_str();
    let middle_len = middle.trim_end().chars().count();
    // the blanks before the cursor go, and the middle leader before them
    let mut from = col.min(chars.len());
    while from > 0 && is_blank(chars[from - 1]) {
        from -= 1;
    }
    let Some(from) = from.checked_sub(middle_len) else {
        return;
    };
    if !end.ends_with(c) {
        return;
    }
    let mut with: Vec<char> = end.chars().collect();
    with.pop();
    let col = col.min(chars.len());
    chars.splice(from..col, with.iter().copied());
    set_line(cx, line, &chars);
    goto(cx, line, from + with.len());
}

/// Breaks the cursor line before `textwidth` as long as it is too long with
/// `c` typed at the cursor, as `formatoptions` says: text with `t`, a
/// comment, whose leader the new line gets, with `c`.
fn wrap(cx: &mut Cx, opts: &Opts, c: char) {
    // without `autoindent` a blank under the cursor stays
    let (line, col) = coords(cx);
    let mut kept_blank = None;
    if !opts.autoindent {
        let mut chars = line_chars(cx, line);
        if chars.get(col).copied().is_some_and(is_blank) {
            kept_blank = Some(std::mem::replace(&mut chars[col], 'x'));
            set_line(cx, line, &chars);
            goto(cx, line, col);
        }
    }

    let leaders = super::language::comments(cx.helix.editor);
    let mut no_leader = false;
    let mut comments = false;
    loop {
        let (line, col) = coords(cx);
        let chars = line_chars(cx, line);
        if opts.column(&chars, col) + opts.width(c, 0) <= opts.textwidth {
            break;
        }
        if no_leader {
            comments = false;
        } else if opts.formats('c') {
            comments = true;
        }
        let leader_len = if comments {
            leader_of(&leaders, &chars, false).map_or(0, |leader| leader.len)
        } else {
            0
        };
        if leader_len == 0 {
            no_leader = true;
            if !opts.formats('t') {
                break;
            }
        }
        if col == 0 {
            break;
        }

        // where to break: before the last word that starts at or before
        // the margin
        let want = opts.at_column(&chars, opts.textwidth);
        let at = |cur: usize| {
            if cur == col {
                c
            } else {
                chars.get(cur).copied().unwrap_or('\0')
            }
        };
        let mut cur = col;
        let mut found = None;
        loop {
            if is_blank(at(cur)) {
                // the start of the blanks
                while cur > 0 && is_blank(at(cur)) {
                    cur -= 1;
                }
                if cur == 0 && is_blank(at(cur)) {
                    break;
                }
                if cur < leader_len {
                    break;
                }
                if opts.formats('1') {
                    // not after a word of one letter
                    if cur == 0 || cur <= leader_len {
                        break;
                    }
                    if is_blank(at(cur - 1)) {
                        cur -= 1;
                        continue;
                    }
                }
                cur += 1;
                found = Some(cur);
                if cur <= want {
                    break;
                }
            }
            if cur == 0 {
                break;
            }
            cur -= 1;
        }
        let Some(found) = found else {
            break;
        };

        // what stays in front of the cursor on the new line
        let mut word = found;
        while chars.get(word).copied().is_some_and(is_blank) {
            word += 1;
        }
        let rest = col.saturating_sub(word);

        match cx.helix.editor.replace_mode() {
            Some(ReplaceMode::Virtual) => {
                // the rest of the line goes, and what is carried over is
                // typed over the next line
                super::replace::wrap(cx, opts, found, word);
                continue;
            }
            Some(ReplaceMode::Replace) => {
                let blanks: String = chars[found..word].iter().collect();
                super::replace::broke(cx, rest, blanks, true);
            }
            None => {}
        }
        goto(cx, line, found);
        let how = Open {
            above: false,
            split: true,
            comments,
            delete_blanks: true,
        };
        let old_indent = cx.state.insert.as_ref().map_or(0, |s| s.old_indent);
        let auto = cx.state.insert.as_ref().is_some_and(|s| s.blank_indent);
        let opened = open_line(cx, opts, how, old_indent, auto);
        if opened.comment {
            no_leader = false;
        }
        let (line, col) = coords(cx);
        if cx.helix.editor.replace_mode().is_some() {
            super::replace::indented(cx, rest, col);
        }
        goto(cx, line, col + rest);
        if let Some(session) = cx.state.insert.as_mut() {
            session.old_indent = 0;
            session.ai_col = Some(opened.ai_col);
            session.end_comment = opened.end_comment;
            session.blank_indent = false;
        }
    }

    if let Some(blank) = kept_blank {
        let (line, col) = coords(cx);
        let mut chars = line_chars(cx, line);
        if col < chars.len() {
            chars[col] = blank;
            set_line(cx, line, &chars);
            goto(cx, line, col);
        }
    }
}

// ----- comment leaders ----------------------------------------------------------

/// The comment leader a line starts with.
pub(super) struct Leader {
    /// Its length in characters, with the blanks before and after it.
    pub(super) len: usize,
    /// The part of the comment leaders of the buffer it is.
    pub(super) part: usize,
}

/// The comment leader `line` starts with, if it has one: one of `comments`,
/// the leaders of the buffer. `above` is for a line opened above it.
pub(super) fn leader_of(
    comments: &[(&'static str, String)],
    line: &[char],
    above: bool,
) -> Option<Leader> {
    let mut i = first_nonblank(line);
    let mut result = None;
    let mut got_comment = false;
    while i < line.len() {
        let mut found = None;
        // a middle leader matches until an end leader matches better
        let mut middle: Option<(usize, usize)> = None;
        for (part, (flags, string)) in comments.iter().enumerate() {
            if middle.is_some() && !flags.contains('m') && !flags.contains('e') {
                break;
            }
            if got_comment && !flags.contains('n') {
                continue;
            }
            if above && flags.contains('O') {
                continue;
            }
            let string: Vec<char> = string.chars().collect();
            if !line[i..].starts_with(&string) {
                continue;
            }
            let after = line.get(i + string.len()).copied();
            if flags.contains('b') && !after.is_none_or(is_blank) {
                continue;
            }
            if flags.contains('m') {
                if middle.is_none() {
                    middle = Some((string.len(), part));
                }
                continue;
            }
            if middle.is_some_and(|(len, _)| string.len() > len) {
                middle = None;
            }
            if middle.is_none() {
                found = Some((string.len(), part));
            }
            break;
        }
        let Some((len, part)) = middle.or(found) else {
            break;
        };
        i += len;
        // with the blanks after it
        while line.get(i).copied().is_some_and(is_blank) {
            i += 1;
        }
        let first = result.as_ref().map_or(part, |leader: &Leader| leader.part);
        result = Some(Leader {
            len: i,
            part: first,
        });
        got_comment = true;
        if !comments[part].0.contains('n') {
            break;
        }
    }
    result
}

// ----- a new line ---------------------------------------------------------------

/// How a line is opened.
#[derive(Clone, Copy)]
struct Open {
    /// Above the cursor line, as `O`; below it otherwise.
    above: bool,
    /// The cursor line is broken at the cursor, as `<CR>` does; whole
    /// otherwise, as for `o`.
    split: bool,
    /// The new line gets the comment leader of the cursor line.
    comments: bool,
    /// The blanks the new line would start with go even without
    /// `autoindent`.
    delete_blanks: bool,
}

/// What [`open_line`] did.
struct Opened {
    /// The new line got a comment leader.
    comment: bool,
    /// What is before the cursor was put there automatically.
    auto: bool,
    /// The column the indent of the new line ends in.
    ai_col: usize,
    end_comment: Option<char>,
}

/// Opens a line and puts the cursor in it, after its indent and comment
/// leader. With `autoindent` it gets the indent of the cursor line, or
/// `second_indent` if that has none. `auto` says that the blanks before the
/// cursor were put there automatically: they go.
fn open_line(cx: &mut Cx, opts: &Opts, how: Open, second_indent: usize, auto: bool) -> Opened {
    let (lnum, col) = coords(cx);
    let saved = line_chars(cx, lnum);
    let (mut head, extra) = if how.split {
        (saved[..col].to_vec(), Some(saved[col..].to_vec()))
    } else {
        (saved.clone(), None)
    };
    let truncate = !how.above && auto;
    let mut auto = auto;

    // the language of the buffer says what the indent is, if it can
    let smart = if how.above {
        super::language::new_line_indent_above(cx.helix.editor, lnum)
    } else {
        let at = pos_of(cx, lnum, if how.split { col } else { usize::MAX });
        super::language::new_line_indent(cx.helix.editor, lnum, at)
    };
    let autoindent = opts.autoindent || smart.is_some();
    let comments = super::language::comments(cx.helix.editor);

    let mut indent = 0;
    if autoindent {
        indent = opts.indent_width(&head);
        if indent == 0 {
            indent = second_indent;
        }
        auto = true;
    }

    // the comment leader of the cursor line goes in front of the new line
    let mut leader: Vec<char> = Vec::new();
    let mut end_comment = None;
    let mut newcol = 0;
    let found = how
        .comments
        .then(|| leader_of(&comments, &head, how.above))
        .flatten()
        .filter(|leader| leader.len > 0)
        .filter(|_| super::language::leader_starts_comment(cx.helix.editor, lnum));
    if let Some(found) = found {
        let flags = comments[found.part].0;
        let mut lead_len = found.len;
        let mut replacement: Option<&str> = None;
        let mut extra_space = false;
        // where the comment ends in the cursor line
        let mut comment_end = None;
        match flags.chars().find(|flag| "smef".contains(*flag)) {
            // `O` on the start of a comment puts no leader
            Some('s') if how.above => lead_len = 0,
            Some(flag @ ('s' | 'm')) => {
                let middle = found.part + usize::from(flag == 's');
                let (end_flags, end) = (comments[middle + 1].0, comments[middle + 1].1.as_str());
                if end_flags.contains('x') {
                    end_comment = end.chars().last();
                }
                // a comment that ends in the same line is over
                let end: Vec<char> = end.chars().collect();
                let ends = (!how.above)
                    .then(|| (lead_len..head.len()).find(|&at| head[at..].starts_with(&end)))
                    .flatten();
                match ends {
                    Some(at) => {
                        comment_end = Some(at);
                        lead_len = 0;
                    }
                    None => replacement = Some(comments[middle].1.as_str()),
                }
            }
            // `o` on the end of a comment puts no leader, `O` the middle one
            Some('e') if !how.above => {
                comment_end = Some(first_nonblank(&head));
                lead_len = 0;
            }
            Some('e') => {
                replacement = Some(comments[found.part - 1].1.as_str());
                extra_space = true;
                if flags.contains('x') {
                    end_comment = comments[found.part].1.chars().last();
                }
            }
            // a leader for the first line only is blanked out
            Some('f') if how.above => lead_len = 0,
            Some('f') => replacement = Some(""),
            _ => {}
        }

        if lead_len > 0 {
            leader = head[..lead_len].to_vec();
            if let Some(replacement) = replacement {
                let replacement: Vec<char> = replacement.chars().collect();
                let offset: String = flags
                    .chars()
                    .filter(|c| c.is_ascii_digit() || *c == '-')
                    .collect();
                let mut offset: isize = offset.parse().unwrap_or(0);
                let from = first_nonblank(&leader);
                // the characters of the old leader the new one covers
                let cells = |chars: &[char]| -> usize {
                    chars.iter().map(|c| c.width().unwrap_or(1)).sum::<usize>()
                };
                let mut covered = 0;
                while from + covered < leader.len()
                    && cells(&leader[from..=from + covered]) <= cells(&replacement)
                {
                    covered += 1;
                }
                leader.splice(from..from + covered, replacement.iter().copied());
                // what is left of the old leader becomes blanks
                let mut at = from + replacement.len();
                while at < leader.len() {
                    if !is_blank(leader[at]) {
                        if leader.get(at + 1) == Some(&'\t') {
                            leader.remove(at);
                            continue;
                        }
                        let wide = leader[at].width().unwrap_or(1) > 1;
                        leader[at] = ' ';
                        if wide {
                            leader.insert(at, ' ');
                            at += 1;
                        }
                    }
                    at += 1;
                }
                if autoindent {
                    indent = opts.indent_width(&leader);
                }
                if (indent as isize) + offset < 0 {
                    offset = -(indent as isize);
                    indent = 0;
                } else {
                    indent = (indent as isize + offset) as usize;
                }
                // the blanks at the end make up for the shift
                while offset > 0 && leader.last() == Some(&' ') {
                    if leader[first_nonblank(&leader)..].contains(&'\t') {
                        break;
                    }
                    leader.pop();
                    offset -= 1;
                }
                if leader.last().copied().is_some_and(is_blank) {
                    extra_space = false;
                }
            }
            if extra_space {
                leader.push(' ');
            }
            if indent > 0 {
                // the indent is set below
                let blanks = first_nonblank(&leader);
                leader.drain(..blanks);
            }
            newcol = leader.len();
        } else if let Some(at) = comment_end {
            // after the end of a C comment the indent is that of its start
            if head[at..].starts_with(&['*', '/']) && autoindent {
                if let Some(width) = comment_start_indent(cx, opts, lnum, &head[..at]) {
                    indent = width;
                }
            }
        }
    }
    let comment = !leader.is_empty();
    if let Some(width) = smart.filter(|_| !comment) {
        indent = width;
    }

    let mut new_line = leader;
    if let Some(mut extra) = extra {
        if autoindent || how.delete_blanks {
            let blanks = first_nonblank(&extra);
            extra.drain(..blanks);
        }
        new_line.extend(extra);
    }
    if comment {
        auto = true;
    } else {
        end_comment = None;
    }
    let mut ai_col = 0;
    if indent > 0 {
        let blanks = opts.indent(indent);
        ai_col = blanks.len();
        newcol += blanks.len();
        new_line.splice(0..0, blanks);
    }

    if truncate {
        while head.last().copied().is_some_and(is_blank) {
            head.pop();
        }
    }

    let ending = line_ending(cx);
    let new_line: String = new_line.into_iter().collect();
    if how.above {
        let at = pos_of(cx, lnum, 0);
        change(cx, at, at, &format!("{new_line}{ending}"));
        goto(cx, lnum, newcol);
    } else {
        let from = pos_of(cx, lnum, if how.split { head.len() } else { usize::MAX });
        let to = pos_of(cx, lnum, usize::MAX);
        // a fold grows with a line of its own that is broken in two
        helix_view::doc_mut!(cx.helix.editor).breaks_line = how.split;
        let next = to + ending.chars().count();
        if !how.split
            && to == pos_of(cx, lnum, 0)
            && cx.with_buffer_text(|text| next <= text.len_chars())
        {
            // below an empty line: the new line goes in front of the line
            // after it, so that the marks of the empty line stay in it
            change(cx, next, next, &format!("{new_line}{ending}"));
        } else {
            change(cx, from, to, &format!("{ending}{new_line}"));
        }
        helix_view::doc_mut!(cx.helix.editor).breaks_line = false;
        goto(cx, lnum + 1, newcol);
    }
    // a line that is opened leaves `U` no line to put back
    helix_view::doc_mut!(cx.helix.editor).line_undo = None;
    Opened {
        comment,
        auto,
        ai_col,
        end_comment,
    }
}

/// The indent of the line the C comment starts in that ends after `before`
/// in line `lnum`.
fn comment_start_indent(cx: &Cx, opts: &Opts, lnum: usize, before: &[char]) -> Option<usize> {
    let starts = |line: &[char]| line.windows(2).any(|pair| pair == ['/', '*']);
    if starts(before) {
        return Some(opts.indent_width(before));
    }
    (0..lnum).rev().find_map(|line| {
        let line = line_chars(cx, line);
        starts(&line).then(|| opts.indent_width(&line))
    })
}

/// `<CR>`: breaks the line at the cursor.
fn new_line(cx: &mut Cx) {
    // where no change can be made, a line break typed in the first line of
    // a block ends Insert mode
    let in_block = (cx.state.insert.as_ref()).is_some_and(|session| session.block.is_some());
    if super::modifiable::refuse_in_insert(cx.helix.editor) {
        if in_block {
            return leave(cx, Leave::Esc);
        }
        // the key is no part of what was typed
        if let Some(session) = cx.state.insert.as_mut() {
            session.end_ascii_run();
        }
        return;
    }
    stop_arrow(cx);
    let opts = Opts::of(cx);
    let replace = cx.helix.editor.replace_mode();
    if replace == Some(ReplaceMode::Virtual) {
        super::replace::new_line(cx, &opts);
        if let Some(session) = cx.state.insert.as_mut() {
            session.clear_ai();
        }
        return ran(cx, EditKind::Other);
    }
    // between an opener and its closer the line break opens the pair,
    // unless it is one of the text of a register
    let opens_pair = replace.is_none() && !cx.state.typeahead.from_register() && between_pair(cx);
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let old_indent = std::mem::take(&mut session.old_indent);
    let auto = session.blank_indent;
    let how = Open {
        above: false,
        split: true,
        comments: opts.formats('r'),
        // in Replace mode the blanks the rest of the line starts with go
        delete_blanks: replace.is_some(),
    };
    let split = byte_cursor(cx);
    let version = helix_view::doc!(cx.helix.editor).version();
    if replace.is_some() {
        let (lnum, col) = coords(cx);
        let blanks: String = line_chars(cx, lnum)
            .into_iter()
            .skip(col)
            .take_while(|&c| is_blank(c))
            .collect();
        super::replace::broke(cx, 0, blanks, false);
    }
    let opened = open_line(cx, &opts, how, old_indent, auto);
    if replace.is_some() {
        let (_, col) = coords(cx);
        super::replace::indented(cx, 0, col);
    }
    if let Some(session) = cx.state.insert.as_mut() {
        session.blank_indent = opened.auto;
        session.ai_col = Some(opened.ai_col);
        session.end_comment = opened.end_comment;
    }
    if opens_pair {
        open_pair(cx, &opts);
    }
    // the line changed where it was split: the mark `.`
    let (view, doc) = helix_view::current!(cx.helix.editor);
    if version != doc.version() {
        doc.marks.relocate_change(view.id, split);
    }
    ran(cx, EditKind::Other);
}

/// Whether the cursor is between an opener and its closer, of the auto-pairs
/// of the buffer.
fn between_pair(cx: &Cx) -> bool {
    let cursor = cx.cursor();
    let between = with_pairs(cx, |pairs, text| {
        let before = cursor.checked_sub(1).and_then(|at| text.get_char(at));
        let pair = before.and_then(|before| pairs.get(before).filter(|pair| pair.open == before));
        pair.is_some_and(|pair| text.get_char(cursor) == Some(pair.close))
    });
    between == Some(true)
}

/// A line break put the closer of a pair on the cursor line, in front of
/// the cursor: opens a line between it and the line of its opener, one
/// `shiftwidth` deeper than that one unless the language of the buffer
/// said so already, and puts the cursor there.
fn open_pair(cx: &mut Cx, opts: &Opts) {
    let (closer, _) = coords(cx);
    let opener = closer - 1;
    let outer = opts.indent_width(&line_chars(cx, opener));
    goto(cx, opener, usize::MAX);
    let how = Open {
        above: false,
        split: false,
        comments: false,
        delete_blanks: false,
    };
    let opened = open_line(cx, opts, how, 0, false);
    if let Some(session) = cx.state.insert.as_mut() {
        session.blank_indent = opened.auto;
        session.ai_col = Some(opened.ai_col);
        session.end_comment = None;
    }
    let (inner, _) = coords(cx);
    if opts.indent_width(&line_chars(cx, inner)) <= outer {
        shift(cx, false);
    }
}

// ----- <Tab> --------------------------------------------------------------------

/// With `smart-tab` on, a `<Tab>` typed after text moves the cursor and
/// inserts nothing: behind the end of the syntax node the cursor is in,
/// which behind the end of a node is the node around it. Returns whether
/// the cursor went: with no syntax tree it does not, and a `<Tab>` the
/// engine types again is one that was inserted.
fn leaves_node(cx: &mut Cx) -> bool {
    let editor = &*cx.helix.editor;
    let on = matches!(
        editor.config().smart_tab,
        Some(SmartTabConfig { enable: true, .. })
    );
    if !on || editor.replace_mode().is_some() || cx.state.typeahead.replaying() {
        return false;
    }
    let cursor = cx.cursor();
    let target = {
        let doc = helix_view::doc!(editor);
        let text = doc.text().slice(..);
        let from = text.char_to_byte(cursor) as u32;
        let to = text.char_to_byte(next_grapheme_boundary(text, cursor)) as u32;
        doc.syntax()
            .and_then(|syntax| syntax.named_descendant_for_byte_range(from, to))
            .map(|node| text.byte_to_char(node.end_byte() as usize))
    };
    let Some(target) = target.filter(|&target| target > cursor) else {
        return false;
    };
    // as a key that moves the cursor, it ends the insert
    start_arrow(cx, cursor);
    cx.set_insert_cursor(target);
    true
}

/// `<Tab>`: a tab, or blanks up to the next `softtabstop`, in the indent with
/// `smarttab` up to the next `shiftwidth`. With `expandtab` they stay blanks;
/// otherwise as many of them as possible become tabs.
fn tab(cx: &mut Cx) {
    let opts = Opts::of(cx);
    let (lnum, col) = coords(cx);
    let mut line = line_chars(cx, lnum);
    let in_indent = first_nonblank(&line) >= col;
    if !in_indent && leaves_node(cx) {
        return;
    }
    let smart = opts.smarttab && in_indent;

    stop_arrow(cx);
    let plain = !(opts.expandtab || smart && opts.tabstop != opts.shiftwidth);
    if plain && opts.softtabstop == 0 {
        insert_char(cx, '\t', false, false);
        return;
    }
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    session.clear_ai();

    let column = opts.column(&line, col);
    let stop = if smart {
        opts.shiftwidth
    } else if opts.softtabstop > 0 {
        opts.softtabstop
    } else {
        opts.tabstop
    };
    let blanks = stop - column % stop;
    let replace = cx.helix.editor.replace_mode();
    if replace.is_some() {
        // the first blank takes the place of a character; in Virtual
        // Replace mode each of them fills its screen column
        for typed in 0..blanks {
            if typed == 0 || replace == Some(ReplaceMode::Virtual) {
                super::replace::put(cx, ' ');
            } else {
                super::replace::fill(cx);
            }
        }
        line = line_chars(cx, lnum);
    } else {
        line.splice(col..col, std::iter::repeat_n(' ', blanks));
    }
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let mut cursor = col + blanks;

    if !opts.expandtab && (opts.softtabstop > 0 || smart) {
        // the blanks before the cursor become tabs where they can
        let mut first = cursor;
        while first > 0 && is_blank(line[first - 1]) {
            first -= 1;
        }
        let mut column = opts.column(&line, first);
        let want = opts.column(&line, cursor);
        let mut at = first;
        let mut changed = false;
        while line.get(at).copied().is_some_and(is_blank) {
            let width = opts.tabstop - column % opts.tabstop;
            if column + width > want {
                break;
            }
            if line[at] != '\t' {
                line[at] = '\t';
                if !changed {
                    changed = true;
                    if lnum == session.start.0 && bytes(&line, at) < session.start.1 {
                        session.start.1 = bytes(&line, at);
                    }
                }
            }
            at += 1;
            column += width;
        }
        if changed {
            while column < want && line.get(at) == Some(&' ') {
                column += 1;
                at += 1;
            }
            if cursor > at {
                line.drain(at..cursor);
                // what the blanks took the place of, the tabs did
                let run = col + blanks - first;
                super::replace::joined(session, run, cursor - at);
                cursor = at;
            }
        }
    }
    set_line(cx, lnum, &line);
    goto(cx, lnum, cursor);
    ran(cx, EditKind::Other);
}

// ----- deleting -----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bs {
    /// `<BS>` and `CTRL-H`: one character, or one `softtabstop` of blanks.
    Char,
    /// `CTRL-W`: the word before the cursor.
    Word,
    /// `CTRL-U`: all that was typed before the cursor in the line.
    Line,
}

/// The class of a character as words go: 0 a blank, 1 punctuation, 2 a
/// keyword character, other values for scripts written without blanks.
pub(super) fn class(c: char, iskeyword: &str) -> u32 {
    if c.is_whitespace() || c == '\0' {
        0
    } else if (c as u32) < 0x100 {
        if abbrev::is_keyword(c, iskeyword) {
            2
        } else {
            1
        }
    } else {
        match c as u32 {
            0x3040..=0x309f => 0x3040,
            0x30a0..=0x30ff => 0x30a0,
            0x4e00..=0x9fff => 0x4e00,
            0xac00..=0xd7a3 => 0xac00,
            0x1f000..=0x1faff => 3,
            _ if helix_core::chars::char_is_punctuation(c) => 1,
            _ => 2,
        }
    }
}

/// The start of the character (with what combines with it) that ends before
/// character column `col` of `line`.
pub(super) fn prev_boundary(cx: &Cx, lnum: usize, col: usize) -> usize {
    let pos = pos_of(cx, lnum, col);
    let start = pos_of(cx, lnum, 0);
    cx.with_buffer_text(|text| text::prev_char(text, pos)) - start
}

/// `<BS>`, `CTRL-W` and `CTRL-U`, as far as `backspace` lets them.
fn backspace(cx: &mut Cx, mode: Bs) {
    let opts = Opts::of(cx);
    let (lnum, col) = coords(cx);
    let Some(session) = cx.state.insert.as_ref() else {
        return;
    };
    let mut line = line_chars(cx, lnum);
    let before_start = lnum == session.origin.0 && bytes(&line, col) <= session.origin.1;
    let in_auto_indent = !session.arrow_used && session.ai_col() > 0 && col <= session.ai_col();
    if (lnum == 0 && col == 0)
        || (!opts.backspaces('s') && (session.arrow_used || before_start))
        || (!opts.backspaces('i') && in_auto_indent)
        || (!opts.backspaces('l') && col == 0)
    {
        unrecord(cx);
        return;
    }
    // a blank typed in this insert is taken alone, not with a `softtabstop`
    let typed_blank = session.inserted_space && !session.arrow_used;

    stop_arrow(cx);
    if cx.helix.editor.replace_mode().is_some() {
        return replace_backspace(cx, &opts, mode, typed_blank);
    }
    let in_indent = first_nonblank(&line) >= col;

    let mut joined = false;
    let mut soft = false;
    // where blanks were put back after a tab was taken
    let mut refilled = None;
    let pair = (mode == Bs::Char && col > 0)
        .then(|| pair_deletion(cx))
        .flatten();
    let (lnum, col) = if let Some((from, to)) = pair {
        // what follows the cursor goes as `<Del>` takes it
        let after = to.saturating_sub(cx.cursor());
        if let Some(session) = cx.state.insert.as_mut().filter(|s| s.recording) {
            let del = keys::parse("<Del>").into_iter().map(Input::Key);
            session.typed.extend(del.cycle().take(after));
        }
        change(cx, from, to, "");
        cx.set_insert_cursor(from);
        let (lnum, col) = coords(cx);
        line = line_chars(cx, lnum);
        (lnum, col)
    } else if col == 0 {
        // the line break goes
        let above = lnum - 1;
        let above_line = line_chars(cx, above);
        let above_len = above_line.len();
        line = above_line;
        let (from, to) = (pos_of(cx, above, usize::MAX), pos_of(cx, lnum, 0));
        change(cx, from, to, "");
        joined = true;
        (above, above_len)
    } else {
        let before = line[col - 1];
        soft = mode == Bs::Char
            && ((opts.smarttab && in_indent)
                || (opts.softtabstop != 0 && (before == '\t' || (before == ' ' && !typed_blank))));
        let col = if soft {
            // back to the last `softtabstop`, in the indent with `smarttab`
            // to the last `shiftwidth`, but not over anything but blanks
            let mut column = 0;
            let mut space = 0;
            let mut space_column = 0;
            let mut was_blank = false;
            for (at, &c) in line.iter().enumerate().take(col) {
                let blank = is_blank(c);
                if !was_blank && blank {
                    space = at;
                    space_column = column;
                }
                column += opts.width(c, column);
                was_blank = blank;
            }
            let mut want = column.saturating_sub(1);
            if opts.smarttab && in_indent {
                want -= want % opts.shiftwidth;
            } else {
                want -= want % opts.softtabstop;
            }
            loop {
                let width = opts.width(line[space], space_column);
                if space_column + width > want {
                    break;
                }
                space_column += width;
                space += 1;
            }
            let fill = want.saturating_sub(space_column);
            line.splice(space..col, std::iter::repeat_n(' ', fill));
            if fill > 0 {
                refilled = Some(space);
            }
            space + fill
        } else {
            let cur = backspace_target(cx, &opts, mode, lnum, col, &line);
            line.drain(cur..col);
            // the mark `.` goes where the cursor does, also where the text
            // that follows begins as what was taken did
            if cur < col {
                let start = pos_of(cx, lnum, 0);
                change(cx, start + cur, start + col, "");
            }
            cur
        };
        if soft {
            set_line(cx, lnum, &line);
        }
        (lnum, col)
    };
    match pair {
        // as the pair leaves it, also after the last line ending
        Some((from, _)) => cx.set_insert_cursor(from),
        None => goto(cx, lnum, col),
    }
    let low = bytes(&line, refilled.unwrap_or(col));
    backspaced(cx, mode, (lnum, col, bytes(&line, col)), low, joined, soft);
}

/// What `<BS>`, `CTRL-W` and `CTRL-U` leave to the session: the cursor is
/// in line `lnum` at column `col`, byte column `byte`; the text changed
/// from byte column `low` on; `joined` says that the line break before the
/// line went and `soft` that blanks up to a `softtabstop` did.
fn backspaced(
    cx: &mut Cx,
    mode: Bs,
    (lnum, col, byte): (usize, usize, usize),
    low: usize,
    joined: bool,
    soft: bool,
) {
    if let Some(session) = cx.state.insert.as_mut() {
        session.end_comment = None;
        if soft {
            session.inserted_space = false;
        }
        if joined {
            if lnum + 1 == session.start.0 {
                session.start = (lnum, byte);
            }
            if let Some(step) = session.step.as_mut() {
                step.top = step.top.min(lnum);
            }
            session.clear_ai();
        }
        if col <= 1 {
            session.clear_ai();
        }
        if lnum == session.origin.0 && low < session.origin.1 {
            session.origin.1 = low;
        }
    }
    ran(
        cx,
        match mode {
            Bs::Char => EditKind::Backspace,
            Bs::Word | Bs::Line => EditKind::Other,
        },
    );
}

/// `<BS>`, `CTRL-W` and `CTRL-U` in Replace mode: what was typed goes
/// character by character, and what it took the place of comes back. Where
/// nothing was typed the cursor only moves.
fn replace_backspace(cx: &mut Cx, opts: &Opts, mode: Bs, typed_blank: bool) {
    let (lnum, col) = coords(cx);
    let line = line_chars(cx, lnum);
    let before = cx.cursor();
    let version = helix_view::doc!(cx.helix.editor).version();
    let mut joined = false;
    let mut soft = false;
    if col == 0 {
        // the insert starts in the line above from here on, as if the
        // line break went, also where it stays
        // A break above the line where this undo step began was not
        // entered in this step: the cursor crosses it without joining.
        if cx.state.insert.as_ref().is_some_and(|s| lnum <= s.start.0) {
            // Consume the entry for the break even where the break itself
            // stays: further backspaces restore characters of the line above.
            if let Some(s) = cx.state.insert.as_mut() {
                s.typed_over(lnum - 1);
                super::replace::crossed(s);
            }
            goto(cx, lnum - 1, usize::MAX);
        } else {
            super::replace::join(cx);
        }
        joined = true;
    } else {
        let in_indent = first_nonblank(&line) >= col;
        let before = line[col - 1];
        soft = mode == Bs::Char
            && ((opts.smarttab && in_indent)
                || (opts.softtabstop != 0 && (before == '\t' || (before == ' ' && !typed_blank))));
        if soft {
            // back to the last `softtabstop`, over blanks only
            let mut want = opts.column(&line, col).saturating_sub(1);
            if opts.smarttab && in_indent {
                want -= want % opts.shiftwidth;
            } else {
                want -= want % opts.softtabstop;
            }
            loop {
                let (_, col) = coords(cx);
                let line = line_chars(cx, lnum);
                if col == 0 || !is_blank(line[col - 1]) || opts.column(&line, col) <= want {
                    break;
                }
                super::replace::back(cx);
            }
            loop {
                let (_, col) = coords(cx);
                if opts.column(&line_chars(cx, lnum), col) >= want {
                    break;
                }
                match cx.helix.editor.replace_mode() {
                    Some(ReplaceMode::Virtual) => super::replace::put(cx, ' '),
                    _ => super::replace::fill(cx),
                }
            }
        } else {
            let target = backspace_target(cx, opts, mode, lnum, col, &line);
            while coords(cx).1 > target {
                super::replace::back(cx);
            }
        }
    }
    if helix_view::doc!(cx.helix.editor).version() == version
        && helix_view::doc!(cx.helix.editor).changes().is_empty()
    {
        // Even where backspacing only moved the cursor, undo restores the
        // saved line before it goes on to the preceding edit.
        let after = cx.cursor();
        cx.set_insert_cursor(before);
        super::registers::save_unchanged_line(cx, lnum);
        cx.set_insert_cursor(after);
    }
    let (lnum, col) = coords(cx);
    let byte = bytes(&line_chars(cx, lnum), col);
    backspaced(cx, mode, (lnum, col, byte), byte, joined, soft);
}

/// The column `<BS>`, `CTRL-W` or `CTRL-U` goes back to from column `col`
/// of `line`: one character, or the start of the word, of the line or of
/// the insert.
fn backspace_target(
    cx: &Cx,
    opts: &Opts,
    mode: Bs,
    lnum: usize,
    col: usize,
    line: &[char],
) -> usize {
    let iskeyword = abbrev::keyword_option(cx.helix.editor);
    let origin = cx.state.insert.as_ref().map_or((0, 0), |s| s.origin);
    // `CTRL-U` keeps the indent
    let mut mincol = 0;
    if mode == Bs::Line && opts.autoindent {
        let indent = first_nonblank(line);
        if indent < col {
            mincol = indent;
        }
    }
    let nostop = opts.backspaces('p');
    // whether the word `CTRL-W` deletes is made of keyword characters
    let mut word: Option<bool> = None;
    let mut cur = col;
    let mut cclass = line.get(cur).map_or(0, |&c| class(c, &iskeyword));
    loop {
        let at = prev_boundary(cx, lnum, cur);
        let c = line[at];
        let prev_cclass = std::mem::replace(&mut cclass, class(c, &iskeyword));
        if mode == Bs::Word {
            let keyword = cclass >= 2;
            match word {
                None if !c.is_whitespace() => word = Some(keyword),
                Some(kind) if c.is_whitespace() || keyword != kind || prev_cclass != cclass => {
                    break
                }
                _ => {}
            }
        }
        cur = at;
        if mode == Bs::Char {
            break;
        }
        if !(cur > mincol && (nostop || lnum != origin.0 || bytes(line, cur) != origin.1)) {
            break;
        }
    }
    cur
}

/// `<Del>`: deletes the character under the cursor, at the end of a line
/// the line break.
fn delete_under(cx: &mut Cx) {
    stop_arrow(cx);
    let opts = Opts::of(cx);
    let cursor = cx.cursor();
    let (line_end, next, last) = cx.with_buffer_text(|text| {
        let line = text::line_of(text, cursor);
        (
            text::line_end(text, line),
            text::next_char(text, cursor),
            line == text::last_line(text),
        )
    });
    if cursor < line_end {
        change(cx, cursor, next, "");
    } else if opts.backspaces('l') && !last {
        let (line, _) = coords(cx);
        let lines = last_line(cx) + 1;
        if let Some(step) = cx.state.insert.as_mut().and_then(|s| s.step.as_mut()) {
            // the next line is one the step did not cover yet
            if line + step.lines >= step.bottom + lines {
                step.bottom += 1;
            }
        }
        let to = pos_of(cx, line + 1, 0);
        change(cx, cursor, to, "");
    }
    cx.set_insert_cursor(cursor);
    if let Some(session) = cx.state.insert.as_mut() {
        session.clear_ai();
    }
    ran(cx, EditKind::DeleteForward);
}

// ----- the indent ---------------------------------------------------------------

/// `CTRL-T` and `CTRL-D`: gives the line one `shiftwidth` of indent more or
/// less, rounded to a multiple of `shiftwidth`. `0 CTRL-D` and `^ CTRL-D`
/// take the `0` or `^` typed before and all of the indent, which after `^`
/// the next line gets back.
fn shift(cx: &mut Cx, less: bool) {
    stop_arrow(cx);
    super::replace::remember(cx);
    let opts = Opts::of(cx);
    let (lnum, mut col) = coords(cx);
    let mut line = line_chars(cx, lnum);
    let Some(session) = cx.state.insert.as_mut() else {
        return;
    };
    let last = session.last_text;
    let width = opts.indent_width(&line);
    let mut removed = None;
    let new_width = if less && matches!(last, Some('0' | '^')) && col > 0 {
        col -= 1;
        line.remove(col);
        removed = Some(bytes(&line, col));
        if last == Some('^') {
            session.old_indent = opts.indent_width(&line);
        }
        0
    } else {
        let whole = width / opts.shiftwidth;
        if !less {
            (whole + 1) * opts.shiftwidth
        } else if !width.is_multiple_of(opts.shiftwidth) {
            whole * opts.shiftwidth
        } else {
            whole.saturating_sub(1) * opts.shiftwidth
        }
    };

    // the cursor stays on its character, or in the indent as many screen
    // columns in front of the text as it was
    let column = opts.column(&line, col);
    let old_blanks = first_nonblank(&line);
    let indent = opts.indent(new_width);
    // the indent is set as a whole: the mark `.` goes to the line start,
    // or stays where `0` or `^` went if the indent is what it was
    let changed_at = match removed {
        Some(removed) if line[..old_blanks] == indent[..] => removed,
        _ => 0,
    };
    line.splice(..old_blanks, indent);
    let blanks = first_nonblank(&line);
    let mut less_cols = old_blanks as isize - blanks as isize;
    let cursor = if col >= old_blanks {
        if col == old_blanks {
            less_cols = isize::MAX;
        }
        col - old_blanks + blanks
    } else {
        let want = new_width.saturating_sub(width - column);
        let mut at = 0;
        let mut reached = 0;
        while at < line.len() {
            let next = reached + opts.width(line[at], reached);
            if next > want {
                break;
            }
            reached = next;
            at += 1;
        }
        if reached != want {
            line.splice(at..at, std::iter::repeat_n(' ', want - reached));
            at += want - reached;
        }
        less_cols = isize::MAX;
        at
    };

    let adjust = |col: usize| {
        if (col as isize) <= less_cols {
            0
        } else {
            (col as isize - less_cols) as usize
        }
    };
    if lnum == session.start.0 && session.start.1 != 0 {
        session.start.1 = adjust(session.start.1);
    }
    session.ai_col = Some(adjust(session.ai_col()));
    if session.blank_indent && first_nonblank(&line) < line.len() {
        session.clear_ai();
    }
    session.inserted_space = false;
    let version = helix_view::doc!(cx.helix.editor).version();
    set_line(cx, lnum, &line);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    if version != doc.version() {
        doc.marks.relocate_change(view.id, (lnum, changed_at));
    }
    goto(cx, lnum, cursor);
    super::replace::retype(cx);
    ran(cx, EditKind::Other);
}

// ----- text from elsewhere ------------------------------------------------------

/// `CTRL-E` and `CTRL-Y`: types the character below or above the cursor.
fn copy_character(cx: &mut Cx, below: bool) {
    unrecord(cx);
    let opts = Opts::of(cx);
    let (lnum, col) = coords(cx);
    let from = if below {
        (lnum < last_line(cx)).then(|| lnum + 1)
    } else {
        lnum.checked_sub(1)
    };
    let Some(from) = from else {
        return;
    };
    let column = opts.column(&line_chars(cx, lnum), col);
    let line = line_chars(cx, from);
    let Some(&c) = line.get(opts.at_column(&line, column)) else {
        return;
    };
    stop_arrow(cx);
    if let Some(session) = cx.state.insert.as_mut() {
        if session.recording {
            if is_blank(c) {
                // a blank is repeated as typed after `CTRL-V`
                session.typed.push(Input::Key(crate::ctrl!('v')));
            }
            session.typed.push(Input::Text(c));
        }
    }
    // as it is: the line is not broken for it
    insert_char(cx, c, false, false);
}

/// `CTRL-A` and `CTRL-@`: types again what was typed in the last insert;
/// `CTRL-@` then leaves Insert mode.
fn insert_last(cx: &mut Cx, leave: bool) {
    unrecord(cx);
    let mut replay = cx.state.last_insert.clone();
    if leave {
        replay.push(Input::Key(ESC));
    }
    cx.state.typeahead.replay(replay);
}

/// The keys that type `text`. A line break is `<CR>` and a tab `<Tab>`.
/// Other control characters are the keys they stand for, or with
/// `literally` text.
fn typed(text: &str, literally: bool) -> Vec<Input> {
    text.chars()
        .map(|c| match c {
            '\n' => Input::Key(ENTER),
            '\t' => Input::Key(KeyEvent {
                code: KeyCode::Tab,
                modifiers: KeyModifiers::NONE,
            }),
            '\x1b' if !literally => Input::Key(ESC),
            c if (c as u32) < 0x20 && !literally => Input::Key(KeyEvent {
                code: KeyCode::Char(char::from(c as u8 | 0x40).to_ascii_lowercase()),
                modifiers: KeyModifiers::CONTROL,
            }),
            c => Input::Text(c),
        })
        .collect()
}

/// `CTRL-R {register}` and `CTRL-R CTRL-R {register}`: types the text of the
/// register.
fn insert_register(cx: &mut Cx, literally: bool) {
    let Some(name) = cx.arg else {
        return unrecord(cx);
    };
    if name == '.' {
        return insert_last(cx, false);
    }
    let content = registers::is_register(name)
        .then(|| {
            cx.helix
                .editor
                .registers
                .content(Some(name), cx.helix.editor)
        })
        .flatten();
    let Some(content) = content else {
        return unrecord(cx);
    };
    // the small-delete register is put, not typed
    if name == '-' && content.kind == helix_view::register::RegisterKind::Charwise {
        return put_register(cx, false);
    }
    unrecord(cx);
    // the clipboards are typed as they are
    let literally = literally || matches!(name, '*' | '+');
    let text = typed(&content.text, literally);
    cx.state.typeahead.replay_register(text);
}

/// `CTRL-R CTRL-O {register}` and `CTRL-R CTRL-P {register}`: puts the text
/// of the register before the cursor, as it is, with `CTRL-P` with the
/// indent of the cursor line.
fn put_register(cx: &mut Cx, indent: bool) {
    let Some(name) = cx.arg.filter(|&name| registers::is_register(name)) else {
        return unrecord(cx);
    };
    let content = cx
        .helix
        .editor
        .registers
        .content(Some(name), cx.helix.editor);
    let Some(content) = content else {
        return;
    };
    stop_arrow(cx);
    let marks = helix_view::doc!(cx.helix.editor).change_marks;
    cx.register = Some(name);
    cx.count = None;
    let lines = last_line(cx) + 1;
    registers::put_before(cx, indent);
    cx.state.failed = false;
    cx.register = None;
    // the undo step covers what the put saved: the line below it too
    if let Some(step) = cx.state.insert.as_mut().and_then(|s| s.step.as_mut()) {
        if let Some(UndoLines::Put {
            undo_end: below, ..
        }) = cx.state.undo_lines.take()
        {
            let below = (below + step.lines).saturating_sub(lines);
            step.bottom = step.bottom.max(below.min(step.lines - 1));
        }
    }
    // the cursor goes after the text, also at the end of a line
    let end = helix_view::doc!(cx.helix.editor).change_marks;
    if let ([_, Some(end)], false) = (end, content.text.ends_with('\n')) {
        let pos = cx.with_buffer_text(|text| {
            let pos = text::at_coords(text, end);
            text::next_char(text, pos)
        });
        if !content.text.is_empty() {
            cx.set_insert_cursor(pos);
        }
    } else {
        let pos = cx.cursor();
        cx.set_insert_cursor(pos);
    }
    helix_view::doc_mut!(cx.helix.editor).change_marks = marks;
    if let Some(session) = cx.state.insert.as_mut() {
        session.clear_ai();
    }
    ran(cx, EditKind::Other);
}

// ----- moving the cursor --------------------------------------------------------

/// The screen column the Insert-mode cursor is in.
fn cursor_column(cx: &Cx) -> usize {
    let (lnum, col) = coords(cx);
    Opts::of(cx).column(&line_chars(cx, lnum), col)
}

/// Whether the key that runs is the one after `CTRL-G U`, which moves the
/// cursor in its line without ending the insert. What was typed then holds
/// both.
fn keeps_undo(cx: &mut Cx) -> bool {
    let Some(session) = cx.state.insert.as_mut() else {
        return false;
    };
    if session.keep_undo != KeepUndo::Now {
        return false;
    }
    if session.recording {
        let at = session.typed_mark.min(session.typed.len());
        let keys = keys::parse("<C-g>U").into_iter().map(Input::Key);
        session.typed.splice(at..at, keys);
    }
    true
}

fn left(cx: &mut Cx) {
    let cursor = cx.cursor();
    let (lnum, col) = coords(cx);
    if col > 0 {
        if !keeps_undo(cx) {
            start_arrow(cx, cursor);
        }
        let pos = cx.with_buffer_text(|text| text::prev_char(text, cursor));
        cx.set_insert_cursor(pos);
    } else if Opts::of(cx).whichwrap.contains('[') && lnum > 0 {
        start_arrow(cx, cursor);
        goto(cx, lnum - 1, usize::MAX);
        cx.state.want_column = Some(usize::MAX);
    } else {
        unrecord(cx);
    }
}

fn right(cx: &mut Cx) {
    let cursor = cx.cursor();
    let (lnum, _) = coords(cx);
    let next = cx.with_buffer_text(|text| text::next_char(text, cursor));
    if next > cursor {
        if !keeps_undo(cx) {
            start_arrow(cx, cursor);
        }
        cx.set_insert_cursor(next);
    } else if Opts::of(cx).whichwrap.contains(']') && lnum < last_line(cx) {
        start_arrow(cx, cursor);
        goto(cx, lnum + 1, 0);
    } else {
        unrecord(cx);
    }
}

/// `<Up>` and `<Down>`, and with `to_start` `CTRL-G k` and `CTRL-G j`, which
/// go to the column the insert started in.
fn vertical(cx: &mut Cx, down: bool, to_start: bool) {
    let cursor = cx.cursor();
    let (lnum, _) = coords(cx);
    // the lines of a closed fold the cursor is in are left as one line; a
    // closed fold above is entered at its last line, as in the Oracle
    let closed = super::fold::closed_at(cx.helix.editor, lnum);
    let target = if down {
        let end = closed.map_or(lnum, |(_, end)| end);
        (end < last_line(cx)).then(|| end + 1)
    } else {
        closed.map_or(lnum, |(start, _)| start).checked_sub(1)
    };
    let Some(target) = target else {
        return unrecord(cx);
    };
    let opts = Opts::of(cx);
    let want = match cx.state.want_column {
        Some(column) => column,
        None => cursor_column(cx),
    };
    let column = match (to_start, cx.state.insert.as_ref()) {
        (true, Some(session)) => {
            let start = session.start;
            let line = line_chars(cx, start.0);
            opts.column(&line, chars_at(&line, start.1))
        }
        _ => want,
    };
    let line = line_chars(cx, target);
    let col = if column == usize::MAX {
        line.len()
    } else {
        opts.at_column(&line, column)
    };
    goto(cx, target, col);
    cx.state.want_column = Some(want);
    start_arrow(cx, cursor);
}

fn home(cx: &mut Cx, buffer: bool) {
    let cursor = cx.cursor();
    let (lnum, _) = coords(cx);
    goto(cx, if buffer { 0 } else { lnum }, 0);
    start_arrow(cx, cursor);
}

fn end(cx: &mut Cx, buffer: bool) {
    let cursor = cx.cursor();
    let (lnum, _) = coords(cx);
    let line = if buffer { last_line(cx) } else { lnum };
    goto(cx, line, usize::MAX);
    cx.state.want_column = Some(usize::MAX);
    start_arrow(cx, cursor);
}

/// `<PageUp>` and `<PageDown>`: scrolls one page, as `CTRL-B` and `CTRL-F` do.
/// As in the Oracle, the insert goes on where the cursor lands; it ends only
/// if nothing could be scrolled.
fn page(cx: &mut Cx, forward: bool) {
    unrecord(cx);
    let cursor = cx.cursor();
    let want = match cx.state.want_column {
        Some(column) => column,
        None => cursor_column(cx),
    };
    cx.state.want_column = Some(want);
    if !super::scroll::page(cx, forward) {
        cx.set_insert_cursor(cursor);
        cx.state.want_column = Some(want);
        start_arrow(cx, cursor);
        return;
    }
    // in Insert mode the cursor may be after the last character of a line
    let opts = Opts::of(cx);
    let (lnum, col) = coords(cx);
    let line = line_chars(cx, lnum);
    let startofline = cx.helix.editor.options.startofline;
    let col = if startofline {
        col
    } else if want == usize::MAX {
        line.len()
    } else {
        opts.at_column(&line, want)
    };
    goto(cx, lnum, col);
    cx.state.want_column = Some(want);
}

/// One character on, as vim's word Motions step: from the last character of
/// a line to the position after it, and from there to the next line.
/// `None` at the end of the buffer.
fn step_forward(text: DocumentText, pos: usize) -> Option<usize> {
    let line = text::line_of(text, pos);
    if pos < text::line_end(text, line) {
        Some(text::next_char(text, pos))
    } else if line < text::last_line(text) {
        Some(text::line_start(text, line + 1))
    } else {
        None
    }
}

fn step_backward(text: DocumentText, pos: usize) -> Option<usize> {
    let line = text::line_of(text, pos);
    if pos > text::line_start(text, line) {
        Some(text::prev_char(text, pos))
    } else if line > 0 {
        Some(text::line_end(text, line - 1))
    } else {
        None
    }
}

fn class_at(text: DocumentText, pos: usize, iskeyword: &str) -> u32 {
    if pos >= text::line_end(text, text::line_of(text, pos)) {
        0
    } else {
        class(text.char(pos), iskeyword)
    }
}

fn is_empty_line_at(text: DocumentText, pos: usize) -> bool {
    let line = text::line_of(text, pos);
    pos == text::line_start(text, line) && text::is_empty_line(text, line)
}

/// `<S-Right>` and `<C-Right>`: to the start of the next word.
fn word_right(cx: &mut Cx) {
    let cursor = cx.cursor();
    let iskeyword = abbrev::keyword_option(cx.helix.editor);
    let target = cx.with_buffer_text(|text| {
        let class_at = |pos| class_at(text, pos, &iskeyword);
        let start_class = class_at(cursor);
        let mut pos = step_forward(text, cursor)?;
        if start_class != 0 {
            while class_at(pos) == start_class {
                match step_forward(text, pos) {
                    Some(next) => pos = next,
                    None => return Some(pos),
                }
            }
        }
        while class_at(pos) == 0 {
            if is_empty_line_at(text, pos) {
                break;
            }
            match step_forward(text, pos) {
                Some(next) => pos = next,
                None => break,
            }
        }
        Some(pos)
    });
    match target {
        Some(pos) => {
            start_arrow(cx, cursor);
            cx.set_insert_cursor(pos);
        }
        None => unrecord(cx),
    }
}

/// `<S-Left>` and `<C-Left>`: to the start of the word before the cursor.
fn word_left(cx: &mut Cx) {
    let cursor = cx.cursor();
    let iskeyword = abbrev::keyword_option(cx.helix.editor);
    let target = cx.with_buffer_text(|text| {
        let class_at = |pos| class_at(text, pos, &iskeyword);
        let mut pos = step_backward(text, cursor)?;
        while class_at(pos) == 0 {
            if is_empty_line_at(text, pos) {
                return Some(pos);
            }
            match step_backward(text, pos) {
                Some(prev) => pos = prev,
                None => return Some(pos),
            }
        }
        let word = class_at(pos);
        loop {
            match step_backward(text, pos) {
                Some(prev) if class_at(prev) == word => pos = prev,
                _ => return Some(pos),
            }
        }
    });
    match target {
        Some(pos) => {
            start_arrow(cx, cursor);
            cx.set_insert_cursor(pos);
        }
        None => unrecord(cx),
    }
}
