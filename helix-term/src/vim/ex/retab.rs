//! `:[range]ret[ab][!] [new_tabstop]`: the runs of blanks that hold a tab
//! are written again for the new `tabstop`, and with `!` the runs of
//! spaces as well. The text stays in the screen columns it is in.

use helix_core::{command_line::Args, Tendril, Transaction};
use helix_view::{
    editor::SetScope,
    marks::{After, ChangedAfter, ExBlock, UndoLines},
    options::{Opt, Value},
};

use super::{line, lines};
use crate::{
    compositor,
    ui::PromptEvent,
    vim::{self, marks, modifiable, options, text},
};

pub fn retab(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), false);
    }
    Ok(())
}

pub fn retab_bang(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), true);
    }
    Ok(())
}

/// Reads the new `tabstop`; `None` for the one there is.
fn read_tabstop(arguments: &str) -> Result<Option<usize>, String> {
    let arguments = arguments.trim();
    if arguments.is_empty() {
        return Ok(None);
    }
    if arguments.starts_with('-') && arguments[1..].bytes().all(|b| b.is_ascii_digit()) {
        return Err("E487: Argument must be positive".into());
    }
    match arguments.parse::<usize>() {
        Ok(0) => Ok(None),
        Ok(tabstop) if tabstop <= 9999 && arguments.bytes().all(|b| b.is_ascii_digit()) => {
            Ok(Some(tabstop))
        }
        _ => Err(format!("E475: Invalid argument: {arguments}")),
    }
}

/// What `line` is after `:retab`, if one of its runs of blanks is written
/// again: the line may then be what it was. `old` is the `tabstop` the
/// line is drawn with and `new` the one the blanks are written for;
/// `spaces` is `expandtab`, and `all` is the `!`.
fn retabbed(line: &str, old: usize, new: usize, spaces: bool, all: bool) -> Option<String> {
    let mut out = String::with_capacity(line.len());
    let mut written = false;
    // the screen column and the run of blanks that ends there
    let mut column = 0;
    let mut run = String::new();
    let mut run_start = 0;
    let rope = helix_core::Rope::from_str(line);
    let slice = rope.slice(..);
    let mut flush = |out: &mut String, run: &mut String, start: usize, end: usize| {
        if run.is_empty() {
            return;
        }
        let tab = run.contains('\t');
        let width = end - start;
        if tab || (all && width > 1) {
            let (tabs, blanks) = if spaces {
                (0, width)
            } else {
                let first = new - start % new;
                if first <= width {
                    (1 + (width - first) / new, (width - first) % new)
                } else {
                    (0, width)
                }
            };
            if spaces || tab || tabs + blanks < width {
                written = true;
                out.extend(std::iter::repeat_n('\t', tabs));
                out.extend(std::iter::repeat_n(' ', blanks));
                run.clear();
                return;
            }
        }
        out.push_str(run);
        run.clear();
    };
    for (at, start, width) in text::cells(slice, 0, old) {
        let end = at + helix_core::graphemes::next_grapheme_boundary(slice.slice(at..), 0);
        let cell = slice.slice(at..end).to_string();
        if cell == " " || cell == "\t" {
            if run.is_empty() {
                run_start = start;
            }
            run.push_str(&cell);
        } else {
            flush(&mut out, &mut run, run_start, start);
            out.push_str(&cell);
        }
        column = start + width;
    }
    flush(&mut out, &mut run, run_start, column);
    written.then_some(out)
}

fn run(cx: &mut compositor::Context, arguments: &str, all: bool) {
    let tabstop = match read_tabstop(arguments) {
        Ok(tabstop) => tabstop,
        Err(message) => return cx.editor.set_error(message),
    };
    if modifiable::is_off(cx.editor) {
        return cx.editor.set_error(lines::E21);
    }
    let count = lines::line_count(cx.editor);
    let (first, last) = match cx.editor.ex.range {
        Some(_) => line::lines(cx.editor),
        None => (0, count - 1),
    };
    let old = helix_view::doc!(cx.editor).tab_width();
    let new = tabstop.unwrap_or(old);
    let spaces = cx.editor.option(Opt::Expandtab) == Value::Bool(true);
    // the lines that are written again, and whether they are others then
    let written: Vec<(usize, String, bool)> = lines::text_of(cx.editor, first, last)
        .into_iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let after = retabbed(&line, old, new, spaces, all)?;
            let changed = after != line;
            Some((first + i, after, changed))
        })
        .collect();
    let saved = marks::cursor_pos(cx.editor);
    // the column vertical Motions aim for is the one the cursor keeps
    let want = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        cx.editor
            .ex
            .want_column
            .unwrap_or_else(|| text::column_of(doc.text().slice(..), vim::cursor(cx.editor), old))
    };
    if let (Some(top), Some(bottom)) = (written.first(), written.last()) {
        let (top, bottom) = (top.0, bottom.0);
        // an undo and a redo go to the first line that is another
        let target = written
            .iter()
            .find(|(.., changed)| *changed)
            .map_or(top, |(line, ..)| *line);
        // and back to where the cursor was if that is in the line or
        // next to it
        let cursor = lines::cursor_after(&[(target, 1)], saved, count);
        lines::change(cx, None, None, |cx| {
            cx.begin_change(cx.cursor());
            let (view, doc) = helix_view::current!(cx.helix.editor);
            let range = doc.change_marks;
            let t = doc.text().slice(..);
            let changes: Vec<_> = written
                .iter()
                .filter(|(.., changed)| *changed)
                .map(|(line, after, _)| {
                    (
                        text::line_start(t, *line),
                        text::line_end(t, *line),
                        Some(Tendril::from(after.as_str())),
                    )
                })
                .collect();
            if changes.is_empty() {
                // the lines are saved for an undo all the same
                lines::step_of_nothing(cx, top);
            } else {
                let transaction = Transaction::change(doc.text(), changes.into_iter());
                // the marks stay where they are, in their lines
                let marks = doc.marks.clone();
                doc.apply(&transaction, view.id);
                doc.marks = marks;
            }
            let (view, doc) = helix_view::current!(cx.helix.editor);
            doc.marks.changed(view.id, (top, 0), doc.text_width());
            // the marks `[` and `]` stay what they are
            doc.change_marks = range;
            Some(UndoLines::Ex {
                undo: After {
                    cursor,
                    changed: ChangedAfter::At((top, 0)),
                    marks: Some([(top, 0), (bottom, 0)]),
                },
                redo: After {
                    cursor,
                    changed: ChangedAfter::At((bottom, 0)),
                    marks: Some([(top, 0), (bottom, 0)]),
                },
                block: ExBlock::None,
            })
        });
    }
    if let Some(tabstop) = tabstop {
        if let Err(error) = options::set(cx.editor, &format!("tabstop={tabstop}"), SetScope::Local)
        {
            return cx.editor.set_error(error.to_string());
        }
    }
    // the cursor stays in its line, in the screen column it aimed for
    let pos = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        text::at_column(doc.text().slice(..), saved.0, want, doc.tab_width())
    };
    vim::set_cursor(cx.editor, pos);
    line::keep_column(cx.editor);
}
