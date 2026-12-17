//! `:[range]sor[t][!] [b][f][i][l][n][o][r][u][x] [/{pattern}/]`: sorts the
//! lines of the range, or of the buffer.
//!
//! Each line is sorted by its key: the line, what follows the match of the
//! pattern, or with `r` the match. A line the pattern does not match has
//! an empty key. The sort is stable, and `!` turns the sorted lines round.

use std::cmp::Ordering;

use helix_core::{
    command_line::Args, search::Pattern, vim_pattern::PatternOptions, LineEnding, Rope,
};
use helix_view::{
    marks::{After, ChangedAfter, CursorAfter, ExBlock, UndoLines},
    options::{Opt, Value},
    Editor,
};

use super::{line, lines};
use crate::{
    compositor,
    ui::PromptEvent,
    vim::{self, marks, modifiable},
};

pub fn sort(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), false);
    }
    Ok(())
}

pub fn sort_bang(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), true);
    }
    Ok(())
}

/// The number a line is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Number {
    Decimal,
    Hex,
    Octal,
    Binary,
    Float,
}

/// The flags of `:sort`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Flags {
    ignore_case: bool,
    number: Option<Number>,
    unique: bool,
    /// Sort by the match of the pattern and not by what follows it.
    by_match: bool,
    /// The pattern; empty for the last search pattern.
    pattern: Option<String>,
}

const INVALID: &str = "E474: Invalid argument";

/// Reads the pattern that ends at `delimiter`. Returns it and what follows
/// the delimiter.
fn read_pattern(rest: &str, delimiter: char) -> Result<(String, &str), String> {
    let mut pattern = String::new();
    let mut chars = rest.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == delimiter {
            return Ok((pattern, &rest[at + c.len_utf8()..]));
        }
        pattern.push(c);
        if c == '\\' {
            match chars.next() {
                // a delimiter that is not the slash is itself in the pattern
                Some((_, next)) if next == delimiter && delimiter != '/' => {
                    pattern.pop();
                    pattern.push(next);
                }
                Some((_, next)) => pattern.push(next),
                None => {}
            }
        }
    }
    Err("E682: Invalid search pattern or delimiter".into())
}

fn read_flags(arguments: &str) -> Result<Flags, String> {
    let mut flags = Flags::default();
    let mut numbers = 0;
    // The collation of the locale is that of the `C` locale: lines are
    // compared byte by byte, and `i` does nothing beside `l`.
    let mut locale = false;
    let mut rest = arguments;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let number = match c {
            ' ' | '\t' => continue,
            'i' => {
                flags.ignore_case = true;
                continue;
            }
            'l' => {
                locale = true;
                continue;
            }
            'u' => {
                flags.unique = true;
                continue;
            }
            'r' => {
                flags.by_match = true;
                continue;
            }
            'n' => Number::Decimal,
            'x' => Number::Hex,
            'o' => Number::Octal,
            'b' => Number::Binary,
            'f' => Number::Float,
            // a comment
            '"' => break,
            delimiter if !delimiter.is_alphabetic() && flags.pattern.is_none() => {
                let (pattern, after) = read_pattern(rest, delimiter)?;
                flags.pattern = Some(pattern);
                rest = after;
                continue;
            }
            _ => return Err(INVALID.into()),
        };
        numbers += 1;
        flags.number = Some(number);
    }
    if numbers > 1 {
        return Err(INVALID.into());
    }
    if locale {
        flags.ignore_case = false;
    }
    Ok(flags)
}

/// What a line is sorted by.
#[derive(Debug, Clone, PartialEq)]
enum Key {
    Text(String),
    /// `None` for a line that has no number: it comes before all that have
    /// one.
    Number(Option<i128>),
    Float(f64),
}

fn compare(a: &Key, b: &Key) -> Ordering {
    match (a, b) {
        (Key::Text(a), Key::Text(b)) => a.as_bytes().cmp(b.as_bytes()),
        (Key::Number(a), Key::Number(b)) => a.cmp(b),
        (Key::Float(a), Key::Float(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    }
}

/// The first number of `text` in the base of `number`, with the `-` before
/// it.
fn number_in(text: &str, number: Number) -> Option<i128> {
    let bytes = text.as_bytes();
    let (radix, starts): (u32, fn(&u8) -> bool) = match number {
        Number::Decimal => (10, u8::is_ascii_digit),
        Number::Hex => (16, u8::is_ascii_hexdigit),
        // the number begins with a digit and ends before one that is none
        // of its base
        Number::Octal => (8, u8::is_ascii_digit),
        Number::Binary => (2, |b| matches!(b, b'0' | b'1')),
        Number::Float => return None,
    };
    let mut at = bytes.iter().position(starts)?;
    let negative = at > 0 && bytes[at - 1] == b'-';
    // `0x` and `0b` before the digits are no part of the number
    let prefix: &[u8] = match number {
        Number::Hex => b"xX",
        Number::Binary => b"bB",
        _ => b"",
    };
    if bytes[at] == b'0'
        && bytes.get(at + 1).is_some_and(|b| prefix.contains(b))
        && bytes
            .get(at + 2)
            .is_some_and(|b| (*b as char).is_digit(radix))
    {
        at += 2;
    }
    let mut value: i128 = 0;
    for digit in bytes[at..]
        .iter()
        .map_while(|b| (*b as char).to_digit(radix))
    {
        value = value
            .saturating_mul(i128::from(radix))
            .saturating_add(i128::from(digit));
    }
    Some(if negative { -value } else { value })
}

/// The floating point number `text` begins with, after blanks; 0 if it
/// begins with none. A line of nothing comes before every number.
fn float_in(text: &str) -> f64 {
    if text.is_empty() {
        return f64::NEG_INFINITY;
    }
    let text = text.trim_start_matches([' ', '\t']);
    let bytes = text.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let start = usize::from(matches!(bytes.first(), Some(b'-' | b'+')));
    let mut end = digits(start);
    if end == start {
        return 0.0;
    }
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end = digits(end + 1);
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'-' | b'+')));
            if bytes.get(sign).is_some_and(u8::is_ascii_digit) {
                end = digits(sign);
            }
        }
    }
    text[..end].parse().unwrap_or(0.0)
}

fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The lines `old` as `:sort` with `flags` leaves them. `pattern` is the
/// pattern of the flags, compiled.
fn sorted(old: &[String], flags: &Flags, pattern: Option<&Pattern>, reverse: bool) -> Vec<String> {
    let key = |line: &String| {
        let part = match pattern {
            None => line.as_str(),
            Some(pattern) => {
                let rope = Rope::from_str(line);
                let found = pattern
                    .matches(rope.slice(..), 0)
                    .next()
                    .map(|found| (rope.char_to_byte(found.start), rope.char_to_byte(found.end)));
                match found {
                    Some((start, end)) if flags.by_match => &line[start..end],
                    Some((_, end)) => &line[end..],
                    None => "",
                }
            }
        };
        match flags.number {
            Some(Number::Float) => Key::Float(float_in(part)),
            Some(number) => Key::Number(number_in(part, number)),
            None if flags.ignore_case => Key::Text(lowercase(part)),
            None => Key::Text(part.to_string()),
        }
    };
    let mut keyed: Vec<(Key, &String)> = old.iter().map(|line| (key(line), line)).collect();
    keyed.sort_by(|a, b| compare(&a.0, &b.0));
    if reverse {
        keyed.reverse();
    }
    let mut new: Vec<String> = Vec::with_capacity(keyed.len());
    for (_, line) in keyed {
        let same = new.last().is_some_and(|last| {
            if flags.ignore_case {
                lowercase(last) == lowercase(line)
            } else {
                last == line
            }
        });
        if !(flags.unique && same) {
            new.push(line.clone());
        }
    }
    new
}

/// Compiles the pattern of the flags: `ignorecase` applies to it, and
/// `smartcase` does not. With no pattern it is the last search pattern.
fn compile(editor: &Editor, pattern: &str) -> Result<Pattern, String> {
    let (pattern, magic) = if pattern.is_empty() {
        match &editor.search.borrow().last {
            Some(last) => (last.pattern.clone(), last.magic),
            None => return Err("E35: No previous regular expression".into()),
        }
    } else {
        (pattern.to_string(), editor.options.magic)
    };
    let doc = helix_view::doc!(editor);
    let Value::String(iskeyword) = doc.option(Opt::Iskeyword) else {
        unreachable!("iskeyword is a string option")
    };
    Pattern::new(
        &pattern,
        &PatternOptions {
            ignorecase: editor.options.ignorecase,
            smartcase: false,
            magic,
            last_substitute: None,
            iskeyword: Some(&iskeyword),
            crlf: doc.line_ending == LineEnding::Crlf,
            composing: helix_core::search::may_compose(doc.text().slice(..)),
        },
    )
}

fn run(cx: &mut compositor::Context, arguments: &str, reverse: bool) {
    let flags = match read_flags(arguments) {
        Ok(flags) => flags,
        Err(message) => return cx.editor.set_error(message),
    };
    if modifiable::is_off(cx.editor) {
        return cx.editor.set_error(lines::E21);
    }
    let pattern = match flags.pattern.as_deref().map(|p| compile(cx.editor, p)) {
        Some(Ok(pattern)) => Some(pattern),
        Some(Err(message)) => return cx.editor.set_error(message),
        None => None,
    };
    let count = lines::line_count(cx.editor);
    let (first, last) = match cx.editor.ex.range {
        Some(_) => line::lines(cx.editor),
        None => (0, count - 1),
    };
    // one line is sorted
    if first == last {
        return;
    }
    let old = lines::text_of(cx.editor, first, last);
    let new = sorted(&old, &flags, pattern.as_ref(), reverse);
    let changed = new != old;
    let saved = marks::cursor_pos(cx.editor);
    let new_last = first + new.len() - 1;
    // When the saved cursor is too far away to restore, undo and redo
    // land on the first differing line of the restored block. If all its
    // lines match the prefix of the other block, they land on its first.
    let common = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let exchange_cursor =
        |len| match lines::cursor_after(&[(first, len)], saved, count - old.len() + len) {
            CursorAfter::Line(_) if common < len => CursorAfter::Line(first + common),
            cursor => cursor,
        };
    lines::change(cx, None, None, |cx| {
        cx.begin_change(cx.cursor());
        if changed {
            let range = helix_view::doc!(cx.helix.editor).change_marks;
            // the lines that are no more go from the end of the range, and
            // the marks of the line before them with them
            let keep = new.len() - 1;
            lines::replace_lines(cx, first, last, &new, keep);
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.marks.changed(view.id, (first, 0), doc.text_width());
            // the marks `[` and `]` stay what they are
            doc.change_marks = range;
        } else {
            // the lines are saved for an undo all the same
            lines::step_of_nothing(cx, first);
        }
        // Vim puts the sorted lines below the range and deletes the lines
        // of the range: an undo and a redo exchange the two blocks
        Some(UndoLines::Ex {
            undo: After {
                cursor: exchange_cursor(old.len()),
                changed: ChangedAfter::At((first, 0)),
                marks: Some([(first, 0), (last, 0)]),
            },
            redo: After {
                cursor: exchange_cursor(new.len()),
                changed: ChangedAfter::At((first, 0)),
                marks: Some([(first, 0), (new_last, 0)]),
            },
            block: if new.len() != old.len() {
                ExBlock::Exchanged(first, old.len(), new.len())
            } else {
                ExBlock::None
            },
        })
    });
    let pos = lines::first_nonblank(cx.editor, first);
    vim::set_cursor(cx.editor, pos);
    lines::forget_column(cx.editor);
}
