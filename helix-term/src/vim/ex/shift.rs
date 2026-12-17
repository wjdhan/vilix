//! `:>` and `:<`: shift lines by `shiftwidth`.

use helix_core::{command_line::Args, Tendril, Transaction};
use helix_view::{
    marks::{After, ChangedAfter, CursorAfter, ExBlock, UndoLines},
    options::{Opt, Value},
};

use super::{line, lines};
use crate::{
    compositor,
    ui::PromptEvent,
    vim::{self, jumps, operators::indent_padding, text},
};

pub fn right(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        shift(cx, args.first().unwrap_or_default(), '>');
    }
    Ok(())
}

pub fn left(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        shift(cx, args.first().unwrap_or_default(), '<');
    }
    Ok(())
}

/// Shifts the lines of the range, or `{count}` lines from its last one,
/// once for the name and once more for every further `>` or `<`.
fn shift(cx: &mut compositor::Context, arguments: &str, name: char) {
    let mut amount = 1;
    let mut rest = arguments.trim_start();
    while let Some(more) = rest.strip_prefix(name) {
        amount += 1;
        rest = more.trim_start();
    }
    let count = match line::count(rest) {
        Ok(count) => count,
        Err(message) => return cx.editor.set_error(message),
    };
    let editor = &mut *cx.editor;
    if editor.option(Opt::Modifiable) == Value::Bool(false) {
        return editor.set_error("E21: Cannot make changes, 'modifiable' is off");
    }
    let (first, last) = line::lines_counted(editor, count);
    let number = |opt| match editor.option(opt) {
        Value::Number(n) => usize::try_from(n).unwrap_or(0),
        _ => 0,
    };
    let tab = number(Opt::Tabstop).max(1);
    let step = match number(Opt::Shiftwidth) {
        0 => tab,
        n => n,
    };
    let round = editor.options.shiftround;
    let spaces = editor.option(Opt::Expandtab) == Value::Bool(true);
    let saved = lines::coords_in_line(editor, first);
    // where the cursor was is where `''` goes back to
    jumps::set_pcmark(editor);
    let (_, doc) = helix_view::current_ref!(editor);
    let t = doc.text().slice(..);
    let changes: Vec<_> = (first..=last)
        .filter_map(|i| {
            let start = text::line_start(t, i);
            let end = text::line_end(t, i);
            if start == end {
                return None;
            }
            let s = t.slice(start..end).to_string();
            let len = s.len() - s.trim_start_matches([' ', '\t']).len();
            let old = s[..len]
                .chars()
                .fold(0, |n, c| n + if c == '\t' { tab - n % tab } else { 1 });
            let new = match (name, round) {
                ('<', true) => (old.saturating_sub(1) / step).saturating_sub(amount - 1) * step,
                ('<', false) => old.saturating_sub(step.saturating_mul(amount)),
                (_, true) => (old / step + amount) * step,
                (_, false) => old + step * amount,
            };
            let prefix = indent_padding(0, new, tab, spaces);
            (prefix != s[..len]).then(|| (start, start + len, Some(Tendril::from(prefix))))
        })
        .collect();
    let changed = !changes.is_empty();
    lines::change(cx, None, None, |cx| {
        // an undo and a redo put the cursor in the first line of the range
        let origin = lines::in_line(cx.helix.editor, first);
        cx.begin_change(origin);
        if changed {
            let (view, doc) = helix_view::current!(cx.helix.editor);
            let tx = Transaction::change(doc.text(), changes.into_iter());
            doc.apply(&tx, view.id);
        } else {
            // the lines are saved for an undo all the same
            lines::step_of_nothing(cx, first);
        }
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, (first, 0), doc.text_width());
        let t = doc.text().slice(..);
        let end = text::coords(t, text::line_end(t, last)).1.saturating_sub(1);
        doc.change_marks = [Some((first, 0)), Some((last, end))];
        // an undo and a redo exchange all the lines of the range
        let after = After {
            cursor: CursorAfter::At(saved),
            changed: ChangedAfter::At((first, 0)),
            marks: Some([(first, 0), (last, 0)]),
        };
        Some(UndoLines::Ex {
            undo: after,
            redo: after,
            block: ExBlock::None,
        })
    });
    let editor = &mut *cx.editor;
    // the cursor goes to the last line: to its first character that is no
    // blank, but one line that did not change leaves it in its column
    let pos = if changed || first != last {
        let (_, doc) = helix_view::current_ref!(editor);
        text::first_nonblank(doc.text().slice(..), last)
    } else {
        lines::in_line(editor, last)
    };
    vim::set_cursor(editor, pos);
    line::keep_column(editor);
    // a shift leaves the cursor in a line that is displayed
    vim::fold::view_before_update(editor);
}
