//! Normal and Visual commands that move a window rather than edit its buffer.

use super::{text, Bindings, Command, Cx};
use helix_view::{current, current_ref, options::Opt, view::Viewport};

#[derive(Clone, Copy)]
enum Distance {
    Line,
    Half,
    Page,
}

pub(super) fn register(b: &mut Bindings) {
    b.describe_normal(&[
        ("z^", "Show previous screen"),
        ("z+", "Show next screen"),
        ("zt", "Place cursor line at top"),
        ("z<CR>", "Top, first nonblank"),
        ("zz", "Center cursor line"),
        ("z.", "Center, first nonblank"),
        ("zb", "Place cursor line at bottom"),
        ("z-", "Bottom, first nonblank"),
        ("zH", "Scroll left half a screen"),
        ("zL", "Scroll right half a screen"),
        ("zs", "Place cursor at left edge"),
        ("ze", "Place cursor at right edge"),
        ("zh", "Scroll left by columns"),
        ("z<Left>", "Scroll left by columns"),
        ("zl", "Scroll right by columns"),
        ("z<Right>", "Scroll right by columns"),
    ]);
    let next_page = Command::new(|cx| scroll(cx, Distance::Page, true));
    let previous_page = Command::new(|cx| scroll(cx, Distance::Page, false));
    for key in ["<S-CR>", "<S-NL>", "<S-+>", "<S-Down>"] {
        b.normal(key, next_page);
    }
    for key in ["<S-->", "<S-Up>"] {
        b.normal(key, previous_page);
    }
    b.normal("z^", Command::new(|cx| align(cx, Align::Previous, true)));
    b.normal("z+", Command::new(|cx| align(cx, Align::Next, true)));
    for (key, command) in [
        ("<C-f>", next_page),
        ("<PageDown>", next_page),
        ("<C-b>", previous_page),
        ("<PageUp>", previous_page),
    ] {
        b.normal(key, command);
        b.visual(key, command);
    }
    for (key, run) in [
        (
            "<C-d>",
            (|cx| scroll(cx, Distance::Half, true)) as fn(&mut Cx),
        ),
        ("<C-u>", |cx| scroll(cx, Distance::Half, false)),
        ("<C-e>", |cx| scroll(cx, Distance::Line, true)),
        ("<C-y>", |cx| scroll(cx, Distance::Line, false)),
        ("zt", |cx| align(cx, Align::Top, false)),
        ("z<CR>", |cx| align(cx, Align::Top, true)),
        ("zz", |cx| align(cx, Align::Center, false)),
        ("z.", |cx| align(cx, Align::Center, true)),
        ("zb", |cx| align(cx, Align::Bottom, false)),
        ("z-", |cx| align(cx, Align::Bottom, true)),
        ("zH", |cx| sideways(cx, Side::Half, false)),
        ("zL", |cx| sideways(cx, Side::Half, true)),
        ("zs", |cx| sideways(cx, Side::Edge, false)),
        ("ze", |cx| sideways(cx, Side::Edge, true)),
    ] {
        b.normal(key, Command::new(run));
        b.visual(key, Command::new(run));
    }
    for (key, right) in [
        ("h", false),
        ("<Left>", false),
        ("l", true),
        ("<Right>", true),
    ] {
        let command = Command::new(if right {
            |cx| sideways(cx, Side::Column, true)
        } else {
            |cx| sideways(cx, Side::Column, false)
        });
        b.normal(&format!("z{key}"), command);
        b.visual(&format!("z{key}"), command);
        b.normal_with_count("z", key, command);
        b.visual_with_count("z", key, command);
    }
}

fn scrolloff(cx: &Cx) -> usize {
    i64::try_from(cx.helix.editor.option(Opt::Scrolloff))
        .unwrap_or(0)
        .max(0) as usize
}

/// Scrolling moves the active end, not the opposite corner of a selection.
fn move_head(cx: &mut Cx, pos: usize, want: Option<usize>) {
    cx.state.want_column = want;
    match cx.helix.editor.mode {
        helix_view::document::Mode::VisualBlock => {
            super::visual_block::moved(cx.state, cx.helix.editor, pos)
        }
        mode if mode.is_visual() => {
            super::visual::extend(cx.helix.editor, cx.state.visual_anchor, pos)
        }
        _ => super::set_cursor(cx.helix.editor, pos),
    }
}

/// Commit both halves of an explicit placement together. A following motion
/// can then start from exactly the viewport this command established.
fn place(cx: &mut Cx, top: usize, pos: usize, want: Option<usize>) {
    move_head(cx, pos, want);
    let (view, doc) = current!(cx.helix.editor);
    let mut offset = doc.view_offset(view.id);
    offset.anchor = doc.text().line_to_char(top);
    offset.vertical_offset = 0;
    doc.set_view_offset(view.id, offset);
    view.retain_topline(doc);
}

fn cursor_bounds(layout: &Viewport, top: usize, margin: usize) -> (usize, usize) {
    let bottom = layout.bottom(top);
    let center = layout
        .advance(top, (layout.height - 1) / 2, true)
        .min(bottom);
    let lo = if top == 0 {
        top
    } else {
        layout
            .advance(top, margin.min((layout.height - 1) / 2), true)
            .min(center)
    };
    let hi = if bottom == layout.last {
        bottom
    } else {
        layout
            .advance(bottom, margin.min(layout.height / 2), false)
            .max(center)
    };
    (lo, hi)
}

fn scroll(cx: &mut Cx, distance: Distance, forward: bool) {
    if !scrolled(cx, distance, forward) && !matches!(distance, Distance::Line) {
        cx.state.typeahead.clear();
    }
}

/// Scrolls one page from Insert mode, as `<PageDown>` and `<PageUp>` do
/// there. Whether the window or the cursor moved.
pub(super) fn page(cx: &mut Cx, forward: bool) -> bool {
    scrolled(cx, Distance::Page, forward)
}

/// `CTRL-X CTRL-E` and `CTRL-X CTRL-Y` of Insert mode: scrolls the window
/// one line, unless the cursor would have to move for it.
pub(super) fn line_in_insert(cx: &mut Cx, forward: bool) {
    let margin = scrolloff(cx);
    let cursor = cx.cursor();
    let (view, doc) = current!(cx.helix.editor);
    let geometry = view.viewport(doc);
    let text = doc.text().slice(..);
    let line = text::line_of(text, cursor);
    let old = text::line_of(text, doc.view_offset(view.id).anchor);
    let top = if forward {
        (old + 1).min(geometry.last)
    } else {
        old.saturating_sub(1)
    };
    let (lo, hi) = cursor_bounds(&geometry, top, margin);
    drop(geometry);
    if top == old || line < lo || line > hi {
        return;
    }
    let mut offset = doc.view_offset(view.id);
    offset.anchor = doc.text().line_to_char(top);
    offset.vertical_offset = 0;
    doc.set_view_offset(view.id, offset);
    view.retain_topline(doc);
}

/// Scrolls the window. Whether the window or the cursor moved.
fn scrolled(cx: &mut Cx, distance: Distance, forward: bool) -> bool {
    let margin = scrolloff(cx);
    let count = cx.count1();
    let want = cx.want_column();
    let cursor = cx.cursor();
    let sol = cx.helix.editor.options.startofline;
    let past_end = cx.helix.editor.mode.is_visual() && cx.helix.editor.options.selection != "old";
    let (view, doc) = current!(cx.helix.editor);
    let height = view.inner_height().max(1);
    if matches!(distance, Distance::Half) && cx.count.is_some() {
        view.options
            .set(Opt::Scroll, (count.min(height) as i64).into());
    }
    let geometry = view.viewport(doc);
    let text = doc.text().slice(..);
    let line = text::line_of(text, cursor);
    let old = text::line_of(text, doc.view_offset(view.id).anchor);
    let shift = |line: usize, n: usize| {
        if forward {
            line.saturating_add(n).min(geometry.last)
        } else {
            line.saturating_sub(n)
        }
    };
    let mut desired = want;
    let (top, mut target) = match distance {
        Distance::Line => (shift(old, count), line),
        Distance::Page => {
            let edge = if forward {
                geometry.bottom(old) == geometry.last
            } else {
                old == 0
            };
            let step = if edge {
                height
            } else {
                height.saturating_sub(2).max(1)
            };
            let rows = count.saturating_mul(step);
            let top = geometry.advance(old, rows, forward);
            if forward && top >= line && geometry.rows(top) > 1 && top < geometry.last {
                // If the page boundary cuts a wrapped line, the window starts
                // at its beginning but the cursor lands in its visible part.
                let cut = rows
                    .saturating_sub(geometry.distance(old, top, rows))
                    .min(geometry.rows(top) - 1);
                let width = usize::from(view.inner_width(doc)).max(1);
                if want != usize::MAX {
                    // A cut row has three leading continuation cells. The
                    // first usable occurrence of the goal column may thus
                    // be on the following row (clamped at line end).
                    let column = want % width;
                    let row = cut + usize::from(cut != 0 && column < 3);
                    desired = desired.max(row * width + column);
                }
            }
            (
                top,
                if top == old {
                    geometry.visible_line(line)
                } else if forward {
                    top
                } else {
                    geometry.bottom(top)
                },
            )
        }
        Distance::Half => {
            let amount = match view.options.values.scroll {
                0 => (height / 2).max(1),
                n => (n as usize).min(height),
            };
            let top = geometry.advance(old, amount, forward);
            let top = if forward {
                top.min(geometry.ending_at(geometry.last).max(old))
            } else {
                top
            };
            if doc.wrap()
                && (geometry.rows(line) > 1
                    || geometry.distance(line, shift(line, amount), amount.saturating_add(1))
                        > amount)
            {
                let moved = geometry.distance(old, top, amount);
                let rows = if old != top
                    && moved < amount
                    && top != 0
                    && top != geometry.ending_at(geometry.last)
                {
                    amount - 1
                } else {
                    amount
                };
                let next = geometry.move_rows(
                    cursor,
                    if forward {
                        rows as isize
                    } else {
                        -(rows as isize)
                    },
                    want,
                );
                let next = text::on_character(text, next);
                desired = text::column_of(text, next, doc.tab_width());
                (top, text::line_of(text, next))
            } else {
                (top, shift(line, amount))
            }
        }
    };
    let (lo, hi) = cursor_bounds(&geometry, top, margin);
    target = target.clamp(lo, hi);
    let moved = old != top || line != target;
    let indent = moved && sol && !matches!(distance, Distance::Line);
    let pos = if indent {
        text::first_nonblank(text, target)
    } else if line == target && desired == want {
        cursor
    } else {
        text::at_wanted_column(
            doc.buffer_text(),
            target,
            desired,
            doc.tab_width(),
            past_end,
        )
    };
    drop(geometry);
    place(cx, top, pos, (!indent).then_some(desired));
    moved
}

#[derive(Clone, Copy)]
enum Align {
    Top,
    Center,
    Bottom,
    Next,
    Previous,
}

fn align(cx: &mut Cx, alignment: Align, indent: bool) {
    if cx.count.is_some() {
        super::jumps::set_pcmark(cx.helix.editor);
    }
    let margin = scrolloff(cx);
    let cursor = cx.cursor();
    {
        // as in vim, a later change of the window height goes by where the
        // cursor line was before this command
        let (view, doc) = current!(cx.helix.editor);
        view.capture_fraction(doc);
    }
    let (view, doc) = current_ref!(cx.helix.editor);
    let layout = view.viewport(doc);
    let text = doc.text().slice(..);
    let from = text::line_of(text, cursor);
    let old = text::line_of(text, doc.view_offset(view.id).anchor);
    let mut line = cx.count.map_or(from, |n| (n - 1).min(layout.last));
    let bottom_top =
        |line| layout.ending_at(layout.advance(line, margin.min(layout.height / 2), true));
    match alignment {
        Align::Next if cx.count.is_none() => line = (layout.bottom(old) + 1).min(layout.last),
        Align::Previous => {
            line = if cx.count.is_none() {
                old.saturating_sub(1)
            } else if margin >= layout.height / 2 {
                layout
                    .before(line, layout.height / 2)
                    .min(layout.ending_at(layout.last))
            } else {
                bottom_top(line)
            }
        }
        _ => {}
    }
    let top = match alignment {
        Align::Center => layout.center(line),
        _ if margin >= layout.height / 2 => layout.center(line).min(layout.ending_at(layout.last)),
        Align::Bottom | Align::Previous => bottom_top(line),
        Align::Top | Align::Next => layout.advance(line, margin, false),
    };
    let pos = if indent {
        text::first_nonblank(text, line)
    } else {
        let byte = text.char_to_byte(cursor) - text.line_to_byte(from);
        let limit =
            if cx.helix.editor.mode.is_visual() && cx.helix.editor.options.selection != "old" {
                text::line_end(text, line)
            } else {
                text::line_last_char(text, line)
            };
        text.byte_to_char((text.line_to_byte(line) + byte).min(text.char_to_byte(limit)))
    };
    drop(layout);
    place(
        cx,
        top,
        pos,
        if indent { None } else { cx.state.want_column },
    );
}

#[derive(Clone, Copy)]
enum Side {
    Column,
    Half,
    Edge,
    Middle,
}

/// `:align-view-middle`: the window is scrolled sideways until the cursor
/// is in its middle column, or as near to it as the line allows. With
/// `wrap` on there is nothing to scroll.
pub(super) fn middle(cx: &mut Cx) {
    sideways(cx, Side::Middle, false);
}

fn sideways(cx: &mut Cx, side: Side, right: bool) {
    let cursor = cx.cursor();
    let (view, doc) = current_ref!(cx.helix.editor);
    if doc.wrap() {
        return;
    }
    let text = doc.text().slice(..);
    let line = text::line_of(text, cursor);
    let tab = doc.tab_width();
    let width = usize::from(view.inner_width(doc)).max(1);
    let margin = (view.options.values.sidescrolloff.max(0) as usize).min((width - 1) / 2);
    let count = cx
        .count1()
        .saturating_mul(cx.inner_count.unwrap_or(1).max(1));
    let old = doc.view_offset(view.id).horizontal_offset;
    let span = |pos| {
        text::cells(text, line, tab)
            .find(|&(at, _, _)| at == pos)
            .map_or((0, 0), |(_, col, w)| (col, col + w - 1))
    };
    let (start, end) = span(cursor);
    let mut left = match side {
        Side::Edge if right => (end + 1 + margin).saturating_sub(width),
        Side::Edge => start.saturating_sub(margin),
        Side::Middle => start.saturating_sub(width / 2),
        _ => {
            let n = if matches!(side, Side::Half) {
                count.saturating_mul(usize::from(view.area.width) / 2)
            } else {
                count
            };
            if right {
                old.saturating_add(n)
            } else {
                old.saturating_sub(n)
            }
        }
    };
    if old == left {
        return;
    }
    let drawn = text::column_of(text, cursor, tab);
    let preferred = drawn.clamp(
        left.saturating_add(margin),
        left.saturating_add(width - 1 - margin),
    );
    let mut pos = text::at_column(text, line, preferred, tab);
    let (first, last) = span(pos);
    if first < left {
        let next = text::next_char(text, pos);
        if next < text::line_end(text, line) {
            pos = next
        } else {
            left = first
        }
    } else if last >= left.saturating_add(width) {
        pos = text::prev_char(text, pos);
    }
    let (view, doc) = current!(cx.helix.editor);
    let mut offset = doc.view_offset(view.id);
    offset.horizontal_offset = left;
    doc.set_view_offset(view.id, offset);
    if cursor != pos {
        move_head(cx, pos, None);
    }
}
