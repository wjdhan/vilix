use crate::compositor::{Component, Context};
use helix_core::unicode::{segmentation::UnicodeSegmentation, width::UnicodeWidthStr};
use helix_view::graphics::{Margin, Rect};
use helix_view::info::Info;
use tui::buffer::Buffer as Surface;
use tui::text::Text;
use tui::widgets::{Block, Paragraph, Widget};

/// The narrowest column of a box of two that still says what a key does.
const MIN_COLUMN: usize = 30;
/// The blanks between the two columns.
const GAP: usize = 3;

/// Only the presentation is clipped. Reserve the border and status lines.
/// Choices that do not fit in the rows are laid out in two columns where
/// the width holds two; if some still don't fit, spend the last visible
/// row on their count.
pub(super) fn render_hint(mut info: Info, area: Rect, surface: &mut Surface, cx: &mut Context) {
    let rows = area.height.saturating_sub(4);
    if rows == 0 {
        return;
    }
    if info.height > rows {
        // the border and the margin of the box
        let column = (usize::from(area.width.saturating_sub(4)).saturating_sub(GAP)) / 2;
        match two_columns(&info.text, usize::from(rows), column) {
            Some(text) => {
                info.height = text.lines().count() as u16;
                let width = text
                    .lines()
                    .map(str::width)
                    .fold(info.title.width(), usize::max);
                info.width = u16::try_from(width).unwrap_or(u16::MAX);
                info.text = text;
            }
            None => {
                let visible = usize::from(rows - 1);
                let end = info
                    .text
                    .split_inclusive('\n')
                    .take(visible)
                    .map(str::len)
                    .sum();
                info.text.truncate(end);
                let more =
                    crate::guidance::more(cx.editor.config().info_language, info.height - rows + 1);
                info.width = info.width.max(more.width() as u16);
                info.text.push_str(&more);
                info.height = rows;
            }
        }
    }
    info.render(area, surface, cx);
}

/// The lines of `text` in two columns of `column` cells, the first half
/// of them on the left, in at most `rows` rows. `None` where two columns
/// do not hold them all, or a column would be too narrow. A line longer
/// than its column ends in `…`.
fn two_columns(text: &str, rows: usize, column: usize) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    if column < MIN_COLUMN || lines.len() > rows * 2 {
        return None;
    }
    let fitted = |line: &str| -> String {
        if line.width() <= column {
            return line.to_string();
        }
        let mut cut = String::new();
        let mut remaining = column - 1; // leave room for the ellipsis
        for glyph in line.graphemes(true) {
            let width = glyph.width();
            if width > remaining {
                break;
            }
            cut.push_str(glyph);
            remaining -= width;
        }
        cut.push('…');
        cut
    };
    let half = lines.len().div_ceil(2);
    let left = lines[..half].iter().map(|line| fitted(line));
    let left_width = left.clone().map(|line| line.width()).max().unwrap_or(0);
    let mut out = String::new();
    for (row, left) in left.enumerate() {
        out.push_str(&left);
        if let Some(right) = lines.get(half + row) {
            out.push_str(&" ".repeat(left_width - left.width() + GAP));
            out.push_str(&fitted(right));
        }
        out.push('\n');
    }
    Some(out)
}

impl Component for Info {
    fn render(&mut self, viewport: Rect, surface: &mut Surface, cx: &mut Context) {
        let text_style = cx.editor.theme.get("ui.text.info");
        let popup_style = cx.editor.theme.get("ui.popup.info");

        // Anchor above both status lines, even for oversized command output.
        let available = viewport.clip_bottom(2);
        let width = self.width.saturating_add(4).min(available.width);
        let height = self.height.saturating_add(2).min(available.height);
        if width < 2 || height < 3 {
            return;
        }
        let area = Rect::new(
            available.right() - width,
            available.bottom() - height,
            width,
            height,
        );
        // Erase the start of any glyph straddling the left border, or the
        // terminal will skip the border as a continuation cell. A stored
        // glyph spans at most as many cells as it has bytes.
        let start = area
            .left()
            .saturating_sub(tui::buffer::SYMBOL_CAPACITY as u16);
        for y in area.top()..area.bottom() {
            for x in (start.max(surface.area.left())..area.left()).rev() {
                let cell = &mut surface[(x, y)];
                if cell.width() > usize::from(area.left() - x) {
                    cell.set_char(' ');
                    break;
                }
            }
        }
        surface.clear_with(area, popup_style);

        let block = Block::bordered()
            .title(self.title.as_ref())
            .border_style(popup_style);

        let margin = Margin::horizontal(1);
        let inner = block.inner(area).inner(margin);
        block.render(area, surface);

        Paragraph::new(&Text::from(self.text.as_str()))
            .style(text_style)
            .render(inner, surface);
    }
}
