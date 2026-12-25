//! Family `cmdline` (ticket 23): command-line editing and the cmdline window.
//!
//! The keys of a command line are read by the prompt (`ui/prompt.rs`), which
//! holds the line and the cursor. Here is where the cursor goes and what a
//! key deletes, as the Oracle does it: positions are byte offsets in the
//! line, always at the begin of a character with what combines with it.

use helix_core::unicode::{segmentation::UnicodeSegmentation, width::UnicodeWidthStr};
use helix_view::{
    cmdline::Entry,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    register::RegisterKind,
    Editor,
};

use helix_view::document::Mode;

use super::{
    abbrev, bindings::Lookup, repeat::Change, visual, Bindings, Command, Cx, Engine, Input,
    Pending, ENTER, ESC,
};
use crate::commands;

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("q:", "Open command history"),
        ("q/", "Open search history"),
        ("q?", "Open search history"),
    ]);
    bindings.normal("q:", Command::new(|cx| request(cx, ':', String::new())));
    bindings.normal("q/", Command::new(|cx| request(cx, '/', String::new())));
    bindings.normal("q?", Command::new(|cx| request(cx, '?', String::new())));
    // the line begins with the range of what was selected, as after `:`
    bindings.visual(
        "q:",
        Command::new(|cx| {
            super::ex::leave_visual(cx);
            request(cx, ':', "'<,'>".into());
        }),
    );
}

// ----- the cmdline window ------------------------------------------------------
//
// The window is a window as any other, on a buffer of the lines of a
// history (`Editor::open_cmdwin`), so every key edits it as it edits any
// text. Here is what is special in it: `<CR>` and `CTRL-C` leave it for the
// command line it stands for, and the engine keeps what it was doing when
// the window opened.

/// The cmdline window that is to open once the key that asked for it is
/// dealt with.
pub(super) struct Request {
    /// `:`, `/` or `?`.
    pub kind: char,
    /// The command line as typed so far, and the byte its cursor is at.
    pub line: String,
    pub cursor: usize,
    /// It was asked for from a command line, with `CTRL-F`.
    pub typed: bool,
}

/// What the engine was doing when the cmdline window opened.
pub(super) struct Stash {
    pending: Pending,
    /// The column used by a range-only Ex command belongs to the outer
    /// buffer, not to a nested Ex prompt on the history buffer.
    ex_column: Option<usize>,
    change: Option<Change>,
    change_origin: Option<(usize, usize)>,
}

/// How the cmdline window is left.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Leave {
    /// `<CR>`: the line under the cursor runs.
    Execute,
    /// `CTRL-C`: the line under the cursor is on the command line.
    Edit,
    /// `:quit` and its like: nothing runs.
    Discard,
}

/// `q:`, `q/` and `q?`. A count and a register do nothing.
fn request(cx: &mut Cx, kind: char, line: String) {
    let cursor = line.len();
    cx.state.cmdwin_request = Some(Request {
        kind,
        line,
        cursor,
        typed: false,
    });
}

/// Describe the keys in the command-line window without executing them.
pub(super) fn window_label(
    keys: &[KeyEvent],
    normal: Option<&'static str>,
) -> Option<&'static str> {
    // open_cmdwin refuses a second history window.
    if matches!(keys, [q, key] if q.unmodified_char() == Some('q') && matches!(key.unmodified_char(), Some(':' | '/' | '?')))
    {
        return None;
    }
    match in_window(keys) {
        InWindow::Closes => Some("Close command-line window"),
        InWindow::Refused(_) => None,
        InWindow::Same => normal,
    }
}

/// What the keys of a Normal-mode command are in the cmdline window.
#[derive(PartialEq, Eq)]
enum InWindow {
    /// What they are anywhere.
    Same,
    /// They close the window.
    Closes,
    /// They report the given error without leaving the window.
    Refused(&'static str),
}

fn in_window(keys: &[KeyEvent]) -> InWindow {
    let keys: Vec<KeyEvent> = keys
        .iter()
        .copied()
        .filter(|&key| key != super::bindings::COUNT)
        .collect();
    let is = |names: &[&str]| names.iter().any(|name| super::keys::parse(name) == keys);
    if is(&["<C-\\><C-n>", "<C-w>c", "<C-w>q", "<C-w><C-q>"]) {
        return InWindow::Closes;
    }
    if keys.first() == Some(&crate::ctrl!('w')) {
        // the keys that give windows another size stay
        let sizes = ["+", "-", "_", "<C-_>", "<lt>", ">", "|", "=", "d", "<C-d>"];
        let rest = &keys[1..];
        return if sizes.iter().any(|name| super::keys::parse(name) == rest) {
            InWindow::Same
        } else {
            InWindow::Refused(helix_view::cmdline::E11)
        };
    }
    let leaves = [
        "gt",
        "gT",
        "<C-PageUp>",
        "<C-PageDown>",
        "<C-^>",
        "<C-6>",
        "<C-]>",
        "<C-t>",
        "g]",
        "g<C-]>",
        "gf",
        "gF",
        "[f",
        "]f",
        "<C-o>",
        "[b",
        "]b",
        "[B",
        "]B",
        "[a",
        "]a",
        "[A",
        "]A",
        "[q",
        "]q",
        "[Q",
        "]Q",
        "[<C-q>",
        "]<C-q>",
        "[l",
        "]l",
        "[L",
        "]L",
        "[<C-l>",
        "]<C-l>",
        "<F1>",
        "<Help>",
        "ZZ",
    ];
    if is(&["ZQ"]) {
        InWindow::Refused("E354: Invalid register name: '^@'")
    } else if is(&leaves) {
        InWindow::Refused(helix_view::cmdline::E11)
    } else {
        InWindow::Same
    }
}

/// What an Ex command is in the cmdline window.
pub(crate) enum ExInWindow {
    /// What it is anywhere.
    Same,
    /// It closes the window, and nothing else.
    Closes,
    /// Returns the window's current line to the command line.
    Edit,
    /// The window closes and the command runs: it quits the editor.
    Quits,
    /// It would leave the window: `E11`.
    Refused,
}

/// What the command that has `name` in the command table is in the cmdline
/// window.
pub(crate) fn ex_in_window(name: &str) -> ExInWindow {
    let name = name.strip_suffix('!').unwrap_or(name);
    match name {
        "quit" | "close" | "exit" => ExInWindow::Closes,
        "quit-all" | "cquit" => ExInWindow::Quits,
        "tabclose" | "tabonly" => ExInWindow::Edit,
        "open"
        | "edit"
        | "enew"
        | "reload"
        | "reload-all"
        | "update"
        | "saveas"
        | "hide"
        | "only"
        | "split"
        | "vsplit"
        | "new"
        | "vnew"
        | "hsplit"
        | "hsplit-new"
        | "vsplit-new"
        | "help"
        | "write-quit"
        | "wq"
        | "write-quit-all"
        | "write-buffer-close"
        | "config-open"
        | "config-open-workspace"
        | "log-open"
        | "args"
        | "next"
        | "Next"
        | "previous"
        | "first"
        | "rewind"
        | "last"
        | "tag"
        | "pop"
        | "tselect"
        | "tjump"
        | "vimgrep"
        | "vimgrepadd"
        | "grep"
        | "grepadd"
        | "lvimgrep"
        | "lvimgrepadd"
        | "lgrep"
        | "lgrepadd"
        | "diagnostics"
        | "tab" => ExInWindow::Refused,
        _ if name.starts_with("buffer") && name != "buffers" => ExInWindow::Refused,
        _ if name.starts_with("debug-") => ExInWindow::Refused,
        // `:bnext` and its like, the tab pages and the lists
        "bnext" | "bNext" | "bprevious" | "bfirst" | "brewind" | "blast" | "bmodified"
        | "bdelete" | "bwipeout" => ExInWindow::Refused,
        // the forms of them that split the window
        _ if name.starts_with("sb") => ExInWindow::Refused,
        _ if name.starts_with("tab") && name != "tabs" => ExInWindow::Refused,
        _ if is_list_command(name) => ExInWindow::Refused,
        _ => ExInWindow::Same,
    }
}

/// Whether `name` is a command of the quickfix or the location list
/// (`:copen`, `:cnext`, `:lfirst`, …).
fn is_list_command(name: &str) -> bool {
    const REST: &[&str] = &[
        "open", "close", "window", "c", "l", "next", "previous", "Next", "first", "last", "rewind",
        "nfile", "pfile", "Nfile", "older", "newer", "do", "fdo", "above", "below", "before",
        "after",
    ];
    let rest = name.strip_prefix('c').or_else(|| name.strip_prefix('l'));
    (name == "cc" || name == "ll") || rest.is_some_and(|rest| REST.contains(&rest))
}

/// Closes the cmdline window for an Ex command that is run in it: nothing
/// of it runs. The engine finds the window gone when it gets its next key.
pub(crate) fn close(editor: &mut Editor) {
    editor.close_cmdwin();
}

impl Engine {
    /// The window is gone that the engine did not close itself (an Ex
    /// command did): what the engine was doing when it opened is given up.
    pub(super) fn sync_cmdwin(&mut self, editor: &mut Editor) {
        if editor.cmdwin.is_some() {
            return;
        }
        if self.state.cmdwin.take().is_some() {
            self.state.pending = Pending::default();
        }
    }

    /// Opens the cmdline window: the lines of the history, and the command
    /// line as it was typed so far as the last one. What the engine was
    /// doing waits until the window is left.
    pub(super) fn open_cmdwin(&mut self, cx: &mut commands::Context, request: Request) {
        if cx.editor.cmdwin.is_some() {
            // from a command line the window was asked for with `CTRL-F`
            cx.editor.set_error(if request.typed {
                helix_view::cmdline::E11
            } else {
                "E1292: Command-line window is already open"
            });
            return self.fail(cx.editor);
        }
        let Request {
            kind, line, cursor, ..
        } = request;
        if !request.typed && kind != ':' {
            // the search the line of the window is for
            let key = KeyEvent {
                code: KeyCode::Char(kind),
                modifiers: KeyModifiers::NONE,
            };
            let Lookup::Found(found) = self.bindings.normal_lookup(&[key], false) else {
                return;
            };
            self.state.pending = Pending {
                wants_line: Some(found),
                keys: vec![key],
                ..Pending::default()
            };
        }
        // Visual mode ends, as it does for a command line that is entered
        if cx.editor.mode.is_visual() {
            let mut ctx = Cx {
                helix: cx,
                state: &mut self.state,
                count: None,
                register: None,
                numbered_delete: false,
                arg: None,
                inner_count: None,
            };
            visual::finish(&mut ctx);
        }
        let history = helix_view::cmdline::history_of(kind);
        let entries = cx.editor.cmdline_history.of(history).entries();
        let mut lines: Vec<String> = entries.iter().map(|entry| entry.line.clone()).collect();
        lines.push(line);
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mode = cx.editor.mode;
        if let Err(message) = cx.editor.open_cmdwin(kind, &lines, cursor) {
            cx.editor.set_error(message);
            // the command that waited for the line is given up with it
            cx.editor.mode = mode;
            return self.fail(cx.editor);
        }
        self.state.cmdwin = Some(Stash {
            ex_column: cx.editor.ex.want_column,
            pending: std::mem::take(&mut self.state.pending),
            change: self.state.change.take(),
            change_origin: self.state.change_origin.take(),
        });
        self.state.want_column = None;
    }

    /// The keys that leave the cmdline window: `<CR>` runs the line under
    /// the cursor and `CTRL-C` puts it on the command line, in Normal and
    /// in Insert mode. Returns whether `input` was such a key.
    pub(super) fn cmdwin_key(&mut self, cx: &mut commands::Context, input: &Input) -> bool {
        let Input::Key(key) = *input else {
            return false;
        };
        let pending = &self.state.pending;
        let reads = pending.wants_arg.is_some()
            || pending.special.is_some()
            || pending.register_follows
            || self.state.reader.is_some();
        let idle = !reads
            && pending.keys.is_empty()
            && pending.insert_keys.is_empty()
            && pending.operator.is_none();
        let how = if key == crate::ctrl!('c') && pending.special.is_none() {
            Leave::Edit
        } else if idle && (key == ENTER || key == crate::ctrl!('m') || key == crate::ctrl!('j')) {
            Leave::Execute
        } else {
            return false;
        };
        self.leave_cmdwin(cx, how);
        true
    }

    /// Leaves the cmdline window with the line under the cursor.
    pub(super) fn leave_cmdwin(&mut self, cx: &mut commands::Context, how: Leave) {
        if cx.editor.cmdwin.is_none() {
            return;
        }
        let (line, column) = {
            let (view, doc) = helix_view::current_ref!(cx.editor);
            let text = doc.text().slice(..);
            let pos = doc.selection(view.id).primary().cursor(text);
            let index = text.char_to_line(pos.min(text.len_chars()));
            let line = super::marks::line_text(doc, index);
            let column = text.char_to_byte(pos) - text.line_to_byte(index);
            let column = column.min(line.len());
            (line, column)
        };
        // what was being typed in the window ends as after `<Esc>`
        if cx.editor.mode == Mode::Insert {
            self.insert_input(cx, Input::Key(ESC));
        } else if cx.editor.mode.is_visual() {
            cx.editor.mode = Mode::Normal;
        }
        self.cancel(cx.editor);
        self.state.insert_restart = None;
        self.end_change(cx.editor);

        let Some(window) = cx.editor.close_cmdwin() else {
            return;
        };
        if let Some(stash) = self.state.cmdwin.take() {
            cx.editor.ex.want_column = stash.ex_column;
            self.state.pending = stash.pending;
            self.state.change = stash.change;
            self.state.change_origin = stash.change_origin;
        }
        self.state.want_column = None;
        let pending = &self.state.pending;
        if how != Leave::Discard && pending.operator.is_some() {
            cx.editor.mode = Mode::OperatorPending;
        }
        let kind = window.kind;
        match (how, kind) {
            (Leave::Execute, ':') => {
                if !line.is_empty() {
                    cx.callback.push(Box::new(move |_, cx| {
                        crate::commands::typed::enter_ex_line(cx, &line);
                    }));
                }
            }
            (Leave::Edit, ':') => {
                crate::commands::typed::command_mode_at(cx, line, column);
            }
            (Leave::Execute, _) if pending.operator.is_some() => {
                // The search moves independently of the Operator. Its next
                // Motion starts at the match, but its region starts here.
                let pending = &mut self.state.pending;
                pending
                    .search_origin
                    .get_or_insert_with(|| super::cursor(cx.editor));
                let Some(super::Found::Motion(motion)) = pending.wants_line.take() else {
                    return self.cancel(cx.editor);
                };
                let count = pending.count;
                pending.keys.clear();
                cx.editor.search.borrow_mut().line = Some(line);
                if let Some(target) = self.target(cx.editor, motion, count, None, None) {
                    super::jumps::set_pcmark(cx.editor);
                    super::set_cursor(cx.editor, target.pos);
                } else {
                    self.cancel(cx.editor);
                }
            }
            (Leave::Execute, _) => return self.line_read(cx, Some(line)),
            (Leave::Edit, _) => {
                let count = self.state.pending.count;
                super::search::read_line_at(cx, kind, count, Some((line, column)));
            }
            (Leave::Discard, ':') => {}
            (Leave::Discard, _) => return self.line_read(cx, None),
        }
        self.settle(cx, false);
    }

    /// Whether the keys of the Normal-mode command that is complete are
    /// what they are anywhere: in the cmdline window some close it, and
    /// those that would leave it are refused.
    pub(super) fn runs_in_cmdwin(&mut self, cx: &mut commands::Context) -> bool {
        if cx.editor.cmdwin.is_none() {
            return true;
        }
        match in_window(&self.state.pending.keys) {
            InWindow::Same => true,
            InWindow::Closes => {
                self.leave_cmdwin(cx, Leave::Discard);
                false
            }
            InWindow::Refused(error) => {
                cx.editor.set_error(error);
                self.fail(cx.editor);
                false
            }
        }
    }
}

/// The begin of the character in front of `cursor`.
pub(crate) fn left(line: &str, cursor: usize) -> usize {
    line[..cursor]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(at, _)| at)
}

/// The end of the character at `cursor`.
pub(crate) fn right(line: &str, cursor: usize) -> usize {
    line[cursor..]
        .graphemes(true)
        .next()
        .map_or(cursor, |character| cursor + character.len())
}

/// `<S-Left>` and `<C-Left>`: one character left, and on to the begin of the
/// WORD that character is in. Only a space ends a WORD, and each of several
/// spaces is a stop.
pub(crate) fn word_left(line: &str, cursor: usize) -> usize {
    let mut cursor = left(line, cursor);
    while cursor > 0 && !line[..cursor].ends_with(' ') {
        cursor = left(line, cursor);
    }
    cursor
}

/// `<S-Right>` and `<C-Right>`: one character right, and on to the end of
/// the WORD that begins there.
pub(crate) fn word_right(line: &str, cursor: usize) -> usize {
    let mut cursor = right(line, cursor);
    while cursor < line.len() && !line[cursor..].starts_with(' ') {
        cursor = right(line, cursor);
    }
    cursor
}

/// `CTRL-W`: where the word in front of `cursor` begins, with the blanks
/// between it and the cursor. A word is a run of characters of one class, as
/// `iskeyword` tells them apart.
pub(crate) fn word_before(line: &str, cursor: usize, iskeyword: &str) -> usize {
    let class = |at: usize| {
        line[at..]
            .chars()
            .next()
            .map(|c| super::insert::class(c, iskeyword))
    };
    let mut start = cursor;
    while start > 0 && class(left(line, start)) == Some(0) {
        start = left(line, start);
    }
    if start > 0 {
        let word = class(left(line, start));
        while start > 0 && class(left(line, start)) == word {
            start = left(line, start);
        }
    }
    start
}

/// `<LeftMouse>`: the begin of the character of `line` that is drawn in
/// screen column `column`, counted from the first character; the end of the
/// line for a column after it.
pub(crate) fn at_column(line: &str, column: usize) -> usize {
    let mut end = 0;
    for (at, character) in line.grapheme_indices(true) {
        end += character.width();
        if column < end {
            return at;
        }
    }
    line.len()
}

/// The text `CTRL-R {register}` inserts: the lines of the register with a
/// carriage return between them. `None` for a register that holds nothing
/// and for a name that is none.
pub(crate) fn register_text(editor: &Editor, name: char) -> Option<String> {
    let content = editor.registers.content(Some(name), editor)?;
    let text = match content.kind {
        RegisterKind::Linewise => content.text.strip_suffix('\n').unwrap_or(&content.text),
        _ => &content.text,
    };
    Some(text.replace('\n', "\r"))
}

/// What `CTRL-R` inserts of the text under the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Object {
    /// `CTRL-W`: the word.
    Word,
    /// `CTRL-A`: the WORD.
    BigWord,
    /// `CTRL-L`: the line.
    Line,
    /// `CTRL-F`: the file name.
    File,
    /// `CTRL-P`: the file name, if such a file is found.
    FoundFile,
}

/// `CTRL-R CTRL-W` and its like: the text under the cursor, or after it in
/// its line. While a search shows where its pattern matches, the cursor is
/// the end of that match. `before` is the command line in front of its
/// cursor: the part of the word that ends it is not inserted again.
pub(crate) fn object(editor: &Editor, object: Object, before: &str) -> Option<String> {
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let shown = editor
        .search
        .borrow()
        .preview
        .as_ref()
        .map(|p| p.current.end);
    let pos = shown
        .unwrap_or_else(|| doc.selection(view.id).primary().cursor(text))
        .min(text.len_chars());
    let line_index = text.char_to_line(pos);
    let start = text.line_to_char(line_index);
    let line = text.line(line_index).to_string();
    let line = line.trim_end_matches(['\n', '\r']);
    // behind the end of the line there is nothing but the line
    let column = line.char_indices().nth(pos - start).map(|(at, _)| at);
    let iskeyword = abbrev::keyword_option(editor);
    match object {
        Object::Word => {
            let word = word_at(line, column?, &iskeyword)?;
            let typed = typed_part(before, word, &iskeyword, editor.options.ignorecase);
            Some(word[typed..].to_string())
        }
        Object::BigWord => big_word_at(line, column?).map(str::to_string),
        Object::Line => Some(line.to_string()),
        Object::File => super::misc::file_name_at(line, column?).map(str::to_string),
        Object::FoundFile => {
            let name = super::misc::file_name_at(line, column?)?;
            let path = helix_stdx::path::expand_tilde(std::path::Path::new(name));
            let beside = doc.path().and_then(|file| file.parent());
            let found = path.exists() || beside.is_some_and(|dir| dir.join(&path).exists());
            found.then(|| name.to_string())
        }
    }
}

/// The run of characters `inside` holds that byte `at` of `line` is in.
fn run_at(line: &str, at: usize, inside: impl Fn(char) -> bool) -> &str {
    let start = line[..at]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| inside(c))
        .last()
        .map_or(at, |(start, _)| start);
    let end = line[at..]
        .char_indices()
        .find(|&(_, c)| !inside(c))
        .map_or(line.len(), |(end, _)| at + end);
    &line[start..end]
}

/// The word under byte `column` of `line` or the first one after it; where
/// the rest of the line has none, the first run of other characters that
/// are no blanks.
pub(crate) fn word_at<'a>(line: &'a str, column: usize, iskeyword: &str) -> Option<&'a str> {
    let class = |c: char| super::insert::class(c, iskeyword);
    let rest = || line[column..].char_indices();
    let (at, c) = rest()
        .find(|&(_, c)| class(c) >= 2)
        .or_else(|| rest().find(|&(_, c)| class(c) == 1))?;
    let kind = class(c);
    Some(run_at(line, column + at, |c| class(c) == kind))
}

/// The WORD under byte `column` of `line`, or the first one after it.
pub(crate) fn big_word_at(line: &str, column: usize) -> Option<&str> {
    let (at, _) = line[column..]
        .char_indices()
        .find(|&(_, c)| !c.is_whitespace())?;
    Some(run_at(line, column + at, |c| !c.is_whitespace()))
}

/// How many bytes of `word` are typed already: `before`, the command line
/// in front of its cursor, ends with the keyword characters `word` begins
/// with.
pub(crate) fn typed_part(before: &str, word: &str, iskeyword: &str, ignorecase: bool) -> usize {
    let typed = run_at(before, before.len(), |c| {
        super::insert::class(c, iskeyword) >= 2
    });
    let same =
        |(a, b): (char, char)| a == b || (ignorecase && a.to_lowercase().eq(b.to_lowercase()));
    let count = typed.chars().count();
    if count > 0 && word.chars().count() >= count && typed.chars().zip(word.chars()).all(same) {
        word.char_indices()
            .nth(count)
            .map_or(word.len(), |(at, _)| at)
    } else {
        0
    }
}

/// The key a character of a register is when it is typed.
pub(crate) fn key_of(c: char) -> KeyEvent {
    let key = |code, modifiers| KeyEvent { code, modifiers };
    let ctrl = |c: char| key(KeyCode::Char(c), KeyModifiers::CONTROL);
    match c {
        '\r' => key(KeyCode::Enter, KeyModifiers::NONE),
        '\t' => key(KeyCode::Tab, KeyModifiers::NONE),
        '\x1b' => key(KeyCode::Esc, KeyModifiers::NONE),
        '\x7f' => ctrl('?'),
        '\0' => ctrl('@'),
        '\x01'..='\x1a' => ctrl(char::from(c as u8 + 0x60)),
        '\x1c'..='\x1f' => ctrl(char::from(c as u8 + 0x40)),
        c => key(KeyCode::Char(c), KeyModifiers::NONE),
    }
}

/// `<Up>` and its like: which line of `entries` the command line recalls.
/// `at` is the line it shows now, `None` for the one that is being typed;
/// `prefix` is what a line must begin with, if the key asks for that.
/// Returns where the command line is then, or `None` if it stays: there is
/// no such line.
pub(crate) fn recall(
    entries: &[Entry],
    at: Option<usize>,
    older: bool,
    prefix: Option<&str>,
) -> Option<Option<usize>> {
    let mut at = at.unwrap_or(entries.len());
    loop {
        if older {
            at = at.checked_sub(1)?;
        } else {
            if at >= entries.len() {
                return None;
            }
            at += 1;
            // past the newest line is the one that was typed
            if at == entries.len() {
                return Some(None);
            }
        }
        if prefix.is_none_or(|prefix| entries[at].line.starts_with(prefix)) {
            return Some(Some(at));
        }
    }
}

/// The Ex command `:history`.
pub mod ex {
    use helix_core::command_line::Args;
    use helix_view::{
        cmdline::{History, Kind},
        info::Info,
    };

    use crate::{compositor, guidance::Label, ui::PromptEvent};

    /// The histories the Oracle has, by the name `:history` knows each
    /// under and the character that stands for it. Vilix keeps the first
    /// two; the others are always empty.
    const NAMES: [(&str, &str, Option<Kind>, Label); 5] = [
        (
            "cmd",
            ":",
            Some(Kind::Command),
            Label::new("cmd history", "명령 기록"),
        ),
        (
            "search",
            "/?",
            Some(Kind::Search),
            Label::new("search history", "검색 기록"),
        ),
        ("expr", "=", None, Label::new("expr history", "표현식 기록")),
        ("input", "@", None, Label::new("input history", "입력 기록")),
        (
            "debug",
            ">",
            None,
            Label::new("debug history", "디버깅 기록"),
        ),
    ];

    /// What `:history` was asked for: which histories (indexes of
    /// [`NAMES`]) and which of their lines.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Request {
        pub(crate) names: Vec<usize>,
        pub(crate) first: i64,
        pub(crate) last: i64,
    }

    /// Reads the arguments of `:history`: `[{name}] [{first}][, [{last}]]`.
    pub(crate) fn parse(args: &str) -> Result<Request, String> {
        let args = args.trim();
        let letters = args
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(args.len());
        let (names, rest) = if letters > 0 {
            let name = &args[..letters];
            let found = NAMES.iter().position(|(full, ..)| full.starts_with(name));
            match found {
                Some(found) => (vec![found], &args[letters..]),
                None if "all".starts_with(name) => ((0..NAMES.len()).collect(), &args[letters..]),
                None => return Err(format!("E488: Trailing characters: {args}")),
            }
        } else {
            let sign = args.chars().next();
            match NAMES
                .iter()
                .position(|(_, signs, ..)| sign.is_some_and(|sign| signs.contains(sign)))
            {
                Some(found) => (vec![found], &args[1..]),
                None => (vec![0], args),
            }
        };
        // a number, with what follows it
        fn number(text: &str) -> (Option<i64>, &str) {
            let text = text.trim_start();
            let digits = text.strip_prefix('-').unwrap_or(text);
            let end = digits
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(digits.len());
            let end = text.len() - digits.len() + end;
            match text[..end].parse() {
                Ok(number) => (Some(number), text[end..].trim_start()),
                Err(_) => (None, text),
            }
        }
        let (first, rest) = number(rest);
        let (last, rest) = match rest.strip_prefix(',') {
            Some(rest) => {
                let (last, rest) = number(rest);
                if first.is_none() && last.is_none() {
                    return Err(format!("E1510: Value too large: {args}"));
                }
                (last.unwrap_or(-1), rest)
            }
            // one number is one line; none is all of them
            None => (first.unwrap_or(-1), rest),
        };
        if !rest.is_empty() {
            return Err(format!("E488: Trailing characters: {rest}"));
        }
        Ok(Request {
            names,
            first: first.unwrap_or(1),
            last,
        })
    }

    /// The listing of one history: its heading, and under it the lines
    /// from `first` to `last` with their numbers, the newest marked `>`. A
    /// negative number counts from the newest line back.
    fn listing(heading: &str, history: Option<&History>, first: i64, last: i64) -> String {
        let mut out = format!("      #  {heading}");
        let entries = history.map(History::entries).unwrap_or_default();
        let Some(newest) = entries.last().map(|entry| entry.index as i64) else {
            return out;
        };
        let absolute = |number: i64| {
            if number < 0 {
                newest + 1 + number
            } else {
                number
            }
        };
        let (first, last) = (absolute(first), absolute(last));
        for entry in entries {
            let index = entry.index as i64;
            if (first..=last).contains(&index) {
                let mark = if index == newest { '>' } else { ' ' };
                out.push_str(&format!("\n{mark}{index:>6}  {}", entry.line));
            }
        }
        out
    }

    /// `:history`: lists the lines that were entered on the command line.
    pub fn history(
        cx: &mut compositor::Context,
        args: Args,
        event: PromptEvent,
    ) -> anyhow::Result<()> {
        if event != PromptEvent::Validate {
            return Ok(());
        }
        let request = match parse(args.first().unwrap_or_default()) {
            Ok(request) => request,
            Err(error) => {
                cx.editor.set_error(error);
                return Ok(());
            }
        };
        let language = cx.editor.config().info_language;
        let histories = &cx.editor.cmdline_history;
        let text = request
            .names
            .iter()
            .map(|&name| {
                let (_, _, kind, heading) = NAMES[name];
                let history = kind.map(|kind| histories.of(kind));
                listing(heading.get(language), history, request.first, request.last)
            })
            .collect::<Vec<_>>()
            .join("\n");
        let lines: Vec<(&str, &str)> = text.lines().map(|line| (line, "")).collect();
        let mut info = Info::new(Label::new("History", "기록").get(language), &lines);
        info.width = info
            .width
            .min(cx.editor.tree.area().width.saturating_sub(4));
        cx.editor.show_output(info);
        Ok(())
    }
}
