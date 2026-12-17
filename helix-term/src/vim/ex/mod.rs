//! Family `ex` (ticket 20): the Ex line. `:s` and `:g` are in
//! [`substitute`] and [`global`] (ticket 22).
//!
//! [`line`] reads and runs an Ex line: addresses, a name abbreviated as vim
//! allows ([`names`]), arguments, and `|` between commands. The commands
//! that take whole lines are in [`lines`] and [`shift`] (ticket 49), in
//! [`sort`], [`shell`] (`:!`, a filter and `:read`) and [`retab`]. Here are
//! the keys that open the command line.

pub mod global;
pub mod line;
pub mod lines;
pub mod names;
pub mod retab;
pub mod shell;
pub mod shift;
pub mod sort;
pub mod substitute;

use helix_view::document::Mode;

use super::{text, visual, Bindings, Command, Cx};
use crate::commands::{typed, MappableCommand};

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.normal(":", Command::new(command_line));
    bindings.visual(":", Command::new(visual_command_line));
    global::register(bindings);
    substitute::register(bindings);
}

/// `:`, and `{count}:`, which starts the line with the range of `count`
/// lines from the cursor down.
fn command_line(cx: &mut Cx) {
    keep_want_column(cx);
    let range = match cx.count.take() {
        None => return cx.inherited(&MappableCommand::command_mode),
        Some(0 | 1) => ".".to_string(),
        Some(count) => format!(".,.+{}", count - 1),
    };
    cx.helix.register = cx.register;
    typed::command_mode_with(cx.helix, range);
}

/// `:` in Visual mode: Visual mode ends, the cursor goes to the start of
/// what was selected, and the line starts with the range of the lines that
/// were selected.
fn visual_command_line(cx: &mut Cx) {
    leave_visual(cx);
    cx.helix.register = cx.register;
    typed::command_mode_with(cx.helix, "'<,'>".to_string());
}

/// Visual mode ends for a command line that starts with `'<,'>`: the
/// cursor goes to the start of what was selected.
pub(super) fn leave_visual(cx: &mut Cx) {
    let linewise = cx.helix.editor.mode == Mode::VisualLine;
    let block_corner =
        (cx.helix.editor.mode == Mode::VisualBlock).then(|| super::visual_block::corner(cx));
    let head = cx.cursor();
    let anchor = cx.state.visual_anchor;
    visual::finish(cx);
    let start = cx.with_text(|t| {
        let (anchor_line, head_line) = (text::line_of(t, anchor), text::line_of(t, head));
        if linewise && head_line >= anchor_line {
            Some(text::line_start(t, anchor_line))
        } else if !linewise && head > anchor {
            Some(anchor)
        } else {
            None
        }
    });
    // the column the cursor is left in is the one vertical Motions aim for
    cx.state.want_column = None;
    match block_corner.or(start) {
        Some(start) => cx.set_cursor(start),
        // The cursor of Visual mode can be after the last character of its
        // line, and the Oracle leaves it there: it is the column an Ex
        // command keeps and vertical Motions aim for, and the cursor is
        // put on a character only when it moves next.
        None if cx.with_text(|t| head == text::line_end(t, text::line_of(t, head))) => {
            let (view, doc) = helix_view::current!(cx.helix.editor);
            let t = doc.text().slice(..);
            let column = text::column_of(t, head, doc.tab_width());
            if head > text::line_start(t, text::line_of(t, head)) {
                doc.set_selection(view.id, helix_core::Selection::point(head));
                cx.state.want_column = Some(column);
            }
        }
        None => {}
    }
    cx.count = None;
    keep_want_column(cx);
}

/// Remembers the column vertical Motions aim for: it is the column an Ex
/// command keeps the cursor in when it goes to a line, and it stays what it
/// is then.
fn keep_want_column(cx: &mut Cx) {
    cx.helix.editor.ex.want_column = Some(cx.want_column());
}
