//! Positions in a buffer as vim sees it: lines that end where their line
//! ending starts, and a last line that is the last one with a line ending.

use helix_core::{
    graphemes::{grapheme_width, tab_width_at},
    DocumentText,
};
use helix_stdx::rope::RopeSliceExt;

/// The index of the last line of the buffer. The empty line a rope has after
/// a final line ending is not a line of the buffer.
pub fn last_line<'a>(text: impl Into<DocumentText<'a>>) -> usize {
    let text = text.into();
    let lines = text.len_lines();
    if lines > 1 && text.line_to_char(lines - 1) == text.len_chars() {
        lines - 2
    } else {
        lines - 1
    }
}

/// The line of `pos`, which may be the position after the last line ending.
pub fn line_of<'a>(text: impl Into<DocumentText<'a>>, pos: usize) -> usize {
    let text = text.into();
    text.char_to_line(pos.min(text.len_chars()))
        .min(last_line(text))
}

pub fn line_start<'a>(text: impl Into<DocumentText<'a>>, line: usize) -> usize {
    let text = text.into();
    text.line_to_char(line)
}

/// The position after the last character of `line`: where its line ending
/// starts. The cursor rests here only in Insert mode.
pub fn line_end<'a>(text: impl Into<DocumentText<'a>>, line: usize) -> usize {
    let text = text.into();
    text.line_end(line)
}

pub fn is_empty_line<'a>(text: impl Into<DocumentText<'a>>, line: usize) -> bool {
    let text = text.into();
    line_start(text, line) == line_end(text, line)
}

/// The last character of `line`, or its start if it is empty.
pub fn line_last_char<'a>(text: impl Into<DocumentText<'a>>, line: usize) -> usize {
    let text = text.into();
    let (start, end) = (line_start(text, line), line_end(text, line));
    if start == end {
        start
    } else {
        text.prev(end).max(start)
    }
}

/// Line, from 0, and byte column of `pos`, as vim counts columns.
pub fn coords<'a>(text: impl Into<DocumentText<'a>>, pos: usize) -> (usize, usize) {
    let text = text.into();
    let line = line_of(text, pos);
    let pos = pos.clamp(line_start(text, line), line_end(text, line));
    (line, text.char_to_byte(pos) - text.line_to_byte(line))
}

/// The position in `line` at byte column `column`, at most the end of the
/// line.
pub fn at_coords<'a>(text: impl Into<DocumentText<'a>>, (line, column): (usize, usize)) -> usize {
    let text = text.into();
    let line = line.min(last_line(text));
    let byte = (text.line_to_byte(line) + column).min(text.len_bytes());
    text.byte_to_char(byte).min(line_end(text, line))
}

/// The first character of `line` that is not a blank, or its last character
/// if it holds only blanks.
pub fn first_nonblank<'a>(text: impl Into<DocumentText<'a>>, line: usize) -> usize {
    let text = text.into();
    let (start, end) = (line_start(text, line), line_end(text, line));
    (start..end)
        .find(|&pos| !matches!(text.char(pos), ' ' | '\t'))
        .unwrap_or_else(|| line_last_char(text, line))
}

/// Whether nothing but blanks is before `pos` in its line.
pub fn in_indent<'a>(text: impl Into<DocumentText<'a>>, pos: usize) -> bool {
    let text = text.into();
    let start = line_start(text, line_of(text, pos));
    (start..pos).all(|pos| matches!(text.char(pos), ' ' | '\t'))
}

/// `pos` moved to where the cursor may rest in Normal mode: on a character
/// of a line of the buffer.
pub fn on_character<'a>(text: impl Into<DocumentText<'a>>, pos: usize) -> usize {
    let text = text.into();
    let line = line_of(text, pos);
    pos.clamp(line_start(text, line), line_last_char(text, line))
}

/// The character after `pos`, at most the end of its line.
pub fn next_char<'a>(text: impl Into<DocumentText<'a>>, pos: usize) -> usize {
    let text = text.into();
    let end = line_end(text, line_of(text, pos));
    if pos >= end {
        end
    } else {
        text.next(pos).min(end)
    }
}

/// The character before `pos`, at least the start of its line.
pub fn prev_char<'a>(text: impl Into<DocumentText<'a>>, pos: usize) -> usize {
    let text = text.into();
    let start = line_start(text, line_of(text, pos));
    if pos <= start {
        start
    } else {
        text.prev(pos).max(start)
    }
}

pub(super) fn cell_width(
    grapheme: helix_core::RopeSlice,
    column: usize,
    tab_width: usize,
) -> usize {
    if grapheme == "\t" {
        tab_width_at(column, tab_width as u16)
    } else {
        let cluster = std::borrow::Cow::from(grapheme);
        if cluster.contains('\u{200d}')
            || cluster
                .chars()
                .any(|c| matches!(c, '\u{1f3fb}'..='\u{1f3ff}'))
        {
            // A joined emoji or a modified one fills one double-width cell pair.
            2
        } else {
            grapheme_width(&cluster)
        }
    }
}

/// The characters of `line` as (position, first screen column, width in
/// columns), counted from 0 in an unwrapped line.
pub fn cells<'a>(
    text: impl Into<DocumentText<'a>>,
    line: usize,
    tab_width: usize,
) -> impl Iterator<Item = (usize, usize, usize)> + 'a {
    let text = text.into();
    let (start, end) = (line_start(text, line), line_end(text, line));
    let mut column = 0;
    let mut at = start;
    text.slice(start..end).graphemes().map(move |grapheme| {
        let width = cell_width(grapheme, column, tab_width);
        let cell = (at, column, width);
        column += width;
        at += grapheme.len_chars();
        cell
    })
}

/// The screen column the cursor has on the character at `pos`: the last
/// column a tab fills, the first column of any other character.
pub fn column_of<'a>(text: impl Into<DocumentText<'a>>, pos: usize, tab_width: usize) -> usize {
    let text = text.into();
    let mut end = 0;
    for (at, column, width) in cells(text, line_of(text, pos), tab_width) {
        if pos <= at {
            return if text.char(at) == '\t' {
                column + width - 1
            } else {
                column
            };
        }
        end = column + width;
    }
    end
}

/// The character of `line` that fills screen column `column`, or the last
/// character of the line if it is shorter.
pub fn at_column<'a>(
    text: impl Into<DocumentText<'a>>,
    line: usize,
    column: usize,
    tab_width: usize,
) -> usize {
    at_wanted_column(text.into(), line, column, tab_width, false)
}

/// Like `at_column`, but when `past_end` is allowed a short line can put
/// the cursor just after its last character.
pub fn at_wanted_column(
    text: DocumentText,
    line: usize,
    column: usize,
    tab_width: usize,
    past_end: bool,
) -> usize {
    cells(text, line, tab_width)
        .find(|(_, start, width)| column < start + width)
        .map_or_else(
            || {
                if past_end {
                    line_end(text, line)
                } else {
                    line_last_char(text, line)
                }
            },
            |(at, ..)| at,
        )
}
