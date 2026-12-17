//! Family `registers` (ticket 09): Registers, delete, change, yank and put.
//!
//! - `d`, `c` and `y` with a Motion or doubled, and the commands that are one
//!   of them with a fixed Motion: `x` `<Del>` `X` `D` `C` `Y` `s` `S`.
//! - `p` `P` `gp` `gP` `]p` `[p` `]P` `[P`, for charwise, linewise and
//!   blockwise text.
//! - The marks `[` and `]` these commands and an undo leave.
//! - `:registers` and `:display`.
//!
//! Which register a yank or a delete writes, and what a put reads, is decided
//! by [`helix_view::register::Registers`].

use helix_core::{unicode::segmentation::UnicodeSegmentation, RopeSlice, Tendril, Transaction};
use helix_view::{
    options::{Opt, Value},
    register::{self, Content, RegisterKind},
    Editor,
};

use super::{insert, text, Bindings, Command, Cx, Operator, Refused, Region, RegionKind};

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("]p", "Put after, adjust indent"),
        ("[p", "Put before, adjust indent"),
        ("[P", "Put before, adjust indent"),
        ("]P", "Put before, adjust indent"),
        ("gp", "Put after, cursor past text"),
        ("gP", "Put before, cursor past text"),
    ]);
    bindings.operator(
        "d",
        Some("Delete lines"),
        Operator {
            refused: Some(Refused::AtStartOrInLine),
            ..Operator::change(delete)
        },
    );
    bindings.operator("c", Some("Change lines"), Operator::change(change));
    bindings.operator("y", Some("Yank lines"), Operator::new(yank));

    bindings.normal("x", Command::change(delete_characters));
    bindings.normal(
        "<Del>",
        Command::change(|cx| {
            cx.register = None;
            delete_characters(cx);
        }),
    );
    bindings.normal("X", Command::change(delete_characters_before));
    bindings.normal("D", Command::change(delete_to_line_end));
    bindings.normal("C", Command::change(change_to_line_end));
    bindings.normal("Y", Command::new(yank_to_line_end));
    bindings.normal("s", Command::change(substitute_characters));
    bindings.normal("S", Command::change(substitute_lines));

    bindings.normal("p", Command::change(|cx| put(cx, AFTER)).put());
    bindings.normal("P", Command::change(|cx| put(cx, BEFORE)).put());
    bindings.normal(
        "gp",
        Command::change(|cx| put(cx, AFTER.cursor_after())).put(),
    );
    bindings.normal(
        "gP",
        Command::change(|cx| put(cx, BEFORE.cursor_after())).put(),
    );
    bindings.normal("]p", Command::change(|cx| put(cx, AFTER.indented())).put());
    bindings.normal("[p", Command::change(|cx| put(cx, BEFORE.indented())).put());
    bindings.normal("]P", Command::change(|cx| put(cx, BEFORE.indented())).put());
    bindings.normal("[P", Command::change(|cx| put(cx, BEFORE.indented())).put());
}

/// Whether `name` can follow `"` in Normal mode.
pub fn is_register(name: char) -> bool {
    register::is_name(name)
}

// ----- marks ------------------------------------------------------------------

/// The column vim gives the mark `]` after a yank of lines.
const END_OF_LINE: usize = 2_147_483_646;

/// Sets the marks `[` and `]`, each as line from 0 and byte column.
fn set_marks(editor: &mut Editor, start: (usize, usize), end: (usize, usize)) {
    helix_view::doc_mut!(editor).change_marks = [Some(start), Some(end)];
}

/// The marks `[` and `]` an undo or a redo leaves, which changed `before`
/// into `after`: the first changed line and the last line that took the
/// place of the changed ones.
pub(super) fn marks_of_undo(before: RopeSlice, after: RopeSlice) -> [(usize, usize); 2] {
    let (old, new) = (text::last_line(before) + 1, text::last_line(after) + 1);
    let shorter = old.min(new);
    let top = (0..shorter)
        .take_while(|&line| before.line(line) == after.line(line))
        .count();
    let bottom = (1..=shorter - top)
        .take_while(|&back| before.line(old - back) == after.line(new - back))
        .count();
    let changed = new - top - bottom;
    let last = text::last_line(after);
    [
        (top.min(old - 1).min(last), 0),
        ((top + changed.max(1) - 1).min(last), 0),
    ]
}

// ----- the text of a region -----------------------------------------------------

/// The text of `region` as a Register holds it, and whether it is put into
/// the numbered registers when deleted: it is linewise or spans lines.
pub(super) fn content_of(editor: &Editor, region: &Region) -> (Content, bool) {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let (first, last) = region.lines(text);
    let ending = doc.line_ending.as_str();
    let unix = |slice: RopeSlice| {
        let taken = slice.to_string();
        if ending == "\n" {
            taken
        } else {
            taken.replace(ending, "\n")
        }
    };
    match region.kind {
        RegionKind::Linewise => {
            let mut lines =
                unix(text.slice(text::line_start(text, first)..text::line_end(text, last)));
            lines.push('\n');
            (Content::new(lines, RegisterKind::Linewise), true)
        }
        RegionKind::Charwise => (
            Content::new(
                unix(text.slice(region.start..region.end)),
                RegisterKind::Charwise,
            ),
            last > first,
        ),
    }
}

/// Whether the register named before the command cannot be written; the
/// command then fails.
fn read_only(cx: &Cx) -> bool {
    cx.register.is_some_and(|name| !register::is_writable(name))
}

/// Stores deleted text. `spans_lines` says it is linewise or spans lines;
/// after a Motion for which even a small delete is numbered
/// ([`Cx::numbered_delete`]), it goes into `1` all the same.
pub(super) fn store_deleted(cx: &mut Cx, content: Content, spans_lines: bool) {
    let numbered = cx.numbered_delete;
    let editor = &mut *cx.helix.editor;
    let clipboard = editor.options.clipboard.clone();
    editor
        .registers
        .delete(cx.register, content, spans_lines, numbered, &clipboard);
}

// ----- delete -------------------------------------------------------------------

/// What a linewise delete must preserve in another visible window on the buffer.
struct OtherWindow {
    view: helix_view::ViewId,
    displaced: bool,
    context_mark: Option<helix_view::marks::Pos>,
}

impl OtherWindow {
    fn before_delete(editor: &Editor, region: &Region) -> Vec<Self> {
        if region.kind != RegionKind::Linewise {
            return Vec::new();
        }
        let (_, doc) = helix_view::current_ref!(editor);
        let text = doc.text().slice(..);
        let (first, last) = region.lines(text);
        editor
            .tree
            .views()
            .filter(|(view, focused)| !focused && view.doc == doc.id())
            .map(|(view, _)| {
                let pos = doc.selection(view.id).primary().cursor(text);
                Self {
                    view: view.id,
                    displaced: (first..=last).contains(&text::line_of(text, pos)),
                    context_mark: view.pcmark(doc),
                }
            })
            .collect()
    }

    fn after_delete(self, editor: &mut Editor, first: usize) {
        let view = editor.tree.get_mut(self.view);
        let doc = editor.documents.get_mut(&view.doc).unwrap();
        // A cursor on a deleted line goes to column zero of the preceding
        // line (or the new first line). The previous-context mark stays
        // at the same line and column, even if that line went away.
        if self.displaced {
            let text = doc.text().slice(..);
            let pos = text::line_start(text, first.saturating_sub(1));
            doc.set_selection(
                self.view,
                helix_core::Selection::single(pos, text::next_char(text, pos)),
            );
        }
        if let Some(mark) = self
            .context_mark
            .filter(|mark| Some(*mark) != view.pcmark(doc))
        {
            view.jumps.set_context(doc, mark);
        }
    }
}

/// `d`: deletes the region into a register.
pub(super) fn delete(cx: &mut Cx, region: &Region) {
    if read_only(cx) {
        return cx.fail();
    }
    if region.kind == RegionKind::Linewise && helix_view::doc!(cx.helix.editor).has_no_lines() {
        // the buffer never had a line, or its last one was deleted
        // already: there is none to delete
        return;
    }
    let want_column = cx.want_column();
    let region = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        let text = doc.text().slice(..);
        let (first, last) = region.lines(text);
        // A charwise delete over several lines that leaves only blanks
        // before and after it takes the whole lines, unless the region is
        // to be taken as it is.
        let rest_is_blank = !region.exact
            && region.kind == RegionKind::Charwise
            && (region.end..text::line_end(text, last))
                .all(|pos| matches!(text.char(pos), ' ' | '\t'));
        if last > first && rest_is_blank && text::in_indent(text, region.start) {
            Region {
                kind: RegionKind::Linewise,
                ..*region
            }
        } else {
            *region
        }
    };
    if region.kind == RegionKind::Charwise && region.start == region.end {
        // In virtual space the cursor can be after the last character of
        // its line: the Change is made, of nothing.
        let after_line = cx.with_text(|text| {
            region.start == text::line_end(text, text::line_of(text, region.start))
        });
        let past_end = super::past_end(cx.helix.editor)
            || super::rests_after_line(cx.helix.editor)
            || (region.inclusive && super::rests_past_end(cx.helix.editor));
        if !(past_end && after_line) {
            if !region.inclusive || region.visual {
                // nothing between where an exclusive Motion began and
                // where it ended: the line is saved for an undo all the
                // same, which is an undo step
                cx.begin_change(region.start);
                let line = cx.with_text(|text| text::line_of(text, region.start));
                step_of_nothing(cx, line, line);
            }
            return;
        }
    }
    // a cursor that rests after its line stays there when nothing is deleted
    let rests = region.start == region.end && super::rests_past_end(cx.helix.editor);

    let (content, numbered) = content_of(cx.helix.editor, &region);
    let (from, to, first, mark, every_line, tail) = cx.with_text(|text| {
        let (first, last) = region.lines(text);
        let every_line =
            region.kind == RegionKind::Linewise && first == 0 && last == text::last_line(text);
        let (from, to) = match region.kind {
            RegionKind::Charwise => (region.start, region.end),
            // The buffer keeps its last line ending: lines at its end go
            // with the line ending before them, and the only line is emptied.
            RegionKind::Linewise if last < text::last_line(text) => (
                text::line_start(text, first),
                text::line_start(text, last + 1),
            ),
            RegionKind::Linewise if first > 0 => {
                (text::line_end(text, first - 1), text::line_end(text, last))
            }
            RegionKind::Linewise => (0, text::line_end(text, last)),
        };
        (
            from,
            to,
            first,
            text::coords(
                text,
                if region.kind == RegionKind::Linewise
                    && cx.helix.editor.cmdwin.is_some()
                    && super::rests_past_end(cx.helix.editor)
                {
                    text::on_character(text, region.start)
                } else {
                    region.start
                },
            ),
            every_line,
            // the last lines go after an empty line: the change of the text
            // is the same as that empty line deleted
            (region.kind == RegionKind::Linewise
                && first > 0
                && last == text::last_line(text)
                && text::is_empty_line(text, first - 1))
            .then_some(last),
        )
    });

    store_deleted(cx, content, numbered);
    cx.begin_change(region.start);
    // Deleting the last, empty line changes it into another empty line.
    // The transaction has no characters to remove but Vim records a change.
    if from == to && region.kind == RegionKind::Linewise {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, (first, 0), doc.text_width());
        // an undo step all the same
        save_unchanged_line(cx, first);
    }
    let transaction = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        Transaction::change(doc.text(), [(from, to, None)].into_iter())
    };
    // Where the change of the text does not tell which lines went, the
    // lines the Oracle saves for an undo are said.
    let (region_last, ends_at_line_start, last_is_empty) = cx.with_text(|text| {
        let (_, last) = region.lines(text);
        let end_line = text::line_of(text, region.end);
        (
            end_line,
            region.end > region.start && region.end == text::line_start(text, end_line),
            text::is_empty_line(text, last),
        )
    });
    if cx.state.undo_lines.is_none() {
        if let Some(last) = tail {
            // the lines go after the empty line before them, which stays
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Change {
                first: first - 1,
                last,
                tail_only: true,
            });
        } else if every_line && last_is_empty && region_last > 0 {
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
                first: 0,
                undo_end: region_last,
                redo_end: 0,
            });
        } else if region.kind == RegionKind::Charwise
            && (region.visual || cx.helix.editor.search.borrow().selected.is_some())
            && ends_at_line_start
            && region_last > first
        {
            // with the line break the line after it is exchanged too
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
                first,
                undo_end: region_last,
                redo_end: first,
            });
        }
    }
    let after_line = region.start < region.end && super::rests_past_end(cx.helix.editor);
    let deleted_top = region
        .visual
        .then(|| {
            let (view, doc) = helix_view::current_ref!(cx.helix.editor);
            doc.text().char_to_line(doc.view_offset(view.id).anchor)
        })
        .filter(|&top| first < top && top <= region_last);
    let others = OtherWindow::before_delete(cx.helix.editor, &region);
    if region.kind == RegionKind::Charwise && (region.exact || after_line) {
        // exactly these characters: the marks never see whole lines go;
        // nor do they from a cursor that rests after its line
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.apply_characters_delete(&transaction, view.id);
    } else if let Some(last) = tail {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.apply_lines_exchange(&transaction, view.id, first, last);
        doc.describe_saved_lines([helix_view::marks::SavedLines {
            first,
            before: last - first + 1,
            after: 0,
            same: 0,
        }]);
    } else {
        cx.apply(&transaction);
    }
    if region.kind == RegionKind::Linewise {
        let in_window = cx.helix.editor.cmdwin.is_some();
        let (view, doc) = helix_view::current!(cx.helix.editor);
        if every_line {
            // The last deleted line is replaced by Vim's empty buffer line:
            // the marks that were in the lines are gone with them.
            // … and those left after the end by lines deleted before
            // Deleting the sole empty history line preserves the window's
            // last-cursor mark on its replacement.
            let cursor_mark = (in_window && from == to)
                .then(|| doc.marks.get('"'))
                .flatten();
            doc.marks.exchange_lines(0, usize::MAX, 0);
            if let Some(pos) = cursor_mark {
                doc.marks.set('"', pos);
            }
            doc.marks.relocate_change(view.id, (0, 0));
            // no line is left, which is not one empty line
            doc.set_no_lines();
        }
        for window in others {
            window.after_delete(cx.helix.editor, first);
        }
    }
    set_marks(cx.helix.editor, mark, mark);
    match region.kind {
        RegionKind::Charwise if rests => {
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.set_selection(view.id, helix_core::Selection::point(from));
        }
        RegionKind::Charwise => cx.set_cursor(from),
        // the cursor stays in its column, in the line that took the place
        // of the deleted ones
        RegionKind::Linewise => {
            let line = cx.with_text(|text| first.min(text::last_line(text)));
            if region.end_adjusted || cx.helix.editor.options.startofline {
                // … unless the region became linewise by giving up its last
                // line, or `startofline` is set: then on the first character
                // that is not a blank
                let pos = cx.with_text(|text| text::first_nonblank(text, line));
                cx.set_cursor(pos);
            } else {
                cx.set_cursor_in_line(line, want_column);
                // Remember the column displayed *now*. A following `zc`
                // must not recalculate it inside the newly closed fold.
                cx.state.want_column = None;
                cx.state.want_column = Some(cx.want_column());
            }
        }
    }
    if let Some(top) = deleted_top {
        let margin = cx.helix.editor.options.scrolloff();
        let (view, doc) = helix_view::current!(cx.helix.editor);
        view.follow_deleted_top(doc, top, margin);
    }
}

/// The region of `count` characters from the cursor, at most to the end of
/// its line: what `x` and `s` act on.
fn characters(cx: &Cx) -> Region {
    let start = cx.cursor();
    let count = cx.count1();
    let end = cx.with_buffer_text(|text| {
        let limit = text::line_end(text, text::line_of(text, start));
        let mut end = start;
        for _ in 0..count {
            end = text::next_char(text, end);
        }
        end.min(limit)
    });
    let region = Region {
        kind: RegionKind::Charwise,
        start,
        end,
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    };
    // a closed fold is taken whole, but not from the last character of a
    // line, where `l` does not move
    let on_last =
        cx.with_buffer_text(|text| start == text::line_last_char(text, text::line_of(text, start)));
    if on_last {
        return region;
    }
    super::fold::whole(cx.helix.editor, region)
}

/// The region from the cursor to the end of its line and of `count - 1`
/// lines more, as the Motion `$` gives it: what `D`, `C` and `Y` act on.
/// `None` if a count asks for lines after the last one.
fn to_line_end(cx: &Cx) -> Option<Region> {
    let start = cx.cursor();
    let count = cx.count1();
    // the lines of a closed fold count as one line
    let line = cx.with_buffer_text(|text| text::line_of(text, start));
    // … but not from the last character of a line without a count, where
    // `$` does not move: no closed fold is taken whole then
    let on_last = cx.with_buffer_text(|text| start == text::line_last_char(text, line));
    let stays = on_last && count == 1;
    let (first_end, end_line) = match stays {
        true => (line, line),
        false => (
            super::fold::counted(cx.helix.editor, line, 1),
            super::fold::counted(cx.helix.editor, line, count),
        ),
    };
    let region = cx.with_buffer_text(|text| {
        if count > 1 && first_end >= text::last_line(text) {
            return None;
        }
        Some(Region {
            kind: RegionKind::Charwise,
            start,
            end: text::line_end(text, end_line),
            end_adjusted: false,
            inclusive: true,
            exclusive: false,
            exact: false,
            visual: false,
            repeated: None,
        })
    })?;
    if stays {
        return Some(region);
    }
    // a closed fold is taken whole
    Some(super::fold::whole(cx.helix.editor, region))
}

/// `x` and `<Del>`: deletes `count` characters under and after the cursor,
/// as `dl` does.
fn delete_characters(cx: &mut Cx) {
    // As in `dl`, settle the context mark of the command that typed the
    // keys before the deletion can remove the line the mark is in.
    super::jumps::check_pcmark_of_keys(cx.helix.editor);
    let region = characters(cx);
    if region.start == region.end && super::rests_past_end(cx.helix.editor) {
        // after the last character there is nothing to delete: an empty
        // register is written, the cursor stays, and it is an undo step
        // of the line
        if read_only(cx) {
            return cx.fail();
        }
        let (content, numbered) = content_of(cx.helix.editor, &region);
        store_deleted(cx, content, numbered);
        delete_nothing(cx);
        let here = cx.with_text(|text| text::coords(text, region.start));
        set_marks(cx.helix.editor, here, here);
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.set_selection(view.id, helix_core::Selection::point(region.start));
        return;
    }
    if region.start == region.end && !super::past_end(cx.helix.editor) {
        return delete_nothing(cx);
    }
    delete(cx, &region);
}

/// `x` where the line has no character, and `X` in its first column:
/// nothing is deleted and no register is written, and it is an undo step
/// all the same, of the line of the cursor. The column of the cursor is
/// the one vertical Motions aim for from here on.
fn delete_nothing(cx: &mut Cx) {
    if read_only(cx) {
        return cx.fail();
    }
    let pos = cx.cursor();
    cx.begin_change(pos);
    let line = cx.with_text(|text| text::line_of(text, pos));
    if save_unchanged_line(cx, line) {
        cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
            first: line,
            undo_end: line,
            redo_end: line,
        });
    }
    cx.set_cursor(pos);
}

/// Makes an undo step of the line `line` that changes nothing: the Oracle
/// has saved the line for an undo by the time a command finds nothing to
/// change. An undo and a redo of it exchange the lines `line..=last`.
pub(super) fn step_of_nothing(cx: &mut Cx, line: usize, last: usize) {
    if save_unchanged_line(cx, line) {
        cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
            first: line,
            undo_end: last,
            redo_end: last,
        });
    }
}

/// Save a line for undo even though its contents did not change.
/// The transaction holds its line ending without moving marks.
pub(super) fn save_unchanged_line(cx: &mut Cx, line: usize) -> bool {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let text = doc.text().slice(..);
    let (from, to) = (text::line_end(text, line), text.len_chars());
    let to = to.min(text.line_to_char((line + 1).min(text.len_lines())));
    if from < to {
        let same = Tendril::from(text.slice(from..to).to_string());
        let transaction = Transaction::change(doc.text(), [(from, to, Some(same))].into_iter());
        return doc.apply_same_text(&transaction, view.id);
    }
    false
}

/// `X`: deletes `count` characters before the cursor, as `dh` does.
fn delete_characters_before(cx: &mut Cx) {
    let end = cx.cursor();
    let count = cx.count1();
    let start = cx.with_text(|text| {
        let mut start = end;
        for _ in 0..count {
            start = text::prev_char(text, start);
        }
        start
    });
    if start == end {
        return delete_nothing(cx);
    }
    let region = Region {
        kind: RegionKind::Charwise,
        start,
        end,
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    };
    // as `dh`, which goes backward, it takes no closed fold whole
    delete(cx, &region);
}

/// `D`: deletes to the end of the line, as `d$` does.
fn delete_to_line_end(cx: &mut Cx) {
    if super::rests_past_end(cx.helix.editor) && cx.count.is_none() {
        // from after the last character `$` goes back onto it, and it is
        // what goes
        let end = cx.cursor();
        let region = Region {
            kind: RegionKind::Charwise,
            start: cx.with_text(|text| text::prev_char(text, end)),
            end,
            end_adjusted: false,
            inclusive: false,
            exclusive: false,
            exact: false,
            visual: false,
            repeated: None,
        };
        return delete(cx, &region);
    }
    match to_line_end(cx) {
        Some(region) => delete(cx, &region),
        None => cx.fail(),
    }
}

// ----- change -------------------------------------------------------------------

/// `c`: deletes the region into a register and starts Insert mode where it
/// was. Lines are changed into one line, which keeps the indent of the first
/// one if `autoindent` is set.
pub(super) fn change(cx: &mut Cx, region: &Region) {
    if region.kind == RegionKind::Linewise && helix_view::doc!(cx.helix.editor).has_no_lines() {
        // there is no line to change: Insert mode starts, and that is all
        return insert::start(cx, region.start);
    }
    // a register that cannot be written takes nothing; Insert mode starts all the same
    let keep = read_only(cx);
    let (content, numbered) = content_of(cx.helix.editor, region);
    let autoindent = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        doc.option(Opt::Autoindent) == Value::Bool(true)
    };

    let (from, to, origin, blank_indent) = cx.with_text(|text| {
        let (first, last) = region.lines(text);
        match region.kind {
            RegionKind::Charwise => (region.start, region.end, region.start, false),
            RegionKind::Linewise => {
                let (start, end) = (text::line_start(text, first), text::line_end(text, last));
                let indent = if autoindent {
                    (start..text::line_end(text, first))
                        .take_while(|&pos| matches!(text.char(pos), ' ' | '\t'))
                        .count()
                } else {
                    0
                };
                // Where an undo puts the cursor: vim saves it on the second
                // line while it deletes the lines after the first.
                let origin = if last > first {
                    let column = region.start - start;
                    let next = text::line_start(text, first + 1);
                    (next + column).min(text::line_end(text, first + 1))
                } else {
                    // of one line, where the region begins, if that is
                    // before its first character that is no blank
                    text::first_nonblank(text, first).min(region.start)
                };
                (start + indent, end, origin, indent > 0)
            }
        }
    });

    // In Insert mode the Operator marks are still the start of the
    // changed region. For one line only, the change starts no later
    // than its first nonblank, even with autoindent off.
    let line_mark = (region.kind == RegionKind::Linewise).then(|| {
        cx.with_text(|t| {
            let (first, last) = region.lines(t);
            let pos = if first == last { origin } else { region.start };
            text::coords(t, pos)
        })
    });
    if !keep {
        let nothing = region.kind == RegionKind::Charwise
            && from == to
            && (!region.inclusive || region.repeated.is_some());
        // from a cursor that rests after its line nothing is taken, and a
        // register is written all the same
        if !nothing || super::rests_after_line(cx.helix.editor) {
            store_deleted(cx, content, numbered);
        }
    }
    cx.begin_change(origin);
    if !keep && from == to && region.kind == RegionKind::Linewise {
        // An empty line is changed into an empty line: there is no
        // character to remove, but the Oracle records a change.
        let (view, doc) = helix_view::current!(cx.helix.editor);
        let first = text::line_of(doc.text().slice(..), from);
        doc.marks.changed(view.id, (first, 0), doc.text_width());
    }
    if from == to
        && (!region.inclusive
            || cx.with_text(|text| text::is_empty_line(text, text::line_of(text, from))))
    {
        // nothing goes: an undo step all the same
        let line = cx.with_text(|text| text::line_of(text, from));
        if save_unchanged_line(cx, line) && region.kind == RegionKind::Charwise {
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
                first: line,
                undo_end: line,
                redo_end: line,
            });
        }
    }
    if !keep && from < to {
        let (first, last) = cx.with_text(|text| region.lines(text));
        if region.kind == RegionKind::Linewise && first < last {
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Change {
                first,
                last,
                tail_only: false,
            });
        } else if region.kind == RegionKind::Charwise
            && first < last
            && region.exact
            && cx.with_text(|t| text::is_empty_line(t, last) && last == text::last_line(t))
        {
            // The empty last line is exchanged too, even if the text
            // transaction looks like whole lines removed before it.
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
                first,
                undo_end: last,
                redo_end: first,
            });
        }
        let mut to = to;
        if region.kind == RegionKind::Linewise && first < last {
            // the lines after the first go as lines, whatever the first
            // one keeps of its indent: the marks see lines deleted
            let (rest, end) = cx.with_text(|text| {
                if last < text::last_line(text) {
                    (
                        text::line_start(text, first + 1),
                        text::line_start(text, last + 1),
                    )
                } else {
                    (text::line_end(text, first), to)
                }
            });
            let transaction = {
                let (_, doc) = helix_view::current_ref!(cx.helix.editor);
                Transaction::change(doc.text(), [(rest, end, None)].into_iter())
            };
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.apply_lines_exchange(&transaction, view.id, first + 1, last);
            to = cx.with_text(|text| text::line_end(text, first));
        }
        if from < to {
            let transaction = {
                let (_, doc) = helix_view::current_ref!(cx.helix.editor);
                Transaction::change(doc.text(), [(from, to, None)].into_iter())
            };
            if region.kind == RegionKind::Charwise {
                let (view, doc) = helix_view::current!(cx.helix.editor);
                doc.apply_characters_delete(&transaction, view.id);
            } else {
                cx.apply(&transaction);
            }
        } else {
            // the line that is left was empty: it is changed all the same
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.marks.changed(view.id, (first, 0), doc.text_width());
        }
    }
    // the line that is left gets the indent the language of the buffer
    // gives it, if it can
    let (mut from, mut blank_indent) = (from, blank_indent);
    if region.kind == RegionKind::Linewise && !keep {
        let line = cx.with_text(|text| text::line_of(text, from));
        if let Some(width) = super::language::new_line_indent_above(cx.helix.editor, line) {
            let (start, end, indent) = {
                let editor = &*cx.helix.editor;
                let expandtab = editor.option(Opt::Expandtab) == Value::Bool(true);
                let tab = match editor.option(Opt::Tabstop) {
                    Value::Number(tab) => tab.max(1) as usize,
                    _ => 8,
                };
                let (_, doc) = helix_view::current_ref!(editor);
                let text = doc.text().slice(..);
                (
                    text::line_start(text, line),
                    from,
                    super::operators::indent_padding(0, width, tab, expandtab),
                )
            };
            let transaction = {
                let (_, doc) = helix_view::current_ref!(cx.helix.editor);
                Transaction::change(
                    doc.text(),
                    [(start, end, Some(helix_core::Tendril::from(indent.as_str())))].into_iter(),
                )
            };
            cx.apply(&transaction);
            from = start + indent.len();
            blank_indent = !indent.is_empty();
        }
    }
    // text of no characters that an exclusive Motion gave is no text
    // changed: the marks stay until something is typed
    let untouched = region.kind == RegionKind::Charwise
        && region.start == region.end
        && !region.inclusive
        && !region.visual
        && region.repeated.is_none()
        && cx.state.by_motion;
    if !untouched {
        let mark = line_mark.unwrap_or_else(|| cx.with_text(|text| text::coords(text, from)));
        set_marks(cx.helix.editor, mark, mark);
    }

    // the count was the Operator's: the typed text is inserted once
    cx.count = None;
    insert::start(cx, from);
    if let Some(session) = cx.state.insert.as_mut() {
        session.blank_indent = blank_indent && !keep;
    }
}

/// `C`: changes to the end of the line, as `c$` does.
fn change_to_line_end(cx: &mut Cx) {
    match to_line_end(cx) {
        Some(mut region) => {
            if region.start == region.end
                && cx.helix.editor.cmdwin.is_some()
                && super::rests_past_end(cx.helix.editor)
            {
                region.start = cx.with_text(|text| text::prev_char(text, region.end));
            }
            change(cx, &region);
        }
        None => cx.fail(),
    }
}

/// `s`: changes `count` characters, as `cl` does.
fn substitute_characters(cx: &mut Cx) {
    let mut region = characters(cx);
    if region.start == region.end && cx.helix.editor.cmdwin.is_some() {
        if !super::rests_past_end(cx.helix.editor) {
            cx.count = None;
            return insert::start(cx, region.start);
        }
        region.inclusive = true;
    }
    change(cx, &region);
}

/// `S`: changes `count` lines, as `cc` does.
fn substitute_lines(cx: &mut Cx) {
    let cursor = cx.cursor();
    let count = cx.count1();
    let lines = super::fold::doubled(cx.helix.editor, cursor, count);
    match lines.map(|region| super::fold::whole(cx.helix.editor, region)) {
        Some(region) => change(cx, &region),
        None => cx.fail(),
    }
}

// ----- yank ---------------------------------------------------------------------

/// `y`: copies the region into a register. The cursor goes to its start.
pub(super) fn yank(cx: &mut Cx, region: &Region) {
    if cx.register == Some('_') {
        return;
    }
    let (content, _) = content_of(cx.helix.editor, region);
    let editor = &mut *cx.helix.editor;
    let clipboard = editor.options.clipboard.clone();
    if !editor.registers.yank(cx.register, content, &clipboard) {
        return cx.fail();
    }

    // the match `gn` took ends with the line break before the line its end
    // is the start of, whether that line is empty or not
    let matched = cx.helix.editor.search.borrow().selected.is_some();
    let (start, end) = cx.with_text(|text| {
        let (first, last) = region.lines(text);
        match region.kind {
            RegionKind::Linewise => ((first, 0), (last, END_OF_LINE)),
            RegionKind::Charwise => {
                let end = if region.end > region.start {
                    if let Some(end) = region.last_mark(text) {
                        return (text::coords(text, region.start), end);
                    }
                    let line = text::line_of(text, region.end);
                    if text::is_empty_line(text, line) && !matched {
                        // The region ends on an empty line, which has no
                        // character to take. A Motion that ended before
                        // the line after it stepped back from here.
                        let end = if region.inclusive {
                            (line, 0)
                        } else {
                            text::coords(text, text::line_last_char(text, line - 1))
                        };
                        return (text::coords(text, region.start), end);
                    }
                    // A region ending with a line break leaves `]` on
                    // the last character of the line that break ended.
                    text::line_last_char(text, line - 1)
                } else if region.inclusive || region.start == 0 {
                    region.start
                } else if region.start == text::line_start(text, first) {
                    // nothing was yanked: the position before, as vim leaves it
                    text::line_last_char(text, first - 1)
                } else {
                    text::prev_char(text, region.start)
                };
                (text::coords(text, region.start), text::coords(text, end))
            }
        }
    });
    set_marks(cx.helix.editor, start, end);
    cx.set_cursor(region.start);
}

/// Whether the region ends at the end of the line of the cursor.
fn at_line_end(cx: &Cx, region: &Region) -> bool {
    cx.with_text(|text| region.end == text::line_end(text, text::line_of(text, cx.cursor())))
}

/// `Y`: yanks to the end of the line, as `y$` does (the Oracle maps it).
fn yank_to_line_end(cx: &mut Cx) {
    match to_line_end(cx) {
        Some(region) => {
            let cursor = cx.cursor();
            let fold_end = super::fold::end_marked(cx.helix.editor, &region, cursor)
                .filter(|_| region.start < cursor || cx.count1() > 1 || !at_line_end(cx, &region));
            yank(cx, &region);
            if let Some(line) = fold_end {
                super::fold::mark_end(cx.helix.editor, line);
            }
        }
        None => cx.fail(),
    }
}

// ----- put ----------------------------------------------------------------------

/// How a put command puts.
#[derive(Clone, Copy)]
struct Put {
    /// Before the cursor, as `P`; after it otherwise.
    before: bool,
    /// The cursor is left after the text, as by `gp`.
    cursor_after: bool,
    /// Lines get the indent of the cursor line, as by `]p`.
    indent: bool,
    /// The rows of a block get no blanks after them, as by `zp`.
    inner: bool,
}

const AFTER: Put = Put {
    before: false,
    cursor_after: false,
    indent: false,
    inner: false,
};
const BEFORE: Put = Put {
    before: true,
    ..AFTER
};

impl Put {
    const fn cursor_after(self) -> Put {
        Put {
            cursor_after: true,
            ..self
        }
    }

    const fn indented(self) -> Put {
        Put {
            indent: true,
            ..self
        }
    }
}

/// Where a put left its text.
struct Placed {
    /// The marks `[` and `]`.
    marks: [(usize, usize); 2],
    /// The cursor, as line and byte column.
    cursor: (usize, usize),
}

/// `CTRL-R CTRL-O` and `CTRL-R CTRL-P` in Insert mode: puts the text of the
/// register before the cursor as `gP` does, with `indent` as `[p` does.
pub(super) fn put_before(cx: &mut Cx, indent: bool) {
    put(
        cx,
        Put {
            indent,
            ..BEFORE.cursor_after()
        },
    );
}

/// `[<MiddleMouse>` and `]<MiddleMouse>`: puts as `[p` or `]p` does, and
/// leaves the cursor after the text as `gP` and `gp` do.
pub(super) fn put_at_click(cx: &mut Cx, before: bool) {
    let how = if before { BEFORE } else { AFTER };
    put(cx, how.indented().cursor_after());
}

/// A linewise put first saves an empty block just below the cursor,
/// then saves the insertion at the actual destination.
pub(super) fn put_entry(first: usize, after: usize) -> helix_view::marks::SavedLines {
    helix_view::marks::SavedLines {
        first,
        before: 0,
        after,
        same: 0,
    }
}

/// Puts the text of a register `count` times.
fn put(cx: &mut Cx, how: Put) {
    let cursor = cx.cursor();
    let here = cx.with_text(|text| text::coords(text, cursor));
    set_marks(cx.helix.editor, here, here);

    let editor = &*cx.helix.editor;
    let Some(content) = editor.registers.content(cx.register, editor) else {
        // Put saves its undo step before discovering the register is empty.
        cx.begin_change(cursor);
        if save_unchanged_line(cx, here.0) {
            let at = here.0 + 1;
            cx.state.undo_lines = Some(helix_view::marks::UndoLines::Nothing { at });
            helix_view::doc_mut!(cx.helix.editor).describe_saved_lines([put_entry(at, 0)]);
        }
        // a cursor that rests after its line is put on a character
        if super::rests_past_end(cx.helix.editor) {
            cx.set_cursor(cursor);
        }
        return cx.fail();
    };
    // the text inserted last is typed again: its marks are those of an insert
    let as_inserted = cx.register == Some('.');
    put_content(cx, content, how, as_inserted);
}

/// Puts `content` `count` times before the cursor or after it, as `P` and
/// `p` put the text of a register.
pub(super) fn put_text(cx: &mut Cx, content: Content, before: bool) {
    put_content(cx, content, Put { before, ..AFTER }, false);
}

fn put_content(cx: &mut Cx, content: Content, how: Put, as_inserted: bool) {
    let cursor = cx.cursor();
    let here = cx.with_text(|text| text::coords(text, cursor));
    let at_empty_last = content.kind == RegisterKind::Linewise
        && cx.with_text(|text| {
            let line = text::line_of(text, cursor);
            line == text::last_line(text) && text::is_empty_line(text, line)
        });
    let count = cx.count1();

    let (changes, placed) = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        let text = doc.text().slice(..);
        let ending = doc.line_ending.as_str();
        match content.kind {
            RegisterKind::Charwise => {
                put_characters(text, cursor, &content, count, how, ending, as_inserted)
            }
            RegisterKind::Linewise => {
                let mut lines: Vec<String> = Vec::new();
                for _ in 0..count {
                    lines.extend(content.lines().into_iter().map(String::from));
                }
                if how.indent {
                    let expandtab = doc.option(Opt::Expandtab) == Value::Bool(true);
                    let tab_width = doc.tab_width();
                    let line = text::line_of(text, cursor);
                    let target = indent_of(&text.line(line).to_string(), tab_width);
                    reindent(&mut lines, target, tab_width, expandtab);
                }
                // lines go above or below all the lines of a closed fold
                let line = text::line_of(text, cursor);
                let at = match super::fold::closed_at(cx.helix.editor, line) {
                    Some((first, _)) if how.before => text::line_start(text, first),
                    Some((_, last)) => text::line_start(text, last),
                    None => cursor,
                };
                put_lines(text, at, &lines, how, ending)
            }
            RegisterKind::Blockwise { width } => put_block(
                text,
                cursor,
                &content.lines(),
                width,
                count,
                how,
                ending,
                doc.tab_width(),
            ),
        }
    };

    cx.begin_change(cursor);
    if as_inserted {
        cx.helix
            .editor
            .registers
            .set_last_inserted(content.text.repeat(count));
    }
    let put_something = !changes.is_empty();
    if put_something || (content.kind == RegisterKind::Charwise && save_unchanged_line(cx, here.0))
    {
        // Vim also saves the line below the put in its undo entry.
        let first = placed.marks[0].0;
        let linewise = content.kind == RegisterKind::Linewise;
        // lines put above the cursor line: that line is saved too
        let mut saved = (
            first,
            here.0 + 1,
            placed.marks[1].0 + 1 + usize::from(how.before && linewise),
        );
        // lines put above or below a closed fold: the Oracle saves the
        // lines from the cursor line on
        let fold = super::fold::closed_at(cx.helix.editor, here.0).filter(|_| linewise);
        if let Some((_, last)) = fold {
            let lines = placed.marks[1].0 - placed.marks[0].0 + 1;
            saved = if how.before {
                (first, here.0 + 1, here.0 + lines + 1)
            } else {
                (here.0 + 1, last + 1, (here.0 + lines + 1).max(last + lines))
            };
        }
        cx.state.undo_lines = Some(helix_view::marks::UndoLines::Put {
            first,
            top: saved.0,
            undo_end: saved.1,
            redo_end: saved.2,
            characterwise: content.kind == RegisterKind::Charwise,
            at_empty_end: at_empty_last.then(|| (here.0, placed.marks[1].0 - first + 1)),
        });
        if put_something {
            let transaction = {
                let (_, doc) = helix_view::current_ref!(cx.helix.editor);
                Transaction::change(doc.text(), changes.into_iter())
            };
            if at_empty_last && !how.before {
                let (view, doc) = helix_view::current!(cx.helix.editor);
                doc.apply_inserted_lines(
                    &transaction,
                    view.id,
                    first,
                    placed.marks[1].0 - first + 1,
                );
            } else {
                cx.apply(&transaction);
            }
            if linewise {
                helix_view::doc_mut!(cx.helix.editor).describe_saved_lines([
                    put_entry(here.0 + 1, 0),
                    put_entry(first, placed.marks[1].0 - first + 1),
                ]);
            }
        }
        if matches!(content.kind, RegisterKind::Blockwise { .. }) {
            // a block changes its lines from their first column
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.marks.relocate_change(view.id, (first, 0));
        }
        if at_empty_last && !how.before && put_something {
            // lines put below the last line, which is empty: the change of
            // the text does not tell that they are below it
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.marks.relocate_change(view.id, placed.marks[0]);
        }
    }
    if as_inserted {
        super::marks::insert_left(cx.helix.editor, placed.marks[1]);
    }
    set_marks(cx.helix.editor, placed.marks[0], placed.marks[1]);
    let [start, end] = placed.marks;
    if content.kind == RegisterKind::Charwise && start.0 == end.0 && put_something {
        // after Insert-mode `CTRL-O`, Insert mode goes on after text of one line
        let after = cx.with_text(|text| {
            let end = text::at_coords(text, end);
            text::coords(
                text,
                if as_inserted {
                    end
                } else {
                    text::next_char(text, end)
                },
            )
        });
        insert::put_after_ctrl_o(cx.state, after);
    }
    let pos = cx.with_text(|text| text::at_coords(text, placed.cursor));
    cx.set_cursor(pos);
}

type Changes = Vec<(usize, usize, Option<Tendril>)>;

/// The length in bytes of the last character of the line `text` ends with:
/// a letter with its combining marks or an emoji sequence is one character.
/// 0 where that line is empty.
fn last_character(text: &str) -> usize {
    text.graphemes(true)
        .next_back()
        .filter(|character| !character.contains(['\n', '\r']))
        .map_or(0, str::len)
}

/// Charwise text goes into the line: after the character under the cursor,
/// or before it.
fn put_characters(
    text: RopeSlice,
    cursor: usize,
    content: &Content,
    count: usize,
    how: Put,
    ending: &str,
    as_inserted: bool,
) -> (Changes, Placed) {
    let at = if how.before {
        cursor
    } else {
        text::next_char(text, cursor)
    };
    let start = text::coords(text, at);
    let lines = content.lines();
    let inserted = lines.join(ending).repeat(count);
    if inserted.is_empty() {
        // nothing is put: the marks are where the cursor stays
        let cursor = text::coords(text, cursor);
        let placed = Placed {
            marks: [cursor, cursor],
            cursor,
        };
        return (Vec::new(), placed);
    }

    // where the text ends: in the line it began in, or after its last
    // line break, behind the last line of the last copy
    let rows = (lines.len() - 1) * count;
    let end = if rows == 0 {
        (start.0, start.1 + inserted.len())
    } else {
        (start.0 + rows, lines[lines.len() - 1].len())
    };
    let last_char = (end.0, end.1 - last_character(&inserted));

    let placed = Placed {
        marks: [start, if as_inserted { end } else { last_char }],
        cursor: if how.cursor_after {
            end
        } else if rows > 0 {
            start
        } else {
            last_char
        },
    };
    (vec![(at, at, Some(inserted.into()))], placed)
}

/// Lines go below the cursor line, or above it.
fn put_lines(
    text: RopeSlice,
    cursor: usize,
    lines: &[String],
    how: Put,
    ending: &str,
) -> (Changes, Placed) {
    let line = text::line_of(text, cursor);
    let last = text::last_line(text);
    let joined = lines.join(ending);
    // the buffer keeps its last line ending: after the last line, the lines
    // go behind a line ending of their own
    let (at, inserted, first) = if how.before {
        (text::line_start(text, line), joined + ending, line)
    } else if line < last {
        (text::line_start(text, line + 1), joined + ending, line + 1)
    } else {
        (
            text::line_end(text, line),
            format!("{ending}{joined}"),
            line + 1,
        )
    };

    let last_new = first + lines.len() - 1;
    let last_line = &lines[lines.len() - 1];
    let last_char = last_character(last_line);
    let first_nonblank = |line: &str| {
        let blanks = line.len() - line.trim_start_matches([' ', '\t']).len();
        if blanks == line.len() {
            // only blanks: the last of them
            line.len().saturating_sub(1)
        } else {
            blanks
        }
    };
    let cursor = if how.cursor_after {
        // the line after the text, or the last line of the buffer
        let lines_after = last + 1 + lines.len();
        ((last_new + 1).min(lines_after - 1), 0)
    } else {
        (first, first_nonblank(&lines[0]))
    };
    let placed = Placed {
        marks: [(first, 0), (last_new, last_line.len() - last_char)],
        cursor,
    };
    (vec![(at, at, Some(inserted.into()))], placed)
}

/// The width in screen columns of the blanks `line` starts with.
fn indent_of(line: &str, tab_width: usize) -> usize {
    let mut width = 0;
    for c in line.chars() {
        match c {
            ' ' => width += 1,
            '\t' => width += tab_width - width % tab_width,
            _ => break,
        }
    }
    width
}

/// Gives the first of `lines` the indent `target` and moves the others by
/// as much, as `]p` does. Empty lines stay empty.
fn reindent(lines: &mut [String], target: usize, tab_width: usize, expandtab: bool) {
    let mut difference: Option<isize> = None;
    for line in lines.iter_mut().filter(|line| !line.is_empty()) {
        let old = indent_of(line, tab_width) as isize;
        let new = match difference {
            Some(difference) => (old + difference).max(0) as usize,
            None => {
                difference = Some(target as isize - old);
                target
            }
        };
        let rest = line.trim_start_matches([' ', '\t']);
        let indent = if expandtab {
            " ".repeat(new)
        } else {
            "\t".repeat(new / tab_width) + " ".repeat(new % tab_width).as_str()
        };
        *line = indent + rest;
    }
}

/// The rows of a block go into the cursor line and the lines below it, all
/// at the screen column after the character under the cursor, or at its
/// column. Lines too short are filled with blanks, and lines are added at
/// the end of the buffer.
#[allow(clippy::too_many_arguments)]
fn put_block(
    text: RopeSlice,
    cursor: usize,
    rows: &[&str],
    width: usize,
    count: usize,
    how: Put,
    ending: &str,
    tab_width: usize,
) -> (Changes, Placed) {
    let first = text::line_of(text, cursor);
    let last = text::last_line(text);
    let column = text::cells(text, first, tab_width)
        .find(|&(pos, ..)| pos == cursor)
        .map_or(
            0,
            |(_, column, cell)| if how.before { column } else { column + cell },
        );
    // as a line of its own shows it: a tab reaches the next tab stop
    let row_width = |row: &str| -> usize {
        text::cells(RopeSlice::from(row), 0, tab_width)
            .last()
            .map_or(0, |(_, start, cell)| start + cell)
    };

    let mut changes: Changes = Vec::new();
    let mut top = (first, 0);
    let mut bottom = (first, 0);
    let mut after = (first, 0);
    for (index, row) in rows.iter().enumerate() {
        let line = first + index;
        let fill = if how.inner {
            String::new()
        } else {
            " ".repeat(width.saturating_sub(row_width(row)))
        };
        // what is before the block in this line, as (position, bytes
        // before it, blanks to add, columns of a split tab left over)
        let (at, replaced, bytes_before, lead, tail, at_end) = if line > last {
            (text::line_end(text, last), 0, 0, column, 0, true)
        } else {
            let line_start = text.line_to_byte(line);
            let bytes = |pos: usize| text.char_to_byte(pos) - line_start;
            let mut line_width = 0;
            let mut found = None;
            for (pos, start, cell) in text::cells(text, line, tab_width) {
                line_width = start + cell;
                if found.is_none() && column < start + cell {
                    found = Some((pos, start, cell));
                }
            }
            match found {
                Some((pos, start, _)) if start == column => (pos, 0, bytes(pos), 0, 0, false),
                // the column is inside a tab, which is split into blanks
                Some((pos, start, cell)) if text.char(pos) == '\t' => (
                    pos,
                    1,
                    bytes(pos),
                    column - start,
                    start + cell - column,
                    false,
                ),
                // or inside a wide character, which stays after the block
                Some((pos, start, _)) => (pos, 0, bytes(pos), column - start, 0, false),
                None => {
                    let end = text::line_end(text, line);
                    (end, 0, bytes(end), column - line_width, 0, true)
                }
            }
        };

        let mut inserted = " ".repeat(lead);
        for copy in 0..count {
            inserted.push_str(row);
            // the last copy is not filled up where the line ends with it
            if copy + 1 < count || !at_end {
                inserted.push_str(&fill);
            }
        }
        let block_start = bytes_before + lead;
        let block_end = bytes_before + inserted.len();
        inserted.push_str(&" ".repeat(tail));
        if index == 0 {
            top = (line, block_start);
        }
        bottom = (line, block_end.saturating_sub(1));
        after = (line, block_end);

        if line > last {
            // a line of its own at the end of the buffer
            let added = format!("{ending}{inserted}");
            match changes.last_mut() {
                Some((from, to, Some(tendril))) if *from == at && *to == at => {
                    tendril.push_str(&added)
                }
                _ => changes.push((at, at, Some(added.into()))),
            }
        } else {
            changes.push((at, at + replaced, Some(inserted.into())));
        }
    }

    let placed = Placed {
        marks: [top, bottom],
        cursor: if how.cursor_after { after } else { top },
    };
    (changes, placed)
}

/// `zp` and `zP`: as `p` and `P`, but the rows of a block get no blanks
/// after them.
pub(super) fn put_block_inner(cx: &mut Cx, before: bool) {
    put(
        cx,
        Put {
            before,
            inner: true,
            ..AFTER
        },
    );
}

// ----- :registers ---------------------------------------------------------------

/// What `:registers` and `:display` show: every register that holds
/// something, or those named in `names`, each with its type (`c`, `l` or
/// `b`), its name and its text, a line break shown as `^J`.
pub fn listing(editor: &Editor, names: &str) -> String {
    let wanted: Vec<char> = names
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let mut out = String::from("Type Name Content");
    for (name, content) in editor.registers.listing(editor) {
        if !wanted.is_empty() && !wanted.contains(&name) {
            continue;
        }
        let kind = match content.kind {
            RegisterKind::Charwise => 'c',
            RegisterKind::Linewise => 'l',
            RegisterKind::Blockwise { .. } => 'b',
        };
        let shown = content.text.replace('\n', "^J").replace('\t', "^I");
        out.push_str(&format!("\n  {kind}  \"{name}   {shown}"));
    }
    out
}
