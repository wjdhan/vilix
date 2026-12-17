//! The `modifiable` option: a buffer that has it off takes no change. A
//! command that changes text fails there before it does anything, with
//! E21; what it leaves behind is what the Oracle was seen to leave.

use helix_view::{
    document::Mode,
    options::{Opt, Value},
    Editor,
};

use super::{text, visual, visual_block, Cx, Refused, Region, RegionKind};

const E21: &str = "E21: Cannot make changes, 'modifiable' is off";

/// Whether the current buffer takes no change.
pub(super) fn is_off(editor: &Editor) -> bool {
    editor.option(Opt::Modifiable) == Value::Bool(false)
}

/// Where the cursor goes when an Operator is refused in Normal mode, if it
/// moves. `doubled` is whether the Operator was typed twice, as `cc`.
pub(super) fn start(cx: &Cx, region: &Region, how: Refused, doubled: bool) -> Option<usize> {
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    let text = doc.text().slice(..);
    let cursor = cx.cursor();
    match (region.kind, doubled) {
        (_, true) if how != Refused::AtStart => None,
        (_, true) => Some(text::first_nonblank(text, text::line_of(text, cursor))),
        (RegionKind::Charwise, false) => Some(region.start),
        // lines begin in the column vertical Motions aim for
        (RegionKind::Linewise, false) => {
            let tab_width = doc.tab_width();
            let column = cx
                .state
                .want_column
                .unwrap_or_else(|| text::column_of(text, cursor, tab_width));
            Some(text::at_column(
                text,
                region.lines(text).0,
                column,
                tab_width,
            ))
        }
    }
}

/// A command that changes text was typed where no change can be made.
/// `start` is where the region of an Operator begins in Normal mode.
pub(super) fn refuse(cx: &mut Cx, how: Refused, start: Option<usize>) {
    let mode = cx.helix.editor.mode;
    if mode.is_visual() {
        let (anchor, head) = (cx.state.visual_anchor, cx.cursor());
        let start = if mode == Mode::VisualBlock {
            // the upper left corner of the block, by screen columns
            visual_block::corner(cx)
        } else if mode == Mode::VisualLine && how == Refused::Put {
            cx.with_text(|t| text::line_start(t, text::line_of(t, anchor.min(head))))
        } else {
            anchor.min(head)
        };
        match how {
            Refused::Put => {
                if mode == Mode::VisualBlock {
                    visual_block::moved(cx.state, cx.helix.editor, start);
                } else {
                    visual::extend(cx.helix.editor, anchor, start);
                }
                let at = cx.with_text(|t| text::coords(t, start));
                let doc = helix_view::doc_mut!(cx.helix.editor);
                if mode == Mode::VisualBlock {
                    doc.marks.set_visual_block(at, at);
                } else {
                    doc.marks.set_visual(at, at, mode == Mode::VisualLine);
                }
                doc.change_marks = [Some(at), Some(at)];
            }
            Refused::AtStart | Refused::AtStartOrInLine | Refused::InPlace | Refused::Lines => {
                if mode == Mode::VisualBlock {
                    visual_block::unforce(cx);
                }
                visual::finish(cx);
                match how {
                    // also after the end of a line, where Visual mode
                    // had it
                    Refused::InPlace => {
                        let (view, doc) = helix_view::current!(cx.helix.editor);
                        doc.set_selection(view.id, helix_core::Selection::point(head));
                    }
                    Refused::Lines => {
                        let pos = cx.with_text(|t| {
                            let first = text::line_of(t, anchor.min(head));
                            if text::line_of(t, head) == first {
                                head
                            } else {
                                text::line_start(t, first)
                            }
                        });
                        cx.set_cursor(pos);
                    }
                    _ => cx.set_cursor(start),
                }
            }
        }
    } else {
        match how {
            Refused::Put => {
                let at = cx.with_text(|t| text::coords(t, cx.cursor()));
                helix_view::doc_mut!(cx.helix.editor).change_marks = [Some(at), Some(at)];
            }
            Refused::AtStart | Refused::AtStartOrInLine | Refused::Lines => {
                if let Some(start) = start {
                    cx.set_cursor(start);
                }
            }
            Refused::InPlace => {}
        }
    }
    cx.helix.editor.set_error(E21);
    cx.fail();
}

/// Insert mode is about to change the text. Where no change can be made
/// that fails with E21 and Insert mode goes on; says whether it failed.
pub(super) fn refuse_in_insert(editor: &mut Editor) -> bool {
    let off = is_off(editor);
    if off {
        editor.set_error(E21);
    }
    off
}

/// A command that starts Insert mode fails where no change can be made,
/// after it has moved the cursor.
pub(super) fn refuse_at(cx: &mut Cx) {
    cx.state.change = None;
    cx.helix.editor.set_error(E21);
    cx.fail();
}
