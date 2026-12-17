//! Normal-mode operators and simple changes that don't use a register.

use helix_core::{Assoc, Tendril, Transaction};
use helix_view::options::{Opt, Value};

use super::{text, Arg, Bindings, Command, Cx, Operator, Refused, Region, RegionKind};

pub(super) fn register(b: &mut Bindings) {
    b.describe_visual(&[
        ("gu", "Lowercase selection"),
        ("gU", "Uppercase selection"),
        ("g~", "Swap case in selection"),
        ("g?", "ROT13 selection"),
        ("gq", "Format selected lines"),
        ("gw", "Format selection, keep cursor"),
        ("gJ", "Join selected lines without spaces"),
    ]);
    b.describe_normal(&[
        ("gu", "Lowercase over motion"),
        ("gU", "Uppercase over motion"),
        ("g~", "Swap case over motion"),
        ("g?", "ROT13 over motion"),
        ("gq", "Format over motion"),
        ("gw", "Format over motion, keep cursor"),
        ("gJ", "Join without adding spaces"),
    ]);
    for (key, doubled, run) in [
        ("gu", "Lowercase lines", lower as fn(&mut Cx, &Region)),
        ("gU", "Uppercase lines", upper),
        ("g~", "Swap case on lines", swap),
        ("~", "Swap case on lines", swap),
        ("g?", "ROT13 lines", rot13),
        ("=", "Reindent lines", |cx, r| indent(cx, r, Indent::Equal)),
    ] {
        b.operator(key, Some(doubled), Operator::change(run));
    }
    // the filter opens the command line where no change can be made, too:
    // the Ex command it enters is what fails
    b.operator(
        "!",
        Some("Filter lines"),
        Operator {
            refused: None,
            ..Operator::change(filter)
        },
    );
    for (key, doubled, run, refused) in [
        (
            ">",
            "Shift lines right",
            (|cx, r| indent(cx, r, Indent::Right)) as fn(&mut Cx, &Region),
            Refused::AtStartOrInLine,
        ),
        (
            "<",
            "Shift lines left",
            |cx, r| indent(cx, r, Indent::Left),
            Refused::AtStartOrInLine,
        ),
        (
            "gq",
            "Format lines",
            |cx, r| format_lines(cx, r, false),
            Refused::InPlace,
        ),
        (
            "gw",
            "Format lines, keep cursor",
            |cx, r| format_lines(cx, r, true),
            Refused::InPlace,
        ),
    ] {
        b.operator(
            key,
            Some(doubled),
            Operator {
                refused: Some(refused),
                ..Operator::change(run)
            },
        );
    }
    b.normal("~", Command::change(tilde));
    b.normal("J", Command::change(|cx| join(cx, false)));
    b.normal("gJ", Command::change(|cx| join(cx, true)));
    b.normal(
        "r",
        Command {
            arg: Arg::Literal,
            ..Command::change(replace)
        },
    );
    b.normal("<C-a>", Command::change(|cx| number(cx, true)));
    b.normal("<C-x>", Command::change(|cx| number(cx, false)));
}

fn edit(cx: &mut Cx, start: usize, end: usize, new: &str) {
    cx.begin_change(cx.cursor());
    let doc = helix_view::doc!(cx.helix.editor);
    let tx = Transaction::change(
        doc.text(),
        [(start, end, Some(Tendril::from(new)))].into_iter(),
    );
    cx.apply(&tx);
}
/// Some Operators report a whole line or several successive edits to Vim's
/// changelist, even when the application applies a single transaction.
fn changed_at(cx: &mut Cx, pos: usize) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let position = text::coords(doc.text().slice(..), pos);
    doc.marks.changed(view.id, position, doc.text_width());
}

fn marks(cx: &mut Cx, start: usize, end: usize) {
    let m = cx.with_text(|t| [text::coords(t, start), text::coords(t, end)]);
    helix_view::doc_mut!(cx.helix.editor).change_marks = m.map(Some);
}
fn chars_at(cx: &Cx) -> (usize, usize, usize) {
    let start = cx.cursor();
    cx.with_text(|t| {
        let mut end = start;
        let mut n = 0;
        while n < cx.count1() {
            let next = text::next_char(t, end);
            if end == next {
                break;
            }
            end = next;
            n += 1;
        }
        (start, end, n)
    })
}
fn replace(cx: &mut Cx) {
    let (start, end, n) = chars_at(cx);
    if n != cx.count1() {
        return cx.fail();
    }
    let c = cx.arg.unwrap();
    if matches!(c, '\x05' | '\x19') {
        return replace_from_line(cx, start, n, c);
    }
    // typed after `CTRL-V`, the character is text and nothing else
    let literal = cx.state.literal_arg;
    let (line_break, tab) = (c == '\n' && !literal, c == '\t' && !literal);
    let doc = helix_view::doc!(cx.helix.editor);
    let mut last_tab_start = start;
    let new = if line_break {
        let mut s = doc.line_ending.as_str().to_string();
        if doc.option(Opt::Autoindent) == Value::Bool(true) {
            let t = doc.text().slice(..);
            let line = text::line_of(t, start);
            s.extend(
                t.slice(text::line_start(t, line)..start)
                    .chars()
                    .take_while(|c| matches!(c, ' ' | '\t')),
            );
        }
        s
    } else if tab {
        let t = doc.text().slice(..);
        let tab = doc.tab_width();
        let sw = opt_number(cx, Opt::Shiftwidth);
        let sw = if sw == 0 { tab } else { sw };
        let unit = if cx.helix.editor.options.smarttab && text::in_indent(t, start) {
            sw
        } else {
            match cx.helix.editor.option(Opt::Softtabstop) {
                Value::Number(n) if n < 0 => sw,
                Value::Number(n) if n > 0 => n as usize,
                _ => tab,
            }
        };
        let line = text::line_of(t, start);
        let col = text::cells(t, line, tab)
            .take_while(|(p, _, _)| *p < start)
            .map(|(_, col, width)| col + width)
            .last()
            .unwrap_or(0);
        let target = col + unit - col % unit + (n - 1) * unit;
        let expand = cx.helix.editor.option(Opt::Expandtab) == Value::Bool(true);
        if n > 1 {
            last_tab_start += indent_padding(col, target - unit, tab, expand).len();
        }
        let padding = indent_padding(col, target, tab, expand);
        if expand {
            last_tab_start = start + padding.len().saturating_sub(1);
        }
        padding
    } else {
        c.to_string().repeat(n)
    };
    let doc_ending_len = doc.line_ending.as_str().chars().count();
    let pos = start + new.chars().count() - usize::from(!line_break);
    edit(cx, start, end, &new);
    marks(cx, start, pos + usize::from(tab));
    if !line_break {
        changed_at(cx, if tab { last_tab_start } else { pos });
    }
    if tab || line_break {
        let end = cx.with_text(|t| text::coords(t, pos + usize::from(tab)));
        super::marks::insert_left(cx.helix.editor, end);
    }
    cx.set_cursor(if line_break && pos > start + doc_ending_len {
        pos - 1
    } else {
        pos
    });
    let typed = match c {
        // a control character is typed again after `CTRL-V`; the line
        // feed stands for NUL
        '\0' => "\x16\n".into(),
        c if literal && c.is_ascii_control() => format!("\x16{c}"),
        c => c.to_string(),
    };
    cx.helix.editor.registers.set_last_inserted(typed);
}

/// `r CTRL-E` and `r CTRL-Y`: each of the `n` characters from `start` gives
/// way to the character in its screen column in the line below or above.
/// Where that line has none there, the character stays.
fn replace_from_line(cx: &mut Cx, start: usize, n: usize, key: char) {
    let below = key == '\x05';
    let tab = helix_view::doc!(cx.helix.editor).tab_width();
    let (mut pos, mut last, mut changed) = (start, start, None);
    for nth in 0..n {
        let (next, found) = cx.with_text(|t| {
            let line = text::line_of(t, pos);
            let next = text::next_char(t, pos);
            // where the cursor was put, it is in the last column of a tab
            let column = text::cells(t, line, tab).find(|(at, _, _)| *at == pos).map(
                |(at, column, width)| match t.char(at) {
                    '\t' if nth == 0 => column + width - 1,
                    _ => column,
                },
            );
            let from = if below {
                (line < text::last_line(t)).then(|| line + 1)
            } else {
                line.checked_sub(1)
            };
            let found = column.zip(from).and_then(|(column, from)| {
                text::cells(t, from, tab)
                    .find(|(_, first, width)| (*first..first + width).contains(&column))
                    .map(|(at, _, _)| t.char(at))
            });
            (next, found)
        });
        last = pos;
        match found {
            Some(c) => {
                edit(cx, pos, next, &c.to_string());
                changed = Some(pos);
                pos += 1;
            }
            None => pos = next,
        }
    }
    if changed.is_none() {
        // it is an undo step all the same: one that changes nothing
        let (end, same) = cx.with_text(|t| {
            let end = text::next_char(t, start);
            (end, t.slice(start..end).to_string())
        });
        let marks = helix_view::doc!(cx.helix.editor).marks.clone();
        edit(cx, start, end, &same);
        helix_view::doc_mut!(cx.helix.editor).marks.put_back(marks);
    }
    marks(cx, start, last);
    if let Some(pos) = changed {
        changed_at(cx, pos);
    }
    cx.set_cursor(last);
    cx.helix
        .editor
        .registers
        .set_last_inserted(format!("\x16{key}"));
}

#[derive(Clone, Copy)]
enum Case {
    Lower,
    Upper,
    Swap,
    Rot13,
}
fn converted(s: &str, how: Case) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match how {
            Case::Lower => out.push(c.to_lowercase().next().unwrap()),
            Case::Upper | Case::Swap if matches!(how, Case::Upper) || c.is_lowercase() => {
                // Vim uses a single code point, not Unicode's full case expansion.
                let mut upper = c.to_uppercase();
                let first = upper.next().unwrap();
                out.push(if c == 'ß' {
                    'ẞ'
                } else if upper.next().is_some() {
                    c
                } else {
                    first
                });
            }
            Case::Upper | Case::Swap => out.push(c.to_lowercase().next().unwrap()),
            Case::Rot13 => out.push(match c {
                'A'..='M' | 'a'..='m' => (c as u8 + 13) as char,
                'N'..='Z' | 'n'..='z' => (c as u8 - 13) as char,
                _ => c,
            }),
        }
    }
    out
}
pub(super) fn lower(cx: &mut Cx, r: &Region) {
    case(cx, r, Case::Lower)
}
pub(super) fn upper(cx: &mut Cx, r: &Region) {
    case(cx, r, Case::Upper)
}
pub(super) fn swap(cx: &mut Cx, r: &Region) {
    case(cx, r, Case::Swap)
}
pub(super) fn rot13(cx: &mut Cx, r: &Region) {
    case(cx, r, Case::Rot13)
}
fn case(cx: &mut Cx, r: &Region, how: Case) {
    // a Motion that did not move from the start of a line
    let empty_at_start = cx.state.by_motion
        && !cx.state.to_line_end
        && r.kind == RegionKind::Charwise
        && r.start == r.end
        && !r.visual
        && !cx.state.on_object
        && cx.with_text(|t| text::coords(t, r.start).1 == 0);
    let (start, end, pos) = cx.with_text(|t| {
        let (first, last) = r.lines(t);
        if r.kind == RegionKind::Linewise {
            (
                text::line_start(t, first),
                text::line_end(t, last),
                // the lines of a Text object begin where the object does,
                // those of a Motion where the cursor or the Motion is,
                // whichever comes first. A doubled Operator on one line
                // stops no later than its first nonblank; on several it
                // keeps the column vertical Motions aim for.
                if cx.state.on_object || r.visual {
                    r.start
                } else if cx.state.doubled && first == last {
                    cx.cursor().min(text::first_nonblank(t, first))
                } else if cx.state.doubled {
                    text::at_column(
                        t,
                        first,
                        cx.want_column(),
                        helix_view::doc!(cx.helix.editor).tab_width(),
                    )
                } else if cx.helix.editor.options.startofline {
                    text::first_nonblank(t, first)
                } else {
                    r.start
                },
            )
        } else if empty_at_start && first > 0 {
            // the Oracle ends such a region in the line before, and takes
            // the line of the cursor whole
            (r.start, text::line_end(t, first), r.start)
        } else if empty_at_start {
            // in the first line there is no line before: one character
            (r.start, text::next_char(t, r.start), r.start)
        } else {
            (r.start, r.end, r.start)
        }
    });
    let (new, changed) = cx.with_text(|t| {
        let old = t.slice(start..end);
        let new = converted(&old.to_string(), how);
        let changed = old != new.as_str();
        (new, changed)
    });
    let mark = cx.with_text(|t| {
        let (line, col) = text::coords(t, end);
        let first = text::line_of(t, start);
        if empty_at_start && first > 0 {
            // where the region ends: after the line before
            (
                first - 1,
                text::line_end(t, first - 1) - text::line_start(t, first - 1),
            )
        } else if col == 0 && end > start && r.kind == RegionKind::Charwise {
            // the line break the region ends with
            text::coords(t, end - 1)
        } else {
            r.last_mark(t).unwrap_or((line, col.saturating_sub(1)))
        }
    });
    // the cursor is where the region begins before the text changes: an
    // undo puts it back there
    cx.begin_change(pos);
    if changed {
        edit(cx, start, end, &new)
    } else {
        // text that has that case already is an undo step all the same,
        // and no change as the marks see it: of lines it is the lines
        // whole, with their ends
        let (view, doc) = helix_view::current!(cx.helix.editor);
        let t = doc.text().slice(..);
        let end = if r.kind == RegionKind::Linewise {
            t.line_to_char((text::line_of(t, end) + 1).min(t.len_lines()))
        } else {
            end
        };
        if start < end {
            let same = Tendril::from(t.slice(start..end).to_string());
            let tx = Transaction::change(doc.text(), [(start, end, Some(same))].into_iter());
            doc.apply_same_text(&tx, view.id);
        } else {
            // of an empty line too
            let line = text::line_of(t, start);
            if text::is_empty_line(t, line) || r.visual {
                super::registers::save_unchanged_line(cx, line);
            } else {
                // text of no characters in a line that has some: an undo
                // and a redo exchange that line
                super::registers::step_of_nothing(cx, line, line);
            }
        }
        if r.visual && r.kind == RegionKind::Charwise {
            let only_break = cx.with_text(|t| {
                let line = text::line_of(t, start);
                (text::is_empty_line(t, line) && end <= start + 1).then_some(line)
            });
            if let Some(line) = only_break {
                // the line break of an empty line: the Oracle saves the
                // line below it too
                cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
                    first: line,
                    undo_end: line + 1,
                    redo_end: line + 1,
                });
            }
        }
    }
    let (first, last) = cx.with_text(|t| r.lines(t));
    if cx.state.undo_lines.is_none()
        && (r.kind == RegionKind::Linewise || (r.visual && first < last))
    {
        // an undo and a redo exchange every line of the region, an empty
        // one too
        cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
            first,
            undo_end: last,
            redo_end: last,
        });
    }
    let m = cx.with_text(|t| text::coords(t, start));
    helix_view::doc_mut!(cx.helix.editor).change_marks = [Some(m), Some(mark)];
    cx.set_cursor(pos);
}
fn tilde(cx: &mut Cx) {
    let (start, end, n) = chars_at(cx);
    if n == 0 && super::rests_past_end(cx.helix.editor) {
        // after the last character of a line there is none to change:
        // the cursor goes on to the next line
        let next = cx.with_text(|t| {
            let line = text::line_of(t, start);
            (line < text::last_line(t)).then(|| text::line_start(t, line + 1))
        });
        return match next {
            Some(next) => cx.set_cursor(next),
            None => {
                if cx.helix.editor.cmdwin.is_some() {
                    cx.set_cursor(start);
                }
                cx.fail();
            }
        };
    }
    if n == 0 {
        return cx.fail();
    }
    let (old, new) = cx.with_text(|t| {
        let old = t.slice(start..end).to_string();
        let new = converted(&old, Case::Swap);
        (old, new)
    });
    let next = start + new.chars().count();
    if old == new {
        // no character has another case: nothing changes, the cursor
        // moves, and it is an undo step all the same
        cx.begin_change(start);
        let line = cx.with_text(|t| text::line_of(t, start));
        super::registers::step_of_nothing(cx, line, line);
        return cx.set_cursor(next);
    }
    edit(cx, start, end, &new);
    let m = cx.with_text(|t| {
        let from = text::coords(t, start);
        let (line, col) = text::coords(t, text::on_character(t, next));
        [Some(from), Some((line, col.saturating_sub(1)))]
    });
    helix_view::doc_mut!(cx.helix.editor).change_marks = m;
    cx.set_cursor(next)
}

fn opt_number(cx: &Cx, opt: Opt) -> usize {
    match cx.helix.editor.option(opt) {
        Value::Number(n) => n as usize,
        _ => unreachable!(),
    }
}
fn opt_string(cx: &Cx, opt: Opt) -> String {
    match cx.helix.editor.option(opt) {
        Value::String(s) => s,
        _ => unreachable!(),
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Indent {
    Left,
    Right,
    Equal,
}
/// Fill display columns without disturbing text to the left.
pub(super) fn indent_padding(from: usize, to: usize, tab: usize, spaces: bool) -> String {
    let tabs = if spaces { 0 } else { to / tab - from / tab };
    let spaces = if tabs == 0 { to - from } else { to % tab };
    "\t".repeat(tabs) + " ".repeat(spaces).as_str()
}
pub(super) fn visual_indent(cx: &mut Cx, r: &Region, how: Indent) {
    indent_region(cx, r, how, true);
    shown_after_shift(cx, how);
}

fn indent(cx: &mut Cx, r: &Region, how: Indent) {
    indent_region(cx, r, how, false);
    shown_after_shift(cx, how);
}

/// A shift leaves the cursor in a line that is displayed: the folds that
/// hide it open, whatever `foldopen` says.
fn shown_after_shift(cx: &mut Cx, how: Indent) {
    if how != Indent::Equal {
        super::fold::view_before_update(cx.helix.editor);
    }
}

fn indent_region(cx: &mut Cx, r: &Region, how: Indent, visual: bool) {
    let tab = opt_number(cx, Opt::Tabstop);
    let step = match opt_number(cx, Opt::Shiftwidth) {
        0 => tab,
        n => n,
    };
    let round = cx.helix.editor.options.shiftround;
    let spaces = cx.helix.editor.option(Opt::Expandtab) == Value::Bool(true);
    let (first, last) = cx.with_text(|t| r.lines_of_text(t));
    let shifts = if visual { cx.count1() } else { 1 };
    let first_nonblank =
        cx.with_text(|t| text::coords(t, text::first_nonblank(t, r.lines_of_text(t).1)).1);
    let (origin, old_end) = cx.with_text(|t| {
        // Charwise, the region ends on its last character if it was
        // selected, if its Motion is inclusive, or if its Motion gave up
        // the start of the next line.
        let on_last = r.kind == RegionKind::Charwise
            && r.end > r.start
            && (visual
                || r.inclusive
                || (cx.state.on_object && !r.exclusive)
                || r.end == text::line_end(t, text::line_of(t, r.end)));
        // … but a region selected to after the last character of the
        // buffer ends there: no line break follows to end on
        let after_buffer = visual
            && r.repeated.is_none()
            && r.end == text::line_end(t, text::last_line(t))
            && helix_view::doc!(cx.helix.editor)
                .marks
                .visual_endpoints()
                .into_iter()
                .flatten()
                .any(|end| text::at_coords(t, end) == r.end);
        let end = if on_last && !after_buffer {
            helix_core::graphemes::prev_grapheme_boundary(t, r.end)
        } else {
            r.end
        };
        // An exclusive region made linewise by giving up the start of
        // the next line keeps that target column for the mark `]`.
        let end = if r.end_adjusted && r.kind == RegionKind::Linewise {
            (last, 0)
        } else {
            text::coords(t, end)
        };
        (text::coords(t, r.start), end)
    });
    // `$` wants the end of the line
    let to_line_end = cx.state.to_line_end;
    let want = if to_line_end {
        usize::MAX
    } else {
        cx.state.motion_want.unwrap_or_else(|| cx.want_column())
    };
    let doubled = cx.state.doubled;
    // A Text object selected as lines can end on the line break even
    // though the Normal-mode cursor is clipped to the last character.
    // So can the cursor of Visual mode itself, also when the dot command
    // selected with it.
    let head = if let Some((_, head)) = r.repeated.filter(|_| visual) {
        Some(cx.with_text(|t| text::coords(t, head)))
    } else if r.visual {
        helix_view::doc!(cx.helix.editor).marks.visual_endpoints()[1]
    } else {
        None
    }
    .unwrap_or_else(|| cx.with_text(|t| text::coords(t, cx.cursor())));
    // `>>` and `<<` begin in the column vertical Motions aim for, which an
    // Ex command can have left the cursor out of, or at the cursor if that
    // is before it
    let origin = if doubled && !visual && how != Indent::Equal && !to_line_end {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        let t = doc.text().slice(..);
        let aimed = text::coords(t, text::at_column(t, origin.0, want, doc.tab_width()));
        if head.0 == aimed.0 {
            aimed.min(head)
        } else {
            aimed
        }
    } else {
        origin
    };
    // the language of the buffer says what the indent of a line is, if it can
    let smart = (how == Indent::Equal)
        .then(|| super::language::line_indents(cx.helix.editor, first, last))
        .flatten();
    let doc = helix_view::doc!(cx.helix.editor);
    let t = doc.text().slice(..);
    let width = |s: &str| {
        s.chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .fold(0, |n, c| n + if c == '\t' { tab - n % tab } else { 1 })
    };
    // with no language the lines are indented as C text
    let plain = if how == Indent::Equal && smart.is_none() {
        let lines: Vec<String> = (0..=last)
            .map(|i| {
                t.slice(text::line_start(t, i)..text::line_end(t, i))
                    .to_string()
            })
            .collect();
        c_indents(&lines, first, step, width)
    } else {
        Vec::new()
    };
    let changes = (first..=last).filter_map(|i| {
        let start = text::line_start(t, i);
        let end = text::line_end(t, i);
        if start == end {
            return None;
        }
        let s = t.slice(start..end).to_string();
        let body = s.trim_start_matches([' ', '\t']);
        let len = s.len() - body.len();
        let old = width(&s);
        let new = match how {
            Indent::Left if round => {
                (old.saturating_sub(1) / step).saturating_sub(shifts - 1) * step
            }
            Indent::Left => old.saturating_sub(step.saturating_mul(shifts)),
            Indent::Right if round => (old / step + shifts) * step,
            Indent::Right => old + step * shifts,
            Indent::Equal if body.is_empty() => 0,
            Indent::Equal => match &smart {
                Some(indents) => indents[i - first].unwrap_or(old),
                None => plain[i - first],
            },
        };
        let prefix = indent_padding(0, new, tab, spaces);
        (prefix != s[..len]).then(|| (start, start + len, Some(Tendril::from(prefix))))
    });
    let tx = Transaction::change(doc.text(), changes);
    // an undo puts the cursor where the region of a Motion begins
    let from = if doubled && !visual {
        cx.cursor()
    } else {
        r.start
    };
    cx.begin_change(from);
    if tx.changes().is_empty() {
        // no line has an indent to take: an undo step all the same
        let (view, doc) = helix_view::current!(cx.helix.editor);
        let t = doc.text().slice(..);
        let (start, end) = (text::line_start(t, first), text::line_end(t, last));
        if start < end {
            let same = Tendril::from(t.slice(start..end).to_string());
            let tx = Transaction::change(doc.text(), [(start, end, Some(same))].into_iter());
            doc.apply_same_text(&tx, view.id);
        } else {
            super::registers::save_unchanged_line(cx, first);
        }
    } else {
        cx.apply(&tx);
    }
    // an undo and a redo exchange every line of the region, shifted or not
    cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
        first,
        undo_end: last,
        redo_end: last,
    });
    if how != Indent::Equal {
        changed_at(cx, cx.with_text(|t| text::line_start(t, first)));
    }
    let (start_mark, end_mark) = cx.with_text(|t| {
        if how != Indent::Equal {
            let end = text::coords(t, text::line_end(t, last)).1.saturating_sub(1);
            (origin, (last, end))
        } else if r.kind != RegionKind::Linewise && r.repeated.is_some() {
            // repeated: as far as the region was made, which can be the
            // line break
            let (from, to) = r.repeated.unwrap_or_default();
            (origin, text::coords(t, from.max(to)))
        } else if r.kind != RegionKind::Linewise {
            (origin, (last, old_end.1))
        } else if doubled {
            // `==` is `=_`: from the cursor to the first character of the
            // last line that was no blank, whichever comes first
            let target = (last, first_nonblank);
            (origin.min(target), origin.max(target))
        } else if r.visual || visual {
            // lines selected in Visual mode: the column of the cursor
            // counts, the other end is the start of its line
            (
                (
                    first,
                    if r.repeated.is_some() {
                        origin.1
                    } else if head.0 == first && first != last {
                        head.1
                    } else {
                        0
                    },
                ),
                (last, if head.0 == last { head.1 } else { 0 }),
            )
        } else {
            (origin, (last, old_end.1))
        }
    });
    helix_view::doc_mut!(cx.helix.editor).change_marks = [Some(start_mark), Some(end_mark)];
    if cx.helix.editor.options.startofline {
        cx.set_cursor(cx.with_text(|t| text::first_nonblank(t, first)))
    } else {
        cx.set_cursor_in_line(first, want);
        // the column the cursor is in now is the one vertical Motions aim
        // for: on a tab that is its last column
        cx.state.want_column = None;
    }
}

/// The indents of the lines from `first` to the last of `lines`, as C text
/// has them: the part of the Oracle's C indenting that `=` needs where the
/// buffer has no language.
///
/// - A preprocessor line begins in the first column.
/// - A line inside a `/* … */` comment is in line with the text after
///   the comment's start.
/// - After a `{` the first statement is one `shiftwidth` in. After `}`
///   the indent returns to that of the line that opened the block.
/// - Otherwise keep the indent of the preceding code, even inside a block.
///
/// Braces in strings, character constants and comments do not count.
/// `width` gives the indent a line has.
fn c_indents(
    lines: &[String],
    first: usize,
    shiftwidth: usize,
    width: impl Fn(&str) -> usize,
) -> Vec<usize> {
    let mut indents = Vec::new();
    // the column the open comment starts in
    let mut comment: Option<usize> = None;
    // for each open block, the indent of the line that opens it
    let mut blocks: Vec<usize> = Vec::new();
    let mut next_indent = 0;
    for (i, line) in lines.iter().enumerate() {
        let body = line.trim_start_matches([' ', '\t']);
        let preprocessor = comment.is_none() && body.starts_with('#');
        let indent = if i < first {
            width(line)
        } else if body.is_empty() {
            0
        } else if let Some(column) = comment {
            column + 3
        } else if preprocessor {
            0
        } else if body.starts_with('}') {
            blocks.last().copied().unwrap_or(0)
        } else {
            next_indent
        };
        if i >= first {
            indents.push(indent);
        }
        if body.is_empty() || preprocessor {
            continue;
        }
        let mut is_code = false;
        let mut after_line = indent;
        let chars: Vec<char> = body.chars().collect();
        let mut at = 0;
        while at < chars.len() {
            let c = chars[at];
            let next = chars.get(at + 1).copied();
            if comment.is_some() {
                if c == '*' && next == Some('/') {
                    comment = None;
                    at += 1;
                }
            } else if c == '/' && next == Some('*') {
                comment = Some(indent + at);
                at += 1;
            } else if c == '/' && next == Some('/') {
                break;
            } else if matches!(c, '"' | '\'' | '`') {
                // a quote that is closed in the line: what it holds is no code
                let mut end = at + 1;
                while end < chars.len() && chars[end] != c {
                    end += if chars[end] == '\\' { 2 } else { 1 };
                }
                if end < chars.len() {
                    at = end;
                }
                is_code = true;
            } else {
                match c {
                    '{' => {
                        blocks.push(indent);
                        after_line = indent + shiftwidth;
                    }
                    '}' => after_line = blocks.pop().unwrap_or(0),
                    _ => {}
                }
                is_code |= !c.is_whitespace();
            }
            at += 1;
        }
        if is_code {
            next_indent = after_line;
        }
    }
    indents
}

/// The comment leaders of the buffer: the fixed `--clean` value of
/// `comments` on plain text, the comment tokens of the language in a buffer
/// that has one.
struct Leaders {
    comments: Vec<(&'static str, String)>,
}
impl Leaders {
    fn of(editor: &helix_view::Editor) -> Self {
        Self {
            comments: super::language::comments(editor),
        }
    }
    /// The comment leader `s` starts with after its indent, without the
    /// blanks after it, and the flags of that part of `comments`. Nested
    /// leaders, as `> >`, are one.
    fn found<'s>(&self, s: &'s str) -> Option<(&'s str, &'static str)> {
        let s = s.trim_start_matches([' ', '\t']);
        let chars: Vec<char> = s.chars().collect();
        let leader = super::insert::leader_of(&self.comments, &chars, false)?;
        let bytes: usize = chars[..leader.len].iter().map(|c| c.len_utf8()).sum();
        let token = s[..bytes].trim_end_matches([' ', '\t']);
        (!token.is_empty()).then_some((token, self.comments[leader.part].0))
    }
    fn at<'s>(&self, s: &'s str) -> Option<&'s str> {
        self.found(s).map(|(token, _)| token)
    }
}
pub(super) fn join(cx: &mut Cx, raw: bool) {
    let count = cx.count1().max(2);
    let js = cx.helix.editor.options.joinspaces;
    let strip = opt_string(cx, Opt::Formatoptions).contains('j');
    let leaders = Leaders::of(cx.helix.editor);
    let (first, last) = cx.with_text(|t| {
        let first = text::line_of(t, cx.cursor());
        (first, (first + count - 1).min(text::last_line(t)))
    });
    if first == last {
        // On the last line a count of more than two joins what there is,
        // which is nothing, and still marks the end of the line as changed.
        if count <= 2 {
            return cx.fail();
        }
        let end = cx.with_text(|t| text::coords(t, text::line_end(t, first)));
        cx.begin_change(cx.cursor());
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, end, doc.text_width());
        doc.change_marks = [Some(end), Some(end)];
        // the line is saved for an undo: an undo step all the same
        super::registers::step_of_nothing(cx, first, first);
        // the cursor is left at the start of the line
        let start = cx.with_text(|t| text::line_start(t, first));
        cx.set_cursor(start);
        return;
    }
    let doc = helix_view::doc!(cx.helix.editor);
    let t = doc.text().slice(..);
    let start = text::line_start(t, first);
    let split = text::line_end(t, first);
    let mut joined = t.slice(start..split).to_string();
    let mut last_join_byte = joined.len();
    let mut parts = Vec::with_capacity(last - first);
    let mut in_comment = leaders.at(&joined).is_some() && !joined.contains("*/");
    for i in first + 1..=last {
        let line = t
            .slice(text::line_start(t, i)..text::line_end(t, i))
            .to_string();
        last_join_byte = joined.len();
        let mut body = line.trim_start_matches([' ', '\t']);
        let next = leaders.at(body);
        if raw {
            // `gJ` takes the leader of a comment away too, with the indent
            // before it, and nothing else
            let rest = match next.filter(|token| strip && in_comment && *token != "*/") {
                Some(token) => &body[token.len()..],
                None => line.as_str(),
            };
            in_comment = next.is_some() && !line.contains("*/");
            parts.push(helix_view::marks::JoinedLine {
                join_at: last_join_byte,
                text_at: last_join_byte,
                stripped: line.len() - rest.len(),
            });
            joined.push_str(rest);
            continue;
        }
        if let Some(token) = next.filter(|token| strip && in_comment && *token != "*/") {
            body = body[token.len()..].trim_start_matches([' ', '\t']);
        }
        in_comment = next.is_some() && !line.contains("*/");
        if !body.is_empty()
            && !body.starts_with(')')
            && !joined.is_empty()
            && !joined.ends_with('\t')
        {
            let trimmed = joined.trim_end_matches(' ');
            let spaces = if js && trimmed.ends_with(['.', '!', '?']) {
                2usize
            } else {
                1
            };
            let missing = spaces.saturating_sub(joined.len() - trimmed.len());
            joined.extend(std::iter::repeat_n(' ', missing));
        }
        parts.push(helix_view::marks::JoinedLine {
            join_at: last_join_byte,
            text_at: joined.len(),
            stripped: line.len() - body.len(),
        });
        joined.push_str(body);
    }
    let end = text::line_end(t, last);
    let new_end = start + joined.chars().count();
    let offset = t.char_to_byte(split) - t.char_to_byte(start);
    let tx = Transaction::change(
        doc.text(),
        [(split, end, Some(Tendril::from(&joined[offset..])))].into_iter(),
    );
    cx.begin_change(cx.cursor());
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.apply_join(&tx, view.id, first, &parts);
    // an undo and a redo exchange every line that was joined, an empty
    // one too
    cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
        first,
        undo_end: last,
        redo_end: first,
    });
    marks(cx, split, new_end);
    cx.set_cursor(start + joined[..last_join_byte].chars().count());
}

/// The number containing the cursor, or the first one after it on this line.
/// Prefixes are part of the number only if their base is enabled.
fn number(cx: &mut Cx, add: bool) {
    number_in(cx, add, None);
}

pub(super) fn number_in(cx: &mut Cx, add: bool, range: Option<(usize, usize)>) {
    let formats = opt_string(cx, Opt::Nrformats);
    let has = |name| formats.split(',').any(|f| f == name);
    let (line, start, cursor) = cx.with_text(|t| {
        let pos = cx.cursor();
        let (line, cursor) = text::coords(t, pos);
        let (start, end) =
            range.unwrap_or_else(|| (text::line_start(t, line), text::line_end(t, line)));
        (
            t.slice(start..end).to_string(),
            start,
            if range.is_some() { 0 } else { cursor },
        )
    });
    let bytes = line.as_bytes();
    let mut i = 0;
    let count = cx.count1() as u64;
    while i < bytes.len() {
        let begin = i;
        let c = bytes[i];
        if c.is_ascii_alphabetic() && has("alpha") && i >= cursor {
            let base = if c.is_ascii_uppercase() { b'A' } else { b'a' };
            let n = u64::from(c - base);
            let letter = if add {
                (n + count).min(25)
            } else {
                n.saturating_sub(count)
            };
            let pos = start + line[..i].chars().count();
            edit(
                cx,
                pos,
                pos + 1,
                &char::from(base + letter as u8).to_string(),
            );
            changed_at(cx, start);
            marks(cx, pos, pos);
            cx.set_cursor(pos);
            return;
        }
        if !c.is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut radix = 10;
        let mut digits = i;
        if c == b'0' && i + 2 < bytes.len() {
            match bytes[i + 1] {
                b'x' | b'X' if has("hex") && bytes[i + 2].is_ascii_hexdigit() => {
                    radix = 16;
                    digits += 2
                }
                b'b' | b'B' if has("bin") && matches!(bytes[i + 2], b'0' | b'1') => {
                    radix = 2;
                    digits += 2
                }
                _ => (),
            }
        }
        i = digits;
        while i < bytes.len() && (bytes[i] as char).is_digit(radix) {
            i += 1
        }
        let raw = &line[digits..i];
        if i <= cursor {
            continue;
        }
        if radix == 10
            && raw.starts_with('0')
            && raw.len() > 1
            && has("octal")
            && raw.bytes().all(|b| b < b'8')
        {
            radix = 8
        }
        // An out-of-range literal is clipped, without adding the count.
        let (magnitude, count) =
            u64::from_str_radix(raw, radix).map_or((u64::MAX, 0), |n| (n, count));
        let dash = begin > 0 && bytes[begin - 1] == b'-';
        let unsigned = has("unsigned")
            || (has("blank") && dash && begin > 1 && !matches!(bytes[begin - 2], b' ' | b'\t'));
        let negative = radix == 10 && dash && !unsigned;
        let (magnitude, minus) = if radix == 10 {
            if add == negative && count > magnitude {
                if !negative && unsigned {
                    (0, false)
                } else {
                    (count - magnitude, !negative)
                }
            } else {
                let mag = if add == negative {
                    magnitude - count
                } else if has("unsigned") || has("blank") {
                    magnitude.saturating_add(count)
                } else {
                    magnitude.wrapping_add(count)
                };
                (mag, negative && mag != 0)
            }
        } else {
            (
                if add {
                    magnitude.wrapping_add(count)
                } else {
                    magnitude.wrapping_sub(count)
                },
                false,
            )
        };
        let width = if raw.starts_with('0') || radix != 10 {
            raw.len()
        } else {
            0
        };
        let width = if radix == 10 && has("octal") {
            0
        } else {
            width
        };
        let value = match radix {
            16 if raw
                .bytes()
                .rev()
                .find(u8::is_ascii_alphabetic)
                .is_some_and(|b| b.is_ascii_uppercase()) =>
            {
                format!("{magnitude:0width$X}")
            }
            16 => format!("{magnitude:0width$x}"),
            2 => format!("{magnitude:0width$b}"),
            8 => {
                let s = format!("{magnitude:0width$o}");
                if s.starts_with('0') {
                    s
                } else {
                    format!("0{s}")
                }
            }
            _ => format!("{magnitude:0width$}"),
        };
        let new = format!(
            "{}{}{}",
            if minus { "-" } else { "" },
            &line[begin..digits],
            value
        );
        let from = start + line[..begin].chars().count() - usize::from(negative);
        let to = start + line[..i].chars().count();
        let pos = from + new.len() - 1;
        edit(cx, from, to, &new);
        changed_at(cx, start);
        marks(cx, from, pos);
        cx.set_cursor(pos);
        return;
    }
    if range.is_none() {
        // no number to change: the Oracle has saved the line by then, which
        // is an undo step
        let pos = cx.cursor();
        cx.begin_change(pos);
        let line = cx.with_text(|t| text::line_of(t, pos));
        super::registers::step_of_nothing(cx, line, line);
    }
    cx.fail()
}

/// Build a transaction of just the gaps between words. Besides keeping marks
/// inside a word attached to it, this lets `gw` restore its original cursor.
fn format_lines(cx: &mut Cx, r: &Region, keep: bool) {
    if !keep {
        let range = cx.with_text(|text| {
            let (first, last) = r.lines_of_text(text);
            helix_core::Range::new(text.line_to_char(first), text.line_to_char(last + 1))
        });
        if crate::commands::format_range(cx.helix, range) {
            return;
        }
    }
    use helix_core::{
        graphemes::{grapheme_width, tab_width_at},
        unicode::segmentation::UnicodeSegmentation,
    };
    let width = match opt_number(cx, Opt::Textwidth) {
        0 => 79,
        n => n,
    };
    let tab = opt_number(cx, Opt::Tabstop);
    let fo = opt_string(cx, Opt::Formatoptions);
    let ai = cx.helix.editor.option(Opt::Autoindent) == Value::Bool(true);
    let columns = |s: &str, initial: usize| {
        s.graphemes(true).fold(initial, |n, g| {
            n + if g == "\t" {
                tab_width_at(n, tab as u16)
            } else {
                grapheme_width(g)
            }
        })
    };
    let leaders = Leaders::of(cx.helix.editor);
    let doc = helix_view::doc!(cx.helix.editor);
    let t = doc.text().slice(..);
    let (first, last) = r.lines_of_text(t);
    // an exclusive Motion that gave up the start of the line after the
    // region, or an object that takes its line break: that line is where
    // the region was made to
    let to_next_line = r.end_adjusted && !r.visual && last < text::last_line(t);
    let lines_before = t.len_lines();
    let version = doc.version();
    let mark = text::coords(t, r.start);
    let repeated_from = r.repeated.map(|(from, _)| text::coords(t, from));
    // `gqq` is `gq_`: from the cursor or from the first character of the
    // last line that is no blank, whichever comes first
    let mark = if cx.state.doubled && !keep {
        mark.min(text::coords(t, text::first_nonblank(t, last)))
    } else {
        mark
    };
    let ending = doc.line_ending.as_str();
    let origin = cx.state.object_origin.unwrap_or_else(|| cx.cursor());
    let mut joined_prefix = None;
    let mut changes = Vec::new();
    // the lines that are left as they were, and where their text starts
    let mut rejoined = Vec::new();
    let mut paragraphs = Vec::new();
    let mut last_split = None;
    // where a line is broken, and the bytes the next line begins with
    let mut breaks = Vec::new();
    // the first line of the paragraph that was joined last and not broken
    let mut last_join = None;
    let mut i = first;
    while i <= last {
        let first_line = i;
        let mut words = Vec::new();
        let mut leader = None;
        let mut continuation = String::new();
        let mut first_width = 0;
        let mut number_indent = false;
        let changes_before = changes.len();
        let breaks_before = breaks.len();
        let mut split = None;
        while i <= last {
            let line_start = text::line_start(t, i);
            let line = t.slice(line_start..text::line_end(t, i)).to_string();
            let trimmed = line.trim_start_matches([' ', '\t']);
            let found = if fo.contains('q') {
                leaders.found(trimmed)
            } else {
                None
            };
            let token = found.map(|(token, _)| token);
            // a leader for the first line of a comment only, as `-`: the
            // line starts a paragraph, whose other lines get blanks for it
            let first_only = found.is_some_and(|(_, flags)| flags.contains('f'));
            let body = trimmed[token.map_or(0, str::len)..].trim_start_matches([' ', '\t']);
            let prefix = &line[..line.len() - body.len()];
            if body.is_empty() {
                if i == first_line {
                    i += 1
                }
                break;
            }
            let number_end = body.bytes().take_while(u8::is_ascii_digit).count();
            let list = fo.contains('n')
                && number_end > 0
                && body[number_end..]
                    .trim_start_matches(['.', ':', ')', ']', '}'])
                    .starts_with([' ', '\t']);
            let same_leader = token == leader.as_deref()
                || (leader.as_deref() == Some("/*") && token == Some("*"));
            if i != first_line && (!same_leader || list || first_only) {
                break;
            }
            if i == first_line {
                first_width = columns(prefix, 0);
                leader = token.map(str::to_owned);
                continuation = if first_only {
                    " ".repeat(columns(prefix, 0))
                } else if token == Some("/*") {
                    format!("{} * ", &line[..line.len() - trimmed.len()])
                } else if token.is_some() || ai {
                    prefix.to_owned()
                } else {
                    String::new()
                };
                if list && ai {
                    number_indent = true;
                    let item = &body[..body.find([' ', '\t']).unwrap_or(number_end)];
                    let space = body[item.len()..].len()
                        - body[item.len()..].trim_start_matches([' ', '\t']).len();
                    continuation.push_str(&" ".repeat(item.len() + space));
                }
            } else if i == first_line + 1 && ai && fo.contains('2') {
                continuation = prefix.to_owned()
            }
            let mut at = prefix.len();
            let mut pos = line_start + prefix.chars().count();
            for word in body.split([' ', '\t']).filter(|w| !w.is_empty()) {
                // The gap contains only single-byte spaces and tabs.
                let gap = line[at..].find(word).unwrap();
                let start = pos + gap;
                pos = start + word.chars().count();
                words.push((start, pos, i, word.to_owned()));
                at += gap + word.len();
            }
            i += 1;
        }
        if words.is_empty() {
            continue;
        }
        let break_gap = format!("{ending}{continuation}");
        let mut col = columns(&words[0].3, first_width);
        for k in 1..words.len() {
            let (_, end, line, previous) = &words[k - 1];
            let (start, _, next_line, word) = &words[k];
            let gap = if line == next_line {
                t.slice(*end..*start).to_string()
            } else if cx.helix.editor.options.joinspaces && previous.ends_with(['.', '!', '?']) {
                "  ".into()
            } else {
                " ".into()
            };
            let n = columns(word, columns(&gap, col));
            let reserve = if fo.contains('1') && word.chars().count() == 1 && k + 1 < words.len() {
                1 + columns(&words[k + 1].3, 0)
            } else {
                0
            };
            let replacement =
                if n + reserve > width && !(fo.contains('1') && previous.chars().count() == 1) {
                    split = Some((*end, number_indent));
                    breaks.push((*end, continuation.len()));
                    col = columns(word, columns(&continuation, 0));
                    &break_gap
                } else {
                    col = n;
                    &gap
                };
            if t.slice(*end..*start) != replacement.as_str() {
                if line != next_line && text::line_of(t, origin) == *next_line && origin < *start {
                    // A cursor in a prefix lost to the join stays this
                    // many bytes before the first word, not on the word.
                    joined_prefix = Some((*start, t.char_to_byte(*start) - t.char_to_byte(origin)));
                }
                changes.push((*end, *start, Some(Tendril::from(replacement.as_str()))));
            } else if line != next_line {
                // The Oracle joined the two lines and broke them again: a
                // mark in what the join took away is after it now.
                rejoined.push((*start, continuation.len()));
            }
        }
        // The Oracle joins the lines of a paragraph and then breaks the one
        // line: the last of those changes is where the text changed last,
        // also where they leave the text as it was.
        let joined_lines = words.last().unwrap().2 - first_line;
        let joined = joined_lines != 0;
        if joined || split.is_some() {
            paragraphs.push(helix_view::marks::Reflow {
                first: first_line,
                joined: joined_lines,
                breaks: breaks.len() - breaks_before,
            });
        }
        if changes.len() != changes_before || joined {
            last_split = split;
            last_join = (split.is_none() && joined).then_some(first_line);
        }
    }
    let tx = Transaction::change(doc.text(), changes.into_iter());
    // A wrap changes the end of the line that was split. For a numbered
    // paragraph the continuation's hanging indent is applied afterwards.
    let last_split =
        last_split.map(|(at, indent)| (tx.changes().map_pos(at, Assoc::Before), indent));
    let last_join = last_join.map(|line| {
        tx.changes()
            .map_pos(text::line_start(t, line), Assoc::Before)
    });
    let (cursor, before_word) = joined_prefix.unwrap_or((origin, 0));
    let cursor = tx.changes().map_pos(cursor, Assoc::After);
    let end = tx.changes().map_pos(text::line_end(t, last), Assoc::After);
    for (at, _) in rejoined.iter_mut() {
        *at = tx.changes().map_pos(*at, Assoc::After);
    }
    for (at, _) in breaks.iter_mut() {
        *at = tx.changes().map_pos(*at, Assoc::Before);
    }
    cx.begin_change(origin);
    if tx.changes().is_empty() && !r.visual {
        // the text is formatted already: an undo step all the same, of
        // every line of the region
        let (view, doc) = helix_view::current!(cx.helix.editor);
        let t = doc.text().slice(..);
        let (start, end) = (text::line_start(t, first), text::line_end(t, last));
        if start < end {
            let same = Tendril::from(t.slice(start..end).to_string());
            let tx = Transaction::change(doc.text(), [(start, end, Some(same))].into_iter());
            doc.apply_same_text(&tx, view.id);
        } else {
            super::registers::save_unchanged_line(cx, first);
        }
    } else {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.apply_format(&tx, view.id, &paragraphs);
    }
    let doc = helix_view::doc!(cx.helix.editor);
    if doc.version() != version {
        let lines_after = doc.text().len_lines();
        cx.state.undo_lines = Some(helix_view::marks::UndoLines::Format {
            first,
            undo_end: last,
            redo_end: (last + lines_after) - lines_before,
        });
    }
    // the marks the joins left after where a line is broken go with the
    // text to the next line
    for (at, indent) in breaks {
        let (line, column) = cx.with_text(|t| text::coords(t, at));
        helix_view::doc_mut!(cx.helix.editor)
            .marks
            .broken(line, column, indent);
    }
    for (at, floor) in rejoined {
        let line = cx.with_text(|t| text::line_of(t, at));
        helix_view::doc_mut!(cx.helix.editor)
            .marks
            .rejoined(line, floor);
    }
    let pos = cx.with_text(|t| text::first_nonblank(t, text::line_of(t, end)));
    if let Some(at) = last_join {
        // a join takes the line after away: that line is what changed
        let line = cx.with_text(|t| text::line_of(t, at)) + 1;
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, (line, 0), doc.text_width());
    }
    if let Some((at, indent)) = last_split {
        let at = if indent {
            cx.with_text(|t| text::line_start(t, text::line_of(t, at) + 1))
        } else {
            at
        };
        changed_at(cx, at);
    }
    let end_mark = cx.with_text(|t| {
        if to_next_line {
            text::coords(t, text::first_nonblank(t, text::line_of(t, end) + 1))
        } else {
            text::coords(t, pos)
        }
    });
    helix_view::doc_mut!(cx.helix.editor).change_marks = [Some(mark), Some(end_mark)];
    // `gw` leaves the cursor where it was: repeated, where its region begins
    cx.set_cursor(match (keep, repeated_from) {
        (true, Some(from)) => cx.with_text(|t| text::at_coords(t, from)),
        (true, None) if before_word != 0 => cx.with_text(|t| {
            let (line, col) = text::coords(t, cursor);
            text::at_coords(t, (line, col.saturating_sub(before_word)))
        }),
        (true, None) => cursor,
        (false, _) if to_next_line => cx.with_text(|t| text::at_coords(t, end_mark)),
        (false, _) => pos,
    });
}

/// `!{motion}` and `!!`: opens the command line with the range of the
/// lines and `!` on it. The cursor goes to where the region begins.
fn filter(cx: &mut Cx, r: &Region) {
    let (first, last) = cx.with_text(|t| r.lines(t));
    // the match `gn` took was a Visual area, as the lines of `gc` were
    let was_visual = r.visual || cx.helix.editor.search.borrow().selected.is_some();
    let range = if was_visual {
        // and is filtered as from Visual mode
        String::from("'<,'>")
    } else if first == last {
        String::from(".")
    } else if last == cx.with_text(text::last_line) {
        String::from(".,$")
    } else {
        format!(".,.+{}", last - first)
    };
    let want = cx.want_column();
    let (_, doc) = helix_view::current_ref!(cx.helix.editor);
    let t = doc.text().slice(..);
    let cursor = cx.cursor();
    let pos = if cx.state.doubled {
        // as `_` goes to the first character that is no blank, of the
        // last of the lines
        (first == last).then(|| cursor.min(text::first_nonblank(t, first)))
    } else if !was_visual {
        // where the Motion or the Text object begins. A jump that the Text
        // object made from there is none: the mark `'` is what it was
        // before, as after any command that ends where it jumped from.
        Some(r.start)
    } else if first != text::line_of(t, cursor) {
        // as a vertical Motion goes there
        Some(text::at_column(t, first, want, doc.tab_width()))
    } else {
        None
    };
    if let Some(pos) = pos {
        cx.set_cursor(pos);
    }
    cx.helix.editor.ex.want_column = Some(want);
    // the dot command repeats the filter that is entered now
    if let Some(change) = cx.state.change.as_mut() {
        change.filter = true;
    }
    filter_prompt(cx, &range);
}

/// Opens the command line with `range` and the `!` of a filter on it.
pub(super) fn filter_prompt(cx: &mut Cx, range: &str) {
    use crate::ui::{prompt_with_input, PromptEvent};
    cx.helix.editor.ex.filter_entered = None;
    let start = format!("{range}!");
    // what the dot command enters is the last command line all the same
    let repeated = cx.state.typeahead.replaying();
    // the filter is the Ex command `:{range}!{filter}`
    prompt_with_input(
        cx.helix,
        ":".into(),
        format!("{range}!"),
        Some(':'),
        |_, _| Vec::new(),
        move |cx, input, event| {
            if event != PromptEvent::Validate {
                return;
            }
            cx.editor.ex.filter_entered = input.strip_prefix(start.as_str()).map(String::from);
            if repeated && !cx.editor.ex.entered {
                match cx.editor.registers.push(':', input.to_string()) {
                    Ok(()) => cx.editor.ex.entered = true,
                    Err(error) => cx.editor.set_error(error.to_string()),
                }
            }
            if let Err(error) = crate::vim::ex::line::execute(cx, input, true) {
                cx.editor.set_error(error.to_string());
            }
        },
    );
}
