//! `:[range]s[ubstitute]/{pattern}/{string}/[flags] [count]` and the
//! commands that repeat it: `:s`, `:&`, `:&&`, `:~`, and the keys `&` and
//! `g&` (ticket 51, of family `substitute`).
//!
//! A substitute command is read ([`read`]), the matches of its pattern are
//! found in the lines of its range as vim looks for them ([`find`]), and
//! all of them are exchanged for their text in one Change. What the cursor
//! and the marks are left as is what the Oracle was seen to leave.
//!
//! With the flag `c` the command asks about each match first ([`confirm`]):
//! it waits, with the cursor on the match, and the keys that are typed next
//! are its answers ([`answer`]). A substitution is made when it is agreed
//! to, and all of them are one undo step.

use helix_core::{
    command_line::Args,
    search::{LastPattern, Pattern, Submatches},
    vim_pattern::{PatternError, PatternOptions, Replacement},
    LineEnding, RopeSlice, Tendril, Transaction,
};
use helix_view::{
    ex::{Asked, Confirming, GlobalWaits, Substitute, SubstituteFlags},
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    marks::{After, ChangedAfter, CursorAfter, ExBlock, UndoLines},
    options::{Opt, Value},
    Editor,
};

use super::{global, line, lines};
use crate::{
    commands::typed,
    compositor,
    ui::PromptEvent,
    vim::{self, jumps, marks, modifiable, text, Bindings, Command, Cx},
};

const NO_SUBSTITUTE: &str = "E33: No previous substitute regular expression";
const NO_PATTERN: &str = "E35: No previous regular expression";
const LETTERS: &str = "E146: Regular expressions can't be delimited by letters";
const BACKSLASH: &str = "E10: \\ should be followed by /, ? or &";
const EXPRESSION: &str =
    "E15: Invalid expression: \\= in a substitute string is Vimscript, which vilix does not have";

/// The flags a substitute command takes after its string or its name.
const FLAGS: &str = "cegiInp#lr";

/// The names `:s` has with one or two of its flags after it, as
/// `:help :substitute-repeat` lists them: `:sgi` is `:s gi`.
const SHORT: &[&str] = &[
    "sc", "sce", "scg", "sci", "scI", "scn", "scp", "scl", "sgc", "sge", "sg", "sgi", "sgI", "sgn",
    "sgp", "sgl", "sgr", "sic", "sie", "si", "siI", "sin", "sip", "sir", "sIc", "sIe", "sIg",
    "sIi", "sI", "sIn", "sIp", "sIl", "sIr", "src", "srg", "sri", "srI", "srn", "srp", "srl", "sr",
];

/// Whether `name` is `:s` with flags after it.
pub(super) fn is_short(name: &str) -> bool {
    SHORT.contains(&name)
}

/// Registers the bindings of this module.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[("g&", "Repeat substitution throughout buffer")]);
    bindings.normal("&", Command::new(repeat_key));
    bindings.normal("g&", Command::new(repeat_everywhere));
}

/// Runs an Ex line once the key that asked for it is done.
fn ex_line(cx: &mut Cx, line: String) {
    cx.helix.callback.push(Box::new(move |_, cx| {
        typed::execute_ex_line(cx, &line);
    }));
}

/// `&`: `:&&`, as the Oracle's default mapping; with a count on that many
/// lines from the cursor down.
fn repeat_key(cx: &mut Cx) {
    let line = match cx.count.take() {
        Some(count) if count > 1 => format!(".,.+{}&&", count - 1),
        _ => "&&".to_string(),
    };
    ex_line(cx, line);
}

/// `g&`: `:%s//~/&`, the last substitute string for the last search
/// pattern in every line, with the flags of the last substitute.
fn repeat_everywhere(cx: &mut Cx) {
    cx.count = None;
    ex_line(cx, "%s//~/&".to_string());
}

/// The command a substitute command line was entered as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    /// `:s`, which may give a pattern and a string.
    Substitute,
    /// `:&`, with the last substitute pattern.
    Repeat,
    /// `:~`, with the last search pattern.
    RepeatSearch,
}

/// The substitute command the command of the name `name` in the command
/// table is.
pub(super) fn which(name: &str) -> Option<Which> {
    match name {
        "substitute" => Some(Which::Substitute),
        "&" | "&&" => Some(Which::Repeat),
        "~" => Some(Which::RepeatSearch),
        _ => None,
    }
}

pub fn substitute(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), Which::Substitute);
    }
    Ok(())
}

pub fn repeat(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), Which::Repeat);
    }
    Ok(())
}

/// `:&&`: `:&` with `&` as its first flag.
pub fn repeat_with_flags(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        let arguments = format!("&{}", args.first().unwrap_or_default());
        run(cx, &arguments, Which::Repeat);
    }
    Ok(())
}

pub fn repeat_search(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), Which::RepeatSearch);
    }
    Ok(())
}

/// What a substitute command line says.
#[derive(Debug, Default, PartialEq, Eq)]
struct Request {
    /// The pattern and the substitute string, if the command gives them.
    given: Option<(String, String)>,
    /// The pattern is none that was typed: the last search pattern
    /// (`\/{string}/`), or the last substitute pattern (`\&{string}&`).
    vi: Option<bool>,
    /// `&`: the flags of the last substitute stay.
    keep_flags: bool,
    /// The flags, in the order they were typed.
    flags: String,
    count: Option<usize>,
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// Whether `c` can stand around the pattern and the string.
fn is_delimiter(c: char) -> bool {
    !(c.is_alphanumeric() || is_blank(c) || matches!(c, '\\' | '"' | '|'))
}

/// The end of the collection that begins with the `[` at the start of
/// `text`, after its `]`; `None` if it has no end, and the `[` is a
/// character.
fn collection_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().skip(1).peekable();
    if matches!(chars.peek(), Some((_, '^'))) {
        chars.next();
    }
    // a `]` that comes first is one of the collection
    if matches!(chars.peek(), Some((_, ']'))) {
        chars.next();
    }
    while let Some((at, c)) = chars.next() {
        match c {
            ']' => return Some(at + 1),
            '\\' => {
                chars.next();
            }
            _ => {}
        }
    }
    None
}

/// Where the pattern `text` begins with ends: at its `delimiter`, or with
/// the text. A delimiter after a backslash or in a collection is none.
pub(crate) fn pattern_end(text: &str, delimiter: char) -> usize {
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if c == delimiter {
            return at;
        }
        at += match c {
            '\\' => 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
            // a collection without an end takes the rest
            '[' => collection_end(&text[at..]).unwrap_or(text.len() - at),
            c => c.len_utf8(),
        };
    }
    text.len()
}

/// Where the substitute string `text` begins with ends.
fn string_end(text: &str, delimiter: char) -> usize {
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if c == delimiter {
            return at;
        }
        at += match c {
            '\\' => 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
            c => c.len_utf8(),
        };
    }
    text.len()
}

/// Splits what follows the name of `:s` into the pattern, the substitute
/// string and the rest, if it begins with a delimiter.
fn split(arguments: &str) -> Option<(&str, &str, &str)> {
    let delimiter = arguments.chars().next().filter(|c| is_delimiter(*c))?;
    let width = delimiter.len_utf8();
    let body = &arguments[width..];
    let pattern = pattern_end(body, delimiter);
    if pattern == body.len() {
        return Some((body, "", ""));
    }
    let after = &body[pattern + width..];
    let string = string_end(after, delimiter);
    let rest = if string == after.len() {
        ""
    } else {
        &after[string + width..]
    };
    Some((&body[..pattern], &after[..string], rest))
}

/// Reads the forms vi had: `\/{string}/` and `\?{string}?` look for the last
/// search pattern, `\&{string}&` for the last substitute pattern. Returns
/// whether it is the search pattern, the string and the rest.
fn split_vi(arguments: &str) -> Option<(bool, &str, &str)> {
    let delimiter = arguments
        .strip_prefix('\\')?
        .chars()
        .next()
        .filter(|c| matches!(c, '/' | '?' | '&'))?;
    let after = &arguments[2..];
    let string = string_end(after, delimiter);
    let rest = if string == after.len() {
        ""
    } else {
        &after[string + 1..]
    };
    Some((delimiter != '&', &after[..string], rest))
}

/// Where the `|` is that ends the substitute command of which `tail` is
/// what follows its name: a `|` in its pattern or in its string is a
/// character of them, and one in a comment is no end.
pub(super) fn bar(tail: &str, which: Which) -> Option<usize> {
    let blanks = tail.len() - tail.trim_start_matches(is_blank).len();
    let arguments = &tail[blanks..];
    let rest = match (split(arguments), split_vi(arguments)) {
        (Some((.., rest)), _) | (_, Some((.., rest))) if which == Which::Substitute => rest,
        _ => arguments,
    };
    let at = rest.find(['|', '"'])?;
    (rest.as_bytes()[at] == b'|').then_some(tail.len() - rest.len() + at)
}

/// Reads `[&][flags] [count]`, which is all of `text`.
fn read_flags(text: &str, request: &mut Request) -> Result<(), String> {
    let mut rest = text;
    if let Some(after) = rest.strip_prefix('&') {
        request.keep_flags = true;
        rest = after;
    }
    let flags = rest
        .find(|c: char| !FLAGS.contains(c))
        .unwrap_or(rest.len());
    request.flags = rest[..flags].to_string();
    rest = rest[flags..].trim_start_matches(is_blank);
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits > 0 {
        request.count = match rest[..digits].parse() {
            Ok(0) => return Err("E939: Positive count required".into()),
            Ok(count) => Some(count),
            Err(_) => Some(usize::MAX),
        };
        rest = rest[digits..].trim_start_matches(is_blank);
    }
    if rest.is_empty() || rest.starts_with('"') {
        Ok(())
    } else {
        Err(format!("E488: Trailing characters: {rest}"))
    }
}

/// Reads what follows the name of a substitute command.
fn read(arguments: &str, which: Which) -> Result<Request, String> {
    let arguments = arguments.trim_start_matches(is_blank);
    let mut request = Request::default();
    let Some(first) = arguments.chars().next() else {
        return Ok(request);
    };
    if which != Which::Substitute {
        read_flags(arguments, &mut request)?;
        return Ok(request);
    }
    if let Some((pattern, string, rest)) = split(arguments) {
        request.given = Some((pattern.to_string(), string.to_string()));
        read_flags(rest, &mut request)?;
        return Ok(request);
    }
    if let Some((search, string, rest)) = split_vi(arguments) {
        request.given = Some((String::new(), string.to_string()));
        request.vi = Some(search);
        read_flags(rest, &mut request)?;
        return Ok(request);
    }
    match first {
        '\\' => Err(BACKSLASH.into()),
        // the flags of `:s`, its count, or a comment
        c if FLAGS.contains(c) || c.is_ascii_digit() || c == '"' => {
            read_flags(arguments, &mut request)?;
            Ok(request)
        }
        _ => Err(LETTERS.into()),
    }
}

/// The matches a substitute command exchanges, in the order of the text,
/// and the number of lines it found one in.
struct Found {
    matches: Vec<Submatches>,
    lines: usize,
}

/// Finds the matches of `pattern` in the lines `first..=last`, from 0: the
/// first one of each line, or with `all` every one. A match that takes the
/// line break makes the line it ends in the rest of its own line: that line
/// is looked at from where the match ended, as a line of its own, if it is
/// one of the range.
///
/// With `all`, a line is looked at to its end, and no further: nothing
/// matches after its last character, unless the pattern is one that can
/// match the line break (`breaks`).
fn find(
    text: RopeSlice,
    pattern: &Pattern,
    (first, last): (usize, usize),
    all: bool,
    breaks: bool,
) -> Found {
    let len = text.len_bytes();
    let line_end = |line: usize| text.char_to_byte(text::line_end(text, line));
    let next_char =
        |at: usize| text.char_to_byte((text.byte_to_char(at) + 1).min(text.len_chars()));
    let mut matches = Vec::new();
    let mut lines = 0;
    let mut line = first;
    while line <= last {
        let mut current = line;
        let mut from = text.line_to_byte(line);
        let mut previous_end = None;
        let before = matches.len();
        while let Some(found) = pattern.submatches_at(text, from) {
            let Some(range) = found.groups[0].clone() else {
                break;
            };
            if text.byte_to_line(found.began) != current {
                break;
            }
            let end_of_line = line_end(current);
            if range.is_empty() && previous_end == Some(range.start) {
                // nothing where the match before ended is no match
                if range.start >= end_of_line {
                    break;
                }
                from = next_char(range.start);
                if from >= end_of_line {
                    break;
                }
                continue;
            }
            previous_end = Some(range.end);
            let multiline = range.end > end_of_line;
            let after = if range.is_empty() {
                next_char(range.end)
            } else {
                range.end
            };
            matches.push(found);
            if multiline {
                current = text.byte_to_line(range.end);
                if range.end >= len || current > last {
                    break;
                }
                from = range.end;
                continue;
            }
            if !all || (after >= end_of_line && !(breaks && after == end_of_line)) {
                break;
            }
            from = after;
        }
        if matches.len() > before {
            lines += 1;
        }
        line = current + 1;
    }
    Found { matches, lines }
}

/// Whether `changes` only join lines: each takes a line break away and
/// puts nothing there. Then the Oracle joins the lines as `gJ` does, and
/// this is where the first and the last line were joined, in the text
/// afterwards, and how many were. The last line ending of the buffer, which
/// stays, is no change.
fn joins(text: RopeSlice, changes: &[(usize, usize, String)]) -> Option<(usize, usize, usize)> {
    let mut points = Vec::new();
    let mut removed = 0;
    for (from, to, new) in changes {
        if !new.is_empty() {
            return None;
        }
        if from == to {
            continue;
        }
        let line = text.char_to_line(*from);
        if *from != text::line_end(text, line) || *to != text::line_start(text, line + 1) {
            return None;
        }
        points.push(from - removed);
        removed += to - from;
    }
    Some((*points.first()?, *points.last()?, points.len()))
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The pattern a substitute command looks for, and whether it was typed
/// with the command.
fn pattern_of(
    editor: &Editor,
    request: &Request,
    last: &Substitute,
    use_search: bool,
) -> Result<(LastPattern, bool), String> {
    let searched = || editor.search.borrow().last.clone();
    match &request.given {
        Some((pattern, _)) if !pattern.is_empty() => Ok((
            LastPattern {
                pattern: pattern.clone(),
                magic: editor.options.magic,
                no_smartcase: false,
            },
            true,
        )),
        Some(_) if request.vi == Some(false) => {
            Ok((last.pattern.clone().ok_or(NO_SUBSTITUTE)?, false))
        }
        // no pattern is the pattern used last
        Some(_) => Ok((searched().ok_or(NO_PATTERN)?, false)),
        None if last.replacement.is_none() => Err(NO_SUBSTITUTE.into()),
        None if use_search => Ok((searched().ok_or(NO_PATTERN)?, false)),
        None => Ok((last.pattern.clone().ok_or(NO_SUBSTITUTE)?, false)),
    }
}

pub(super) fn compile(
    editor: &Editor,
    pattern: &LastPattern,
    flags: &SubstituteFlags,
    last: &Substitute,
) -> Result<Pattern, String> {
    let doc = helix_view::doc!(editor);
    let Value::String(iskeyword) = doc.option(Opt::Iskeyword) else {
        unreachable!("iskeyword is a string option")
    };
    let (ignorecase, smartcase) = match flags.ignore_case {
        Some(ignore) => (ignore, false),
        None => (
            editor.options.ignorecase,
            editor.options.smartcase && !pattern.no_smartcase,
        ),
    };
    Pattern::new(
        &pattern.pattern,
        &PatternOptions {
            ignorecase,
            smartcase,
            magic: pattern.magic,
            last_substitute: last.replacement.as_ref().map(Replacement::as_str),
            iskeyword: Some(&iskeyword),
            crlf: doc.line_ending == LineEnding::Crlf,
            composing: helix_core::search::may_compose(doc.text().slice(..)),
        },
    )
    // after the message of a malformed pattern the Oracle says that the
    // command is invalid
    .map_err(|message| {
        if message.starts_with("unsupported pattern") {
            message
        } else {
            format!("{message}\nE476: Invalid command")
        }
    })
}

/// A line as `:list` shows it under the `listchars` of the Oracle, which
/// is `tab:> ,trail:-,nbsp:+`: a tab is `>` and the blanks up to where it
/// ends, a blank at the end of the line `-`, a no-break space `+`, and a
/// control character `^` and its letter.
fn listed(line: &str, tab_width: usize) -> String {
    use helix_core::unicode::width::UnicodeWidthChar;
    let trail = line.trim_end_matches(' ').len();
    let mut shown = String::new();
    let mut column = 0;
    for (at, c) in line.char_indices() {
        let before = shown.len();
        match c {
            '\t' => {
                shown.push('>');
                let width = tab_width - column % tab_width;
                shown.extend(std::iter::repeat_n(' ', width - 1));
                column += width;
                continue;
            }
            ' ' if at >= trail => shown.push('-'),
            '\u{a0}' | '\u{202f}' => shown.push('+'),
            '\x7f' => shown.push_str("^?"),
            c if c.is_ascii_control() => {
                shown.push('^');
                shown.push((c as u8 ^ 0x40) as char);
            }
            c => {
                shown.push(c);
                column += c.width().unwrap_or(1);
                continue;
            }
        }
        column += shown.len() - before;
    }
    shown
}

/// The line the flags `p`, `#` and `l` show.
fn shown(editor: &Editor, line: usize, flags: &SubstituteFlags) -> String {
    let mut text = lines::text_of(editor, line, line).remove(0);
    if flags.list {
        text = listed(&text, helix_view::doc!(editor).tab_width());
    }
    if flags.number {
        text = format!("{:>3} {text}", line + 1);
    }
    text
}

fn run(cx: &mut compositor::Context, arguments: &str, which: Which) {
    if let Err(message) = substitute_lines(cx, arguments, which) {
        cx.editor.set_error(message);
    }
}

fn substitute_lines(
    cx: &mut compositor::Context,
    arguments: &str,
    which: Which,
) -> Result<(), String> {
    let request = read(arguments, which)?;
    let last = cx.editor.ex.substitute.clone();
    let mut flags = if request.keep_flags {
        last.flags
    } else {
        SubstituteFlags::default()
    };
    let mut use_search = which == Which::RepeatSearch;
    for flag in request.flags.chars() {
        match flag {
            'g' => flags.all = !flags.all,
            'c' => flags.confirm = !flags.confirm,
            'e' => flags.quiet = !flags.quiet,
            'n' => flags.count = true,
            'i' => flags.ignore_case = Some(true),
            'I' => flags.ignore_case = Some(false),
            'p' => flags.print = true,
            '#' => (flags.print, flags.number) = (true, true),
            'l' => (flags.print, flags.list) = (true, true),
            _ => use_search = true,
        }
    }
    let (pattern, typed) = pattern_of(cx.editor, &request, &last, use_search)?;
    let replacement = match &request.given {
        Some((_, string)) => {
            let previous = last.replacement.as_ref().map(Replacement::as_str);
            Replacement::new(string, previous, cx.editor.options.magic).map_err(
                |error| match error {
                    PatternError::Unsupported(_) => EXPRESSION.to_string(),
                    PatternError::Invalid(message) => message,
                },
            )?
        }
        None => last.replacement.clone().ok_or(NO_SUBSTITUTE)?,
    };
    if !flags.count && modifiable::is_off(cx.editor) {
        cx.editor.ex.forget_line = true;
        return Err(lines::E21.into());
    }
    let count = request.count;
    cx.editor.ex.substitute = Substitute {
        pattern: Some(pattern.clone()),
        replacement: Some(replacement.clone()),
        flags,
    };
    // the pattern is the last search pattern too, unless it is the one of
    // the last substitute that is used again
    if request.vi != Some(false) && (typed || request.given.is_some() || use_search) {
        let state = cx.editor.search.get_mut();
        state.last = Some(pattern.clone());
        state.highlight = true;
        if typed {
            state.history.push(pattern.pattern.clone());
        }
        vim::search::report(cx.editor);
    }
    let compiled = compile(cx.editor, &pattern, &flags, &last)?;
    let (first, last_line) = line::lines_counted(cx.editor, count);
    // whether the pattern can match the line break
    let breaks = pattern.pattern.contains("\\n") || pattern.pattern.contains("\\_");
    let found = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        find(
            doc.text().slice(..),
            &compiled,
            (first, last_line),
            flags.all,
            breaks,
        )
    };
    let subs = found.matches.len();
    if subs == 0 {
        // in the command of a `:global` no match is no error either
        if flags.quiet || cx.editor.ex.global.is_some() {
            return Ok(());
        }
        cx.editor.ex.forget_line = true;
        return Err(format!("E486: Pattern not found: {}", pattern.pattern));
    }
    if flags.count {
        // the matches are counted where they would be substituted: the
        // marks are those of the range, and the cursor is back in its line
        jumps::set_pcmark(cx.editor);
        let line = marks::cursor_pos(cx.editor).0;
        let pos = lines::first_nonblank(cx.editor, line);
        vim::set_cursor(cx.editor, pos);
        lines::forget_column(cx.editor);
        helix_view::doc_mut!(cx.editor).change_marks = [Some((first, 0)), Some((last_line, 0))];
        cx.editor.set_status(format!(
            "{} on {}",
            plural(subs, "match", "matches"),
            plural(found.lines, "line", "lines")
        ));
        return Ok(());
    }

    // the text each match becomes
    let (changes, first_changed, old_lines, joins) = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        let text = doc.text().slice(..);
        let ending = doc.line_ending.as_str();
        // the buffer keeps its last line ending
        let end_of_text = text.char_to_byte(text::line_end(text, text::last_line(text)));
        let changes: Vec<(usize, usize, String)> = found
            .matches
            .iter()
            .map(|found| {
                let range = found.groups[0].clone().unwrap_or_default();
                let (start, end) = (range.start.min(end_of_text), range.end.min(end_of_text));
                let mut new = replacement.expand(|n| {
                    let group = found.groups[n].clone()?;
                    Some(text.byte_slice(group).to_string())
                });
                if ending != "\n" {
                    new = new.replace('\n', ending);
                }
                (text.byte_to_char(start), text.byte_to_char(end), new)
            })
            // nothing in place of the last line ending, which stays, is
            // no substitution
            .filter(|(from, to, new)| {
                !(breaks && from == to && new.is_empty() && text.char_to_byte(*from) == end_of_text)
            })
            .collect();

        let first_changed = text.byte_to_line(found.matches[0].began);
        // with the pattern `\n` and no string the Oracle joins the lines
        let joins = (pattern.pattern == "\\n" && replacement.as_str().is_empty())
            .then(|| joins(text, &changes))
            .flatten();
        (changes, first_changed, text::last_line(text) + 1, joins)
    };
    if changes.is_empty() {
        // the cursor goes to the line all the same
        let line = found.matches.last().map_or(first, |found| {
            let (_, doc) = helix_view::current_ref!(cx.editor);
            doc.text().byte_to_line(found.began)
        });
        let pos = lines::first_nonblank(cx.editor, line);
        vim::set_cursor(cx.editor, pos);
        lines::forget_column(cx.editor);
        return Ok(());
    }
    if flags.confirm {
        confirm(
            cx.editor,
            changes,
            (first, last_line),
            old_lines,
            replacement.as_str(),
        );
        return Ok(());
    }
    // where the text of the last match ends afterwards
    let end = {
        let mut shift: isize = 0;
        let mut end = 0;
        for (from, to, new) in &changes {
            let added = new.chars().count();
            end = (*from as isize + shift) as usize + added;
            shift += added as isize - (*to - *from) as isize;
        }
        end
    };
    // where the cursor was is where `''` goes back to; lines that are
    // only joined are no jump
    if joins.is_none() {
        jumps::set_pcmark(cx.editor);
    }
    let saved = {
        let doc = helix_view::doc!(cx.editor);
        let changes = changes
            .iter()
            .map(|(from, to, new)| (*from, *to, new.as_str()));
        helix_view::document::substituted_lines(doc.text().slice(..), changes)
            .filter(|_| joins.is_none())
    };
    let revision = helix_view::doc_mut!(cx.editor).get_current_revision();
    lines::change(cx, None, None, |cx| {
        let pos = cx.with_text(|t| text::line_start(t, first_changed));
        cx.begin_change(pos);
        let (view, doc) = helix_view::current!(cx.helix.editor);
        let transaction = Transaction::change(
            doc.text(),
            changes
                .iter()
                .map(|(from, to, new)| (*from, *to, Some(Tendril::from(new.as_str())))),
        );
        // a mark stays where it is in its line
        let marks = doc.marks.clone();
        if joins.is_none() {
            doc.apply_substitution(&transaction, view.id);
        } else {
            doc.apply(&transaction, view.id);
        }
        let new_lines = text::last_line(doc.text().slice(..)) + 1;
        let delta = new_lines as isize - old_lines as isize;
        let last_changed = text::line_of(doc.text().slice(..), end).min(new_lines - 1);
        // the last line of the range, which is none if the lines above it
        // were all joined to others
        let range_end = usize::try_from(last_line as isize + delta).ok();
        if delta == 0 {
            doc.marks = marks;
        }
        doc.marks
            .changed(view.id, (first_changed, 0), doc.text_width());
        doc.change_marks = [Some((first, 0)), range_end.map(|line| (line, 0))];
        if let Some((first_join, last_join, _)) = joins {
            // the marks are those of lines that were joined: `[` where
            // the first line was joined, `]` at the end of the line
            let text = doc.text().slice(..);
            let line = text::line_of(text, last_join);
            let end = text::coords(text, text::line_end(text, line));
            doc.change_marks = [Some(text::coords(text, first_join)), Some(end)];
            doc.marks
                .changed(view.id, (first_changed + 1, 0), doc.text_width());
        }
        let top = (first_changed, 0);
        let bottom = (last_changed.max(first_changed), 0);
        // a redo of lines that were joined leaves the marks in the line
        // after them
        let again = if delta < 0 && joins.is_none() {
            ((bottom.0 + 1).min(new_lines - 1), 0)
        } else {
            bottom
        };
        Some(UndoLines::Ex {
            undo: After {
                cursor: CursorAfter::At(top),
                changed: ChangedAfter::At(top),
                marks: Some([
                    top,
                    ((bottom.0 as isize - delta).max(top.0 as isize) as usize, 0),
                ]),
            },
            redo: After {
                cursor: CursorAfter::At(top),
                changed: ChangedAfter::At(again),
                marks: Some([top, again]),
            },
            block: ExBlock::None,
        })
    });
    save_lines(cx.editor, revision, saved);
    // the cursor goes to the line of the last substitution
    let line = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        let text = doc.text().slice(..);
        text::line_of(text, end).min(text::last_line(text))
    };
    // on its first character that is no blank, or where the last line
    // was joined to it
    let pos = match joins {
        Some((_, last_join, _)) => last_join,
        None => after_substitution(cx.editor, line),
    };
    vim::set_cursor(cx.editor, pos);
    lines::forget_column(cx.editor);
    let subs = joins.map_or(subs, |(.., count)| count);
    if flags.print {
        let shown = shown(cx.editor, line, &flags);
        cx.editor.set_status(shown);
    } else if subs > 2 {
        // `report` is 2
        cx.editor.set_status(format!(
            "{} on {}",
            plural(subs, "substitution", "substitutions"),
            plural(found.lines, "line", "lines")
        ));
    }
    Ok(())
}

/// The substitutions made the undo step after `revision`: an undo and a
/// redo of it move the marks by the lines `saved`, which the command made
/// and deleted one by one.
fn save_lines(
    editor: &mut Editor,
    revision: usize,
    saved: Option<Vec<helix_view::marks::SavedLines>>,
) {
    let doc = helix_view::doc_mut!(editor);
    let made = doc.get_current_revision();
    if let Some(commands) = saved {
        if made == revision {
            doc.describe_saved_lines(commands);
            return;
        }
        let step = helix_view::marks::SavedStep {
            // the command says itself where an undo leaves the cursor
            cursor: (0, 0),
            commands,
        };
        doc.saved_steps.insert(made, step);
    }
}

/// Where a substitute command that made a substitution in `line` leaves
/// the cursor: on the first character of the line that is no blank. In
/// the command of a `:global` it is the start of the line, and the
/// `:global` puts the cursor when it is over.
fn after_substitution(editor: &mut Editor, line: usize) -> usize {
    match editor.ex.global.as_mut() {
        Some(global) => {
            global.substituted = true;
            let text = helix_view::doc!(editor).text().slice(..);
            text::line_start(text, line.min(text::last_line(text)))
        }
        None => lines::first_nonblank(editor, line),
    }
}

/// Begins to ask about the substitutions `changes`, each the characters
/// that go and the text that comes: the cursor goes to the first of them,
/// and the keys typed next are the answers.
fn confirm(
    editor: &mut Editor,
    changes: Vec<(usize, usize, String)>,
    range: (usize, usize),
    lines: usize,
    string: &str,
) {
    jumps::set_pcmark(editor);
    let cursor = vim::cursor(editor);
    // the register `:` takes the line when the questions are over
    let entered_line = editor.ex.entered.then(|| {
        let line = editor.registers.newest(':');
        editor.registers.forget_newest(':');
        line
    });
    let (_, doc) = helix_view::current!(editor);
    let text = doc.text().slice(..);
    let line = text::line_of(text, cursor);
    let origin = (line, cursor - text::line_start(text, line));
    let held = std::mem::replace(&mut doc.history_held, true);
    editor.ex.confirming = Some(Confirming {
        doc: doc.id(),
        entered_line: entered_line.flatten(),
        asked: changes
            .into_iter()
            .map(|(from, to, new)| Asked { from, to, new })
            .collect(),
        next: 0,
        shift: 0,
        made: Vec::new(),
        answered: Vec::new(),
        text: doc.text().clone(),
        range,
        lines,
        origin,
        marks: doc.marks.clone(),
        string: string.to_string(),
        held,
        rest: None,
    });
    ask(editor);
}

/// Where the match that is asked about begins, in the text as it is.
fn asked_at(confirming: &Confirming) -> usize {
    let asked = &confirming.asked[confirming.next.min(confirming.asked.len() - 1)];
    (asked.from as isize + confirming.shift) as usize
}

/// Asks about the next match: the cursor goes to it.
fn ask(editor: &mut Editor) {
    let Some(confirming) = editor.ex.confirming.as_ref() else {
        return;
    };
    let pos = asked_at(confirming);
    let question = format!("replace with {} (y/n/a/q/l/^E/^Y)?", confirming.string);
    vim::set_cursor(editor, pos);
    // a match that begins where a line ends has the cursor after the last
    // character of the line
    let (view, doc) = helix_view::current!(editor);
    let text = doc.text().slice(..);
    if pos == text::line_end(text, text::line_of(text, pos)) {
        doc.set_selection(view.id, helix_core::Selection::point(pos));
    }
    // the column vertical Motions aim for stays what it was
    line::keep_column(editor);
    let focus = editor.tree.focus;
    editor.ensure_cursor_in_view(focus);
    editor.set_status(question);
}

/// Makes the substitution that is asked about.
fn make(editor: &mut Editor) {
    let Some(confirming) = editor.ex.confirming.as_mut() else {
        return;
    };
    let Some(asked) = confirming.asked.get(confirming.next).cloned() else {
        return;
    };
    let from = (asked.from as isize + confirming.shift) as usize;
    let to = (asked.to as isize + confirming.shift) as usize;
    let added = asked.new.chars().count();
    confirming.shift += added as isize - (to - from) as isize;
    confirming.made.push((from, from + added));
    confirming.answered.push(confirming.next);
    confirming.next += 1;
    let (view, doc) = helix_view::current!(editor);
    // the cursor is shown on the match, and is at the start of its line
    doc.saved_lines_from((text::line_of(doc.text().slice(..), from), 0));
    let transaction = Transaction::change(
        doc.text(),
        [(from, to, Some(Tendril::from(asked.new.as_str())))].into_iter(),
    );
    doc.apply_substitution(&transaction, view.id);
    // while the questions go on, the mark `.` is at the start of the line
    // the substitution made last ends in
    let line = text::line_of(doc.text().slice(..), from + added);
    doc.marks.relocate_change(view.id, (line, 0));
}

/// `CTRL-E` and `CTRL-Y` while a question waits: the window scrolls a line,
/// as long as the line of the cursor stays in it.
fn scroll(editor: &mut Editor, down: bool) {
    let (view, doc) = helix_view::current!(editor);
    let text = doc.text().slice(..);
    let mut offset = doc.view_offset(view.id);
    let top = text.char_to_line(offset.anchor);
    let cursor = text.char_to_line(doc.selection(view.id).primary().cursor(text));
    let height = view.inner_height().max(1);
    let top = if down {
        if top >= cursor {
            return;
        }
        top + 1
    } else {
        if top == 0 || cursor >= top - 1 + height {
            return;
        }
        top - 1
    };
    offset.anchor = text.line_to_char(top);
    offset.vertical_offset = 0;
    doc.set_view_offset(view.id, offset);
    view.retain_topline(doc);
}

/// How the questions of a substitute command ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// With the answer to the last one: whether that substitution was made.
    Answered(bool),
    /// `q` and `<Esc>`.
    Quit,
    /// `l`: this substitution, and no more.
    Last,
    /// `a`: this substitution and all that follow; which of those made
    /// it is.
    All(usize),
}

/// A key typed while a substitute command waits for an answer: `y` makes
/// the substitution, `n` does not, `a` makes it and all that follow, `l`
/// makes it and ends the command, `q` and `<Esc>` end it; `CTRL-E` and
/// `CTRL-Y` scroll the window. Any other key is no answer. Returns whether
/// a question took the key.
pub fn answer(cx: &mut compositor::Context, key: KeyEvent) -> bool {
    let Some(confirming) = cx.editor.ex.confirming.as_ref() else {
        return false;
    };
    // the buffer it asked in is not the current one any more
    let here = cx.editor.tree.try_get(cx.editor.tree.focus).is_some()
        && helix_view::doc!(cx.editor).id() == confirming.doc;
    if !here {
        let confirming = cx.editor.ex.confirming.take();
        entered(cx.editor, confirming.as_ref());
        let doc = confirming.and_then(|asked| {
            let doc = cx.editor.documents.get_mut(&asked.doc)?;
            (!asked.held).then_some(doc)
        });
        if let Some(doc) = doc {
            doc.history_held = false;
        }
        return false;
    }
    let left = confirming.asked.len() - confirming.next;
    let plain = key.modifiers.is_empty();
    let ctrl = key.modifiers == KeyModifiers::CONTROL;
    match key.code {
        KeyCode::Char('y') if plain => {
            make(cx.editor);
            if left == 1 {
                finish(cx, Ended::Answered(true));
            } else {
                ask(cx.editor);
            }
        }
        KeyCode::Char('n') if plain => {
            if left == 1 {
                finish(cx, Ended::Answered(false));
            } else {
                if let Some(confirming) = cx.editor.ex.confirming.as_mut() {
                    confirming.next += 1;
                }
                ask(cx.editor);
            }
        }
        KeyCode::Char('l') if plain => {
            make(cx.editor);
            finish(cx, Ended::Last);
        }
        KeyCode::Char('a') if plain => {
            let at = confirming.made.len();
            for _ in 0..left {
                make(cx.editor);
            }
            finish(cx, Ended::All(at));
        }
        KeyCode::Char('q') if plain => finish(cx, Ended::Quit),
        KeyCode::Esc => finish(cx, Ended::Quit),
        KeyCode::Char('c' | '[') if ctrl => finish(cx, Ended::Quit),
        KeyCode::Char('e') if ctrl => scroll(cx.editor, true),
        KeyCode::Char('y') if ctrl => scroll(cx.editor, false),
        _ => {}
    }
    true
}

/// The questions are over: the register `:` holds the line that asked, if
/// it was entered on the command line.
fn entered(editor: &mut Editor, confirming: Option<&Confirming>) {
    if let Some(line) = confirming.and_then(|confirming| confirming.entered_line.clone()) {
        let _ = editor.registers.push(':', line);
    }
}

/// The questions of a substitute command are over: the substitutions that
/// were made are one undo step, and the cursor and the marks are left as
/// the Oracle was seen to leave them. The cursor stays on the match that
/// was asked about last, unless the substitution was made there.
fn finish(cx: &mut compositor::Context, ended: Ended) {
    let Some(confirming) = cx.editor.ex.confirming.take() else {
        return;
    };
    entered(cx.editor, Some(&confirming));
    cx.editor.clear_status();
    if !confirming.held {
        helix_view::doc_mut!(cx.editor).history_held = false;
    }
    if let (Some(&(first, _)), Some(&(_, end))) = (confirming.made.first(), confirming.made.last())
    {
        // the line the mark `.` is in: the one of the substitution made
        // last on an answer of its own, where that one begins
        let made_at = match ended {
            Ended::All(at) => confirming.made.get(at).map_or(end, |made| made.0),
            _ => end,
        };
        let mut last_changed = 0;
        let saved = helix_view::document::substituted_lines(
            confirming.text.slice(..),
            confirming.answered.iter().map(|&asked| {
                let asked = &confirming.asked[asked];
                (asked.from, asked.to, asked.new.as_str())
            }),
        );
        let revision = helix_view::doc_mut!(cx.editor).get_current_revision();
        // how many lines the substitution made last added, or took away,
        // and whether what it took had a line break in it
        let (last_delta, last_over_break) =
            confirming.answered.last().map_or((0, false), |&asked| {
                let asked = &confirming.asked[asked];
                let breaks = |text: &str| text.matches('\n').count() as isize;
                let old: String = confirming.text.slice(asked.from..asked.to).into();
                let at_end = asked.to >= confirming.text.len_chars();
                (
                    breaks(&asked.new) - breaks(&old) + isize::from(at_end && old.ends_with('\n')),
                    old.contains('\n'),
                )
            });
        lines::change(cx, None, None, |cx| {
            cx.state.change_origin = Some(confirming.origin);
            let (view, doc) = helix_view::current!(cx.helix.editor);
            let text = doc.text().slice(..);
            let new_lines = text::last_line(text) + 1;
            let delta = new_lines as isize - confirming.lines as isize;
            let top = (text::line_of(text, first), 0);
            let bottom = (text::line_of(text, end).min(new_lines - 1).max(top.0), 0);
            last_changed = bottom.0;
            let made_at = (text::line_of(text, made_at), 0);
            // the last line of the range, or with `l` the line of the
            // substitution; where that one joined lines the mark is gone
            // with the line it was in
            let range_end = match ended {
                Ended::Last => {
                    let began = confirming.made.last().map_or(first, |made| made.0);
                    usize::try_from(text::line_of(text, began) as isize + last_delta).ok()
                }
                _ => usize::try_from(confirming.range.1 as isize + delta).ok(),
            };
            // a mark stays where it is in its line
            if delta == 0 {
                doc.marks = confirming.marks.clone();
            }
            doc.marks.changed(view.id, made_at, doc.text_width());
            doc.change_marks = [
                Some((confirming.range.0, 0)),
                range_end.map(|line| (line, 0)),
            ];
            // a redo of a substitution over a line break is done with
            // the line after it
            let redone = (bottom.0 + usize::from(last_over_break), 0);
            Some(UndoLines::Ex {
                undo: After {
                    cursor: CursorAfter::At(top),
                    changed: ChangedAfter::At(top),
                    marks: Some([
                        top,
                        ((bottom.0 as isize - delta).max(top.0 as isize) as usize, 0),
                    ]),
                },
                redo: After {
                    cursor: CursorAfter::At(top),
                    changed: ChangedAfter::At(redone),
                    marks: Some([top, (redone.0.min(new_lines - 1), 0)]),
                },
                block: ExBlock::None,
            })
        });
        save_lines(cx.editor, revision, saved);
        let pos = match ended {
            Ended::All(_) => Some(after_substitution(cx.editor, last_changed)),
            Ended::Last | Ended::Answered(true) => {
                if let Some(global) = cx.editor.ex.global.as_mut() {
                    global.substituted = true;
                }
                let text = helix_view::doc!(cx.editor).text().slice(..);
                Some(text::line_start(text, last_changed))
            }
            Ended::Quit | Ended::Answered(false) => None,
        };
        if let Some(pos) = pos {
            vim::set_cursor(cx.editor, pos);
        }
        if let (Some(global), Ended::Quit | Ended::Answered(false)) =
            (cx.editor.ex.global.as_mut(), ended)
        {
            global.substituted = true;
        }
    }
    line::keep_column(cx.editor);
    if !cx.editor.ex.each_line {
        jumps::check_pcmark(cx.editor);
    }
    let focus = cx.editor.tree.focus;
    cx.editor.ensure_cursor_in_view(focus);
    // what followed the command on its line runs now
    if let Some(rest) = &confirming.rest {
        if let Err(error) = line::run(cx, rest, false, false) {
            cx.editor.set_error(error.to_string());
        }
    }
    global::resume_after(cx, GlobalWaits::Answers);
    crate::vim::quickfix::resume_after(cx, GlobalWaits::Answers);
}

#[cfg(test)]
mod test {
    use super::*;

    fn request(
        given: Option<(&str, &str)>,
        keep_flags: bool,
        flags: &str,
        count: Option<usize>,
    ) -> Request {
        Request {
            given: given.map(|(pattern, string)| (pattern.to_string(), string.to_string())),
            vi: None,
            keep_flags,
            flags: flags.to_string(),
            count,
        }
    }

    #[test]
    fn a_substitute_command_is_read() {
        let s = |arguments| read(arguments, Which::Substitute);
        assert_eq!(s("/a/b/"), Ok(request(Some(("a", "b")), false, "", None)));
        assert_eq!(
            s("/a/b/g 3"),
            Ok(request(Some(("a", "b")), false, "g", Some(3)))
        );
        assert_eq!(
            s("/a/b/&gi3"),
            Ok(request(Some(("a", "b")), true, "gi", Some(3)))
        );
        assert_eq!(s("/a/b"), Ok(request(Some(("a", "b")), false, "", None)));
        assert_eq!(s("/a"), Ok(request(Some(("a", "")), false, "", None)));
        assert_eq!(
            s(" #a/#b/#"),
            Ok(request(Some(("a/", "b/")), false, "", None))
        );
        // a delimiter after a backslash or in a collection is none
        assert_eq!(
            s(r"/a\/[/]/b\/c/"),
            Ok(request(Some((r"a\/[/]", r"b\/c")), false, "", None))
        );
        assert_eq!(
            s("/[a/b/"),
            Ok(request(Some(("[a/b/", "")), false, "", None))
        );
        assert_eq!(
            s("/a|b/c|d/"),
            Ok(request(Some(("a|b", "c|d")), false, "", None))
        );
        assert_eq!(s(""), Ok(request(None, false, "", None)));
        assert_eq!(s("g 2"), Ok(request(None, false, "g", Some(2))));
        assert_eq!(s("2"), Ok(request(None, false, "", Some(2))));
        assert_eq!(s("&"), Ok(request(Some(("", "")), false, "", None)));
        assert_eq!(
            s("/a/b/ \"c"),
            Ok(request(Some(("a", "b")), false, "", None))
        );
        assert_eq!(s("x"), Err(LETTERS.into()));
        assert_eq!(s(r"\a\b\"), Err(BACKSLASH.into()));
        let vi = |search, string: &str, flags: &str| Request {
            vi: Some(search),
            ..request(Some(("", string)), false, flags, None)
        };
        assert_eq!(s(r"\/X/g"), Ok(vi(true, "X", "g")));
        assert_eq!(s(r"\?X"), Ok(vi(true, "X", "")));
        assert_eq!(s(r"\&X&"), Ok(vi(false, "X", "")));
        assert_eq!(s("/a/b/ g"), Err("E488: Trailing characters: g".into()));
        assert_eq!(s("/a/b/x"), Err("E488: Trailing characters: x".into()));
        assert_eq!(s("/a/b/0"), Err("E939: Positive count required".into()));
        let repeat = |arguments| read(arguments, Which::Repeat);
        assert_eq!(repeat("&g 2"), Ok(request(None, true, "g", Some(2))));
        assert_eq!(repeat("r"), Ok(request(None, false, "r", None)));
        assert_eq!(
            repeat("/a/b/"),
            Err("E488: Trailing characters: /a/b/".into())
        );
    }

    #[test]
    fn a_bar_ends_a_substitute_command_after_its_flags() {
        let s = |tail| bar(tail, Which::Substitute);
        assert_eq!(s("/a/b/|s/c/d/"), Some(5));
        assert_eq!(s("/a|b/c|d/g 2 |x"), Some(13));
        assert_eq!(s("/a/b|s/c/d/"), None);
        assert_eq!(s(r"/a\|b/c/"), None);
        assert_eq!(s("/a/b/ \"c|d"), None);
        assert_eq!(s(" g|x"), Some(2));
        assert_eq!(bar("&|x", Which::Repeat), Some(1));
        assert_eq!(bar("", Which::RepeatSearch), None);
    }
}
