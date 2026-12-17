//! Motions over characters, columns and lines:
//! `h l <BS> <Space> j k + - <CR> _ 0 ^ $ g_ | gg G go` and their key forms.

use helix_view::options::Opt;

use super::{in_line, lines_down, lines_up, option, target, Run};
use crate::vim::{text, Bindings, Motion, MotionCx, MotionKind, Target};

pub(super) fn register(bindings: &mut Bindings) {
    let motions: &[(&[&str], &str, Run)] = &[
        (&["h"], "Character left", |cx| left(cx, 'h')),
        (&["<Left>"], "Character left", |cx| left(cx, '<')),
        (&["<BS>", "<C-h>"], "Character left", |cx| left(cx, 'b')),
        (&["l"], "Character right", |cx| right(cx, 'l')),
        (&["<Right>"], "Character right", |cx| right(cx, '>')),
        (&["<Space>"], "Character right", |cx| right(cx, 's')),
        (&["j", "<Down>", "<C-j>", "<C-n>"], "Line down", down),
        (&["k", "<Up>", "<C-p>"], "Line up", up),
        (
            &["+", "<CR>", "<C-m>"],
            "Next line first nonblank",
            down_to_text,
        ),
        (&["-"], "Previous line first nonblank", up_to_text),
        (&["_"], "Count line first nonblank", line_text),
        (&["0", "<Home>"], "Line start", line_start),
        (&["^"], "First nonblank", line_text_start),
        (&["$", "<End>"], "Line end", line_end),
        (&["g_"], "Last nonblank on line", line_text_end),
        (&["|"], "Go to column", column),
        (&["gg", "<C-Home>"], "First line or count line", |cx| {
            line(cx, false)
        }),
        (&["G"], "Last line or count line", |cx| line(cx, true)),
        (&["<C-End>"], "End of last or count line", last_line_end),
        (&["go"], "Go to byte offset", byte),
    ];
    for &(paths, label, run) in motions {
        for &path in paths {
            bindings.motion(path, Motion::new(run));
            bindings.describe_normal(&[(path, label)]);
        }
    }
}

/// Whether the key with the `whichwrap` flag `key` moves to another line.
fn wraps(cx: &MotionCx, key: char) -> bool {
    option(cx, Opt::Whichwrap).contains(key)
}

/// With `virtualedit=all`, the cursor can move into a tab and beyond the
/// end of a line. Its document position identifies the grapheme, while its
/// desired screen column distinguishes the places inside it.
fn virtual_column(cx: &MotionCx, line: usize, column: usize, kind: MotionKind) -> Target {
    let end = text::line_end(cx.buffer_text(), line);
    let pos = if column >= text::column_of(cx.buffer_text(), end, cx.tab_width) {
        end
    } else {
        text::at_column(cx.buffer_text(), line, column, cx.tab_width)
    };
    Target {
        want_column: Some(column),
        ..target(pos, kind)
    }
}

/// The cursor moved `count` places along its line in virtual space, and how
/// many of them were left over: going left stops in the first column.
fn virtual_horizontal(cx: &MotionCx, forward: bool) -> (Target, usize) {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    // after `$` the cursor aims for the end of the line: it is where it is
    let mut column = if cx.want_column == usize::MAX {
        text::column_of(cx.buffer_text(), cx.pos, cx.tab_width)
    } else {
        cx.want_column
    };
    let cells: Vec<_> = text::cells(cx.buffer_text(), line, cx.tab_width).collect();
    let mut count = cx.count;
    while count != 0 {
        if !forward && column == 0 {
            break;
        }
        let at_column = if forward { column } else { column - 1 };
        let index = cells.partition_point(|&(_, start, width)| start + width <= at_column);
        match cells.get(index) {
            Some(&(pos, start, width)) if cx.text.char(pos) != '\t' => {
                column = if forward { start + width } else { start };
            }
            Some(_) => column = if forward { column + 1 } else { column - 1 },
            None if forward => {
                column = column.saturating_add(count);
                break;
            }
            None => {
                let end = cells.last().map_or(0, |&(_, start, width)| start + width);
                let steps = count.min(column - end);
                count -= steps;
                column -= steps;
                continue;
            }
        }
        count -= 1;
    }
    (
        virtual_column(cx, line, column, MotionKind::Exclusive),
        count,
    )
}

fn virtual_all(cx: &MotionCx) -> bool {
    cx.virtual_space == crate::vim::VirtualSpace::All
}

/// `count` characters left. A key `whichwrap` names goes on in the line
/// above.
fn left(cx: &MotionCx, key: char) -> Option<Target> {
    let wraps = wraps(cx, key);
    let mut pos = cx.pos;
    let mut count = cx.count;
    if virtual_all(cx) && !cx.operator {
        let (target, remaining) = virtual_horizontal(cx, false);
        let line = text::line_of(cx.buffer_text(), cx.pos);
        if remaining == 0 || !wraps || line == 0 {
            return Some(target);
        }
        // the first column is reached with places to go: on in the line above
        pos = text::line_start(cx.buffer_text(), line);
        count = remaining;
    }
    let deletes = matches!(cx.operator_char, Some('d' | 'c'));
    // the cursor of Visual mode can be on a line break
    let on_line_break = cx.editor.mode.is_visual() && cx.editor.options.selection != "old";
    let mut takes_line_break = false;
    for _ in 0..count {
        let line = text::line_of(cx.buffer_text(), pos);
        if pos > text::line_start(cx.buffer_text(), line) {
            pos = text::prev_char(cx.buffer_text(), pos);
        } else if wraps && line > 0 {
            // a delete takes the line break: it starts after the last
            // character of the line above
            takes_line_break = deletes && !text::is_empty_line(cx.buffer_text(), line - 1);
            pos = if takes_line_break || on_line_break {
                text::line_end(cx.buffer_text(), line - 1)
            } else {
                text::line_last_char(cx.buffer_text(), line - 1)
            };
        } else {
            break;
        }
    }
    Some(Target {
        // not moving at all fails, but only without an Operator
        failed: pos == cx.pos && !cx.operator,
        takes_line_break,
        ..target(pos, MotionKind::Exclusive)
    })
}

/// `count` characters right. A key `whichwrap` names goes on in the line
/// below, and the line break counts as a character for an Operator.
fn right(cx: &MotionCx, key: char) -> Option<Target> {
    if virtual_all(cx) && !cx.operator {
        return Some(virtual_horizontal(cx, true).0);
    }
    let wraps = wraps(cx, key);
    let last = text::last_line(cx.buffer_text());
    let mut pos = cx.pos;
    let mut inclusive = false;
    for _ in 0..cx.count {
        let line = text::line_of(cx.buffer_text(), pos);
        let end = text::line_end(cx.buffer_text(), line);
        let next = text::next_char(cx.buffer_text(), pos);
        if pos < end && (next < end || cx.virtual_space != crate::vim::VirtualSpace::None) {
            pos = next;
        } else if wraps && line < last {
            if cx.operator && !inclusive && pos < end {
                inclusive = true;
            } else {
                pos = text::line_start(cx.buffer_text(), line + 1);
                inclusive = false;
            }
        } else {
            // an Operator takes the last character of the line with it
            if cx.operator && !text::is_empty_line(cx.buffer_text(), line) {
                inclusive = true;
            }
            break;
        }
    }
    let kind = if inclusive {
        MotionKind::Inclusive
    } else {
        MotionKind::Exclusive
    };
    Some(Target {
        failed: pos == cx.pos && !cx.operator,
        ..target(pos, kind)
    })
}

/// `count` lines down or up, in the column vertical Motions aim for.
pub(super) fn vertical(cx: &MotionCx, down: bool) -> Option<Target> {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    let line = if down {
        lines_down(cx, line, cx.count)?
    } else {
        lines_up(cx, line, cx.count)?
    };
    if virtual_all(cx) {
        return Some(virtual_column(
            cx,
            line,
            cx.want_column,
            MotionKind::Linewise,
        ));
    }
    let pos = super::in_wanted_column(cx, line);
    Some(Target {
        want_column: Some(cx.want_column),
        ..target(pos, MotionKind::Linewise)
    })
}

fn down(cx: &MotionCx) -> Option<Target> {
    vertical(cx, true)
}

fn up(cx: &MotionCx) -> Option<Target> {
    vertical(cx, false)
}

fn text_start(cx: &MotionCx, line: usize, kind: MotionKind) -> Target {
    target(text::first_nonblank(cx.buffer_text(), line), kind)
}

/// `+`: `count` lines down, on the first character that is not a blank.
fn down_to_text(cx: &MotionCx) -> Option<Target> {
    let line = lines_down(cx, text::line_of(cx.buffer_text(), cx.pos), cx.count)?;
    Some(text_start(cx, line, MotionKind::Linewise))
}

/// `-`: `count` lines up, on the first character that is not a blank.
fn up_to_text(cx: &MotionCx) -> Option<Target> {
    let line = lines_up(cx, text::line_of(cx.buffer_text(), cx.pos), cx.count)?;
    Some(text_start(cx, line, MotionKind::Linewise))
}

/// `_`: `count - 1` lines down, on the first character that is not a blank.
fn line_text(cx: &MotionCx) -> Option<Target> {
    let from = text::line_of(cx.buffer_text(), cx.pos);
    let line = lines_down(cx, from, cx.count - 1)?;
    // A delete or a shift without `startofline` and a yank leave the cursor
    // in its column: the lines they take start there, which the mark `[`
    // shows.
    let keeps_column = match cx.operator_char {
        Some('d' | '<' | '>') => !cx.editor.options.startofline,
        Some('y') => true,
        _ => false,
    };
    if keeps_column && line == from {
        return Some(target(cx.pos, MotionKind::Linewise));
    }
    Some(text_start(cx, line, MotionKind::Linewise))
}

/// `0`: the first character of the line.
fn line_start(cx: &MotionCx) -> Option<Target> {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    Some(Target {
        want_column: Some(0),
        ..target(
            text::line_start(cx.buffer_text(), line),
            MotionKind::Exclusive,
        )
    })
}

/// `^`: the first character of the line that is not a blank.
fn line_text_start(cx: &MotionCx) -> Option<Target> {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    Some(text_start(cx, line, MotionKind::Exclusive))
}

fn end_of(cx: &MotionCx, line: usize) -> Target {
    if cx.editor.mode.is_visual() && cx.editor.options.selection != "old" {
        return Target {
            want_column: Some(usize::MAX),
            ..target(
                text::line_end(cx.buffer_text(), line),
                MotionKind::Inclusive,
            )
        };
    }
    if virtual_all(cx) {
        return target(
            text::line_last_char(cx.buffer_text(), line),
            MotionKind::Inclusive,
        );
    }
    Target {
        want_column: Some(usize::MAX),
        ..target(
            text::line_last_char(cx.buffer_text(), line),
            MotionKind::Inclusive,
        )
    }
}

/// `$`: the last character of the line `count - 1` lines down.
fn line_end(cx: &MotionCx) -> Option<Target> {
    let line = lines_down(cx, text::line_of(cx.buffer_text(), cx.pos), cx.count - 1)?;
    Some(end_of(cx, line))
}

/// `g_`: the last character that is not a blank of the line `count - 1`
/// lines down.
fn line_text_end(cx: &MotionCx) -> Option<Target> {
    let line = lines_down(cx, text::line_of(cx.buffer_text(), cx.pos), cx.count - 1)?;
    let start = text::line_start(cx.buffer_text(), line);
    let mut pos = text::line_last_char(cx.buffer_text(), line);
    while pos > start && matches!(cx.text.char(pos), ' ' | '\t') {
        pos = text::prev_char(cx.buffer_text(), pos);
    }
    Some(target(pos, MotionKind::Inclusive))
}

/// `|`: screen column `count` of the line. Vertical Motions then aim for
/// that column even where the line is shorter.
fn column(cx: &MotionCx) -> Option<Target> {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    let column = cx.count - 1;
    if virtual_all(cx) {
        return Some(virtual_column(cx, line, column, MotionKind::Exclusive));
    }
    Some(Target {
        want_column: Some(column),
        ..target(
            text::at_column(cx.buffer_text(), line, column, cx.tab_width),
            MotionKind::Exclusive,
        )
    })
}

/// The line a count names, or the first or last line of the buffer.
fn counted_line(cx: &MotionCx, last_by_default: bool) -> usize {
    let last = text::last_line(cx.buffer_text());
    if cx.has_count {
        (cx.count.max(1) - 1).min(last)
    } else if last_by_default {
        last
    } else {
        0
    }
}

/// `gg` and `G`: line `count`.
fn line(cx: &MotionCx, last_by_default: bool) -> Option<Target> {
    Some(in_line(cx, counted_line(cx, last_by_default)))
}

/// `<C-End>`: the last character of line `count`, by default the last line.
fn last_line_end(cx: &MotionCx) -> Option<Target> {
    Some(end_of(cx, counted_line(cx, true)))
}

/// `go`: byte `count` of the buffer.
fn byte(cx: &MotionCx) -> Option<Target> {
    let offset = cx.count - 1;
    if offset >= cx.text.len_bytes() {
        return Some(end_of_buffer(cx));
    }
    let pos = cx.buffer_text().floor(cx.text.byte_to_char(offset));
    Some(target(
        text::on_character(cx.buffer_text(), pos),
        MotionKind::Exclusive,
    ))
}

fn end_of_buffer(cx: &MotionCx) -> Target {
    Target {
        kind: MotionKind::Exclusive,
        ..end_of(cx, text::last_line(cx.buffer_text()))
    }
}
