//! Family `misc` (ticket 36): the Normal-mode keys no other family owns.
//!
//! - `ga`, `g8`, `CTRL-G` and `g CTRL-G` print what the Oracle prints about
//!   the character, the file and the position of the cursor, and `g CTRL-G`
//!   in Visual mode about the selected text.
//! - `gx` hands the file name or URL under the cursor, or the selected
//!   text, to the system opener.
//! - `CTRL-Z` suspends, `CTRL-L` draws the screen again, `CTRL-C` interrupts
//!   and `gs` sleeps.
//! - `CTRL-\ CTRL-N` and `CTRL-\ CTRL-G` go to Normal mode.
//! - `[<Space>` and `]<Space>` add empty lines.
//! - The mouse: a click puts the cursor, a drag selects in Visual mode, the
//!   wheel scrolls, the middle button puts ([`Engine::mouse_cursor`],
//!   [`Engine::mouse_drag`], [`Engine::wheel`], [`Engine::middle_click`]).
//!   A button with CTRL or Shift held, or after `g`, `[` or `]`, is a
//!   [`Chord`]: it does what a key does, at the click ([`Engine::chord`]).
//! - `g<` shows the last output of a command again.
//!
//! What a key does outside the editor (the opener, the suspension, the
//! redraw) is an [`Effect`]. Integration builds record the effects instead
//! of the two that would leave the test process: see [`effects`].

use std::time::{Duration, Instant};

use helix_core::{
    graphemes::next_grapheme_boundary, unicode::segmentation::UnicodeSegmentation, RopeSlice,
    Selection, Tendril, Transaction,
};
use helix_view::{
    digraphs::Digraphs,
    document::Mode,
    input::{KeyEvent, MouseButton},
    options::{Opt, Value},
    Editor, ViewId,
};

use super::{
    bindings::{Found, Lookup},
    keys, set_cursor, text, Bindings, Command, Cx, Engine, Input, Operator, Pending, RegionKind,
};
use crate::{
    commands::{self, typed},
    ui::PromptEvent,
};

/// Registers the bindings of this family.
pub(super) fn register(b: &mut Bindings) {
    b.describe_visual(&[
        ("g<C-g>", "Show selection totals"),
        ("gx", "Open selected path or URL"),
    ]);
    b.describe_normal(&[
        ("[<Space>", "Add empty lines above"),
        ("]<Space>", "Add empty lines below"),
        ("ga", "Show character code"),
        ("g8", "Show UTF-8 bytes"),
        ("g<C-g>", "Show cursor position and totals"),
        ("gx", "Open path or URL"),
        ("gs", "Sleep"),
        ("g<", "Show last command output"),
    ]);
    b.normal("ga", Command::new(ascii));
    b.normal("g8", Command::new(utf8));
    b.normal("<C-g>", Command::new(file_info));
    b.normal("g<C-g>", Command::new(position_info));
    b.visual("g<C-g>", Command::new(selection_info));
    b.normal("gx", Command::new(open));
    b.visual("gx", Command::new(open_selection));
    b.normal("gs", Command::new(sleep));
    b.normal("<C-z>", Command::new(suspend));
    b.normal("<C-l>", Command::new(redraw));
    b.normal("<C-c>", Command::new(interrupt));
    for keys in ["<C-\\><C-n>", "<C-\\><C-g>"] {
        // Normal mode is where the editor is: only what was typed of a
        // command is given up
        b.normal(keys, Command::new(|_| {}));
        b.cancel(keys);
    }
    b.cancel("<C-c>");
    b.normal("g<", Command::new(output_again));
    b.visual("g<", Command::new(output_again));
    // `zuw`, `zug`, `zuW` and `zuG` are of spell checking, which vilix
    // leaves out: the key after `zu` is still theirs
    b.prefix("zu");
    // `g@` calls 'operatorfunc', which is always empty: no Vimscript sets it
    b.operator(
        "g@",
        None,
        Operator::new(|cx, _| {
            cx.helix.editor.set_error("E774: 'operatorfunc' is empty");
            cx.fail();
        }),
    );
    b.normal("[<Space>", Command::change(|cx| empty_lines(cx, true)));
    b.normal("]<Space>", Command::change(|cx| empty_lines(cx, false)));
}

// ----- effects outside the editor -------------------------------------------

/// What a key of this family does outside the state of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// The system opener was given this file name or URL.
    Open(String),
    /// The editor suspended itself.
    Suspend,
    /// The whole screen was drawn again.
    Redraw,
}

#[cfg(feature = "integration")]
helix_event::runtime_local! {
    static EFFECTS: std::sync::Mutex<Vec<Effect>> = std::sync::Mutex::new(Vec::new());
}

/// The effects so far, in their order. Integration builds only: there the
/// opener is not started and the editor does not suspend, so that a test
/// can say what a key did without the test process leaving its terminal.
#[cfg(feature = "integration")]
pub fn effects() -> Vec<Effect> {
    EFFECTS.lock().unwrap().clone()
}

/// Notes an effect for [`effects`].
pub(crate) fn record(_effect: Effect) {
    #[cfg(feature = "integration")]
    EFFECTS.lock().unwrap().push(_effect);
}

// ----- ga, g8 ---------------------------------------------------------------

/// The character under the cursor with what composes onto it, or nothing in
/// an empty line.
fn character_at(cx: &Cx) -> String {
    let pos = cx.cursor();
    cx.with_text(|text| {
        if pos >= text::line_end(text, text::line_of(text, pos)) {
            return String::new();
        }
        text.slice(pos..next_grapheme_boundary(text, pos)).into()
    })
}

/// A character below 128 as vim shows it in a message: a control character
/// as `^I`.
fn printable(c: char) -> String {
    match c {
        '\x7f' => "^?".into(),
        c if c.is_ascii_control() => format!("^{}", (c as u8 ^ 0x40) as char),
        c => c.to_string(),
    }
}

/// Whether `c` composes onto the character before it. Shown alone it is
/// drawn on a space.
fn composes(c: char) -> bool {
    !c.is_ascii() && format!(" {c}").graphemes(true).count() == 1
}

/// The digraph that types `c`, as `ga` names it.
fn digraph_of(digraphs: &Digraphs, c: char) -> Option<String> {
    digraphs
        .of(c)
        .map(|(first, second)| format!("{first}{second}"))
}

/// What `ga` prints for `character`: every code point of it in decimal,
/// hexadecimal and octal.
fn ascii_message(digraphs: &Digraphs, character: &str) -> String {
    let mut chars = character.chars().peekable();
    let Some(&first) = chars.peek() else {
        return "NUL".into();
    };
    let mut out = String::new();
    if first.is_ascii() {
        chars.next();
        let (shown, code) = (printable(first), first as u32);
        out = match digraph_of(digraphs, first) {
            Some(digraph) => {
                format!("<{shown}>  {code},  Hex {code:02x},  Oct {code:03o}, Digr {digraph}")
            }
            None => format!("<{shown}>  {code},  Hex {code:02x},  Octal {code:03o}"),
        };
    }
    for c in chars {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push('<');
        if composes(c) {
            out.push(' ');
        }
        out.push(c);
        let code = c as u32;
        let hex = if code < 0x10000 {
            format!("{code:04x}")
        } else {
            format!("{code:08x}")
        };
        out.push_str(&match digraph_of(digraphs, c) {
            Some(digraph) => format!("> {code}, Hex {hex}, Oct {code:o}, Digr {digraph}"),
            None => format!("> {code}, Hex {hex}, Octal {code:o}"),
        });
    }
    out
}

/// `ga`: prints the value of the character under the cursor.
fn ascii(cx: &mut Cx) {
    let message = ascii_message(&cx.helix.editor.digraphs, &character_at(cx));
    cx.helix.editor.set_status(message);
}

/// What `g8` prints for `character`: its bytes in hexadecimal, with `+`
/// before every code point that composes onto the first.
fn utf8_message(character: &str) -> String {
    if character.is_empty() {
        return "NUL".into();
    }
    let mut out = String::new();
    for (index, c) in character.chars().enumerate() {
        if index > 0 {
            out.push_str("+ ");
        }
        for byte in c.to_string().bytes() {
            out.push_str(&format!("{byte:02x} "));
        }
    }
    out
}

/// `g8`: prints the bytes of the character under the cursor. `8g8` looks
/// for a byte sequence that is not UTF-8, and a buffer holds none.
fn utf8(cx: &mut Cx) {
    if cx.count == Some(8) {
        return;
    }
    let message = utf8_message(&character_at(cx));
    cx.helix.editor.set_status(message);
}

// ----- CTRL-G, g CTRL-G -----------------------------------------------------

const NO_LINES: &str = "--No lines in buffer--";

/// `CTRL-G`: prints the file name and where the cursor is in the file. A
/// count gives the whole path, a count above 1 the buffer number too.
fn file_info(cx: &mut Cx) {
    let count = cx.count.unwrap_or(0);
    let cursor = cx.cursor();
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    let text = doc.text().slice(..);

    let mut message = String::new();
    if count > 1 {
        message.push_str(&format!("buf {}: ", doc.id()));
    }
    let path = if count == 0 {
        doc.relative_path()
    } else {
        doc.path()
    };
    let name = path.map_or_else(
        || "[No Name]".into(),
        |path| {
            helix_stdx::path::fold_home_dir(path)
                .to_string_lossy()
                .into_owned()
        },
    );
    let new = doc.path().is_some_and(|path| !path.exists());
    message.push_str(&format!(
        "\"{name}\"{}{}{}{}",
        if doc.is_modified() {
            " [Modified]"
        } else {
            " "
        },
        if new { "[New]" } else { "" },
        if doc.readonly { "[readonly]" } else { "" },
        if doc.is_modified() || new || doc.readonly {
            " "
        } else {
            ""
        },
    ));
    if doc.has_no_lines() {
        message.push_str(NO_LINES);
    } else {
        let lines = text::last_line(text) + 1;
        let line = text::line_of(text, cursor) + 1;
        message.push_str(&format!(
            "{lines} line{} --{}%--",
            if lines == 1 { "" } else { "s" },
            line * 100 / lines
        ));
    }
    cx.helix.editor.set_status(message);
}

/// Bytes, characters and words, as `g CTRL-G` counts them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Counts {
    bytes: usize,
    chars: usize,
    words: usize,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.bytes += other.bytes;
        self.chars += other.chars;
        self.words += other.words;
    }
}

/// Counts `line`, which has no line ending, up to the character that holds
/// byte `limit - 1`. A word is what blanks separate. The line ending counts
/// `eol` bytes and characters if the limit is beyond the text.
fn count_line(line: &str, limit: usize, eol: usize) -> Counts {
    let mut counts = Counts::default();
    let mut in_word = false;
    for character in line.graphemes(true) {
        if counts.bytes >= limit {
            break;
        }
        let blank = matches!(character.as_bytes()[0], b' ' | 9..=13);
        if in_word && blank {
            counts.words += 1;
        }
        in_word = !blank;
        counts.chars += 1;
        counts.bytes += character.len();
    }
    if in_word {
        counts.words += 1;
    }
    if counts.bytes < limit && counts.bytes == line.len() {
        counts.bytes += eol;
        counts.chars += eol;
    }
    counts
}

/// `{a}` if both numbers are the same, `{a}-{b}` if not: a byte column and
/// the screen column it is drawn in.
fn columns(byte: usize, screen: usize) -> String {
    if byte == screen {
        byte.to_string()
    } else {
        format!("{byte}-{screen}")
    }
}

/// The text of `line` without its line ending.
fn line_text(text: RopeSlice, line: usize) -> String {
    text.slice(text::line_start(text, line)..text::line_end(text, line))
        .into()
}

/// `g CTRL-G`: prints the column, line, word, character and byte the cursor
/// is on, each with how many the buffer has.
fn position_info(cx: &mut Cx) {
    let cursor = cx.cursor();
    let list = cx.helix.editor.option(Opt::List) == Value::Bool(true);
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    let text = doc.text().slice(..);
    if doc.has_no_lines() {
        cx.helix.editor.set_status(NO_LINES);
        return;
    }
    let eol = doc.line_ending.len_chars();
    let (line, column) = text::coords(text, cursor);

    let (mut total, mut at_cursor) = (Counts::default(), Counts::default());
    let mut length = 0;
    for index in 0..=text::last_line(text) {
        let content = line_text(text, index);
        if index == line {
            at_cursor = total;
            at_cursor.add(count_line(&content, column + 1, eol));
            length = content.len();
        }
        total.add(count_line(&content, usize::MAX, eol));
    }

    // the cursor is drawn in the last column of a tab, unless tabs are shown
    let tab_width = doc.tab_width();
    let (mut screen, mut width) = (0, 0);
    for (at, start, cells) in text::cells(text, line, tab_width) {
        if at == cursor {
            let tab = text.char(at) == '\t' && !list;
            screen = if tab { start + cells - 1 } else { start };
        }
        width = start + cells;
    }

    let mut message = format!(
        "Col {} of {}; Line {} of {}; Word {} of {}; ",
        columns(column + 1, screen + 1),
        columns(length, width),
        line + 1,
        text::last_line(text) + 1,
        at_cursor.words,
        total.words,
    );
    if at_cursor.chars != at_cursor.bytes || total.chars != total.bytes {
        message.push_str(&format!("Char {} of {}; ", at_cursor.chars, total.chars));
    }
    message.push_str(&format!("Byte {} of {}", at_cursor.bytes, total.bytes));
    cx.helix.editor.set_status(message);
}

/// `g CTRL-G` in Visual mode: prints how many lines, words, characters and
/// bytes are selected, each with how many the buffer has.
fn selection_info(cx: &mut Cx) {
    let (anchor, head) = (cx.state.visual_anchor, cx.cursor());
    let linewise = cx.helix.editor.mode == Mode::VisualLine;
    let exclusive = cx.helix.editor.options.selection == "exclusive";
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    let text = doc.text().slice(..);
    if doc.has_no_lines() {
        cx.helix.editor.set_status(NO_LINES);
        return;
    }
    let eol = doc.line_ending.len_chars();
    let first = text::coords(text, anchor.min(head));
    let mut last = text::coords(text, anchor.max(head));
    if exclusive && last.1 > 0 {
        last.1 -= 1;
    }

    let (mut total, mut selected) = (Counts::default(), Counts::default());
    for index in 0..=text::last_line(text) {
        let content = line_text(text, index);
        if (first.0..=last.0).contains(&index) {
            let start = if index == first.0 && !linewise {
                first.1.min(content.len())
            } else {
                0
            };
            let limit = if index == last.0 && !linewise {
                (last.1 + 1).saturating_sub(start)
            } else {
                usize::MAX
            };
            selected.add(count_line(&content[start..], limit, eol));
        }
        total.add(count_line(&content, usize::MAX, eol));
    }

    let mut message = format!(
        "Selected {} of {} Lines; {} of {} Words; ",
        last.0 - first.0 + 1,
        text::last_line(text) + 1,
        selected.words,
        total.words,
    );
    if selected.chars != selected.bytes || total.chars != total.bytes {
        message.push_str(&format!("{} of {} Chars; ", selected.chars, total.chars));
    }
    message.push_str(&format!("{} of {} Bytes", selected.bytes, total.bytes));
    cx.helix.editor.set_status(message);
}

// ----- gx -------------------------------------------------------------------

/// Whether `c` can be in a file name: the Oracle's `isfname`, and every
/// character that is not ASCII.
pub(super) fn in_file_name(c: char) -> bool {
    let more = if cfg!(windows) {
        "/\\.-_+,#$%{}[]@!~="
    } else {
        "/.-_+,#$%~="
    };
    !c.is_ascii() || c.is_ascii_alphanumeric() || more.contains(c)
}

/// Whether `text` begins with the `://` of a URL.
fn begins_url(text: &str) -> bool {
    text.starts_with("://") || text.starts_with(":\\\\")
}

/// The file name or URL under byte `column` of `line`, or the next one
/// after it: vim's `<cfile>`.
pub(super) fn file_name_at(line: &str, column: usize) -> Option<&str> {
    file_name_range_at(line, column).map(|range| &line[range])
}

/// Where in `line` the name of [`file_name_at`] is.
pub(super) fn file_name_range_at(line: &str, column: usize) -> Option<std::ops::Range<usize>> {
    let mut start = column
        + line[column..]
            .char_indices()
            .find(|&(_, c)| in_file_name(c))?
            .0;
    while let Some((before, c)) = line[..start].char_indices().next_back() {
        if !in_file_name(c) && !begins_url(&line[before..]) {
            break;
        }
        start = before;
    }

    // After `type://` a name goes on over `:`, `?`, `&` and `=`.
    let (mut in_type, mut is_url) = (true, false);
    let mut end = start;
    while let Some(c) = line[end..].chars().next() {
        let rest = &line[end..];
        let escaped_space = rest.starts_with("\\ ");
        if !(in_file_name(c) || escaped_space || begins_url(rest) || is_url && ":?&=".contains(c)) {
            break;
        }
        if c.is_ascii_alphabetic() {
            is_url |= in_type && begins_url(&rest[1..]);
        } else {
            in_type = false;
        }
        end += if escaped_space { 2 } else { c.len_utf8() };
    }

    // punctuation after the name is not part of it, but `..` is a name
    let name = &line.as_bytes()[start..end];
    if let [.., before, last] = name {
        if name.len() > 2 && b".,:;!".contains(last) && *before != b'.' {
            end -= 1;
        }
    }
    Some(start..end)
}

/// `gx`: opens the file or URL under the cursor with the system opener.
fn open(cx: &mut Cx) {
    let cursor = cx.cursor();
    let target = cx.with_text(|text| {
        let (line, column) = text::coords(text, cursor);
        let content: String = text
            .slice(text::line_start(text, line)..text::line_end(text, line))
            .into();
        file_name_at(&content, column).map(str::to_owned)
    });
    let Some(target) = target else {
        cx.helix.editor.set_error("E446: No file name under cursor");
        return cx.fail();
    };
    hand_to_opener(cx, target);
}

/// `gx` in Visual mode: opens what is selected, the lines of it put
/// together without the blanks around them, and ends Visual mode.
fn open_selection(cx: &mut Cx) {
    let region = super::visual::finish(cx);
    let target: String = cx.with_text(|text| {
        let (start, end) = match region.kind {
            RegionKind::Charwise => (region.start, region.end),
            RegionKind::Linewise => {
                let (first, last) = region.lines(text);
                (text::line_start(text, first), text::line_end(text, last))
            }
        };
        String::from(text.slice(start..end))
            .lines()
            .map(str::trim)
            .collect()
    });
    hand_to_opener(cx, target);
}

/// Gives `target` to the system opener: a URL as it is, a path with `~` and
/// variables expanded.
fn hand_to_opener(cx: &mut Cx, target: String) {
    let is_url = target
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0].is_ascii_alphanumeric() && pair[1] == b':');
    let target = if is_url {
        target
    } else {
        helix_stdx::path::expand(&target)
            .to_string_lossy()
            .into_owned()
    };
    cx.helix
        .jobs
        .callback(crate::open_external_callback(target));
}

// ----- gs, CTRL-Z, CTRL-L, CTRL-C -------------------------------------------

/// `gs`: sleeps for count seconds. `CTRL-C` ends the sleep.
fn sleep(cx: &mut Cx) {
    let seconds = cx.count1() as u64;
    cx.state
        .typeahead
        .sleep(Instant::now() + Duration::from_secs(seconds));
}

/// `CTRL-Z`: suspends the editor, as the shell's job control does.
fn suspend(cx: &mut Cx) {
    record(Effect::Suspend);
    if !cfg!(feature = "integration") {
        cx.inherited(&commands::MappableCommand::suspend);
    }
}

/// `CTRL-L`: hides the search highlights until the next search and draws
/// the whole screen again, as the Oracle's default mapping does with
/// `:nohlsearch` and the redraw.
fn redraw(cx: &mut Cx) {
    cx.helix.callback.push(Box::new(|compositor, cx| {
        // the command is family `search`'s: without it nothing is highlighted
        if let Some(nohlsearch) = typed::TYPABLE_COMMAND_MAP.get("nohlsearch") {
            if let Err(error) = typed::execute_command(cx, nohlsearch, "", PromptEvent::Validate) {
                cx.editor.set_error(error.to_string());
            }
        }
        compositor.need_full_redraw();
        record(Effect::Redraw);
    }));
}

/// `CTRL-C`: interrupts. With nothing to interrupt it says how to leave.
fn interrupt(cx: &mut Cx) {
    // after Insert-mode `CTRL-O` it is Normal mode that goes on
    cx.state.insert_restart = None;
    if cx.count.is_some() || cx.register.is_some() {
        return;
    }
    let editor = &mut cx.helix.editor;
    let message = if editor.documents().any(|doc| doc.is_modified()) {
        "Type  :qa!  and press <Enter> to abandon all changes and exit Vilix"
    } else {
        "Type  :qa  and press <Enter> to exit Vilix"
    };
    editor.set_status(message);
}

// ----- g< -------------------------------------------------------------------

/// `g<`: shows the last output of a command that took several lines again,
/// in the info box or as the message it was. With none to show it does
/// nothing.
fn output_again(cx: &mut Cx) {
    cx.helix.editor.show_last_output();
}

// ----- [<Space>, ]<Space> ---------------------------------------------------

/// `[<Space>` and `]<Space>`: count empty lines above or below the line of
/// the cursor, which stays on its character.
fn empty_lines(cx: &mut Cx, above: bool) {
    let count = cx.count1();
    let cursor = cx.cursor();
    cx.begin_change(cursor);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let text = doc.text().slice(..);
    let line = text::line_of(text, cursor);

    // The Oracle makes the lines in an Operator over `count` characters,
    // which leaves the marks `[` and `]` on the first and the last of them,
    // in the line the cursor was in before the lines came.
    let start = text::coords(text, cursor);
    let end = if !text::is_empty_line(text, line) {
        let last = text::line_last_char(text, line);
        let mut pos = cursor;
        for _ in 1..count {
            if pos >= last {
                break;
            }
            pos = text::next_char(text, pos);
        }
        text::coords(text, pos.min(last))
    } else if line > 0 {
        text::coords(text, text::line_last_char(text, line - 1))
    } else {
        (0, 0)
    };

    let eol = doc.line_ending.as_str();
    // Below an empty line the lines go after its line ending: before it
    // they would be lines above, and the marks of the line would move down.
    let at = if above {
        text::line_start(text, line)
    } else if text::is_empty_line(text, line) && line + 1 < text.len_lines() {
        text::line_start(text, line + 1)
    } else {
        text::line_end(text, line)
    };
    let first = if above { line } else { line + 1 };
    let lines = Tendril::from(eol.repeat(count));
    let moved = if above { lines.chars().count() } else { 0 };
    let transaction = Transaction::change(doc.text(), [(at, at, Some(lines))].into_iter());
    doc.apply(&transaction, view.id);
    doc.change_marks = [Some(start), Some(end)];
    cx.state.undo_lines = Some(helix_view::marks::UndoLines::Added { first });
    // the column vertical Motions aim for stays what it was
    set_cursor(cx.helix.editor, cursor + moved);
}

// ----- the mouse ------------------------------------------------------------

/// Where the mouse wheel was turned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    Down,
    Up,
    Left,
    Right,
}

/// A mouse button that stands for a key: with CTRL or Shift held, or after
/// the key `g`, `[` or `]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chord {
    /// `<C-LeftMouse>` and `g<LeftMouse>`: `CTRL-]` at the click.
    Tag,
    /// `<C-RightMouse>` and `g<RightMouse>`: `CTRL-T`. The cursor does not
    /// go to the click.
    Pop,
    /// `<S-LeftMouse>`: Visual mode from the cursor to the click, or its
    /// cursor end to the click. That is what the Oracle's 'mousemodel'
    /// makes of it; `*` at the click is of another one.
    Extend,
    /// `<S-RightMouse>`: `#` at the click.
    WordBackward,
    /// `[<MiddleMouse>`: `[p` at the click, the cursor left after the text.
    PutBefore,
    /// `]<MiddleMouse>`: `]p` at the click, the cursor left after the text.
    PutAfter,
    /// `g<MiddleMouse>`: nothing, as in the Oracle. The button takes the
    /// `g` with it.
    Nothing,
}

impl Chord {
    /// What `button` going down is with the keys `ctrl` or `shift` held, or
    /// after `prefix`, the key that began a command. `None` if it is the
    /// button alone.
    pub fn of(button: MouseButton, ctrl: bool, shift: bool, prefix: Option<char>) -> Option<Chord> {
        let chord = match (button, prefix) {
            (MouseButton::Left, Some('g')) => Chord::Tag,
            (MouseButton::Right, Some('g')) => Chord::Pop,
            (MouseButton::Middle, Some('g')) => Chord::Nothing,
            (MouseButton::Middle, Some('[')) => Chord::PutBefore,
            (MouseButton::Middle, Some(']')) => Chord::PutAfter,
            (MouseButton::Left, _) if ctrl => Chord::Tag,
            (MouseButton::Right, _) if ctrl => Chord::Pop,
            (MouseButton::Left, _) if shift => Chord::Extend,
            (MouseButton::Right, _) if shift => Chord::WordBackward,
            _ => return None,
        };
        Some(chord)
    }

    /// Whether the chord is done where the mouse was clicked.
    pub fn at_click(self) -> bool {
        !matches!(self, Chord::Pop | Chord::Nothing)
    }
}

/// What was typed of a command when a mouse button went down.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Typed {
    /// The keys of the Operator that waits for its Motion. A chord gives
    /// it up; only for `<S-LeftMouse>` the click is where it reaches to.
    pub operator: Option<Vec<KeyEvent>>,
    pub count: Option<usize>,
    pub register: Option<char>,
    /// The key that begins commands of two keys, if it is all that was
    /// typed after the count and the register: `g`, `[` or `]`.
    pub prefix: Option<char>,
}

impl Engine {
    /// The count, the register and the key typed so far of a Normal-mode or
    /// Visual-mode command, for the mouse button that follows them. After
    /// an Operator, or in the middle of another command, there is nothing a
    /// button goes with.
    pub fn typed(&self) -> Typed {
        let pending = &self.state.pending;
        if pending.wants_arg.is_some() || pending.register_follows {
            return Typed::default();
        }
        let operator = pending.operator.as_ref().map(|(_, keys)| keys.clone());
        let prefix = match pending.keys.as_slice() {
            [] => None,
            [key] => match key.unmodified_char() {
                Some(prefix @ ('g' | '[' | ']')) => Some(prefix),
                _ => return Typed::default(),
            },
            _ => return Typed::default(),
        };
        let mut counted = Pending {
            count: pending.count,
            digits: pending.digits,
            ..Pending::default()
        };
        counted.end_count();
        Typed {
            operator,
            count: counted.count,
            register: pending.register,
            prefix,
        }
    }

    /// Types `keys` in vim key notation as a command, after the count and
    /// the register of `typed`. No mapping applies to them.
    fn type_keys(&mut self, cx: &mut commands::Context, typed: &Typed, keys: &str) {
        self.type_all(cx, typed, keys::parse(keys));
    }

    fn type_all(&mut self, cx: &mut commands::Context, typed: &Typed, keys: Vec<KeyEvent>) {
        let count = typed.count.map(|count| count.to_string());
        let register = typed.register.map(|register| format!("\"{register}"));
        let before = [register, count].into_iter().flatten();
        let all: Vec<_> = before
            .flat_map(|keys| keys::parse(&keys))
            .chain(keys)
            .collect();
        for key in all {
            self.handle(cx, Input::Key(key));
        }
    }

    /// A mouse button that is a [`Chord`] went down at `pos` in the current
    /// window, after `typed`. `put_register` is the register the middle
    /// button puts if none was typed.
    pub fn chord(
        &mut self,
        cx: &mut commands::Context,
        chord: Chord,
        pos: usize,
        typed: Typed,
        put_register: char,
    ) {
        self.cancel(cx.editor);
        if cx.editor.mode == Mode::Insert {
            if chord == Chord::Extend {
                // as after `CTRL-O`: Insert mode goes on when the selection
                // is done with
                self.type_keys(cx, &Typed::default(), "<C-o>v");
                self.chord_cursor(cx, pos);
            }
            return;
        }
        match chord {
            Chord::Tag => {
                self.chord_cursor(cx, pos);
                self.type_keys(cx, &typed, "<C-]>");
            }
            Chord::Pop => self.type_keys(cx, &typed, "<C-t>"),
            Chord::WordBackward => {
                self.chord_cursor(cx, pos);
                // the Oracle leaves the count out
                self.type_keys(cx, &Typed::default(), "#");
            }
            Chord::Extend => {
                if !cx.editor.mode.is_visual() {
                    self.state.visual_anchor = super::cursor(cx.editor);
                    self.cx(cx).set_mode(Mode::Visual);
                }
                self.chord_cursor(cx, pos);
                // the Operator that waited takes what is selected: from the
                // cursor to the click, with both characters. Its count is
                // of a Motion, and there is none.
                if let Some(operator) = typed.operator.clone() {
                    let typed = Typed {
                        count: None,
                        ..typed
                    };
                    self.type_all(cx, &typed, operator);
                }
            }
            Chord::PutBefore | Chord::PutAfter => {
                self.mouse_down(cx);
                self.mouse_cursor(cx.editor, pos);
                super::registers::put_at_click(
                    &mut Cx {
                        count: typed.count,
                        register: Some(typed.register.unwrap_or(put_register)),
                        ..self.cx(cx)
                    },
                    chord == Chord::PutBefore,
                );
                self.state.failed = false;
                self.end_change(cx.editor);
            }
            Chord::Nothing => {}
        }
    }

    /// Takes the cursor to `pos` for a chord: in Visual mode the cursor end
    /// of the selection, which goes on.
    fn chord_cursor(&mut self, cx: &mut commands::Context, pos: usize) {
        if !cx.editor.mode.is_visual() {
            return self.mouse_cursor(cx.editor, pos);
        }
        let pos = {
            let (_, doc) = helix_view::current_ref!(cx.editor);
            text::on_character(doc.text().slice(..), pos)
        };
        if cx.editor.mode == Mode::VisualBlock {
            self.state.want_column = None;
            super::visual_block::moved(&mut self.state, cx.editor, pos);
        } else {
            super::visual::extend(cx.editor, self.state.visual_anchor, pos);
        }
        self.state.want_column = None;
    }

    pub(super) fn cx<'a, 'b>(&'a mut self, helix: &'a mut commands::Context<'b>) -> Cx<'a, 'b> {
        Cx {
            helix,
            state: &mut self.state,
            count: None,
            register: None,
            numbered_delete: false,
            arg: None,
            inner_count: None,
        }
    }

    /// A mouse button went down: Visual mode ends, in the window it is in,
    /// and so do the sub-mode of `CTRL-X` and an Insert completion.
    pub fn mouse_down(&mut self, cx: &mut commands::Context) {
        super::completion::clicked(&mut self.cx(cx));
        if cx.editor.mode.is_visual() {
            super::visual::finish(&mut self.cx(cx));
        }
    }

    /// `<LeftMouse>`: puts the cursor of the current window on the character
    /// at `pos`, where the mouse was clicked. In Insert mode the cursor can
    /// be after the last character of a line.
    pub fn mouse_cursor(&mut self, editor: &mut Editor, pos: usize) {
        if editor.mode == Mode::Insert {
            let (view, doc) = helix_view::current!(editor);
            let text = doc.text().slice(..);
            let pos = pos.min(text::line_end(text, text::line_of(text, pos)));
            doc.set_selection(view.id, Selection::point(pos));
            // an abbreviation does not reach over the click
            self.state.insert_start = None;
        } else {
            set_cursor(editor, pos);
        }
        self.state.want_column = None;
    }

    /// `<LeftDrag>`: the mouse moved to `pos` with the left button down.
    /// From Normal mode this starts Visual mode where the button went down,
    /// which is where the cursor is; in Visual mode the cursor end of the
    /// selection follows the mouse. In Insert mode the cursor does.
    pub fn mouse_drag(&mut self, cx: &mut commands::Context, pos: usize) {
        if cx.editor.mode == Mode::Insert {
            return self.mouse_cursor(cx.editor, pos);
        }
        let pos = {
            let (_, doc) = helix_view::current_ref!(cx.editor);
            text::on_character(doc.text().slice(..), pos)
        };
        if !cx.editor.mode.is_visual() {
            let anchor = super::cursor(cx.editor);
            if pos == anchor {
                return;
            }
            self.state.visual_anchor = anchor;
            self.cx(cx).set_mode(Mode::Visual);
        }
        super::visual::extend(cx.editor, self.state.visual_anchor, pos);
        self.state.want_column = None;
    }

    /// The mouse wheel: scrolls the window `view`, the one under the mouse
    /// pointer, as the scroll keys do the current one. `lines` lines up or
    /// down as `CTRL-Y` and `CTRL-E` do, six columns sideways as `zh` and
    /// `zl` do; with `page`, which is the Shift key, a page as `CTRL-B` and
    /// `CTRL-F` do or the width of the window.
    pub fn wheel(
        &mut self,
        cx: &mut commands::Context,
        view: ViewId,
        wheel: Wheel,
        page: bool,
        lines: usize,
    ) {
        let width = {
            let view = cx.editor.tree.get(view);
            usize::from(view.inner_width(&cx.editor.documents[&view.doc]))
        };
        let (keys, count) = match (wheel, page) {
            (Wheel::Down, false) => ("<C-e>", Some(lines)),
            (Wheel::Up, false) => ("<C-y>", Some(lines)),
            (Wheel::Down, true) => ("<C-f>", None),
            (Wheel::Up, true) => ("<C-b>", None),
            (Wheel::Left, page) => ("zh", Some(if page { width } else { 6 })),
            (Wheel::Right, page) => ("zl", Some(if page { width } else { 6 })),
        };
        let Lookup::Found(Found::Command(command)) =
            self.bindings.normal_lookup(&keys::parse(keys), false)
        else {
            return;
        };

        // the scroll keys work in the current window, with the cursor on a
        // character
        let current = std::mem::replace(&mut cx.editor.tree.focus, view);
        let want_column = self.state.want_column;
        if view != current {
            self.state.want_column = None;
        }
        let before = super::cursor(cx.editor);
        let typed_ahead = std::mem::take(&mut self.state.typeahead);
        (command.run)(&mut Cx {
            count,
            ..self.cx(cx)
        });
        // a wheel that cannot scroll further is no command that failed
        self.state.failed = false;
        self.state.typeahead = typed_ahead;
        if view == current && cx.editor.mode.is_visual() {
            // the cursor end of the selection went along
            let head = super::cursor(cx.editor);
            super::visual::extend(cx.editor, self.state.visual_anchor, head);
        }
        if cx.editor.mode == Mode::Insert {
            // The Insert-mode cursor is before a character or after the
            // last one. It only moves if its line left the window, and
            // then it keeps its screen column, unless a page goes to the
            // first non-blank (`startofline`).
            let to_indent = page && cx.editor.options.startofline;
            let (view, doc) = helix_view::current!(cx.editor);
            let text = doc.text().slice(..);
            let after = doc.selection(view.id).primary().cursor(text);
            let line = text::line_of(text, after);
            let pos = if after == text::on_character(text, before) {
                before
            } else if line != text::line_of(text, before) && !to_indent {
                let column = text::column_of(text, before, doc.tab_width());
                text::cells(text, line, doc.tab_width())
                    .find(|(_, start, width)| column < start + width)
                    .map_or_else(|| text::line_end(text, line), |(at, ..)| at)
            } else {
                after
            };
            doc.set_selection(view.id, Selection::point(pos));
        }
        if view != current {
            self.state.want_column = want_column;
        }
        cx.editor.tree.focus = current;
    }

    /// `<MiddleMouse>` in Normal mode: puts the text of `register` before
    /// the character at `pos`, where the mouse was clicked, and leaves the
    /// cursor after it, as `gP` does.
    pub fn middle_click(&mut self, cx: &mut commands::Context, pos: usize, register: char) {
        self.mouse_cursor(cx.editor, pos);
        let Lookup::Found(Found::Command(command)) =
            self.bindings.normal_lookup(&keys::parse("gP"), false)
        else {
            return;
        };
        (command.run)(&mut Cx {
            register: Some(register),
            ..self.cx(cx)
        });
        self.state.failed = false;
        self.end_change(cx.editor);
    }
}
