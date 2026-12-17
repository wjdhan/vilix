//! The Ex commands that take whole lines: `:delete`, `:yank`, `:put`,
//! `:move`, `:copy` and `:t`, `:join`, and `:=`; and what the commands that
//! exchange lines for others share (`:sort`, a filter, `:read`, `:retab`).
//!
//! `:delete`, `:yank`, `:put` and `:join` do what `dd`, `yy`, `p` and `J`
//! do, on the lines of their range: they run those with a state of their
//! own, as one Change. Where the cursor and the marks are left is what the
//! Oracle was seen to leave.

use helix_core::{command_line::Args, Tendril, Transaction};
use helix_view::{
    marks::{After, ChangedAfter, CursorAfter, ExBlock, Pos, UndoLines},
    register::{self, Content, RegisterKind},
    Editor,
};

use super::line;
use crate::{
    commands, compositor,
    ui::PromptEvent,
    vim::{self, jumps, marks, modifiable, operators, registers, text, Cx, Region, RegionKind},
};

pub(super) const E21: &str = "E21: Cannot make changes, 'modifiable' is off";

type Result = anyhow::Result<()>;

/// Runs `run` as a command of Normal mode that makes one Change, with the
/// register `register` and the count `count`. It returns what an undo and
/// a redo of the Change leave, if that is not what they leave of the
/// command of Normal mode.
pub(super) fn change(
    cx: &mut compositor::Context,
    register: Option<char>,
    count: Option<usize>,
    run: impl FnOnce(&mut Cx) -> Option<UndoLines>,
) {
    let mut state = vim::State {
        want_column: cx.editor.ex.want_column,
        ..Default::default()
    };
    let mut helix = commands::Context {
        register: None,
        count: None,
        editor: cx.editor,
        callback: Vec::new(),
        on_next_key_callback: None,
        jobs: cx.jobs,
    };
    let mut vim = Cx {
        helix: &mut helix,
        state: &mut state,
        count,
        register,
        numbered_delete: false,
        arg: None,
        inner_count: None,
    };
    if let Some(step) = run(&mut vim) {
        state.undo_lines = Some(step);
    }
    vim::commit_step(&mut state, cx.editor);
}

/// The column of the cursor is the one vertical Motions aim for from now
/// on.
pub(super) fn forget_column(editor: &mut Editor) {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let pos = vim::cursor(editor);
    let column = if vim::fold::closed_at(editor, text::line_of(text, pos)).is_some() {
        0
    } else {
        text::column_of(text, pos, doc.tab_width())
    };
    editor.ex.kept_column = Some(column);
}

/// The position in `line`, from 0, in the column vertical Motions aim for,
/// or with `startofline` its first character that is no blank.
pub(super) fn in_line(editor: &Editor, line: usize) -> usize {
    if editor.options.startofline {
        return first_nonblank(editor, line);
    }
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let tab_width = doc.tab_width();
    let column = editor
        .ex
        .want_column
        .unwrap_or_else(|| text::column_of(text, vim::cursor(editor), tab_width));
    text::at_column(text, line.min(text::last_line(text)), column, tab_width)
}

/// Line and byte column of the position [`in_line`] gives.
pub(super) fn coords_in_line(editor: &Editor, line: usize) -> (usize, usize) {
    let pos = in_line(editor, line);
    let (_, doc) = helix_view::current_ref!(editor);
    text::coords(doc.text().slice(..), pos)
}

/// The position in `line`, from 0, at byte column `column`, on a
/// character: an Ex command that goes to a line keeps the column of the
/// cursor.
fn at_byte(editor: &Editor, line: usize, column: usize) -> usize {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    text::on_character(text, text::at_coords(text, (line, column)))
}

/// Puts the cursor in `line`, from 0, at byte column `column`, or with
/// `startofline` on its first character that is no blank.
fn go_to_byte(editor: &mut Editor, line: usize, column: usize) {
    if editor.options.startofline {
        let pos = first_nonblank(editor, line);
        vim::set_cursor(editor, pos);
        forget_column(editor);
    } else {
        let pos = at_byte(editor, line, column);
        vim::set_cursor(editor, pos);
        line::keep_column(editor);
    }
}

/// The byte column of the cursor once the range of the command put it in
/// `last`, the last line of the range: a range goes to its last line as a
/// vertical Motion does, and leaves a cursor that is there where it is.
fn column_in_range(editor: &Editor, last: usize) -> usize {
    let cursor = marks::cursor_pos(editor);
    // a `:global` put the cursor at the start of the line, and the column
    // is still the one vertical Motions aim for
    if cursor.0 == last && !editor.ex.each_line {
        cursor.1
    } else {
        coords_in_line(editor, last).1
    }
}

/// Where an undo or a redo puts the cursor that exchanges blocks of lines
/// one after the other, as it was seen in the Oracle. A block is the
/// number of lines above it and the number of lines it has after the
/// exchange. `saved` is where the cursor was when the command was entered,
/// `lines` the number of lines of the buffer after the step.
///
/// The cursor goes to the first line of the topmost block, and back to
/// where it was if that is in the block or next to it, or the line above
/// the one it would go to.
pub(super) fn cursor_after(blocks: &[(usize, usize)], saved: Pos, lines: usize) -> CursorAfter {
    let saved_line = saved.0 + 1;
    let mut topmost = usize::MAX;
    let mut line = saved_line;
    for (i, &(above, count)) in blocks.iter().enumerate() {
        if above >= topmost {
            continue;
        }
        if (above..=above + count + 1).contains(&saved_line) {
            line = saved_line;
            topmost = saved_line - 1;
        } else if count > 0 || (topmost == usize::MAX && i + 1 == blocks.len()) {
            line = above + 1;
            topmost = above;
        }
    }
    let mut line = line.min(lines);
    if line == saved_line + 1 {
        line = saved_line;
    }
    if line == saved_line {
        CursorAfter::At(saved)
    } else {
        CursorAfter::Line(line - 1)
    }
}

/// Makes an undo step that changes no text: vim saves the lines a command
/// is about to change, also when it then changes none. The marks stay
/// what they are.
pub(super) fn step_of_nothing(cx: &mut Cx, line: usize) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let text = doc.text().slice(..);
    let (start, end) = (text::line_start(text, line), text::line_end(text, line));
    // the text of the line, or of an empty line its line ending
    let end = if start == end {
        text::line_start(text, line + 1).max(end)
    } else {
        end
    };
    if start == end {
        return;
    }
    let same = text.slice(start..end).to_string();
    let transaction = Transaction::change(
        doc.text(),
        [(start, end, Some(Tendril::from(same)))].into_iter(),
    );
    let marks = doc.marks.clone();
    let change_marks = doc.change_marks;
    doc.apply(&transaction, view.id);
    doc.marks.put_back(marks);
    doc.change_marks = change_marks;
}

/// Puts `new` as lines of their own below line `dest`, from 1, or above the
/// first line if it is 0. The marks `.` and `[` are in the first of them
/// and `]` in the last one.
pub(super) fn insert_lines(cx: &mut Cx, dest: usize, new: &[String]) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let text = doc.text().slice(..);
    let lines = text::last_line(text) + 1;
    let ending = doc.line_ending.as_str();
    let joined = new.join(ending);
    // the buffer keeps its last line ending
    let (at, inserted) = if dest < lines {
        (text::line_start(text, dest), joined + ending)
    } else {
        (text::line_end(text, lines - 1), format!("{ending}{joined}"))
    };
    let transaction = Transaction::change(
        doc.text(),
        [(at, at, Some(Tendril::from(inserted)))].into_iter(),
    );
    doc.apply(&transaction, view.id);
    doc.marks.relocate_change(view.id, (dest, 0));
    doc.change_marks = [Some((dest, 0)), Some((dest + new.len() - 1, 0))];
}

/// Makes the lines `first..=last`, from 0, the lines `new`. A mark in one
/// of the first `keep` of them stays in its line; one in a later line of
/// them is gone. The marks `.`, `[` and `]` are left to the caller.
pub(super) fn replace_lines(cx: &mut Cx, first: usize, last: usize, new: &[String], keep: usize) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let text = doc.text().slice(..);
    let ending = doc.line_ending.as_str();
    let old = last - first + 1;
    let common = old.min(new.len());
    let to_end = last == text::last_line(text);
    let line = |i: usize| (text::line_start(text, i), text::line_end(text, i));
    let mut changes = Vec::new();
    for (i, wanted) in new.iter().enumerate().take(common) {
        let (start, end) = line(first + i);
        let rest = i + 1 == common;
        if rest && new.len() > old {
            // the lines there are more of follow the last one
            let more = new[common - 1..].join(ending);
            changes.push((start, end, Some(Tendril::from(more))));
        } else if rest && new.len() < old && to_end {
            // the last lines of the buffer go with the line ending before
            // them
            let end = text::line_end(text, last);
            changes.push((start, end, Some(Tendril::from(wanted.as_str()))));
        } else if text.slice(start..end) != wanted.as_str() {
            changes.push((start, end, Some(Tendril::from(wanted.as_str()))));
        }
    }
    if common == 0 {
        let (from, to) = if !to_end {
            (
                text::line_start(text, first),
                text::line_start(text, last + 1),
            )
        } else if first > 0 {
            (text::line_end(text, first - 1), text::line_end(text, last))
        } else {
            (0, text::line_end(text, last))
        };
        changes.push((from, to, None));
    } else if new.len() < old && !to_end {
        changes.push((
            text::line_start(text, first + common),
            text::line_start(text, last + 1),
            None,
        ));
    }
    if changes.is_empty() {
        return;
    }
    let transaction = Transaction::change(doc.text(), changes.into_iter());
    let marks = doc.marks.clone();
    doc.apply(&transaction, view.id);
    doc.marks.put_back(marks);
    if new.len() != old {
        let delta = new.len() as isize - old as isize;
        doc.marks.exchange_lines(first + keep, last, delta);
    }
}

pub(super) fn first_nonblank(editor: &Editor, line: usize) -> usize {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    text::first_nonblank(text, line.min(text::last_line(text)))
}

pub(super) fn line_count(editor: &Editor) -> usize {
    let (_, doc) = helix_view::current_ref!(editor);
    text::last_line(doc.text().slice(..)) + 1
}

/// Reads `[x] [count]`: the register and the count of `:delete` and
/// `:yank`. A number is the count.
fn register_and_count(
    arguments: &str,
) -> std::result::Result<(Option<char>, Option<usize>), String> {
    let arguments = arguments.trim();
    let mut chars = arguments.chars();
    match chars.next() {
        Some(name) if !name.is_ascii_digit() => {
            if !register::is_name(name) || !register::is_writable(name) {
                return Err(format!("E488: Trailing characters: {arguments}"));
            }
            Ok((Some(name), line::count(chars.as_str())?))
        }
        _ => Ok((None, line::count(arguments)?)),
    }
}

/// The region of the lines `first..=last`, from 0, that begins at `start`.
fn region(editor: &Editor, start: usize, last: usize) -> Region {
    let (_, doc) = helix_view::current_ref!(editor);
    Region {
        kind: RegionKind::Linewise,
        start,
        end: text::line_start(doc.text().slice(..), last),
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    }
}

/// `:[range]d[elete] [x] [count]`.
pub fn delete(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let (register, count) = match register_and_count(args.first().unwrap_or_default()) {
        Ok(read) => read,
        Err(message) => {
            cx.editor.set_error(message);
            return Ok(());
        }
    };
    if modifiable::is_off(cx.editor) {
        cx.editor.set_error(E21);
        return Ok(());
    }
    let (first, last) = line::lines_counted(cx.editor, count);
    let to_end = last + 1 == line_count(cx.editor);
    // where the cursor was is where `''` goes back to
    jumps::set_pcmark(cx.editor);
    if helix_view::doc!(cx.editor).has_no_lines() {
        // the buffer holds no line: there is none to delete
        return Ok(());
    }
    change(cx, register, None, |cx| {
        // an undo puts the cursor in the first line of the range
        let start = in_line(cx.helix.editor, first);
        vim::set_cursor(cx.helix.editor, start);
        let region = region(cx.helix.editor, start, last);
        registers::delete(cx, &region);
        // from the last line of the buffer, in a closed fold, the cursor
        // goes to the first line of the fold
        let last_now = line_count(cx.helix.editor).saturating_sub(1);
        let line = vim::fold::closed_at(cx.helix.editor, first.min(last_now))
            .filter(|_| to_end)
            .map_or(first, |(start, _)| start);
        let pos = first_nonblank(cx.helix.editor, line);
        cx.set_cursor(pos);
        helix_view::doc_mut!(cx.helix.editor).change_marks = [Some((first, 0)); 2];
        // the last lines of the buffer go with the line ending before
        // them: an undo adds lines there
        (to_end && first > 0).then_some(UndoLines::Added { first })
    });
    forget_column(cx.editor);
    Ok(())
}

/// `:[range]y[ank] [x] [count]`: the cursor stays where it is.
pub fn yank(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let (register, count) = match register_and_count(args.first().unwrap_or_default()) {
        Ok(read) => read,
        Err(message) => {
            cx.editor.set_error(message);
            return Ok(());
        }
    };
    let (first, last) = line::lines_counted(cx.editor, count);
    let cursor = {
        let (view, doc) = helix_view::current_ref!(cx.editor);
        doc.selection(view.id).clone()
    };
    change(cx, register, None, |cx| {
        let start = cx.with_text(|text| text::line_start(text, first));
        let region = region(cx.helix.editor, start, last);
        registers::yank(cx, &region);
        None
    });
    let (view, doc) = helix_view::current!(cx.editor);
    doc.set_selection(view.id, cursor);
    Ok(())
}

pub fn put(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event == PromptEvent::Validate {
        put_lines(cx, args.first().unwrap_or_default(), false);
    }
    Ok(())
}

pub fn put_bang(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event == PromptEvent::Validate {
        put_lines(cx, args.first().unwrap_or_default(), true);
    }
    Ok(())
}

/// `:[line]pu[t] [x]` and `:[line]pu[t]! [x]`: the text of a register as
/// lines of their own below the line, or above it. Line 0 is above line 1.
fn put_lines(cx: &mut compositor::Context, arguments: &str, above: bool) {
    let arguments = arguments.trim();
    let mut chars = arguments.chars();
    let name = chars.next();
    let rest = chars.as_str().trim();
    let trailing = match name {
        Some(name) if !register::is_name(name) => arguments,
        _ => rest,
    };
    if !trailing.is_empty() {
        return cx
            .editor
            .set_error(format!("E488: Trailing characters: {trailing}"));
    }
    if modifiable::is_off(cx.editor) {
        return cx.editor.set_error(E21);
    }
    let top = cx.editor.ex.range.is_some_and(|range| range.end == 0);
    let line = line::lines(cx.editor).1;
    // the cursor goes to the line, in its column
    let column = marks::cursor_pos(cx.editor).1;
    let start = at_byte(cx.editor, line, column);
    vim::set_cursor(cx.editor, start);
    line::keep_column(cx.editor);
    let here = marks::cursor_pos(cx.editor);
    helix_view::doc_mut!(cx.editor).change_marks = [Some(here); 2];
    let content = match name {
        // the black hole gives a line of nothing
        Some('_') => Some(Content::new("", RegisterKind::Charwise)),
        // the line that runs is in the history of the command line
        // already: the register is the line before it
        Some(':') if cx.editor.ex.entered => cx
            .editor
            .registers
            .history(':', cx.editor)
            .and_then(|mut lines| lines.nth(1))
            .map(|line| Content::new(line, RegisterKind::Charwise)),
        name => cx.editor.registers.content(name, cx.editor),
    };
    let Some(content) = content else {
        // the line was saved for an undo already: there is an undo step,
        // of nothing
        let below = (line + 1).min(line_count(cx.editor) - 1);
        change(cx, None, None, |cx| {
            cx.begin_change(start);
            registers::save_unchanged_line(cx, line);
            helix_view::doc_mut!(cx.helix.editor)
                .describe_saved_lines([registers::put_entry(line + 1, 0)]);
            let after = After {
                cursor: CursorAfter::Keep,
                changed: ChangedAfter::Keep,
                marks: Some([(below, 0); 2]),
            };
            Some(UndoLines::Ex {
                undo: after,
                redo: after,
                block: ExBlock::None,
            })
        });
        cx.editor.ex.forget_line = true;
        return cx.editor.set_error(match name {
            Some(name) => format!("E353: Nothing in register {name}"),
            None => "E353: Nothing in register \"".to_string(),
        });
    };
    let mut lines = content.lines().join("\n");
    lines.push('\n');
    let content = Content::new(lines, RegisterKind::Linewise);
    change(cx, None, None, |cx| {
        registers::put_text(cx, content, above || top);
        // the cursor goes to the last of the lines
        let last = helix_view::doc!(cx.helix.editor).change_marks[1].map_or(line, |end| end.0);
        let pos = first_nonblank(cx.helix.editor, last);
        cx.set_cursor(pos);
        if name == Some('.') {
            // the text inserted last is typed again: the marks are those
            // of an insert
            let (_, doc) = helix_view::current!(cx.helix.editor);
            let text = doc.text().slice(..);
            let end = text::coords(text, text::line_end(text, last));
            doc.change_marks[1] = Some(end);
            marks::insert_left(cx.helix.editor, end);
        }
        None
    });
    forget_column(cx.editor);
}

/// Reads the address `:move` and `:copy` take: the line the lines go
/// below, from 1, and 0 for above the first line.
fn destination(
    cx: &mut compositor::Context,
    arguments: &str,
) -> std::result::Result<usize, String> {
    match line::address(cx.editor, arguments)? {
        Some(line) if line <= line_count(cx.editor) => Ok(line),
        Some(_) => Err("E16: Invalid range".into()),
        // no address is none that is in the buffer
        None => Err("E16: Invalid range".into()),
    }
}

/// The text of the lines `first..=last`, from 0, without their line
/// endings.
pub(super) fn text_of(editor: &Editor, first: usize, last: usize) -> Vec<String> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    (first..=last)
        .map(|line| {
            text.slice(text::line_start(text, line)..text::line_end(text, line))
                .to_string()
        })
        .collect()
}

/// `:[range]co[py] {address}` and `:[range]t {address}`: a copy of the
/// lines goes below the line of the address.
pub fn copy(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let dest = match destination(cx, args.first().unwrap_or_default()) {
        Ok(dest) => dest,
        Err(message) => {
            cx.editor.set_error(message);
            return Ok(());
        }
    };
    if modifiable::is_off(cx.editor) {
        cx.editor.set_error(E21);
        return Ok(());
    }
    let (first, last) = line::lines(cx.editor);
    let count = last - first + 1;
    let lines = line_count(cx.editor);
    let copied = text_of(cx.editor, first, last);
    let saved = marks::cursor_pos(cx.editor);
    let column = column_in_range(cx.editor, last);
    let new_last = dest + count - 1;
    change(cx, None, None, |cx| {
        cx.begin_change(cx.cursor());
        insert_lines(cx, dest, &copied);
        // the marks begin no later than the text ended before the step
        let start = (dest.min(lines - 1), 0);
        Some(UndoLines::Ex {
            undo: After {
                cursor: cursor_after(&[(dest, 0)], saved, lines),
                changed: ChangedAfter::At((dest, 0)),
                marks: Some([start, start]),
            },
            redo: After {
                cursor: cursor_after(&[(dest, count)], saved, lines + count),
                changed: ChangedAfter::At((dest, 0)),
                marks: Some([start, (new_last, 0)]),
            },
            block: ExBlock::None,
        })
    });
    go_to_byte(cx.editor, new_last, column);
    Ok(())
}

/// `:[range]m[ove] {address}`: the lines go below the line of the address.
pub fn move_lines(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let dest = match destination(cx, args.first().unwrap_or_default()) {
        Ok(dest) => dest,
        Err(message) => {
            cx.editor.set_error(message);
            return Ok(());
        }
    };
    if modifiable::is_off(cx.editor) {
        cx.editor.set_error(E21);
        return Ok(());
    }
    let (first, last) = line::lines(cx.editor);
    if (first + 1..=last).contains(&dest) {
        cx.editor
            .set_error("E134: Cannot move a range of lines into itself");
        return Ok(());
    }
    let count = last - first + 1;
    let lines = line_count(cx.editor);
    let down = dest > last;
    // where the lines are afterwards
    let new_first = if down { dest - count } else { dest };
    let new_last = new_first + count - 1;
    let saved = marks::cursor_pos(cx.editor);
    let column = column_in_range(cx.editor, last);
    if new_first != first {
        // the lines between the first and the last one that change place
        let (top, bottom) = (first.min(dest), last.max(dest.saturating_sub(1)));
        let mut changed = text_of(cx.editor, top, bottom);
        if down {
            changed.rotate_left(count);
        } else {
            changed.rotate_right(count);
        }
        change(cx, None, None, |cx| {
            cx.begin_change(cx.cursor());
            let (view, doc) = helix_view::current!(cx.helix.editor);
            let text = doc.text().slice(..);
            let joined = changed.join(doc.line_ending.as_str());
            let transaction = Transaction::change(
                doc.text(),
                [(
                    text::line_start(text, top),
                    text::line_end(text, bottom),
                    Some(Tendril::from(joined)),
                )]
                .into_iter(),
            );
            doc.apply_move(&transaction, view.id, first, last, dest);
            // A move removes whole lines: no line is left saved for `U`.
            doc.line_undo = None;
            doc.change_marks = [Some((new_first, 0)), Some((new_last, 0))];
            // Vim copies the lines to where they go and then deletes them
            // where they were: an undo exchanges the two blocks, the one
            // made last first, and a redo the other way round.
            let old_last = lines - 1;
            let copies = dest;
            let (undo, redo) = if down {
                (
                    After {
                        cursor: cursor_after(&[(first, count), (copies, 0)], saved, lines),
                        changed: ChangedAfter::At((dest, 0)),
                        marks: Some([(first, 0), (dest.min(old_last), 0)]),
                    },
                    After {
                        cursor: cursor_after(&[(copies, count), (first, 0)], saved, lines),
                        changed: ChangedAfter::At((first, 0)),
                        marks: Some([(first, 0), (dest - 1, 0)]),
                    },
                )
            } else {
                (
                    After {
                        cursor: cursor_after(&[(last + 1, count), (copies, 0)], saved, lines),
                        changed: ChangedAfter::At((dest, 0)),
                        marks: Some([(dest, 0), (last, 0)]),
                    },
                    After {
                        cursor: cursor_after(&[(copies, count), (last + 1, 0)], saved, lines),
                        changed: ChangedAfter::At((last + 1, 0)),
                        marks: Some([(dest, 0), ((last + 1).min(old_last), 0)]),
                    },
                )
            };
            Some(UndoLines::Ex {
                undo,
                redo,
                block: ExBlock::Moved(first, last, dest),
            })
        });
    }
    go_to_byte(cx.editor, new_last, column);
    Ok(())
}

pub fn join(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event == PromptEvent::Validate {
        join_lines(cx, args.first().unwrap_or_default(), false);
    }
    Ok(())
}

pub fn join_bang(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event == PromptEvent::Validate {
        join_lines(cx, args.first().unwrap_or_default(), true);
    }
    Ok(())
}

/// `:[range]j[oin][!] [count]`: the lines of the range become one, as by
/// `J`, or with `!` as by `gJ`. One line is joined with the next one.
fn join_lines(cx: &mut compositor::Context, arguments: &str, raw: bool) {
    let count = match line::count(arguments) {
        Ok(count) => count,
        Err(message) => return cx.editor.set_error(message),
    };
    if modifiable::is_off(cx.editor) {
        return cx.editor.set_error(E21);
    }
    let (first, mut last) = line::lines_counted(cx.editor, count);
    let two_addresses = cx.editor.ex.range.is_some_and(|range| range.addresses == 2);
    if first == last && (count.is_some() || !two_addresses) {
        last += 1;
    }
    let last = last.min(line_count(cx.editor) - 1);
    // the cursor goes to the first line, in its column
    let column = marks::cursor_pos(cx.editor).1;
    if first == last {
        // nothing to join
        let pos = at_byte(cx.editor, first, column);
        vim::set_cursor(cx.editor, pos);
        line::keep_column(cx.editor);
        return;
    }
    change(cx, None, Some(last - first + 1), |cx| {
        let start = at_byte(cx.helix.editor, first, column);
        vim::set_cursor(cx.helix.editor, start);
        operators::join(cx, raw);
        // a redo puts the cursor in the column it was to have
        let again = (first, column);
        let pos = first_nonblank(cx.helix.editor, first);
        cx.set_cursor(pos);
        // an undo and a redo exchange every line that was joined, an
        // empty one too
        Some(UndoLines::Ex {
            undo: After {
                cursor: CursorAfter::Keep,
                changed: ChangedAfter::At((first, 0)),
                marks: Some([(first, 0), (last, 0)]),
            },
            redo: After {
                cursor: CursorAfter::At(again),
                changed: ChangedAfter::At((first, 0)),
                marks: Some([(first, 0), (first, 0)]),
            },
            block: ExBlock::Exchanged(first, last - first + 1, 1),
        })
    });
    forget_column(cx.editor);
}

/// What `:=` says of text after it, which the Oracle reads as an expression
/// of Lua.
const LUA: &str = "E15: Invalid expression: text after := is Lua, which vilix does not have";

/// `:[range]=`: says the number of the last line of the range, or of the
/// buffer.
pub fn line_number(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let arguments = args.first().unwrap_or_default().trim();
    if arguments.starts_with('!') {
        cx.editor.set_error("E477: No ! allowed");
        return Ok(());
    }
    // the Oracle reads what follows as an expression of Lua
    if !arguments.is_empty() {
        cx.editor.set_error(LUA);
        return Ok(());
    }
    let number = match cx.editor.ex.range {
        Some(range) => range.end.max(1),
        None => line_count(cx.editor),
    };
    cx.editor.set_status(number.to_string());
    Ok(())
}
