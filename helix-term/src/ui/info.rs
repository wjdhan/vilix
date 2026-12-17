use crate::compositor::{Component, Context};
use helix_core::unicode::width::{UnicodeWidthChar, UnicodeWidthStr};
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
                info.width = text.lines().map(|line| line.width()).max().unwrap_or(0) as u16;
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
                info.text
                    .push_str(&format!("… {} more", info.height - rows + 1));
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
        for c in line.chars() {
            if cut.width() + c.width().unwrap_or(0) + 1 > column {
                break;
            }
            cut.push(c);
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

        // Calculate the area of the terminal to modify. Because we want to
        // render at the bottom right, we use the viewport's width and height
        // which evaluate to the most bottom right coordinate.
        let width = self.width + 2 + 2; // +2 for border, +2 for margin
        let height = self.height + 2; // +2 for border
        let area = viewport.intersection(Rect::new(
            viewport.width.saturating_sub(width),
            viewport.height.saturating_sub(height + 2), // +2 for statusline
            width,
            height,
        ));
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
