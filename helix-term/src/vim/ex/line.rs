//! The Ex line: `:{range}{name}[!]{arguments}`, chained with `|`.
//!
//! A line is run one command after the other. Each has its addresses read,
//! then its name, by which the command is found ([`names`]); the addresses
//! are worked out only once it is known that the command takes lines. The
//! command finds the range it was given in the editor ([`lines`]).

use helix_view::{ex::Range, Editor};

use super::{
    names::{self, Addresses, Found},
    substitute,
};
use crate::{
    commands::typed,
    compositor,
    ui::PromptEvent,
    vim::{self, jumps, marks, search, text},
};

const INVALID_RANGE: &str = "E16: Invalid range";
const SWAP: &str = "Backwards range given, OK to swap (y/n)?";

/// One step of an address.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// A line number where an address begins, a number of lines to go down
    /// after anything else (`:2 3` is line 5).
    Number(usize),
    /// `.`
    Current,
    /// `$`
    Last,
    /// `'x`
    Mark(char),
    /// `/pattern/` and `?pattern?`; the last search pattern if it is empty,
    /// and for `\/` and `\?`.
    Pattern { pattern: String, forward: bool },
    /// `\&`: the last substitute pattern, forward.
    Substitute,
    /// `+n` and `-n`.
    Offset(isize),
}

/// What stands between two separators.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Address {
    /// An address of its own; with no step the current line.
    Steps(Vec<Step>),
    /// `%`: `1,$`.
    All,
    /// `*`: `'<,'>`.
    Visual,
}

/// An address and whether a `;` follows it, which makes it the current line
/// for the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    address: Address,
    sets_cursor: bool,
}

/// Reads the addresses `line` begins with. Returns them and the number of
/// bytes they take, blanks after them included.
fn read_range(line: &str) -> (Vec<Part>, usize) {
    let bytes = line.as_bytes();
    let blanks = |mut at: usize| {
        while matches!(bytes.get(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        at
    };
    let number = |at: usize| {
        let mut end = at;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        (line[at..end].parse::<usize>().unwrap_or(usize::MAX), end)
    };
    // the pattern that begins at `at`, up to its delimiter
    let pattern = |at: usize, delimiter: u8| {
        let mut end = at;
        while end < bytes.len() && bytes[end] != delimiter {
            if bytes[end] == b'\\' && end + 1 < bytes.len() {
                end += 1;
            }
            end += 1;
        }
        let end = end.min(bytes.len());
        (line[at..end].to_string(), (end + 1).min(bytes.len()))
    };
    let mut parts = Vec::new();
    let mut at = blanks(0);
    let mut end = at;
    loop {
        let mut steps = Vec::new();
        let mut whole = None;
        match bytes.get(at) {
            Some(b'%') => (whole, at) = (Some(Address::All), at + 1),
            Some(b'*') => (whole, at) = (Some(Address::Visual), at + 1),
            _ => {}
        }
        while whole.is_none() {
            at = blanks(at);
            match bytes.get(at) {
                Some(b'0'..=b'9') => {
                    let (n, next) = number(at);
                    steps.push(Step::Number(n));
                    at = next;
                }
                Some(b'.') if steps.is_empty() => {
                    steps.push(Step::Current);
                    at += 1;
                }
                Some(b'$') if steps.is_empty() => {
                    steps.push(Step::Last);
                    at += 1;
                }
                Some(b'\'') if steps.is_empty() => {
                    let Some(name) = line[at + 1..].chars().next() else {
                        break;
                    };
                    steps.push(Step::Mark(name));
                    at += 1 + name.len_utf8();
                }
                Some(&delimiter @ (b'/' | b'?')) => {
                    let (pattern, next) = pattern(at + 1, delimiter);
                    steps.push(Step::Pattern {
                        pattern,
                        forward: delimiter == b'/',
                    });
                    at = next;
                }
                Some(b'\\') if steps.is_empty() => {
                    steps.push(match bytes.get(at + 1) {
                        Some(b'/') => Step::Pattern {
                            pattern: String::new(),
                            forward: true,
                        },
                        Some(b'?') => Step::Pattern {
                            pattern: String::new(),
                            forward: false,
                        },
                        Some(b'&') => Step::Substitute,
                        _ => break,
                    });
                    at += 2;
                }
                Some(&sign @ (b'+' | b'-')) => {
                    let (n, next) = match bytes.get(at + 1) {
                        Some(b'0'..=b'9') => number(at + 1),
                        _ => (1, at + 1),
                    };
                    let n = isize::try_from(n).unwrap_or(isize::MAX);
                    steps.push(Step::Offset(if sign == b'+' { n } else { -n }));
                    at = next;
                }
                _ => break,
            }
        }
        at = blanks(at);
        let separator = match bytes.get(at) {
            Some(b',') => Some(false),
            Some(b';') => Some(true),
            _ => None,
        };
        let address = whole.unwrap_or(Address::Steps(steps));
        let empty = address == Address::Steps(Vec::new());
        match separator {
            Some(sets_cursor) => {
                parts.push(Part {
                    address,
                    sets_cursor,
                });
                at = blanks(at + 1);
                end = at;
            }
            None => {
                // no address after the last separator is the current line
                if !empty || !parts.is_empty() {
                    parts.push(Part {
                        address,
                        sets_cursor: false,
                    });
                    end = at;
                }
                break;
            }
        }
    }
    (parts, end)
}

/// The line of the cursor, from 1.
fn cursor_line(editor: &Editor) -> usize {
    marks::cursor_pos(editor).0 + 1
}

/// The number of the last line of the current buffer.
fn last_line(editor: &Editor) -> usize {
    let (_, doc) = helix_view::current_ref!(editor);
    text::last_line(doc.text().slice(..)) + 1
}

/// Puts the cursor in line `line`, from 1, in the column vertical Motions
/// aim for. Line 0 is the first line.
pub(super) fn go_to_line(editor: &mut Editor, line: usize) {
    let pos = {
        let (_, doc) = helix_view::current_ref!(editor);
        let text = doc.text().slice(..);
        let tab_width = doc.tab_width();
        let column = editor
            .ex
            .want_column
            .unwrap_or_else(|| text::column_of(text, vim::cursor(editor), tab_width));
        let line = line.saturating_sub(1).min(text::last_line(text));
        if editor.options.startofline {
            // the first character that is no blank, and vertical Motions
            // aim for its column from then on
            let pos = text::first_nonblank(text, line);
            Err((pos, text::column_of(text, pos, tab_width)))
        } else {
            Ok(text::at_column(text, line, column, tab_width))
        }
    };
    match pos {
        Ok(pos) => {
            vim::set_cursor(editor, pos);
            keep_column(editor);
        }
        Err((pos, column)) => {
            vim::set_cursor(editor, pos);
            editor.ex.kept_column = Some(column);
        }
    }
}

/// Reads the address `arguments` begin with, as `:move` and `:copy` take
/// one: its line from 1, 0 for before the first line, and `None` if there
/// is no address.
pub fn address(editor: &mut Editor, arguments: &str) -> Result<Option<usize>, String> {
    let (parts, _) = read_range(arguments);
    match evaluate(editor, &parts)? {
        Some(lines) => usize::try_from(lines.end)
            .map(Some)
            .map_err(|_| INVALID_RANGE.into()),
        None => Ok(None),
    }
}

/// The Ex command that runs moved the cursor: the column vertical Motions
/// aim for stays what it was when the command line was opened.
pub fn keep_column(editor: &mut Editor) {
    editor.ex.kept_column = editor.ex.want_column;
}

fn mark_line(editor: &Editor, name: char) -> Result<usize, String> {
    match marks::is_name(name)
        .then(|| marks::place(editor, name))
        .flatten()
    {
        Some(marks::Place::Here((line, _))) => Ok(line + 1),
        _ => Err("E20: Mark not set".into()),
    }
}

/// The line the steps of an address lead to. It is below 0 if the offsets
/// went above the buffer.
///
/// `second` says that the address comes after another one: counted from
/// the line of the cursor, it is counted from the last line of the closed
/// fold that line is in.
fn resolve(editor: &mut Editor, steps: &[Step], second: bool) -> Result<isize, String> {
    let mut line: Option<isize> = None;
    let signed = |n: usize| isize::try_from(n).unwrap_or(isize::MAX);
    for step in steps {
        let from = match line {
            Some(line) => line,
            None => {
                let cursor = cursor_line(editor);
                let closed = vim::fold::closed_at(editor, cursor - 1).filter(|_| second);
                signed(closed.map_or(cursor, |(_, last)| last + 1))
            }
        };
        line = Some(match step {
            Step::Number(n) if line.is_none() => signed(*n),
            Step::Number(n) => from.saturating_add(signed(*n)),
            Step::Current => from,
            Step::Last => signed(last_line(editor)),
            Step::Mark(name) => signed(mark_line(editor, *name)?),
            Step::Offset(n) => from.saturating_add(*n),
            Step::Pattern { pattern, forward } => {
                let from = from.clamp(1, signed(last_line(editor))) as usize - 1;
                let pattern = (!pattern.is_empty()).then_some(pattern.as_str());
                signed(search::address(editor, pattern, from, *forward)? + 1)
            }
            Step::Substitute => {
                let Some(last) = editor.ex.substitute.pattern.clone() else {
                    return Err("E33: No previous substitute regular expression".into());
                };
                // it is the pattern used last from now on
                editor.search.get_mut().last = Some(last.clone());
                let from = from.clamp(1, signed(last_line(editor))) as usize - 1;
                signed(search::address_of(editor, &last, from, true)? + 1)
            }
        });
    }
    Ok(line.unwrap_or_else(|| signed(cursor_line(editor))))
}

/// The addresses of a command, worked out.
#[derive(Clone, Copy)]
struct Lines {
    start: isize,
    end: isize,
    /// The second line as it was typed: `end` is the last line of the
    /// closed fold it is in where it is counted from the cursor. A range
    /// is backwards by this one.
    typed_end: isize,
    addresses: usize,
}

impl Lines {
    /// The range a command gets, which is `E16` if it leaves the buffer at
    /// the top.
    fn range(self) -> Result<Range, String> {
        match (usize::try_from(self.start), usize::try_from(self.end)) {
            (Ok(start), Ok(end)) => Ok(Range {
                start,
                end,
                addresses: self.addresses,
            }),
            _ => Err(INVALID_RANGE.into()),
        }
    }
}

/// Works out the addresses: the range is the last two of them, or the one
/// there is. `None` if there is none. An address before a `;` moves the
/// cursor, and it stays there whatever comes after.
fn evaluate(editor: &mut Editor, parts: &[Part]) -> Result<Option<Lines>, String> {
    let mut lines: Vec<isize> = Vec::new();
    let mut typed_end = None;
    let signed = |n: usize| isize::try_from(n).unwrap_or(isize::MAX);
    for part in parts {
        typed_end = None;
        match &part.address {
            Address::All => lines.extend([1, signed(last_line(editor))]),
            Address::Visual => {
                let (start, end) = (mark_line(editor, '<')?, mark_line(editor, '>')?);
                lines.extend([signed(start), signed(end)]);
            }
            Address::Steps(steps) => {
                let second = !lines.is_empty();
                // `.` is the line of the cursor itself where the range is
                // looked at for being backwards
                if second && matches!(steps.first(), Some(Step::Current)) {
                    let searches = steps
                        .iter()
                        .any(|step| matches!(step, Step::Pattern { .. } | Step::Substitute));
                    if !searches {
                        typed_end = Some(resolve(editor, steps, false)?);
                    }
                }
                lines.push(resolve(editor, steps, second)?)
            }
        }
        if part.sets_cursor {
            match usize::try_from(lines[lines.len() - 1]) {
                Ok(line) if line <= last_line(editor) => go_to_line(editor, line),
                _ => return Err(INVALID_RANGE.into()),
            }
        }
    }
    Ok(match lines[..] {
        [] => None,
        [line] => Some(Lines {
            start: line,
            end: line,
            typed_end: line,
            addresses: 1,
        }),
        [.., start, end] => Some(Lines {
            start,
            end,
            typed_end: typed_end.unwrap_or(end),
            addresses: 2,
        }),
    })
}

/// One command of an Ex line.
struct Parsed<'a> {
    /// The command as it was typed, without what is before its addresses
    /// and without the `|` after it.
    text: &'a str,
    parts: Vec<Part>,
    /// The addresses as they were typed.
    range: &'a str,
    /// The name as it was typed; empty if there is none.
    name: &'a str,
    bang: bool,
    found: Found,
    arguments: String,
    /// What follows the `|` after the command, if there is one.
    next: Option<&'a str>,
}

/// The name `line` begins with.
fn read_name(line: &str) -> &str {
    let Some(first) = line.chars().next() else {
        return "";
    };
    if first.is_ascii_alphabetic() {
        let letters = line
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(line.len());
        // a command inherited from Helix has hyphens in its name
        let word = line
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(line.len());
        let word = &line[..word];
        if word.contains('-')
            && (typed::TYPABLE_COMMAND_MAP.contains_key(word)
                || typed::TYPABLE_COMMAND_MAP.contains_key(format!("{word}!").as_str()))
        {
            return word;
        }
        // `:sgi` is `:s gi`
        if substitute::is_short(&line[..letters]) {
            return &line[..1];
        }
        // `:ka` is `:k a`
        if first == 'k' && !names::exists(&line[..letters]) {
            return &line[..1];
        }
        &line[..letters]
    } else if line.starts_with("&&") {
        &line[..2]
    } else if "&~<>!=#@*".contains(first) {
        &line[..1]
    } else {
        ""
    }
}

/// Reads the command `line` begins with.
fn parse(line: &str) -> Parsed<'_> {
    let line = line.trim_start_matches([' ', '\t', ':']);
    let (parts, range_len) = read_range(line);
    let range = line[..range_len].trim_end();
    // a colon between the range and the name is ignored
    let rest = line[range_len..].trim_start_matches([' ', '\t', ':']);
    let name = read_name(rest);
    let mut tail = &rest[name.len()..];
    let mut bang = false;
    // after `:s` a `!` is the delimiter of its pattern
    let delimited = names::vim(name).is_some_and(|name| name.full == "substitute");
    if name.starts_with(|c: char| c.is_ascii_alphabetic()) && tail.starts_with('!') && !delimited {
        bang = true;
        tail = &tail[1..];
    }
    let found = names::find(name, false);
    let consumed = |tail: &str| line.len() - tail.len();
    // `:r !cmd` and `:w !cmd` hand the rest of the line to the shell
    let takes_shell = matches!(
        found.command().map(|command| command.name),
        Some("read" | "write")
    );
    // `:r!cmd` is `:r !cmd`
    if bang
        && found
            .command()
            .is_some_and(|command| command.name == "read")
    {
        bang = false;
        tail = &rest[name.len()..];
    }
    // a substitute command reads its pattern and its string itself: a `|`
    // in them is theirs, and one after its flags ends it
    if let Some(which) = found
        .command()
        .and_then(|command| substitute::which(command.name))
    {
        let (arguments, next) = match substitute::bar(tail, which) {
            Some(at) => (&tail[..at], Some(&tail[at + 1..])),
            None => (tail, None),
        };
        return Parsed {
            text: &line[..consumed(&tail[arguments.len()..])],
            parts,
            range,
            name,
            bang,
            found,
            arguments: arguments.into(),
            next,
        };
    }
    let shell = takes_shell && tail.trim_start().starts_with('!');
    let comment = name.is_empty() && tail.starts_with('"');
    if found.takes_bar() || shell || comment {
        return Parsed {
            text: line,
            parts,
            range,
            name,
            bang,
            found,
            arguments: if comment { String::new() } else { tail.into() },
            next: None,
        };
    }
    let mut arguments = String::new();
    let mut chars = tail.char_indices().peekable();
    let mut next = None;
    let mut end = tail.len();
    while let Some((at, c)) = chars.next() {
        match c {
            // a `|` after a backslash or CTRL-V is one of the argument
            '\\' | '\x16' if matches!(chars.peek(), Some((_, '|'))) => {
                chars.next();
                arguments.push('|');
            }
            '|' => {
                next = Some(&tail[at + 1..]);
                end = at;
                break;
            }
            c => arguments.push(c),
        }
    }
    Parsed {
        text: &line[..consumed(&tail[end..])],
        parts,
        range,
        name,
        bang,
        found,
        arguments,
        next,
    }
}

/// Whether the rest of the line is run.
enum Flow {
    Continue,
    Stop,
}

/// Runs one command. `swap` is whether a backwards range is to be swapped
/// without asking.
fn run_one(
    cx: &mut compositor::Context,
    command: &Parsed,
    asks: bool,
    swap: bool,
    rest: &str,
) -> anyhow::Result<Flow> {
    let fail = |cx: &mut compositor::Context, message: String| {
        cx.editor.set_error(message);
        Ok(Flow::Stop)
    };
    if command.name.is_empty() {
        // only a range: the cursor goes to its last line. Before a `|` this
        // is `:print`, which is a jump.
        if !command.arguments.trim().is_empty() {
            let text = command.text;
            return fail(cx, format!("E492: Not an editor command: {text}"));
        }
        let range = match evaluate(cx.editor, &command.parts)
            .and_then(|lines| lines.map(Lines::range).transpose())
        {
            Ok(range) => range,
            Err(message) => return fail(cx, message),
        };
        let prints = command.next.is_some();
        if prints {
            jumps::set_pcmark(cx.editor);
            go_to_line(
                cx.editor,
                range.map_or_else(|| cursor_line(cx.editor), |r| r.end),
            );
        } else if let Some(range) = range {
            go_to_line(cx.editor, range.end);
            // a bare address moves the cursor without recording a jump
            cx.editor.last_selection = None;
        }
        if prints {
            let line = {
                let (_, doc) = helix_view::current_ref!(cx.editor);
                marks::line_text(doc, marks::cursor_pos(cx.editor).0)
            };
            cx.editor.set_status(line);
        }
        return Ok(Flow::Continue);
    }
    let not_a_command = || format!("E492: Not an editor command: {}", command.text);
    // a command that reads its count itself reads its `!` too
    let found = if command.bang && command.found.addresses() != Addresses::Own {
        match (names::find(command.name, true), &command.found) {
            (found @ Found::Command { .. }, _) => found,
            (_, Found::Command { .. }) => return fail(cx, "E477: No ! allowed".into()),
            (_, found) => *found,
        }
    } else {
        command.found
    };
    let Some(typable) = found.command() else {
        return fail(cx, not_a_command());
    };
    // in the cmdline window some commands close it, and those that would
    // leave it are refused
    if let Some(window) = &mut cx.editor.cmdwin {
        use vim::cmdline::ExInWindow;
        match vim::cmdline::ex_in_window(typable.name) {
            ExInWindow::Same => {}
            ExInWindow::Closes => {
                vim::cmdline::close(cx.editor);
                return Ok(Flow::Continue);
            }
            ExInWindow::Edit => {
                window.return_to_prompt = true;
                return Ok(Flow::Stop);
            }
            ExInWindow::Quits => vim::cmdline::close(cx.editor),
            ExInWindow::Refused => return fail(cx, helix_view::cmdline::E11.into()),
        }
    }
    let event = PromptEvent::Validate;
    match found.addresses() {
        // the command reads its count itself, from the line as it was typed
        Addresses::Own => {
            let line = command.text;
            let result = if typable.name == "pop" && !command.range.is_empty() {
                typed::execute_command(cx, typable, command.range, event)
            } else if let Some(result) = vim::tabs::run(cx, line, event) {
                result
            } else if let Some(result) = vim::windows::ex::run(cx, line, event) {
                result
            } else if let Some(result) = vim::quickfix::run_line(cx, line, event) {
                result
            } else if let Some(result) = vim::buffers::run_line(cx, line, event) {
                // the question of `confirm` waits for its answer: the rest
                // of the line does not run
                if cx.editor.ex.confirm.is_some() {
                    return Ok(Flow::Stop);
                }
                result
            } else if !command.range.is_empty() {
                return fail(cx, "E481: No range allowed".into());
            } else if command.bang {
                match names::find(command.name, true).command() {
                    Some(typable) => typed::execute_command(cx, typable, &command.arguments, event),
                    None => return fail(cx, "E477: No ! allowed".into()),
                }
            } else {
                typed::execute_command(cx, typable, &command.arguments, event)
            };
            result?;
        }
        // typed from Visual mode, a command of the Leader menu that has a
        // key there works on the area, as its key does
        Addresses::None
            if command.range == "'<,'>"
                && command.arguments.is_empty()
                && !command.bang
                && vim::leader::in_visual_mode(typable.name) =>
        {
            vim::leader::request_from_visual(cx.editor, typable.name);
        }
        Addresses::None if !command.parts.is_empty() => {
            return fail(cx, "E481: No range allowed".into());
        }
        Addresses::None => typed::execute_command(cx, typable, &command.arguments, event)?,
        Addresses::Lines => {
            let mut lines = match evaluate(cx.editor, &command.parts) {
                Ok(lines) => lines,
                Err(message) => return fail(cx, message),
            };
            // a backwards range asks before it is found to be invalid
            if let Some(lines) = lines.as_mut().filter(|lines| lines.start > lines.typed_end) {
                if swap {
                    (lines.start, lines.end) = (lines.typed_end, lines.start);
                } else if asks && cx.editor.ex.global.is_none() {
                    cx.editor.ex.question = Some(rest.to_string());
                    if cx.editor.ex.entered {
                        let line = cx.editor.registers.newest(':');
                        cx.editor.registers.forget_newest(':');
                        cx.editor.ex.asked_line = line;
                    }
                    cx.editor.set_status(SWAP);
                    return Ok(Flow::Stop);
                } else {
                    return fail(cx, "E493: Backwards range given".into());
                }
            }
            let range = match lines.map(Lines::range).transpose() {
                Ok(Some(range)) if range.end > last_line(cx.editor) => {
                    return fail(cx, INVALID_RANGE.into());
                }
                Ok(range) => range,
                Err(message) => return fail(cx, message),
            };
            cx.editor.ex.range = range;
            let result = typed::execute_command(cx, typable, &command.arguments, event);
            cx.editor.ex.range = None;
            result?;
        }
    }
    Ok(if cx.editor.is_err() {
        Flow::Stop
    } else {
        Flow::Continue
    })
}

pub(crate) fn run(
    cx: &mut compositor::Context,
    line: &str,
    asks: bool,
    swap: bool,
) -> anyhow::Result<()> {
    // what the commands of one line change is one undo step
    let step = (parse(line).next.is_some() && !writes(line))
        .then(|| LineStep::begin(cx.editor))
        .flatten();
    let result = run_commands(cx, line, asks, swap);
    if let Some(step) = step {
        if cx.editor.ex.normal.is_empty() {
            step.end(cx.editor);
        } else {
            cx.editor.ex.normal_step = Some((step.doc, step.origin));
        }
    }
    result
}

/// Finish the line after the queued `:normal` keys have returned.
pub(crate) fn finish_normal_step(editor: &mut Editor) {
    if let Some((doc, origin)) = editor.ex.normal_step.take() {
        LineStep { doc, origin }.end(editor);
    }
}

/// Whether a command of `line` writes a buffer: a write is of the text as
/// the history has it, so the history is not held for such a line.
fn writes(line: &str) -> bool {
    let mut rest = line;
    loop {
        let command = parse(rest);
        let name = command.name.trim_end_matches('!');
        if name.starts_with('w')
            || name.starts_with("up")
            || name.starts_with('x')
            || name.starts_with("exi")
            || name.starts_with("sav")
        {
            return true;
        }
        match command.next {
            Some(next) => rest = next,
            None => return false,
        }
    }
}

/// The undo step of an Ex line of several commands: the history of the
/// buffer is held while they run, and an undo and a redo go through what
/// each of them saved, as those of a `:global` do.
struct LineStep {
    doc: helix_view::DocumentId,
    origin: (usize, usize),
}

impl LineStep {
    /// `None` where a command holds the history already, which makes the
    /// step.
    fn begin(editor: &mut Editor) -> Option<Self> {
        editor.tree.try_get(editor.tree.focus)?;
        let cursor = vim::cursor(editor);
        let (_, doc) = helix_view::current!(editor);
        if doc.history_held || doc.has_pending_changes() {
            return None;
        }
        doc.history_held = true;
        doc.save_lines();
        let text = doc.text().slice(..);
        let line = text::line_of(text, cursor);
        Some(Self {
            doc: doc.id(),
            origin: (line, cursor - text::line_start(text, line)),
        })
    }

    fn end(self, editor: &mut Editor) {
        let Some(doc) = editor.documents.get_mut(&self.doc) else {
            return;
        };
        doc.history_held = false;
        let saved = doc.take_saved_lines();
        let here = editor.tree.try_get(editor.tree.focus).is_some()
            && helix_view::doc!(editor).id() == self.doc;
        if !here {
            // the line went on in another buffer: what it changed in this
            // one is a step all the same
            let view = editor
                .tree
                .views()
                .find_map(|(view, _)| (view.doc == self.doc).then_some(view.id));
            if let (Some(view), Some(doc)) = (view, editor.documents.get_mut(&self.doc)) {
                doc.append_changes_to_history(editor.tree.get_mut(view));
            }
            return;
        }
        let mut state = vim::State {
            change_origin: Some(self.origin),
            ..Default::default()
        };
        let revision = helix_view::doc_mut!(editor).get_current_revision();
        vim::commit_step(&mut state, editor);
        let doc = helix_view::doc_mut!(editor);
        let made = doc.get_current_revision();
        if let Some(saved) = saved.filter(|_| made != revision) {
            doc.saved_steps.insert(made, saved);
        }
    }
}

fn run_commands(
    cx: &mut compositor::Context,
    line: &str,
    asks: bool,
    mut swap: bool,
) -> anyhow::Result<()> {
    let mut rest = line;
    loop {
        let command = parse(rest);
        // what the command before said stays if nothing follows it
        if !(command.name.is_empty() && command.parts.is_empty()) {
            cx.editor.clear_status();
        }
        cx.editor.ex.forget_line = false;
        // the folds of `foldmethod=indent` follow the text and the options
        cx.editor.sync_folds();
        let flow = run_one(cx, &command, asks, swap, rest);
        cx.editor.sync_folds();
        // with `confirm` a command that changes are in the way of asks
        // what to do with them; the rest of the line runs after the answer
        if cx.editor.options.confirm && !command.bang {
            if let Err(error) = &flow {
                cx.editor.set_error(error.to_string());
            }
            vim::buffers::ask_for(cx.editor, command.text, command.bang);
        }
        if let Some(question) = cx.editor.ex.confirm.as_mut() {
            question.rest = command.next.map(str::to_string);
            return Ok(());
        }
        // what the next command changes it saves for an undo on its own
        if cx.editor.tree.try_get(cx.editor.tree.focus).is_some() {
            helix_view::doc_mut!(cx.editor).next_saved_lines();
        }
        if let Flow::Stop = flow? {
            if std::mem::take(&mut cx.editor.ex.forget_line)
                && command.next.is_some()
                && cx.editor.ex.entered
            {
                cx.editor.registers.forget_newest(':');
            }
            return Ok(());
        }
        swap = false;
        // a substitute command that asks has the rest of the line run when
        // its last question is answered
        if let Some(confirming) = cx.editor.ex.confirming.as_mut() {
            if confirming.rest.is_none() {
                confirming.rest = command.next.map(str::to_string);
                return Ok(());
            }
        }
        // the last window is gone
        if cx.editor.tree.try_get(cx.editor.tree.focus).is_none() {
            return Ok(());
        }
        match command.next {
            Some(next) => rest = next,
            None => return Ok(()),
        }
    }
}

/// Runs an Ex line that was entered. `interactive` is whether it was typed
/// on the command line: there a backwards range asks whether to swap it,
/// elsewhere it is an error.
pub fn execute(cx: &mut compositor::Context, line: &str, interactive: bool) -> anyhow::Result<()> {
    execute_line(cx, line, interactive, interactive)
}

/// Runs the Ex line the register `:` holds: it was not typed, and a
/// backwards range asks all the same.
pub fn execute_again(cx: &mut compositor::Context, line: &str) -> anyhow::Result<()> {
    execute_line(cx, line, false, true)
}

fn execute_line(
    cx: &mut compositor::Context,
    line: &str,
    interactive: bool,
    asks: bool,
) -> anyhow::Result<()> {
    cx.editor.ex.question = None;
    cx.editor.ex.asked_line = None;
    if !interactive {
        // `@:` inside `:normal` still has the desired column of the keys
        // that invoked it, which can be inside a tab under the cursor.
        if cx.editor.ex.normal_depth == 0 {
            cx.editor.ex.want_column = None;
        }
        cx.editor.ex.entered = false;
    }
    // of the patterns one Ex line searches for, the last one goes into
    // the search history
    let began = cx.editor.cmdline_history.search.begin_group();
    let result = run(cx, line, asks, false);
    if began {
        cx.editor.cmdline_history.search.end_group();
    }
    cx.editor.ex.entered = false;
    check_pcmark(cx.editor);
    result
}

/// What a command line that is being typed, or was given up, shows of its
/// command: the commands inherited from Helix preview what they will do.
pub fn preview(cx: &mut compositor::Context, line: &str, event: PromptEvent) -> anyhow::Result<()> {
    let command = parse(line);
    match command.found.command() {
        Some(typable) if command.parts.is_empty() && command.next.is_none() && !command.bang => {
            typed::execute_command(cx, typable, &command.arguments, event)
        }
        _ => Ok(()),
    }
}

/// The command `line` begins with, for the documentation and the
/// completion of the command line. `None` if its name is none.
pub fn command_of(line: &str) -> Option<&'static typed::TypableCommand> {
    let command = parse(line);
    if command.bang {
        names::find(command.name, true).command()
    } else {
        command.found.command()
    }
}

/// Where the last command of an Ex line has its name and its arguments.
pub struct Located<'a> {
    /// Where the name begins: after the addresses.
    pub name_at: usize,
    /// The name as it was typed; empty if there is none.
    pub name: &'a str,
    /// Where the arguments begin: after the name and its `!`.
    pub arguments_at: usize,
}

/// Finds the command the end of `line` is in, for the completion of the
/// command line: the one after the last `|` that ends a command.
pub fn locate(line: &str) -> Located<'_> {
    let mut from = 0;
    loop {
        let command = parse(&line[from..]);
        if let Some(next) = command.next {
            from = line.len() - next.len();
            continue;
        }
        let rest = line[from..].trim_start_matches([' ', '\t', ':']);
        let (_, range_len) = read_range(rest);
        let rest = rest[range_len..].trim_start_matches([' ', '\t', ':']);
        let name_at = line.len() - rest.len();
        let name = &line[name_at..name_at + command.name.len()];
        return Located {
            name_at,
            name,
            arguments_at: name_at + name.len() + usize::from(command.bang),
        };
    }
}

/// A key typed while a backwards range waits for its answer: `y` swaps the
/// range and runs the line, `n` and `<Esc>` give it up. Returns whether a
/// question took the key.
pub fn answer(cx: &mut compositor::Context, key: helix_view::input::KeyEvent) -> bool {
    use helix_view::keyboard::{KeyCode, KeyModifiers};
    if cx.editor.ex.question.is_none() {
        return false;
    }
    let ctrl = key.modifiers == KeyModifiers::CONTROL;
    let answered = match key.code {
        KeyCode::Char('y' | 'n') if key.modifiers.is_empty() => true,
        KeyCode::Esc => true,
        KeyCode::Char('c' | '[') if ctrl => true,
        _ => false,
    };
    if answered {
        if let Some(line) = cx.editor.ex.asked_line.take() {
            let _ = cx.editor.registers.push(':', line);
        }
    }
    match key.code {
        KeyCode::Char('y') if key.modifiers.is_empty() => {
            let line = cx.editor.ex.question.take().unwrap_or_default();
            cx.editor.clear_status();
            if let Err(error) = run(cx, &line, true, true) {
                cx.editor.set_error(error.to_string());
            }
            check_pcmark(cx.editor);
        }
        KeyCode::Char('n') if key.modifiers.is_empty() => give_up(cx.editor),
        KeyCode::Esc => give_up(cx.editor),
        KeyCode::Char('c' | '[') if ctrl => give_up(cx.editor),
        // any other key is no answer
        _ => {}
    }
    true
}

/// A command that set the mark `'` and left the cursor where it was has
/// not jumped.
fn check_pcmark(editor: &mut Editor) {
    // a `:cdo` that waits for the keys of its command is not over
    if editor.tree.try_get(editor.tree.focus).is_some()
        && !editor.ex.each_line
        && editor.ex.list_do.is_none()
    {
        jumps::check_pcmark(editor);
    }
}

fn give_up(editor: &mut Editor) {
    editor.ex.question = None;
    editor.clear_status();
}

/// The lines the Ex command that runs works on, from 0: the range it was
/// given, or the current line. Address 0 is the first line.
///
/// A closed fold the lines start or end in is taken whole, but not by a
/// command that `:folddoopen` or `:folddoclosed` runs at a line.
pub fn lines(editor: &Editor) -> (usize, usize) {
    let (first, last) = lines_given(editor);
    if editor.ex.each_line {
        return (first, last);
    }
    let closed = |line: usize| vim::fold::closed_at(editor, line);
    (
        closed(first).map_or(first, |(start, _)| start),
        closed(last).map_or(last, |(_, end)| end),
    )
}

/// The lines the Ex command that runs was given, from 0, whatever folds
/// are closed there.
pub fn lines_given(editor: &Editor) -> (usize, usize) {
    match editor.ex.range {
        Some(range) => (range.start.saturating_sub(1), range.end.saturating_sub(1)),
        None => {
            let line = marks::cursor_pos(editor).0;
            (line, line)
        }
    }
}

/// The lines a command works on that was given a count after its name
/// (`:{range}> {count}`): `count` lines, the first of them the last line of
/// the range. They end with the buffer.
pub fn lines_counted(editor: &Editor, count: Option<usize>) -> (usize, usize) {
    let (start, end) = lines(editor);
    match count {
        Some(count) => {
            let last = last_line(editor) - 1;
            (end, end.saturating_add(count - 1).min(last))
        }
        None => (start, end),
    }
}

/// Reads the count after the name of a command, which is all there is in
/// `arguments`.
pub fn count(arguments: &str) -> Result<Option<usize>, String> {
    let arguments = arguments.trim();
    if arguments.is_empty() {
        return Ok(None);
    }
    if !arguments.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("E488: Trailing characters: {arguments}"));
    }
    match arguments.parse() {
        Ok(0) => Err("E939: Positive count required".into()),
        Ok(count) => Ok(Some(count)),
        Err(_) => Ok(Some(usize::MAX)),
    }
}
