//! The undo keys of family `repeat` (tickets 47 and 16).
//!
//! - `u`, `<Undo>` and `CTRL-R` with counts, `:undo` and `:redo`.
//! - `g-` and `g+`, `:undo {N}`, `:earlier` and `:later`: to another text
//!   state, in the order the states were made.
//! - `U`: the line changed last as it was before the latest changes in it.
//! - `undolevels`: how many undo steps are kept, and `u` that undoes
//!   itself where the option is not positive.
//!
//! An undo step that several commands made, as `:global` makes one, is
//! undone and redone command by command, as far as the cursor and the
//! marks go ([`after_saved_step`]).
//!
//! A text state is a revision of the buffer's history: the revisions are
//! numbered as vim numbers its changes, and a walk to another one is a row
//! of single undo and redo steps, each of which leaves the cursor and the
//! marks as `u` and `CTRL-R` do.

use helix_core::history::Step;
use helix_view::{
    document::{touched_lines, LineUndo},
    marks::{ChangedAfter, CursorAfter},
    options::Opt,
    Editor,
};

use super::{text, Bindings, Command, Cx, Refused};

const OLDEST: &str = "Already at oldest change";
const NEWEST: &str = "Already at newest change";

/// Registers the bindings of this module.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[("g-", "Older text state"), ("g+", "Newer text state")]);
    // they change text, though they are no Change
    let walks = |run: fn(&mut Cx)| Command {
        refused: Some(Refused::InPlace),
        ..Command::new(run)
    };
    bindings.normal("u", walks(undo));
    bindings.normal("<Undo>", walks(undo));
    bindings.normal("<C-r>", walks(redo));
    bindings.normal("U", walks(line_undo));
    // the Oracle goes to another text state where `modifiable` is off
    bindings.normal("g-", Command::new(older));
    bindings.normal("g+", Command::new(newer));
}

/// The option `undolevels`.
fn levels(editor: &Editor) -> i64 {
    match editor.option(Opt::Undolevels) {
        helix_view::options::Value::Number(levels) => levels,
        _ => 1000,
    }
}

/// A new undo step was made: no more of them are kept than `undolevels`
/// allows.
pub(super) fn step_made(editor: &mut Editor) {
    let levels = levels(editor);
    helix_view::doc_mut!(editor).limit_undo(levels);
}

/// Undoes or redoes one undo step. The history leaves the cursor where it
/// was when the Change it undoes or redoes began. Says whether there was a
/// step.
///
/// `want` is the screen column vertical Motions aim for, if it is not the
/// one of the cursor.
fn step(editor: &mut Editor, undo: bool, want: Option<usize>) -> bool {
    let startofline = editor.options.startofline;
    let (each_line, keep_jumps) = (editor.ex.each_line, editor.ex.keep_jumps);
    let (view, doc) = helix_view::current!(editor);
    let before = doc.text().clone();
    let changed_before = doc.marks.get('.');
    if undo {
        // what a command that holds the history changed so far is the
        // step that is undone: it is a revision before it is looked at
        if doc.history_held && doc.has_pending_changes() {
            // A line exchanged by undo is no longer a pending match, even
            // when its replacement has exactly the same text.
            let batch = doc.take_saved_lines();
            if let (Some(global), Some(saved)) = (editor.ex.global.as_mut(), &batch) {
                global.lines.retain(|&anchor| {
                    doc.marks
                        .resolve(anchor, false)
                        .is_some_and(|(line, _)| !saved.undoes_line(line))
                });
            }
            doc.commit_held_changes(view);
            if let Some(saved) = batch {
                let revision = doc.get_current_revision();
                if !each_line {
                    doc.saved_steps.insert(revision, saved);
                }
                doc.save_lines();
            }
        } else {
            doc.commit_changes(view);
        }
    }
    let revision = doc.get_current_revision();
    let original = helix_core::DocumentText::new(before.slice(..), doc.line_ending);
    let left_at = text::coords(original, doc.selection(view.id).primary().cursor(original));
    let left = helix_view::view::JumpEntry::new(doc, left_at);
    let moved = if undo { doc.undo(view) } else { doc.redo(view) };
    if !moved {
        return false;
    }
    // the place the cursor leaves is the context mark, but not in the
    // command of a `:global`, which set it
    if !(each_line || keep_jumps) {
        view.jumps.push(left);
    }
    let revision = if undo {
        revision
    } else {
        doc.get_current_revision()
    };
    let touched = doc
        .revision_changes(revision, undo)
        .and_then(|changes| touched_lines(&changes, original));
    let last = text::last_line(doc.text().slice(..));
    // a line that is no more is still where the change was
    let first_changed = touched.map_or(0, |touched| touched.first);
    let lines = doc.undo_lines.get(&revision).copied();
    let changed = match lines {
        Some(helix_view::marks::UndoLines::Change {
            first, tail_only, ..
        }) if undo || tail_only => first + 1,
        Some(helix_view::marks::UndoLines::Added { first }) => first,
        // the lines saved last are the ones dealt with first by an undo
        Some(helix_view::marks::UndoLines::BlockInsert { first, last: below }) => {
            if undo || below == first {
                first
            } else {
                (first + 1).min(last)
            }
        }
        Some(helix_view::marks::UndoLines::Scripted {
            first,
            last: made_last,
        }) => if undo {
            first.unwrap_or(first_changed)
        } else {
            made_last
        }
        .min(last),
        // the line saved last is the one a redo is done with last
        Some(helix_view::marks::UndoLines::TypedOver {
            undo_changed,
            redo_changed,
            ..
        }) => if undo { undo_changed } else { redo_changed }.min(last),
        // the first line vim saved for the step, changed or not
        Some(
            helix_view::marks::UndoLines::Typed { first, .. }
            | helix_view::marks::UndoLines::Format { first, .. },
        ) => first.min(last),
        Some(helix_view::marks::UndoLines::Put {
            at_empty_end: Some((0, _)),
            ..
        }) => 0,
        // also where lines put after the last line were
        Some(helix_view::marks::UndoLines::Put { first, .. }) => first,
        _ => first_changed,
    };
    // an Ex command says itself what it leaves, and its saved lines only
    // move the marks
    let saved = doc
        .saved_steps
        .get(&revision)
        .filter(|_| !matches!(lines, Some(helix_view::marks::UndoLines::Ex { .. })))
        .cloned();
    match (lines, changed_before) {
        _ if saved.is_some() => {}
        // no line is changed
        (Some(helix_view::marks::UndoLines::Nothing { .. }), Some(pos)) => {
            doc.marks.set('.', pos);
        }
        (Some(helix_view::marks::UndoLines::Nothing { .. }), None) => {
            doc.marks.delete('.');
        }
        // the latest entry of the changelist is where the mark is
        _ => {
            doc.marks.set('.', (changed, 0));
            doc.marks.relocate_change(view.id, (changed, 0));
        }
    }
    doc.change_marks = match lines {
        Some(helix_view::marks::UndoLines::Change {
            first,
            last: bottom,
            ..
        }) => [
            (first.min(last), 0),
            ((if undo { bottom } else { first + 1 }).min(last), 0),
        ],
        // the lines below the first end one line below it at least
        Some(helix_view::marks::UndoLines::BlockInsert { first, last: below }) => {
            [(first.min(last), 0), (below.max(first + 1).min(last), 0)]
        }
        Some(helix_view::marks::UndoLines::Nothing { at }) => {
            [(at.min(last), 0), (at.min(last), 0)]
        }
        Some(
            helix_view::marks::UndoLines::Put {
                top: first,
                undo_end: undo_last,
                redo_end: redo_last,
                ..
            }
            | helix_view::marks::UndoLines::Format {
                first,
                undo_end: undo_last,
                redo_end: redo_last,
            }
            | helix_view::marks::UndoLines::Typed {
                first,
                undo_end: undo_last,
                redo_end: redo_last,
            }
            | helix_view::marks::UndoLines::TypedOver {
                first,
                undo_end: undo_last,
                redo_end: redo_last,
                ..
            },
        ) => [
            // put lines begin no later than the text ended before the step
            (
                if matches!(lines, Some(helix_view::marks::UndoLines::Put { .. })) {
                    first.min(text::last_line(before.slice(..)))
                } else {
                    first
                }
                .min(last),
                0,
            ),
            ((if undo { undo_last } else { redo_last }).min(last), 0),
        ],
        _ => match touched {
            // the first line of them, which is none after the end of the
            // text as it was, and the last one that took their place
            Some(touched) => [
                (
                    touched
                        .first
                        .min(text::last_line(before.slice(..)))
                        .min(last),
                    0,
                ),
                ((touched.first + touched.after.max(1) - 1).min(last), 0),
            ],
            None => super::registers::marks_of_undo(before.slice(..), doc.text().slice(..)),
        },
    }
    .map(Some);
    // where the cursor goes in a line it is not told the column of: in
    // the column vertical Motions aim for, or with `startofline` on the
    // first character that is no blank
    let in_line = |text: helix_core::DocumentText, line: usize, tab_width: usize| {
        if startofline {
            return text::first_nonblank(text, line);
        }
        let column = want.unwrap_or_else(|| {
            text::column_of(original, text::at_coords(original, left_at), tab_width)
        });
        text::at_column(text, line, column, tab_width)
    };
    // A put above a fold can insert lines well above the cursor. Redo
    // places the cursor at the insertion if the saved cursor was below
    // all the lines inserted (and not the first line below them).
    if let Some(helix_view::marks::UndoLines::Put {
        first,
        top,
        redo_end,
        undo_end,
        characterwise: false,
        ..
    }) = lines
    {
        let text = doc.buffer_text();
        let cursor = text::line_of(text, doc.selection(view.id).primary().cursor(text));
        if !undo && first == top && cursor > first + redo_end.saturating_sub(undo_end) {
            let pos = in_line(text, first.min(last), doc.tab_width());
            doc.set_selection(view.id, helix_core::Selection::point(pos));
        }
    }
    if let Some(helix_view::marks::UndoLines::Format {
        first,
        undo_end,
        redo_end,
    }) = lines
    {
        let text = doc.buffer_text();
        let origin = text::line_of(text, doc.selection(view.id).primary().cursor(text));
        let end = if undo { undo_end } else { redo_end };
        // A cursor outside the exchanged block goes to its first line,
        // unless it was on the line just above or below it.
        if origin + 1 < first || origin > end + 1 {
            let pos = in_line(text, first, doc.tab_width());
            doc.set_selection(view.id, helix_core::Selection::point(pos));
        }
    }
    if let Some(helix_view::marks::UndoLines::Ex {
        undo: undone, redo, ..
    }) = lines
    {
        let after = if undo { undone } else { redo };
        match (after.changed, changed_before) {
            (ChangedAfter::Text, _) => {}
            (ChangedAfter::At(pos), _) | (ChangedAfter::Keep, Some(pos)) => {
                doc.marks.set('.', pos);
            }
            (ChangedAfter::Keep, None) => doc.marks.delete('.'),
        }
        if let Some([start, end]) = after.marks {
            doc.change_marks = [Some(start), Some(end)];
        }
        let text = doc.buffer_text();
        let tab_width = doc.tab_width();
        let pos = match after.cursor {
            CursorAfter::Keep => None,
            CursorAfter::At((line, column)) => {
                let line = line.min(last);
                Some(text::at_coords(text, (line, column)).min(text::line_end(text, line)))
            }
            CursorAfter::Line(line) => Some(in_line(text, line.min(last), tab_width)),
        };
        if let Some(pos) = pos {
            doc.set_selection(view.id, helix_core::Selection::point(pos));
        }
    }
    if let Some(saved) = saved {
        let lines_before = text::last_line(before.slice(..)) + 1;
        let (line, marks) = after_saved_step(&saved, undo, left_at.0, lines_before);
        doc.change_marks = marks.map(|line| Some((line.min(last), 0)));
        let text = doc.buffer_text();
        let tab_width = doc.tab_width();
        // one line below where the first command began is that line
        let line = if line == saved.cursor.0 + 1 {
            line - 1
        } else {
            line
        };
        let pos = if line > last {
            let first = doc
                .folds(view.id)
                .and_then(|folds| folds.closed_at(last, view.folds_shown(doc)))
                .map(|(first, _)| first);
            first.map_or_else(
                || in_line(text, last, tab_width),
                |first| text::line_start(text, first),
            )
        } else if line == saved.cursor.0 {
            text::at_coords(text, saved.cursor).min(text::line_end(text, line))
        } else {
            in_line(text, line, tab_width)
        };
        doc.set_selection(view.id, helix_core::Selection::point(pos));
    }
    // as after a command: the cursor is on a character, and a step that
    // left it where it was leaves the mark `'` what it was, too
    let pos = super::cursor(editor);
    super::set_cursor(editor, pos);
    let (view, doc) = helix_view::current!(editor);
    view.check_jump(doc);
    true
}

/// What an undo or a redo of a step that several commands made leaves: the
/// line of the cursor, and the lines of the marks `[` and `]`. The cursor
/// was in the line `cursor`, and the text had `lines` lines.
///
/// The commands are gone through one by one, the last first for an undo.
/// The cursor goes to the first line that one of them changes, if no
/// command before it changed a line above; a command whose lines hold the
/// place where the step began puts it there. The marks `[` and `]` take in
/// the lines of each command, and move with the lines above them.
fn after_saved_step(
    saved: &helix_view::marks::SavedStep,
    undo: bool,
    cursor: usize,
    lines: usize,
) -> (usize, [usize; 2]) {
    let mut commands: Vec<_> = saved.commands.iter().collect();
    if undo {
        commands.reverse();
    }
    let began = saved.cursor.0;
    let mut cursor = cursor;
    let mut top = usize::MAX;
    // the marks as lines from 1, so that the end can be before any line
    let (mut start, mut end) = (lines, 0);
    for (i, command) in commands.iter().enumerate() {
        let first = command.first;
        let (gone, come) = if undo {
            (command.after, command.before)
        } else {
            (command.before, command.after)
        };
        if first < top {
            if began + 1 >= first && began <= first + come {
                cursor = began;
                top = began;
            } else if command.same == come && top == usize::MAX && i + 1 == commands.len() {
                cursor = first;
                top = first;
            } else if command.same < come {
                cursor = first + command.same;
                top = cursor;
            }
        }
        if gone != come {
            let moved = |line: usize| {
                if line > first + gone {
                    (line + come).saturating_sub(gone)
                } else {
                    line
                }
            };
            start = moved(start);
            end = moved(end);
        }
        start = start.min(first + 1);
        end = end.max(if come == 0 { first + 1 } else { first + come });
    }
    (cursor, [start.saturating_sub(1), end.saturating_sub(1)])
}

/// `u`, `count` times. Where `undolevels` is not positive `u` undoes
/// itself: it redoes what the last `u` undid.
fn undo_steps(editor: &mut Editor, count: usize, mut want: Option<usize>) {
    // in the command of a `:global`, what that `:global` changed so far is
    // all a count undoes
    let count = if editor.ex.each_line && helix_view::doc!(editor).has_pending_changes() {
        1
    } else {
        count
    };
    for _ in 0..count {
        let redo =
            helix_view::doc_mut!(editor).history.get_mut().undone_last() && levels(editor) <= 0;
        if !step(editor, !redo, want.take()) {
            editor.set_status(if redo { NEWEST } else { OLDEST });
            break;
        }
    }
}

/// `CTRL-R`, `count` times. Where `undolevels` is not positive there is
/// nothing it redoes: `u` does that.
fn redo_steps(editor: &mut Editor, count: usize, mut want: Option<usize>) {
    for _ in 0..count {
        if levels(editor) <= 0 || !step(editor, false, want.take()) {
            editor.set_status(NEWEST);
            break;
        }
    }
}

/// Goes to the text state `revision`, 0 being all that can be undone on
/// the way there. Says whether the text changed.
fn go_to(editor: &mut Editor, revision: usize) -> bool {
    let mut moved = false;
    loop {
        let doc = helix_view::doc_mut!(editor);
        let Some(next) = doc.history.get_mut().step_towards(revision) else {
            break;
        };
        if !step(editor, next == Step::Undo, None) {
            break;
        }
        moved = true;
    }
    moved
}

/// The current text state and the newest one.
fn states(editor: &mut Editor) -> (usize, usize) {
    let doc = helix_view::doc_mut!(editor);
    let history = doc.history.get_mut();
    (history.current_revision(), history.newest_revision())
}

/// `g-` and `:earlier {N}`: `count` text states back.
fn go_older(editor: &mut Editor, count: usize) {
    let target = helix_view::doc_mut!(editor)
        .history
        .get_mut()
        .relative_revision(count, true);
    if !go_to(editor, target) {
        editor.set_status(OLDEST);
    }
}

/// `g+` and `:later {N}`: `count` text states on.
fn go_newer(editor: &mut Editor, count: usize) {
    let target = helix_view::doc_mut!(editor)
        .history
        .get_mut()
        .relative_revision(count, false);
    if !go_to(editor, target) {
        editor.set_status(NEWEST);
    }
}

fn undo(cx: &mut Cx) {
    cx.flush_step();
    undo_steps(cx.helix.editor, cx.count1(), cx.state.want_column);
    cx.state.want_column = None;
}

fn redo(cx: &mut Cx) {
    cx.flush_step();
    redo_steps(cx.helix.editor, cx.count1(), cx.state.want_column);
    cx.state.want_column = None;
}

fn older(cx: &mut Cx) {
    cx.flush_step();
    go_older(cx.helix.editor, cx.count1());
    cx.state.want_column = None;
}

fn newer(cx: &mut Cx) {
    cx.flush_step();
    go_newer(cx.helix.editor, cx.count1());
    cx.state.want_column = None;
}

/// `U`: the line changed last becomes what it was before the latest
/// changes in it. That is a change too, which `U` undoes again.
fn line_undo(cx: &mut Cx) {
    cx.flush_step();
    let cursor = cx.cursor();
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    let text = doc.buffer_text();
    let Some(saved) = doc
        .line_undo
        .clone()
        .filter(|saved| saved.line <= text::last_line(text))
    else {
        return cx.fail();
    };
    let (cursor_line, cursor_column) = text::coords(text, cursor);
    let on_line = cursor_line == saved.line;
    let (start, end) = (
        text::line_start(text, saved.line),
        text::line_end(text, saved.line),
    );
    let now: String = text.slice(start..end).into();
    // the cursor goes to the line first, in the column it has: an undo of
    // this puts it back there, or where it is now if that is the line just
    // above or below
    let begin = if cursor_line.abs_diff(saved.line) == 1 {
        cursor
    } else {
        text::at_coords(text, (saved.line, cursor_column)).min(end)
    };
    cx.begin_change(begin);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let transaction = helix_core::Transaction::change(
        doc.text(),
        [(start, end, Some(saved.text.as_str().into()))].into_iter(),
    );
    doc.apply(&transaction, view.id);
    doc.line_undo = Some(LineUndo {
        line: saved.line,
        text: now,
        column: if on_line { cursor_column } else { saved.column },
    });
    // the marks `[` and `]` stay what they are
    doc.marks
        .changed(view.id, (saved.line, 0), doc.text_width());
    let text = doc.buffer_text();
    let pos =
        text::at_coords(text, (saved.line, saved.column)).min(text::line_end(text, saved.line));
    cx.set_cursor(pos);
}

/// The Ex commands of the undo keys.
pub mod ex {
    use std::time::Duration;

    use helix_core::command_line::Args;

    use super::{go_newer, go_older, go_to, redo_steps, states, undo_steps};
    use crate::{compositor, ui::PromptEvent, vim::modifiable};

    type Result = anyhow::Result<()>;

    const E21: &str = "E21: Cannot make changes, 'modifiable' is off";

    /// `:undo`, `:undo {N}`, `:undo!` and `:undo! {N}`.
    fn undo_to(
        cx: &mut compositor::Context,
        args: Args,
        event: PromptEvent,
        forget: bool,
    ) -> Result {
        if event != PromptEvent::Validate {
            return Ok(());
        }
        let arg = args.first().unwrap_or_default().trim();
        if modifiable::is_off(cx.editor) {
            cx.editor.set_error(E21);
            return Ok(());
        }
        if arg.is_empty() {
            undo_steps(cx.editor, 1, None);
        } else {
            let Ok(number) = arg.parse::<usize>() else {
                cx.editor.set_error("E488: Trailing characters");
                return Ok(());
            };
            let doc = helix_view::doc_mut!(cx.editor);
            let history = doc.history.get_mut();
            let Some(target) = history.numbered_revision(number) else {
                cx.editor
                    .set_error(format!("E830: Undo number {number} not found"));
                return Ok(());
            };
            if forget && (target == history.current_revision() || !history.is_ancestor(target)) {
                cx.editor.set_error(
                    "E5767: Cannot use :undo! to redo or move to a different undo branch",
                );
                return Ok(());
            }
            // With a redo pending the numbered header is the first
            // change to discard, not the last change to keep.
            let discard_target = forget && number != 0 && history.can_redo();
            go_to(cx.editor, target);
            if discard_target {
                super::step(cx.editor, true, None);
            }
        }
        if forget {
            helix_view::doc_mut!(cx.editor)
                .history
                .get_mut()
                .forget_newer();
        }
        Ok(())
    }

    pub fn undo(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        undo_to(cx, args, event, false)
    }

    pub fn undo_bang(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        undo_to(cx, args, event, true)
    }

    pub fn redo(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> Result {
        if event == PromptEvent::Validate {
            if modifiable::is_off(cx.editor) {
                cx.editor.set_error(E21);
            } else {
                redo_steps(cx.editor, 1, None);
            }
        }
        Ok(())
    }

    /// How far `:earlier` and `:later` go.
    enum Span {
        /// `{N}`: text states.
        States(usize),
        /// `{N}s`, `{N}m`, `{N}h` and `{N}d`.
        Time(Duration),
        /// `{N}f`: writes of the file.
        Writes(usize),
    }

    fn span(arg: &str) -> Option<Span> {
        let arg = arg.trim();
        if arg.is_empty() {
            return Some(Span::States(1));
        }
        let digits = arg.len() - arg.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let number: u64 = arg[..digits].parse().ok()?;
        let seconds = |unit: u64| Span::Time(Duration::from_secs(number.saturating_mul(unit)));
        Some(match arg[digits..].trim() {
            "" => Span::States(number as usize),
            "s" => seconds(1),
            "m" => seconds(60),
            "h" => seconds(60 * 60),
            "d" => seconds(24 * 60 * 60),
            "f" => Span::Writes(number as usize),
            _ => return None,
        })
    }

    fn through_time(
        cx: &mut compositor::Context,
        args: Args,
        event: PromptEvent,
        earlier: bool,
    ) -> Result {
        if event != PromptEvent::Validate {
            return Ok(());
        }
        let Some(span) = span(args.first().unwrap_or_default()) else {
            cx.editor.set_error("E475: Invalid argument");
            return Ok(());
        };
        let (current, newest) = states(cx.editor);
        let doc = helix_view::doc_mut!(cx.editor);
        let target = match span {
            Span::States(count) => {
                if earlier {
                    go_older(cx.editor, count);
                } else {
                    go_newer(cx.editor, count);
                }
                return Ok(());
            }
            Span::Time(duration) => doc.history.get_mut().revision_at(duration, earlier),
            // the text as it was written, `count` writes before or after
            // the current text state; with no such write, the text before
            // the first change or the newest one
            Span::Writes(count) => {
                let mut written: Vec<usize> = doc.written_revisions().to_vec();
                written.dedup();
                if earlier {
                    written.retain(|&revision| revision < current);
                    count
                        .checked_sub(1)
                        .and_then(|back| written.iter().rev().nth(back).copied())
                        .unwrap_or(if count == 0 { current } else { 0 })
                } else {
                    written.retain(|&revision| revision > current);
                    count
                        .checked_sub(1)
                        .map_or(current, |on| written.get(on).copied().unwrap_or(newest))
                }
            }
        };
        if !go_to(cx.editor, target) {
            cx.editor.set_status(if earlier {
                super::OLDEST
            } else {
                super::NEWEST
            });
        }
        Ok(())
    }

    pub fn earlier(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        through_time(cx, args, event, true)
    }

    pub fn later(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        through_time(cx, args, event, false)
    }
}
