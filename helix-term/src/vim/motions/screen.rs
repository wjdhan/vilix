//! Motions that depend on what the window shows: `H M L` go to a line of
//! the window, `gj gk g0 g^ g$ gm` move by the screen lines a wrapped line
//! takes, and `gM` goes to a share of the width of the line.

use helix_view::options::Opt;

use super::{flag, in_line, lines::vertical, number, target, Run};
use crate::vim::{text, Bindings, Motion, MotionCx, MotionKind, Target};

pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("H", "Top screen line"),
        ("M", "Middle screen line"),
        ("L", "Bottom screen line"),
        ("gj", "Screen line down"),
        ("g<Down>", "Screen line down"),
        ("gk", "Screen line up"),
        ("g<Up>", "Screen line up"),
        ("g0", "Start of screen line"),
        ("g<Home>", "Start of screen line"),
        ("g^", "First nonblank on screen line"),
        ("gm", "Middle screen column"),
        ("g$", "End of screen line"),
        ("g<End>", "Last nonblank on screen line"),
        ("gM", "Middle or percentage of line"),
    ]);
    let motions: &[(&str, Run)] = &[
        ("H", top),
        ("M", middle),
        ("L", bottom),
        ("gj", |cx| screen_lines(cx, true)),
        ("g<Down>", |cx| screen_lines(cx, true)),
        ("gk", |cx| screen_lines(cx, false)),
        ("g<Up>", |cx| screen_lines(cx, false)),
        ("g0", |cx| screen_line_start(cx, Start::Column)),
        ("g<Home>", |cx| screen_line_start(cx, Start::Column)),
        ("g^", |cx| screen_line_start(cx, Start::Text)),
        ("gm", |cx| screen_line_start(cx, Start::Middle)),
        ("g$", |cx| screen_line_end(cx, false)),
        ("g<End>", |cx| screen_line_end(cx, true)),
        ("gM", line_share),
    ];
    for (keys, run) in motions {
        bindings.motion(keys, Motion::new(*run));
    }
}

/// The part of the buffer the current window shows.
struct Window {
    /// The first line shown.
    top: usize,
    /// The screen lines of the window.
    height: usize,
    /// The columns of the window that show text.
    width: usize,
    /// The first column shown of a line that is not wrapped.
    left: usize,
    wrap: bool,
}

/// Physical extent of a single displayed line (before wrapping).
fn extent(cx: &MotionCx, line: usize) -> (usize, usize) {
    crate::vim::fold::closed_at(cx.editor, line).unwrap_or((line, line))
}

impl Window {
    fn of(cx: &MotionCx) -> Window {
        let (view, doc) = helix_view::current_ref!(cx.editor);
        let offset = doc.view_offset(view.id);
        Window {
            top: text::line_of(cx.buffer_text(), offset.anchor),
            height: view.inner_height().max(1),
            width: usize::from(view.inner_width(doc)).max(1),
            left: offset.horizontal_offset,
            wrap: flag(cx, Opt::Wrap),
        }
    }

    /// The screen lines `line` takes.
    fn rows(&self, cx: &MotionCx, line: usize) -> usize {
        if self.wrap && crate::vim::fold::closed_at(cx.editor, line).is_none() {
            line_width(cx, line).div_ceil(self.width).max(1)
        } else {
            1
        }
    }

    /// The line after the last one shown in full, and the screen lines of
    /// the window below the end of the buffer.
    fn bottom(&self, cx: &MotionCx) -> (usize, usize) {
        let last = text::last_line(cx.buffer_text());
        let mut used = 0;
        let mut line = self.top;
        while line <= last {
            let rows = self.rows(cx, line);
            if used + rows > self.height {
                return (line.max(self.top + 1), 0);
            }
            used += rows;
            line = extent(cx, line).1 + 1;
        }
        (line, self.height - used)
    }

    /// `line` moved away from the edges of the window as `scrolloff` asks,
    /// where the window can scroll.
    fn inside(&self, cx: &MotionCx, line: usize) -> usize {
        let (bottom, _) = self.bottom(cx);
        let scrolloff = number(cx, Opt::Scrolloff).min((self.height - 1) / 2);
        let first = if self.top == 0 {
            0
        } else {
            self.top + scrolloff
        };
        let last = if bottom > text::last_line(cx.buffer_text()) {
            bottom - 1
        } else {
            (bottom - 1).saturating_sub(scrolloff)
        };
        line.clamp(first.min(last), last)
    }
}

/// The screen columns `line` takes when it is not wrapped.
fn line_width(cx: &MotionCx, line: usize) -> usize {
    text::column_of(
        cx.buffer_text(),
        text::line_end(cx.buffer_text(), line),
        cx.tab_width,
    )
}

/// The line of the window a Motion asked for: an Operator takes it as it
/// is, the cursor keeps the distance `scrolloff` asks for.
fn window_line(cx: &MotionCx, window: &Window, line: usize) -> Option<Target> {
    let line = line.min(text::last_line(cx.buffer_text()));
    let line = if cx.operator {
        line
    } else {
        window.inside(cx, line)
    };
    Some(in_line(cx, line))
}

/// `H`: line `count` from the top of the window.
fn top(cx: &MotionCx) -> Option<Target> {
    let window = Window::of(cx);
    let (bottom, _) = window.bottom(cx);
    let line = (window.top + cx.count - 1).min(bottom - 1);
    window_line(cx, &window, line)
}

/// `L`: line `count` from the bottom of the window.
fn bottom(cx: &MotionCx) -> Option<Target> {
    let window = Window::of(cx);
    let (bottom, _) = window.bottom(cx);
    let line = (bottom - 1).saturating_sub(cx.count - 1).max(window.top);
    window_line(cx, &window, line)
}

/// `M`: the line in the middle of the text the window shows.
fn middle(cx: &MotionCx) -> Option<Target> {
    let window = Window::of(cx);
    let (_, empty) = window.bottom(cx);
    let half = (window.height - empty).div_ceil(2);
    let last = text::last_line(cx.buffer_text());
    let mut used = 0;
    let mut line = window.top;
    while line < last {
        used += window.rows(cx, line);
        if used >= half {
            break;
        }
        line = (extent(cx, line).1 + 1).min(last);
    }
    if line > window.top && used > window.height {
        line -= 1;
    }
    window_line(cx, &window, line)
}

/// `gj` and `gk`: `count` screen lines down or up, in the same screen
/// column. Without `wrap` they are `j` and `k`.
fn screen_lines(cx: &MotionCx, down: bool) -> Option<Target> {
    let window = Window::of(cx);
    if !window.wrap {
        return vertical(cx, down);
    }
    let width = window.width;
    let last = text::last_line(cx.buffer_text());
    let mut line = text::line_of(cx.buffer_text(), cx.pos);
    // the columns the screen lines of `line` take together
    let span = |line| window.rows(cx, line) * width;

    // At the end of a line the cursor sticks to the last column of the
    // screen, not to the last character of the line.
    let at_end = cx.want_column == usize::MAX;
    let mut want = if at_end {
        let column = text::column_of(cx.buffer_text(), cx.pos, cx.tab_width);
        column / width * width + width - 1
    } else {
        cx.want_column.min(span(line) - 1)
    };

    let mut failed = false;
    for _ in 0..cx.count {
        if down {
            if want + width < span(line) {
                want += width;
            } else if extent(cx, line).1 >= last {
                failed = true;
                break;
            } else {
                line = extent(cx, line).1 + 1;
                want %= width;
            }
        } else if want >= width {
            want -= width;
        } else if extent(cx, line).0 == 0 {
            failed = true;
            break;
        } else {
            line = extent(cx, extent(cx, line).0 - 1).0;
            want += span(line) - width;
        }
    }
    Some(Target {
        want_column: Some(if at_end { usize::MAX } else { want }),
        failed,
        ..target(
            text::at_column(cx.buffer_text(), line, want, cx.tab_width),
            if at_end {
                MotionKind::Inclusive
            } else {
                MotionKind::Exclusive
            },
        )
    })
}

/// The first column of the screen line the cursor is in.
fn screen_line_column(cx: &MotionCx, window: &Window) -> usize {
    if window.wrap {
        let column = text::column_of(cx.buffer_text(), cx.pos, cx.tab_width);
        column / window.width * window.width
    } else {
        window.left
    }
}

enum Start {
    /// `g0`: the first column.
    Column,
    /// `g^`: the first character from there that is not a blank.
    Text,
    /// `gm`: half the width of the window further.
    Middle,
}

/// `g0`, `g^` and `gm`: from the first character of the screen line.
fn screen_line_start(cx: &MotionCx, start: Start) -> Option<Target> {
    let window = Window::of(cx);
    let line = text::line_of(cx.buffer_text(), cx.pos);
    let mut column = screen_line_column(cx, &window);
    if matches!(start, Start::Middle) {
        column += window.width / 2;
    }
    let mut pos = text::at_column(cx.buffer_text(), line, column, cx.tab_width);
    if matches!(start, Start::Text) {
        let last = text::line_last_char(cx.buffer_text(), line);
        while pos < last && matches!(cx.text.char(pos), ' ' | '\t') {
            pos = text::next_char(cx.buffer_text(), pos);
        }
    }
    Some(target(pos, MotionKind::Exclusive))
}

/// `g$`: the last character of the screen line, `count - 1` screen lines
/// down. `g<End>`: the last one that is not a blank.
fn screen_line_end(cx: &MotionCx, nonblank: bool) -> Option<Target> {
    let window = Window::of(cx);
    let mut line = text::line_of(cx.buffer_text(), cx.pos);
    let mut found;
    if window.wrap && cx.count > 1 {
        // as `gj` from the end of the screen line
        let down = MotionCx {
            count: cx.count - 1,
            want_column: usize::MAX,
            ..cx.clone()
        };
        found = screen_lines(&down, true)?;
    } else {
        let mut failed = false;
        if cx.count > 1 {
            let last = text::last_line(cx.buffer_text());
            failed = line == last;
            line = (line + cx.count - 1).min(last);
        }
        let column = screen_line_column(cx, &window) + window.width - 1;
        let mut pos = text::at_column(cx.buffer_text(), line, column, cx.tab_width);
        // a wide character that does not fit is on the next screen line
        if text::column_of(
            cx.buffer_text(),
            text::next_char(cx.buffer_text(), pos),
            cx.tab_width,
        ) > column + 1
            && cx.text.get_char(pos) != Some('\t')
            && pos > text::line_start(cx.buffer_text(), line)
        {
            pos = text::prev_char(cx.buffer_text(), pos);
        }
        found = Target {
            failed,
            ..target(pos, MotionKind::Inclusive)
        };
    }
    if nonblank {
        let start = text::line_start(cx.buffer_text(), text::line_of(cx.buffer_text(), found.pos));
        while found.pos > start && matches!(cx.text.char(found.pos), ' ' | '\t') {
            found.pos = text::prev_char(cx.buffer_text(), found.pos);
        }
    }
    Some(found)
}

/// `gM`: the character at half the width of the line, or at `count`
/// percent of it.
fn line_share(cx: &MotionCx) -> Option<Target> {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    let width = line_width(cx, line);
    let column = if cx.has_count && cx.count <= 100 {
        width * cx.count / 100
    } else {
        width / 2
    };
    Some(target(
        text::at_column(cx.buffer_text(), line, column, cx.tab_width),
        MotionKind::Exclusive,
    ))
}
