//! Searching text: the character searches inherited from Helix, and vim's
//! pattern search ([`Pattern`], [`find`]).
//!
//! A vim search does not see the matches of a pattern as one sequence over
//! the whole text. It looks at one line at a time: the first match that
//! begins in the line, then the next one that begins after the end of that
//! match, and so on to the end of the line (`cpoptions` has `c` in the
//! Oracle). A match that goes on into the next line is the last one of its
//! line, and the next line is looked at from its first column again.
//! [`Pattern::matches`] gives the matches in that order, and everything
//! else here is built on it.

use std::ops::Range;

use crate::movement::Direction;
use crate::vim_pattern::{self, PatternOptions, Translation};
use crate::RopeSlice;
use vim_pattern::Matcher;

// TODO: switch to std::str::Pattern when it is stable.
pub trait CharMatcher {
    fn char_match(&self, ch: char) -> bool;
}

impl CharMatcher for char {
    fn char_match(&self, ch: char) -> bool {
        *self == ch
    }
}

impl<F: Fn(&char) -> bool> CharMatcher for F {
    fn char_match(&self, ch: char) -> bool {
        (*self)(&ch)
    }
}

// Finds the positions of the nth matching character in given direction
// starting from the pos gap-index (see Range struct for explanation)
pub fn find_nth_char<M: CharMatcher>(
    mut n: usize,
    text: RopeSlice,
    char_matcher: M,
    mut pos: usize,
    direction: Direction,
) -> Option<usize> {
    if n == 0 {
        return None;
    }

    let mut chars = text.get_chars_at(pos)?;

    match direction {
        Direction::Forward => loop {
            let c = chars.next()?;
            if char_matcher.char_match(c) {
                n -= 1;
                if n == 0 {
                    return Some(pos);
                }
            }
            pos += 1;
        },
        Direction::Backward => loop {
            let c = chars.prev()?;
            pos -= 1;
            if char_matcher.char_match(c) {
                n -= 1;
                if n == 0 {
                    return Some(pos);
                }
            }
        },
    };
}

// ---------------------------------------------------------------------------
// vim's pattern search
// ---------------------------------------------------------------------------

/// A Vim pattern, compiled for the regex engine.
#[derive(Debug, Clone)]
pub struct Pattern {
    matcher: Matcher,
    translation: Translation,
    /// What the character before a match has to be, where the regex
    /// cannot say it: a keyword character or none, and the test for one.
    start_check: Option<(vim_pattern::Before, regex::Regex)>,
}

/// One match of a [`Pattern`], in byte positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Raw {
    /// The line the pattern began to match in. With `\zs` the match itself
    /// may begin in a later one.
    line: usize,
    start: usize,
    end: usize,
    /// The match ends in a later line than `line`.
    multiline: bool,
}

/// One match of a [`Pattern`], in character positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    /// The position after the last character of the match.
    pub end: usize,
}

/// One match of a [`Pattern`] with its submatches, in byte positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submatches {
    /// Where the pattern began to match. With `\\zs` the match itself may
    /// begin later.
    pub began: usize,
    /// The match (`\\0`) and what the groups `\\1` to `\\9` matched.
    pub groups: [Option<Range<usize>>; 10],
}

/// Whether `text` may hold a character of more than one code point: it is
/// not ASCII only. See [`PatternOptions::composing`].
pub fn may_compose(text: RopeSlice) -> bool {
    text.chunks().any(|chunk| !chunk.is_ascii())
}

/// The number of lines of the buffer: the empty line a rope has after a
/// final line ending is not one.
fn line_count(text: RopeSlice) -> usize {
    let lines = text.len_lines();
    if lines > 1 && text.line_to_byte(lines - 1) == text.len_bytes() {
        lines - 1
    } else {
        lines
    }
}

/// The byte position where the line ending of `line` starts.
fn line_end_byte(text: RopeSlice, line: usize) -> usize {
    text.char_to_byte(crate::line_ending::line_end_char_index(&text, line))
}

impl Pattern {
    /// Compiles a Vim pattern. The error is the message to show.
    pub fn new(pattern: &str, options: &PatternOptions) -> Result<Pattern, String> {
        let translation =
            vim_pattern::translate(pattern, options).map_err(|error| error.to_string())?;
        let matcher = translation
            .matcher(options.crlf)
            .ok_or_else(|| format!("E339: Pattern too long: {pattern}"))?;
        let start_check = translation
            .start_check()
            .and_then(|(before, class)| Some((before, regex::Regex::new(&class).ok()?)));
        Ok(Pattern {
            matcher,
            translation,
            start_check,
        })
    }

    /// Whether a match of the regex that begins at byte `began` is one of
    /// the pattern: the character before it is what `\<` or `\>` at the
    /// start of the pattern asks for.
    fn starts_right(&self, text: RopeSlice, began: usize) -> bool {
        // not inside a character of more than one code point
        if self.translation.starts_at_characters() && began < text.len_bytes() && {
            let char = text.byte_to_char(began);
            crate::graphemes::ensure_grapheme_boundary_next(text, char) != char
        } {
            return false;
        }
        let Some((before, test)) = &self.start_check else {
            return true;
        };
        let keyword = began > 0 && {
            let c = text.char(text.byte_to_char(began) - 1);
            c != '\n' && test.is_match(c.encode_utf8(&mut [0; 4]))
        };
        keyword == (*before == vim_pattern::Before::Keyword)
    }

    /// The first match of the regex that begins at byte `from` or later and
    /// is one of the pattern, as the capture groups of the regex.
    fn captures_at(
        &self,
        text: RopeSlice,
        mut from: usize,
    ) -> Option<regex_cursor::regex_automata::util::captures::Captures> {
        loop {
            if from > text.len_bytes() {
                return None;
            }
            let captures = self.matcher.captures_at(text, from)?;
            let began = captures.get_group(0)?.start;
            if self.starts_right(text, began) {
                return Some(captures);
            }
            // the next match begins at a later character
            if began >= text.len_bytes() {
                return None;
            }
            from = text.char_to_byte(text.byte_to_char(began) + 1);
        }
    }

    /// The first match that begins at byte `from` or later: where the
    /// pattern began to match, and the match.
    fn at(&self, text: RopeSlice, from: usize) -> Option<(usize, Range<usize>)> {
        let captures = self.captures_at(text, from)?;
        let began = captures.get_group(0)?.start;
        let range = self.translation.submatch(0, |group| {
            captures.get_group(group).map(|span| span.range())
        })?;
        Some((began, range))
    }

    /// The first match that begins at byte `from` or later, with what its
    /// groups matched: `:substitute` replaces a match by text made of them.
    pub fn submatches_at(&self, text: RopeSlice, from: usize) -> Option<Submatches> {
        let captures = self.captures_at(text, from)?;
        let began = captures.get_group(0)?.start;
        let mut groups: [Option<Range<usize>>; 10] = Default::default();
        for (n, group) in groups.iter_mut().enumerate() {
            *group = self.translation.submatch(n, |group| {
                captures.get_group(group).map(|span| span.range())
            });
        }
        Some(Submatches { began, groups })
    }

    fn raw_matches<'a>(&'a self, text: RopeSlice<'a>, from_line: usize) -> RawMatches<'a> {
        let lines = line_count(text);
        RawMatches {
            pattern: self,
            text,
            lines,
            from: (from_line < lines).then(|| text.line_to_byte(from_line)),
        }
    }

    /// The matches a vim search sees, from the first one that begins in
    /// `from_line`, in the order of the text.
    pub fn matches<'a>(
        &'a self,
        text: RopeSlice<'a>,
        from_line: usize,
    ) -> impl Iterator<Item = Match> + 'a {
        self.raw_matches(text, from_line).map(move |raw| Match {
            start: text.byte_to_char(raw.start),
            end: text.byte_to_char(raw.end),
        })
    }
}

struct RawMatches<'a> {
    pattern: &'a Pattern,
    text: RopeSlice<'a>,
    lines: usize,
    /// Where the next match is looked for; `None` when there is no more.
    from: Option<usize>,
}

impl Iterator for RawMatches<'_> {
    type Item = Raw;

    fn next(&mut self) -> Option<Raw> {
        let text = self.text;
        let (began, range) = self.pattern.at(text, self.from.take()?)?;
        let line = text.byte_to_line(began);
        if line >= self.lines {
            // the regex engine sees an empty line after the last line ending
            return None;
        }
        let end_of_line = line_end_byte(text, line);
        let multiline = range.end > end_of_line;
        // The next match of the line begins after this one, one character
        // on if this one is empty. There is none if this one ends the line.
        let mut next = range.end;
        if range.is_empty() && next < end_of_line {
            let char = text.byte_to_char(next);
            next = text.char_to_byte(char + 1);
        }
        self.from = if multiline || next >= end_of_line {
            (line + 1 < self.lines).then(|| text.line_to_byte(line + 1))
        } else {
            Some(next)
        };
        Some(Raw {
            line,
            start: range.start,
            end: range.end,
            multiline,
        })
    }
}

/// Where a search starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// At the cursor.
    At(usize),
    /// Before the first character of the buffer: a character offset took the
    /// start off the buffer.
    BeforeBuffer,
    /// After the last character of the buffer.
    AfterBuffer,
}

/// How [`find`] searches.
#[derive(Debug, Clone, Copy)]
pub struct Search {
    pub direction: Direction,
    /// The `count`th match is the one found.
    pub count: usize,
    /// `wrapscan`: the search goes on at the other end of the buffer.
    pub wrap: bool,
    /// A match at the start position is one.
    pub accept_start: bool,
    /// The search is for the end of a match (the search offset `e`).
    pub to_end: bool,
}

/// What [`find`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// Where the cursor goes: the start of the match, or its last character
    /// in a search for the end of a match.
    pub pos: usize,
    pub start: usize,
    pub end: usize,
    /// The search went on at the other end of the buffer.
    pub wrapped: bool,
}

/// Searches for `pattern` as vim's `/`, `?` and `n` do.
pub fn find(text: RopeSlice, pattern: &Pattern, start: Start, search: &Search) -> Option<Found> {
    let lines = line_count(text);
    let mut start = start;
    let mut found: Option<Found> = None;
    let mut wrapped = false;
    let mut remaining = search.count.max(1);
    let mut cycle = None;
    while remaining > 0 {
        let first_match = found.is_none();
        // the line of the start, its byte position, and the bytes of the
        // character there
        let at = match start {
            Start::At(pos) => {
                let pos = pos.min(text.len_chars());
                let line = text.char_to_line(pos).min(lines - 1);
                let byte = text.char_to_byte(pos);
                let len = if byte >= line_end_byte(text, line) {
                    1
                } else {
                    // the whole character, with what composes with it
                    let next = crate::graphemes::next_grapheme_boundary(text, pos);
                    text.char_to_byte(next) - byte
                };
                Some((line, byte, len))
            }
            _ => None,
        };
        let (raw, wraps) = match search.direction {
            Direction::Forward => forward(text, pattern, start, at, search, first_match, lines),
            Direction::Backward => backward(text, pattern, start, at, search),
        }?;
        wrapped |= wraps;
        let (first, end) = (text.byte_to_char(raw.start), text.byte_to_char(raw.end));
        let pos = if search.to_end && first != end {
            // the last character of the match; after a match that ends with
            // a line break, the end of that line
            let line = text.char_to_line(end);
            if end == text.line_to_char(line) {
                crate::line_ending::line_end_char_index(&text, line - 1)
            } else {
                crate::graphemes::prev_grapheme_boundary(text, end)
            }
        } else {
            first
        };
        found = Some(Found {
            pos,
            start: first,
            end,
            wrapped,
        });
        start = Start::At(pos);
        remaining -= 1;
        // The same result on two wraps begins the same cycle. Large counts
        // should not scan a small buffer millions of times.
        if wraps {
            match cycle {
                Some((anchor, previous)) if anchor == pos => remaining %= previous - remaining,
                None => cycle = Some((pos, remaining)),
                _ => {}
            }
        }
    }
    found
}

/// One search forward: the match and whether the search wrapped.
fn forward(
    text: RopeSlice,
    pattern: &Pattern,
    start: Start,
    at: Option<(usize, usize, usize)>,
    search: &Search,
    first_match: bool,
    lines: usize,
) -> Option<(Raw, bool)> {
    let start_line = match (start, at) {
        (_, Some((line, _, _))) => line,
        (Start::AfterBuffer, _) => lines,
        _ => 0,
    };
    // A match that begins after the last line break (`\n\zs` in the last
    // line) is after the buffer: the search goes on from there as from
    // after the last character.
    let after_buffer =
        start == Start::AfterBuffer || at.is_some_and(|(_, pos, _)| pos >= text.len_bytes());
    if !after_buffer {
        for raw in pattern.raw_matches(text, start_line) {
            if let Some((line, pos, char_len)) = at {
                let extra = if search.accept_start { 0 } else { char_len };
                let limit = (pos + extra) as isize;
                let end_of_line = line_end_byte(text, line);
                // In the line of the start a match has to come after the
                // start. A match at the end of the line counts as one on
                // its last character, where the cursor would rest.
                let before = raw.line == line
                    && raw.start <= end_of_line
                    && if search.to_end && first_match {
                        !raw.multiline && (raw.end as isize - 1) < limit
                    } else {
                        (raw.start as isize - (raw.start == end_of_line) as isize) < limit
                    };
                if before {
                    continue;
                }
            }
            return Some((raw, false));
        }
    }
    if !search.wrap {
        return None;
    }
    pattern
        .raw_matches(text, 0)
        .next()
        .filter(|raw| raw.line <= start_line)
        .map(|raw| (raw, true))
}

/// One search backward: the match and whether the search wrapped.
fn backward(
    text: RopeSlice,
    pattern: &Pattern,
    start: Start,
    at: Option<(usize, usize, usize)>,
    search: &Search,
) -> Option<(Raw, bool)> {
    if start == Start::AfterBuffer {
        // every match is before the start
        return pattern.raw_matches(text, 0).last().map(|raw| (raw, false));
    }
    if let Some((line, pos, char_len)) = at {
        let extra = if search.accept_start { char_len } else { 0 };
        let limit = (pos + extra) as isize;
        let before = |raw: &Raw| {
            if search.to_end {
                let end_line = text.byte_to_line(raw.end);
                end_line < line || (end_line == line && (raw.end as isize - 1) < limit)
            } else {
                (raw.start as isize) < limit
            }
        };
        // from the first column the search starts in the line before
        let in_first_column = pos == text.line_to_byte(line) && !search.accept_start;
        let last_line = if in_first_column {
            line.checked_sub(1)
        } else {
            Some(line)
        };
        if let Some(last_line) = last_line {
            // The lines are looked at from the start upwards, a growing
            // number of them at a time: what a line matches does not depend
            // on the lines before it.
            let mut from_line = last_line;
            let mut window = 32;
            loop {
                from_line = from_line.saturating_sub(window);
                // Of each line, the last of its matches that come before
                // the start; they count up to the first that does not.
                let mut best = None;
                let mut closed_line = None;
                for raw in pattern.raw_matches(text, from_line) {
                    if raw.line > last_line {
                        break;
                    }
                    if closed_line == Some(raw.line) {
                        continue;
                    }
                    if before(&raw) {
                        best = Some(raw);
                    } else {
                        closed_line = Some(raw.line);
                    }
                }
                if let Some(raw) = best {
                    return Some((raw, false));
                }
                if from_line == 0 {
                    break;
                }
                window *= 2;
            }
        }
    }
    if !search.wrap {
        return None;
    }
    let start_line = at.map_or(0, |(line, _, _)| line);
    pattern
        .raw_matches(text, start_line)
        .last()
        .map(|raw| (raw, true))
}

/// A search offset: where the cursor goes relative to the match.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Offset {
    /// The offset counts lines, and the cursor goes to the first column.
    pub line: bool,
    /// The offset counts from the end of the match (`e`).
    pub end: bool,
    pub count: i64,
}

/// One search of a search line: `{pattern}/{offset}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub forward: bool,
    /// Empty: the last pattern is searched for again.
    pub pattern: String,
    /// `None` when the line gave neither pattern nor offset: the last
    /// offset is used again.
    pub offset: Option<Offset>,
}

/// Steps over a `[]` collection that begins after `chars[at]`. The result
/// is the index of the `]` that closes it, or the length of `chars` if
/// nothing does.
fn skip_collection(chars: &[char], mut at: usize) -> usize {
    let get = |index: usize| chars.get(index).copied();
    if get(at) == Some('^') {
        at += 1;
    }
    if matches!(get(at), Some(']' | '-')) {
        at += 1;
    }
    while let Some(c) = get(at) {
        match c {
            ']' => break,
            '-' => {
                at += 1;
                if !matches!(get(at), Some(']') | None) {
                    at += 1;
                }
            }
            '\\' if get(at + 1).is_some_and(|next| "]^-n\\nrtebdoxuU".contains(next)) => at += 2,
            '[' => {
                // a class such as `[:alpha:]`, `[=a=]` or `[.a.]`
                let class = get(at + 1)
                    .filter(|mark| ":=.".contains(*mark))
                    .and_then(|mark| {
                        let close = (at + 2..chars.len().saturating_sub(1))
                            .find(|&index| chars[index] == mark && chars[index + 1] == ']')?;
                        let named = chars[at + 2..close].iter().all(|c| c.is_alphanumeric());
                        (named && close > at + 2).then_some(close + 2)
                    });
                at = class.unwrap_or(at + 1);
            }
            _ => at += 1,
        }
    }
    at
}

/// Reads a search line as `/` and `?` take it: a pattern up to the
/// delimiter, an offset, and after `;` another search. `forward` says
/// whether the delimiter of the first search is `/` or `?`. The searches
/// that were read run even if the line then goes wrong: the error is given
/// with them.
pub fn parse_line(line: &str, forward: bool, magic: bool) -> (Vec<Command>, Option<String>) {
    let chars: Vec<char> = line.chars().collect();
    let get = |index: usize| chars.get(index).copied();
    let mut commands = Vec::new();
    let mut forward = forward;
    let mut at = 0;
    loop {
        let delimiter = if forward { '/' } else { '?' };
        if at >= chars.len() {
            commands.push(Command {
                forward,
                pattern: String::new(),
                offset: None,
            });
            break;
        }
        // the pattern ends at the delimiter that is neither escaped nor in
        // a collection
        let mut pattern = String::new();
        let mut brackets_are_magic = magic;
        while let Some(c) = get(at) {
            if c == delimiter {
                break;
            }
            let collection = if c == '[' && brackets_are_magic {
                Some(at + 1)
            } else if c == '\\' && get(at + 1) == Some('[') && !brackets_are_magic {
                Some(at + 2)
            } else {
                None
            };
            if let Some(inside) = collection {
                let close = skip_collection(&chars, inside).min(chars.len().saturating_sub(1));
                pattern.extend(&chars[at..=close]);
                at = close + 1;
            } else if c == '\\' && get(at + 1).is_some() {
                let next = chars[at + 1];
                // `\?` in a backward search is the character `?`
                if next != '?' || forward {
                    pattern.push('\\');
                }
                pattern.push(next);
                match next {
                    'v' | 'm' => brackets_are_magic = true,
                    'V' | 'M' => brackets_are_magic = false,
                    _ => {}
                }
                at += 2;
            } else {
                pattern.push(c);
                at += 1;
            }
        }
        if get(at) == Some(delimiter) {
            at += 1;
        }
        let mut offset = Offset::default();
        match get(at) {
            Some('+' | '-' | '0'..='9') => offset.line = true,
            Some(c @ ('e' | 's' | 'b')) => {
                offset.end = c == 'e';
                at += 1;
            }
            _ => {}
        }
        if let Some(sign @ ('+' | '-' | '0'..='9')) = get(at) {
            let digits_from = if sign.is_ascii_digit() { at } else { at + 1 };
            let digits: String = chars[digits_from..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let number =
                digits
                    .parse::<i64>()
                    .unwrap_or(if digits.is_empty() { 1 } else { i64::MAX });
            offset.count = if sign == '-' { -number } else { number };
            at = digits_from + digits.chars().count();
        }
        commands.push(Command {
            forward,
            pattern,
            offset: Some(offset),
        });
        if get(at) != Some(';') {
            break;
        }
        forward = match get(at + 1) {
            Some('/') => true,
            Some('?') => false,
            _ => return (commands, Some("E386: Expected '?' or '/' after ';'".into())),
        };
        at += 2;
    }
    (commands, None)
}

/// The last search pattern, as it is searched for again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastPattern {
    pub pattern: String,
    /// The value of `magic` when the pattern was given.
    pub magic: bool,
    /// The pattern was not typed (`*`, `gd`): `smartcase` does not apply.
    pub no_smartcase: bool,
}

/// What a search command reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Info(String),
    Error(String),
}

/// The match shown while a search pattern is typed (`incsearch`).
#[derive(Debug, Clone)]
pub struct Preview {
    /// What `hlsearch` highlights while the pattern is typed.
    pub pattern: std::sync::Arc<Pattern>,
    /// The match the search would find.
    pub current: Match,
}

/// What the editor remembers about searching.
#[derive(Debug, Clone)]
pub struct State {
    pub last: Option<LastPattern>,
    /// The direction of the last search command: `n` goes this way.
    pub forward: bool,
    /// The offset of the last search command.
    pub offset: Offset,
    /// `hlsearch` shows the matches. `:nohlsearch` turns this off until the
    /// next search command.
    pub highlight: bool,
    /// The line a search command read on the command line and has not
    /// used yet.
    pub line: Option<String>,
    /// What the search command that ran last has to tell.
    pub report: Option<Report>,
    /// Patterns a search command made and that go into the search history.
    pub history: Vec<String>,
    pub preview: Option<Preview>,
    /// The match selected with CTRL-G/CTRL-T in the search prompt.
    pub stepped: Option<Match>,
    /// The match an Operator took with `gn` or `gN`: the line and byte
    /// column of the end it was selected from and of the end the cursor was
    /// put on. They become the marks `<` and `>`.
    pub selected: Option<[(usize, usize); 2]>,
    /// The marks `<` and `>` were set from `selected` already.
    pub marked: bool,
    /// `n` or `N` made its search a second time: it is a jump twice.
    pub again: bool,
    /// The pattern compiled last, with what it was compiled under.
    compiled: Option<(Compiled, std::sync::Arc<Pattern>)>,
}

/// A pattern and everything that says what it means: `ignorecase`,
/// `smartcase`, `magic`, `iskeyword`, and whether the text has CRLF line
/// endings.
type Compiled = (String, [bool; 5], Option<String>);

impl Default for State {
    fn default() -> Self {
        State {
            last: None,
            forward: true,
            offset: Offset::default(),
            highlight: true,
            line: None,
            report: None,
            history: Vec::new(),
            preview: None,
            stepped: None,
            selected: None,
            marked: false,
            again: false,
            compiled: None,
        }
    }
}

impl State {
    /// Compiles `pattern`, or takes it from the last compilation if that
    /// was of the same pattern under the same options.
    pub fn compile(
        &mut self,
        pattern: &str,
        options: &PatternOptions,
    ) -> Result<std::sync::Arc<Pattern>, String> {
        let key = (
            pattern.to_string(),
            [
                options.ignorecase,
                options.smartcase,
                options.magic,
                options.crlf,
                options.composing,
            ],
            options.iskeyword.map(str::to_string),
        );
        if let Some((compiled, pattern)) = &self.compiled {
            if *compiled == key {
                return Ok(pattern.clone());
            }
        }
        let compiled = std::sync::Arc::new(Pattern::new(pattern, options)?);
        self.compiled = Some((key, compiled.clone()));
        Ok(compiled)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::movement::Direction;

    #[test]
    fn test_find_nth_char() {
        let text = RopeSlice::from("aa ⌚aa \r\n aa");

        // Forward direction
        assert_eq!(find_nth_char(1, text, 'a', 5, Direction::Forward), Some(5));
        assert_eq!(find_nth_char(2, text, 'a', 5, Direction::Forward), Some(10));
        assert_eq!(find_nth_char(3, text, 'a', 5, Direction::Forward), Some(11));
        assert_eq!(find_nth_char(4, text, 'a', 5, Direction::Forward), None);

        // Backward direction
        assert_eq!(find_nth_char(1, text, 'a', 5, Direction::Backward), Some(4));
        assert_eq!(find_nth_char(2, text, 'a', 5, Direction::Backward), Some(1));
        assert_eq!(find_nth_char(3, text, 'a', 5, Direction::Backward), Some(0));
        assert_eq!(find_nth_char(4, text, 'a', 5, Direction::Backward), None);

        // Edge cases
        assert_eq!(find_nth_char(0, text, 'a', 5, Direction::Forward), None); // n = 0
        assert_eq!(find_nth_char(1, text, 'x', 5, Direction::Forward), None); // Not found
        assert_eq!(find_nth_char(1, text, 'a', 20, Direction::Forward), None); // Beyond text
        assert_eq!(find_nth_char(1, text, 'a', 0, Direction::Backward), None); // At start going backward
    }
}
