//! The jumplist and the changelist, of family `marks` (ticket 18).
//!
//! The lists themselves are kept by the window
//! ([`helix_view::view::JumpList`]) and the buffer
//! ([`helix_view::marks::Marks`]). Here are the keys that walk them, what
//! `:jumps` and `:changes` show, and which Motions are jumps.

use std::path::Path;

use helix_view::Editor;

use super::{marks, Bindings, Command, Cx};

/// The Motions of other families that are jumps (`:help jump-motions`):
/// the position they leave is the mark `'` and an entry of the jumplist.
const JUMP_MOTIONS: &[&str] = &[
    "G", "gg", "go", "<C-End>", "<C-Home>", "%", "(", ")", "{", "}", "[[", "]]", "[]", "][", "H",
    "M", "L", "[(", "[{", "])", "]}", "[#", "]#", "[*", "]*", "[/", "]/", "[m", "]m", "[M", "]M",
];

/// Registers the bindings of this module.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[("g;", "Older change"), ("g,", "Newer change")]);
    bindings.normal("<C-o>", Command::new(|cx| walk(cx, false)));
    bindings.normal("<C-i>", Command::new(|cx| walk(cx, true)));
    bindings.normal("<Tab>", Command::new(|cx| walk(cx, true)));
    bindings.normal("g;", Command::new(|cx| change(cx, false)));
    bindings.normal("g,", Command::new(|cx| change(cx, true)));
    for keys in JUMP_MOTIONS {
        bindings.jump(keys);
    }
}

const INVALID_LINE: &str = "E19: Mark has invalid line number";

/// A jump is about to leave the cursor: its position is the mark `'` and
/// the newest entry of the jumplist.
pub fn set_pcmark(editor: &mut Editor) {
    if editor.ex.each_line || editor.ex.keep_jumps {
        return;
    }
    let (view, doc) = helix_view::current!(editor);
    view.push_jump(doc);
}

/// Record the unsuccessful as well as successful searches a Text object
/// actually visited while its range was computed from an immutable buffer.
pub(super) fn record_visits(editor: &mut Editor, visits: std::collections::VecDeque<usize>) {
    let (view, doc) = helix_view::current!(editor);
    for from in visits {
        view.push_jump_to(doc, helix_core::Selection::point(from));
    }
}

/// A command ended: if it jumped without moving the cursor, the mark `'`
/// is what it was.
pub(crate) fn check_pcmark(editor: &mut Editor) {
    // a `:global` is one command, however many its command runs
    if !editor.ex.each_line {
        check_pcmark_of_keys(editor);
    }
}

/// A command typed by keys ended. That is so in the command of a `:global`
/// too: the `:global` set the mark `'`, and after the first command its
/// keys type the mark stays what it is then.
pub(super) fn check_pcmark_of_keys(editor: &mut Editor) {
    let focus = editor.tree.focus;
    if !editor.tree.contains(focus) {
        return;
    }
    let (view, doc) = helix_view::current!(editor);
    view.check_jump(doc);
}

/// Drops the entries of the jumplist that share a line with a later one.
fn cleanup(editor: &mut Editor) {
    let cursor = marks::cursor_pos(editor);
    let view_id = editor.tree.focus;
    let lines: Vec<usize> = {
        let view = editor.tree.get(view_id);
        view.jumps
            .iter()
            .map(|entry| match editor.document(entry.doc_id) {
                Some(doc) => entry.pos(doc).0,
                None => entry.pos_in_file().0,
            })
            .collect()
    };
    let view = editor.tree.get_mut(view_id);
    let cursor = (view.doc, cursor.0);
    view.jumps.cleanup(&lines, Some(cursor));
}

/// Moves `count` entries in the jumplist, to older ones if it is negative.
/// Returns whether there was such an entry.
pub fn jump(editor: &mut Editor, mut count: isize) -> bool {
    cleanup(editor);
    let view_id = editor.tree.focus;
    let entry = loop {
        let view = editor.tree.get(view_id);
        let (len, current) = (view.jumps.len(), view.jumps.current());
        match current.checked_add_signed(count) {
            Some(to) if to < len => {}
            _ => return false,
        }
        let mut current = current;
        if current == len {
            // the first walk after a jump: the cursor is the newest entry,
            // and the walk starts from it
            set_pcmark(editor);
            current = editor.tree.get(view_id).jumps.len() - 1;
        }
        let Some(to) = current.checked_add_signed(count) else {
            editor.tree.get_mut(view_id).jumps.set_current(current);
            return false;
        };
        let view = editor.tree.get_mut(view_id);
        view.jumps.set_current(to);
        let Some(entry) = view.jumps.get(to).copied() else {
            return false;
        };
        if editor.document(entry.doc_id).is_some() {
            break entry;
        }
        // an entry the run before left, in a file that is not open yet:
        // the file is read, and the entry is in its buffer then
        if let Some(path) = editor.files.path_of(entry.doc_id).map(Path::to_path_buf) {
            let opened = editor.open(&path, helix_view::editor::Action::Load);
            let entry = editor.tree.get(view_id).jumps.get(to).copied();
            match (opened, entry) {
                (Ok(_), Some(entry)) if editor.document(entry.doc_id).is_some() => break entry,
                _ => {}
            }
        }
        // an entry whose buffer is gone is passed over
        count += count.signum();
    };
    editor.show_document(view_id, entry.doc_id);
    let doc = helix_view::doc!(editor);
    let pos = entry.pos(doc);
    if pos.0 > super::text::last_line(doc.text().slice(..)) {
        editor.set_error(INVALID_LINE);
        return false;
    }
    marks::set_cursor_at(editor, pos);
    true
}

/// `CTRL-O`, and `CTRL-I` or `<Tab>`.
fn walk(cx: &mut Cx, newer: bool) {
    let count = cx.count1() as isize;
    if jump(cx.helix.editor, if newer { count } else { -count }) {
        cx.state.want_column = None;
    } else {
        cx.fail();
    }
}

/// `g;` and `g,`.
fn change(cx: &mut Cx, newer: bool) {
    let count = cx.count1() as isize;
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let moved = doc
        .marks
        .changelist_move(view.id, if newer { count } else { -count });
    let last = super::text::last_line(doc.text().slice(..));
    match moved {
        // the list is at the entry, and the cursor stays where it is
        Ok((line, _)) if line > last => {
            cx.helix.editor.set_error(INVALID_LINE);
            cx.fail();
        }
        Ok(pos) => {
            marks::set_cursor_at(cx.helix.editor, pos);
            cx.state.want_column = None;
        }
        Err(empty) => {
            cx.helix.editor.set_error(if empty {
                "E664: Changelist is empty"
            } else if newer {
                "E663: At end of changelist"
            } else {
                "E662: At start of changelist"
            });
            cx.fail();
        }
    }
}

// ----- :jumps, :clearjumps and :changes -------------------------------------------

/// One row of `:jumps` or `:changes`: how far the entry `index` is from
/// `current`, with a `>` on the current one.
fn row(index: usize, current: usize, width: usize, (line, column): (usize, usize)) -> String {
    let marker = if index == current { '>' } else { ' ' };
    format!(
        "\n{marker} {:width$} {:5} {column:4} ",
        index.abs_diff(current),
        line + 1
    )
}

pub(super) const JUMPS_HEADING: &str = " jump line  col file/text";
pub(super) const CHANGES_HEADING: &str = "change line  col text";

/// What `:jumps` shows.
pub fn listing(editor: &mut Editor) -> String {
    cleanup(editor);
    let (view, doc) = helix_view::current_ref!(editor);
    let current = view.jumps.current();
    let mut out = String::from(JUMPS_HEADING);
    for (index, entry) in view.jumps.iter().enumerate() {
        let Some(other) = editor.document(entry.doc_id) else {
            // an entry in a file that is not open
            if let Some(path) = editor.files.path_of(entry.doc_id) {
                out.push_str(&row(index, current, 2, entry.pos_in_file()));
                let path = helix_stdx::path::get_relative_path(path);
                out.push_str(&path.to_string_lossy());
            }
            continue;
        };
        let pos = entry.pos(other);
        out.push_str(&row(index, current, 2, pos));
        if other.id() == doc.id() {
            out.push_str(&marks::line_text(doc, pos.0));
        } else {
            out.push_str(&other.display_name());
        }
    }
    if current == view.jumps.len() {
        out.push_str("\n>");
    }
    out
}

/// `:clearjumps`.
pub fn clear(editor: &mut Editor) {
    helix_view::view_mut!(editor).jumps.clear();
}

/// What `:changes` shows.
pub fn changes(editor: &Editor) -> String {
    let (view, doc) = helix_view::current_ref!(editor);
    let current = doc.marks.changelist_at(view.id);
    let list = doc.marks.changelist();
    let mut out = String::from(CHANGES_HEADING);
    for (index, &pos) in list.iter().enumerate() {
        out.push_str(&row(index, current, 3, pos));
        out.push_str(&marks::line_text(doc, pos.0));
    }
    if current == list.len() {
        out.push_str("\n>");
    }
    out
}
