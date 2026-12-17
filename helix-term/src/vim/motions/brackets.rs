//! `%` and the Motions to an unmatched bracket, a comment, a preprocessor
//! conditional or a method: `[( [{ ]) ]} [# ]# [/ ]/ [* ]* [m ]m [M ]M`.
//!
//! Matching is the Oracle's built-in rule and reads the text only: the pairs
//! of `matchpairs`, C comments, and `#if` / `#else` / `#endif` lines.
//! Brackets inside double quotes are passed over when the quotes of the
//! line pair up, and a bracket after a backslash only matches another one
//! after a backslash.

use helix_core::RopeSlice;
use helix_view::options::Opt;

use super::{in_line, option, target, Run, Step, Walker};
use crate::vim::{text, Bindings, Motion, MotionCx, MotionKind, Target};

pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("%", "Matching bracket or count percent"),
        ("[(", "Previous unmatched ("),
        ("[{", "Previous unmatched {"),
        ("])", "Next unmatched )"),
        ("]}", "Next unmatched }"),
        ("[#", "Previous conditional directive"),
        ("]#", "Next conditional directive"),
        ("[/", "Start of block comment"),
        ("[*", "Start of block comment"),
        ("]/", "End of block comment"),
        ("]*", "End of block comment"),
        ("[m", "Previous method start"),
        ("[M", "Previous method end"),
        ("]m", "Next method start"),
        ("]M", "Next method end"),
    ]);
    let motions: &[(&str, Run)] = &[
        ("%", percent),
        ("[(", |cx| unmatched(cx, '(', false)),
        ("[{", |cx| unmatched(cx, '{', false)),
        ("])", |cx| unmatched(cx, ')', true)),
        ("]}", |cx| unmatched(cx, '}', true)),
        ("[#", |cx| unmatched(cx, '#', false)),
        ("]#", |cx| unmatched(cx, '#', true)),
        ("[/", |cx| unmatched(cx, '/', false)),
        ("[*", |cx| unmatched(cx, '/', false)),
        ("]/", |cx| unmatched(cx, '/', true)),
        ("]*", |cx| unmatched(cx, '/', true)),
        ("[m", |cx| method(cx, false, true)),
        ("[M", |cx| method(cx, false, false)),
        ("]m", |cx| method(cx, true, true)),
        ("]M", |cx| method(cx, true, false)),
    ];
    for (keys, run) in motions {
        bindings.motion(keys, Motion::new(*run));
    }
}

/// What to look for from a position.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seek {
    /// Whatever is under or after the cursor in its line: `%`.
    Partner,
    /// The unmatched bracket `0`, an opening one backward or a closing one
    /// forward.
    Unmatched(char),
    /// The unmatched closing bracket of the pair (opening, closing), which
    /// `matchpairs` need not hold.
    Closing(char, char),
    /// The start (backward) or the end (forward) of a C comment.
    Comment,
    /// The `#if` or `#else` before, or the `#else` or `#endif` after.
    Conditional,
}

/// A match: its position, and whether it is a preprocessor line, which an
/// Operator takes linewise.
struct Match {
    pos: usize,
    conditional: bool,
}

/// One line of the buffer as the matching rule reads it: characters by
/// index, and `\0` from the end of the line on.
struct Line(Vec<char>);

impl Line {
    fn of(text: RopeSlice, line: usize) -> Line {
        let range = text::line_start(text, line)..text::line_end(text, line);
        Line(text.slice(range).chars().collect())
    }

    fn at(&self, column: usize) -> char {
        self.0.get(column).copied().unwrap_or('\0')
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    /// The first column at or after `column` that holds no blank.
    fn skip_blanks(&self, mut column: usize) -> usize {
        while matches!(self.at(column), ' ' | '\t') {
            column += 1;
        }
        column
    }

    fn has_at(&self, column: usize, word: &str) -> bool {
        word.chars()
            .enumerate()
            .all(|(index, c)| self.at(column + index) == c)
    }

    /// How many backslashes are right before `column`.
    fn backslashes_before(&self, column: usize) -> usize {
        (0..column)
            .rev()
            .take_while(|&before| self.at(before) == '\\')
            .count()
    }

    /// The column of a `//` comment that is not inside a string or a
    /// character constant, if the line has one.
    fn line_comment(&self) -> Option<usize> {
        let mut column = 0;
        while column < self.len() {
            match self.at(column) {
                // `*//*` ends one C comment and starts the next
                '/' if self.at(column + 1) == '/'
                    && !(column > 0
                        && self.at(column - 1) == '*'
                        && self.at(column + 2) == '*') =>
                {
                    return Some(column)
                }
                quote @ ('"' | '\'') => {
                    // a string or a character constant: on to its end, if
                    // it has one
                    let mut end = column + 1;
                    while end < self.len() && self.at(end) != quote {
                        if self.at(end) == '\\' {
                            end += 1;
                        }
                        end += 1;
                    }
                    if end < self.len() && (quote == '"' || end - column <= 3) {
                        column = end;
                    }
                }
                _ => {}
            }
            column += 1;
        }
        None
    }
}

/// The pairs of `matchpairs`, as (opening, closing).
fn pairs(cx: &MotionCx) -> Vec<(char, char)> {
    option(cx, Opt::Matchpairs)
        .split(',')
        .filter_map(|pair| {
            let mut chars = pair.chars();
            match (chars.next()?, chars.next()?, chars.next()?, chars.next()) {
                (open, ':', close, None) => Some((open, close)),
                _ => None,
            }
        })
        .collect()
}

/// The match for what `seek` names, from `from`.
fn find(cx: &MotionCx, from: usize, seek: Seek, forward: bool) -> Option<Match> {
    let text = cx.text;
    let last = text::last_line(text);
    let pairs = pairs(cx);
    let mut line = text::line_of(text, from);
    let mut column = from - text::line_start(text, line);
    let mut chars = Line::of(text, line);

    // the bracket that nests, the one looked for, and the direction
    let mut open = '\0';
    let mut close = '\0';
    let mut backward = !forward;
    let mut comment: Option<bool> = None; // forward?
    let mut conditional: Option<bool> = None; // forward?
    let mut whole_conditional = false;
    let mut ignore_comment_end = false;
    let mut escaped = false;

    match seek {
        Seek::Comment => {
            comment = Some(forward);
            ignore_comment_end = true;
        }
        Seek::Unmatched(bracket) => {
            let &(opening, closing) = pairs
                .iter()
                .find(|&&(opening, closing)| bracket == opening || bracket == closing)?;
            // an opening bracket is looked for backward, a closing forward
            if bracket == opening {
                (open, close, backward) = (closing, opening, true);
            } else {
                (open, close, backward) = (opening, closing, false);
            }
        }
        Seek::Closing(opening, closing) => (open, close) = (opening, closing),
        Seek::Conditional => {
            conditional = Some(forward);
            whole_conditional = true;
        }
        Seek::Partner => {
            let hash = chars.skip_blanks(0);
            if chars.at(hash) == '#' && column <= hash {
                // before or on the `#` of a preprocessor line
                let word = chars.skip_blanks(hash + 1);
                if ["if", "endif", "el"]
                    .iter()
                    .any(|name| chars.has_at(word, name))
                {
                    conditional = Some(true);
                }
            } else if chars.at(column) == '/' {
                // on a comment?
                if chars.at(column + 1) == '*' {
                    comment = Some(true);
                    backward = false;
                    column += 1;
                } else if column > 0 && chars.at(column - 1) == '*' {
                    comment = Some(false);
                    backward = true;
                    column -= 1;
                }
            } else if chars.at(column) == '*' {
                if chars.at(column + 1) == '/' {
                    comment = Some(false);
                    backward = true;
                } else if column > 0 && chars.at(column - 1) == '/' {
                    comment = Some(true);
                    backward = false;
                }
            }

            if conditional.is_none() && comment.is_none() {
                // the first bracket under or after the cursor
                let partner = (column..chars.len()).find_map(|at| {
                    let c = chars.at(at);
                    pairs.iter().find_map(|&(opening, closing)| {
                        if c == opening {
                            Some((at, opening, closing, false))
                        } else if c == closing {
                            Some((at, closing, opening, true))
                        } else {
                            None
                        }
                    })
                });
                match partner {
                    Some((at, this, other, is_closing)) => {
                        (column, open, close, backward) = (at, this, other, is_closing);
                        escaped = chars.backslashes_before(column) % 2 == 1;
                    }
                    // no bracket in the line: a preprocessor line then?
                    None if chars.at(hash) == '#' => conditional = Some(true),
                    None => return None,
                }
            }
        }
    }

    if let Some(mut forward) = conditional {
        if !whole_conditional {
            let word = chars.skip_blanks(chars.skip_blanks(0) + 1);
            if chars.has_at(word, "if") || chars.has_at(word, "el") {
                forward = true;
            } else if chars.has_at(word, "endif") {
                forward = false;
            } else {
                return None;
            }
        }
        let mut depth = 0;
        loop {
            if (forward && line == last) || (!forward && line == 0) {
                return None;
            }
            line = if forward { line + 1 } else { line - 1 };
            chars = Line::of(text, line);
            let hash = chars.skip_blanks(0);
            if chars.at(hash) != '#' {
                continue;
            }
            let found = || {
                Some(Match {
                    pos: text::line_start(text, line) + hash,
                    conditional: true,
                })
            };
            let word = chars.skip_blanks(hash + 1);
            if forward {
                if chars.has_at(word, "if") {
                    depth += 1;
                } else if chars.has_at(word, "el") {
                    if depth == 0 {
                        return found();
                    }
                } else if chars.has_at(word, "endif") {
                    if depth == 0 {
                        return found();
                    }
                    depth -= 1;
                }
            } else if chars.has_at(word, "if") {
                if depth == 0 {
                    return found();
                }
                depth -= 1;
            } else if whole_conditional && chars.has_at(word, "el") {
                if depth == 0 {
                    return found();
                }
            } else if chars.has_at(word, "endif") {
                depth += 1;
            }
        }
    }

    let at = |line: usize, column: usize| {
        Some(Match {
            pos: text::line_start(text, line) + column,
            conditional: false,
        })
    };

    // Whether the quotes of the line are looked at: unknown for a new line
    let mut quotes: Option<bool> = None;
    let mut in_quote = false;
    // whether the search started inside quotes: unknown until the first line
    // is read
    let mut started_in_quotes: Option<bool> = None;
    let mut depth = 0;
    let mut comment_start: Option<(usize, usize)> = None;
    let mut comment_column = if backward && comment.is_some() {
        chars.line_comment()
    } else {
        None
    };

    loop {
        // the next position
        if backward {
            if column == 0 {
                if line == 0 {
                    break;
                }
                line -= 1;
                chars = Line::of(text, line);
                column = chars.len();
                quotes = None;
                if comment.is_some() {
                    comment_column = chars.line_comment();
                }
            } else {
                column -= 1;
            }
        } else if chars.at(column) == '\0' {
            if line == last {
                break;
            }
            line += 1;
            chars = Line::of(text, line);
            column = 0;
            quotes = None;
        } else {
            column += 1;
        }

        if let Some(forward) = comment {
            // comments do not nest, and quotes in them are not looked at
            if forward {
                if chars.at(column) == '*' && chars.at(column + 1) == '/' {
                    return at(line, column + 1);
                }
            } else if column == 0 {
                continue;
            } else if chars.at(column - 1) == '/'
                && chars.at(column) == '*'
                && (column == 1 || chars.at(column - 2) != '*')
                && comment_column.is_none_or(|comment| column < comment)
            {
                depth += 1;
                comment_start = Some((line, column - 1));
            } else if chars.at(column - 1) == '*' && chars.at(column) == '/' {
                if depth > 0 {
                    let (line, column) = comment_start?;
                    return at(line, column);
                } else if column > 1
                    && chars.at(column - 2) == '/'
                    && comment_column.is_none_or(|comment| column <= comment)
                {
                    return at(line, column - 2);
                } else if ignore_comment_end {
                    continue;
                } else {
                    return None;
                }
            }
            continue;
        }

        // Brackets inside quotes are passed over, but only if the line has
        // an even number of quotes.
        let look_at_quotes = match quotes {
            Some(look) => look,
            None => {
                let mut count: i32 = -1;
                let mut at_start = count;
                let mut index = 0;
                while index < chars.len() {
                    if index == column + usize::from(backward) {
                        at_start = count & 1;
                    }
                    if chars.at(index) == '"'
                        && (index == 0
                            || chars.at(index - 1) != '\''
                            || chars.at(index + 1) != '\'')
                    {
                        count += 1;
                    }
                    if chars.at(index) == '\\' && chars.at(index + 1) != '\0' {
                        index += 1;
                    }
                    index += 1;
                }
                let mut look = count & 1 == 1;
                // an odd number: a string may go on from the line before,
                // or into the next
                if !look {
                    in_quote = false;
                    if chars.len() > 0 && chars.at(chars.len() - 1) == '\\' {
                        look = true;
                        if started_in_quotes.is_none() {
                            in_quote = true;
                            started_in_quotes = Some(true);
                        } else if backward {
                            in_quote = true;
                        }
                    }
                    if line > 0 {
                        let before = Line::of(text, line - 1);
                        if before.len() > 0 && before.at(before.len() - 1) == '\\' {
                            look = true;
                            if started_in_quotes.is_none() {
                                in_quote = at_start == 1;
                                if in_quote {
                                    started_in_quotes = Some(true);
                                }
                            } else if !backward {
                                in_quote = true;
                            }
                        }
                    }
                }
                quotes = Some(look);
                look
            }
        };
        if started_in_quotes.is_none() {
            started_in_quotes = Some(false);
        }

        let c = chars.at(column);
        match c {
            '\0' => {
                // the end of a line that does not end in a backslash ends
                // a quote
                if column == 0 || chars.at(column - 1) != '\\' {
                    in_quote = false;
                    started_in_quotes = Some(false);
                }
                continue;
            }
            '"' => {
                // a quote after an odd number of backslashes is none
                if look_at_quotes && chars.backslashes_before(column).is_multiple_of(2) {
                    in_quote = !in_quote;
                    started_in_quotes = Some(false);
                }
                continue;
            }
            // a character constant, `'x'` or `'\x'`, is passed over
            '\'' if open != '\'' && close != '\'' => {
                if backward {
                    if column > 1 {
                        if chars.at(column - 2) == '\'' {
                            column -= 2;
                            continue;
                        } else if chars.at(column - 2) == '\\'
                            && column > 2
                            && chars.at(column - 3) == '\''
                        {
                            column -= 3;
                            continue;
                        }
                    }
                } else if chars.at(column + 1) != '\0' {
                    if chars.at(column + 1) == '\\'
                        && chars.at(column + 2) != '\0'
                        && chars.at(column + 3) == '\''
                    {
                        column += 3;
                        continue;
                    } else if chars.at(column + 2) == '\'' {
                        column += 2;
                        continue;
                    }
                }
            }
            _ => {}
        }

        // a match outside quotes, or inside them if the search started there
        if (!in_quote || started_in_quotes == Some(true))
            && (c == open || c == close)
            && (chars.backslashes_before(column) % 2 == 1) == escaped
        {
            if c == open {
                depth += 1;
            } else {
                if depth == 0 {
                    return at(line, column);
                }
                depth -= 1;
            }
        }
    }

    if comment == Some(false) && depth > 0 {
        let (line, column) = comment_start?;
        return at(line, column);
    }
    None
}

/// `%`: the partner of the bracket, comment end or preprocessor line under
/// or after the cursor. `{count}%`: the line at `count` percent of the
/// buffer.
fn percent(cx: &MotionCx) -> Option<Target> {
    if cx.has_count {
        if cx.count > 100 {
            return None;
        }
        let lines = text::last_line(cx.buffer_text()) + 1;
        let line = (lines * cx.count).div_ceil(100).clamp(1, lines);
        return Some(in_line(cx, line - 1));
    }
    let found = find(cx, cx.pos, Seek::Partner, true)?;
    Some(target(found.pos, kind_of(&found, MotionKind::Inclusive)))
}

/// An Operator takes a preprocessor line it was sent to linewise.
fn kind_of(found: &Match, kind: MotionKind) -> MotionKind {
    if found.conditional {
        MotionKind::Linewise
    } else {
        kind
    }
}

/// The `}` after `from` that closes the block `from` is in.
pub(in crate::vim) fn block_end(cx: &MotionCx, from: usize) -> Option<usize> {
    find(cx, from, Seek::Unmatched('}'), true).map(|found| found.pos)
}

/// The closing bracket of `pair` (opening, closing) that ends the block
/// `from` is in, by the rule of `%`; `matchpairs` need not hold the pair.
pub(in crate::vim) fn closing(cx: &MotionCx, from: usize, pair: (char, char)) -> Option<usize> {
    find(cx, from, Seek::Closing(pair.0, pair.1), true).map(|found| found.pos)
}

/// `[(` and the like: the `count`th unmatched bracket, comment end or
/// conditional. If there are fewer, the outermost one found.
fn unmatched(cx: &MotionCx, what: char, forward: bool) -> Option<Target> {
    let seek = match what {
        '/' => Seek::Comment,
        '#' => Seek::Conditional,
        bracket => Seek::Unmatched(bracket),
    };
    let mut found = None;
    let mut pos = cx.pos;
    for _ in 0..cx.count {
        match find(cx, pos, seek, forward) {
            Some(next) => {
                pos = next.pos;
                found = Some(next);
            }
            None => break,
        }
    }
    let found = found?;
    Some(target(found.pos, kind_of(&found, MotionKind::Exclusive)))
}

/// `[m` `]m`: the start of the `count`th method before or after the cursor;
/// `[M` `]M`: the end. A method is a `{` `}` block inside the outermost
/// block, as in a Java class.
fn method(cx: &MotionCx, forward: bool, start: bool) -> Option<Target> {
    let bracket = if forward { '}' } else { '{' };
    let seek = Seek::Unmatched(bracket);

    // out of every block around the cursor
    let mut outermost = None;
    let mut inner = None;
    let mut pos = cx.pos;
    while let Some(found) = find(cx, pos, seek, forward) {
        inner = outermost;
        pos = found.pos;
        outermost = Some(pos);
    }

    // `[m` and `]M` look for the bracket of their own direction
    let same = (bracket == '{') == start;
    let mut remaining = cx.count;
    let mut walker = Walker::new(cx);
    let mut result = None;
    if let Some(inner) = inner {
        // the cursor was inside a method
        result = Some(inner);
        walker.pos = inner;
        if same {
            remaining -= 1;
        }
    }
    let mut failed = false;
    while remaining > 0 {
        loop {
            let step = if forward {
                walker.forward()
            } else {
                walker.backward()
            };
            if step == Step::Stuck {
                failed = result.is_none();
                remaining = 1;
                break;
            }
            let Some(c @ ('{' | '}')) = walker.char() else {
                continue;
            };
            if (c == bracket && same) || (remaining == 1 && !same) {
                // the start or end of the class, or the place to be
                outermost = Some(walker.pos);
                result = outermost;
                remaining = 1;
            } else if outermost.is_none() {
                // outside the class before, inside it now
                outermost = Some(walker.pos);
                result = outermost;
            } else {
                // the start or end of another method: on to its partner
                result = find(cx, walker.pos, seek, forward).map(|found| found.pos);
                match result {
                    Some(partner) => walker.pos = partner,
                    None => remaining = 1,
                }
            }
            break;
        }
        remaining -= 1;
    }
    if failed || (result.is_none() && outermost.is_some()) {
        return None;
    }
    Some(target(result?, MotionKind::Exclusive))
}
