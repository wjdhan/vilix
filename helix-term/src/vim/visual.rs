//! Charwise and linewise Visual mode. Keep the actual endpoints (not the
//! expanded line extents) so switching kind and swapping ends lose no column.
use super::{operators, registers, text, Bindings, Command, Cx, Region, RegionKind};
use helix_core::{
    graphemes::{next_grapheme_boundary, prev_grapheme_boundary},
    Selection,
};
use helix_stdx::rope::RopeSliceExt;
use helix_view::{document::Mode, DocumentId, Editor, ViewId};

pub(super) fn register(b: &mut Bindings) {
    b.describe_visual(&[
        ("g<C-a>", "Increment selected numbers progressively"),
        ("g<C-x>", "Decrement selected numbers progressively"),
        ("<C-\\><C-n>", "Leave Visual mode"),
        ("<C-\\><C-g>", "Leave Visual mode"),
    ]);
    b.describe_normal(&[("gv", "Reselect last Visual area")]);
    for (key, mode) in [("v", Mode::Visual), ("V", Mode::VisualLine)] {
        let cmd = if mode == Mode::Visual {
            Command::new(|cx| toggle(cx, Mode::Visual))
        } else {
            Command::new(|cx| toggle(cx, Mode::VisualLine))
        };
        b.normal(key, cmd);
        b.visual(key, cmd);
    }
    for key in ["<Esc>", "<C-c>", r"<C-\><C-n>", r"<C-\><C-g>"] {
        b.visual(key, Command::new(leave));
    }
    b.visual(
        "!",
        // it opens the command line where no change can be made, too: the
        // Ex command it enters is what fails
        Command {
            refused: None,
            ..Command::change(|cx| {
                super::ex::leave_visual(cx);
                // the dot command repeats the filter that is entered now
                if let Some(change) = cx.state.change.as_mut() {
                    change.filter = true;
                }
                operators::filter_prompt(cx, "'<,'>");
            })
        },
    );
    use operators::Indent;
    for (key, cmd) in [
        (
            "<lt>",
            Command::change(|cx| {
                let r = take_region(cx);
                operators::visual_indent(cx, &r, Indent::Left);
            }),
        ),
        (
            ">",
            Command::change(|cx| {
                let r = take_region(cx);
                operators::visual_indent(cx, &r, Indent::Right);
            }),
        ),
        (
            "=",
            Command::change(|cx| {
                let r = take_region(cx);
                operators::visual_indent(cx, &r, Indent::Equal);
            }),
        ),
    ] {
        b.visual(key, cmd);
    }
    b.visual("I", Command::change(|cx| insert_at_edge(cx, false)));
    b.visual("A", Command::change(|cx| insert_at_edge(cx, true)));
    b.visual("p", Command::change(|cx| put(cx, false)).put());
    b.visual("P", Command::change(|cx| put(cx, true)).put());
    b.visual(
        "r",
        Command {
            arg: super::Arg::Literal,
            ..Command::change(replace)
        },
    );
    b.visual("<C-a>", Command::change(|cx| number(cx, true, false)));
    b.visual("<C-x>", Command::change(|cx| number(cx, false, false)));
    b.visual("g<C-a>", Command::change(|cx| number(cx, true, true)));
    b.visual("g<C-x>", Command::change(|cx| number(cx, false, true)));
    b.visual("y", Command::new(yank));
    b.normal("gv", Command::new(reselect));
    b.visual("gv", Command::new(reselect));
    b.visual(
        "o",
        Command::new(|cx| {
            let pos = cx.cursor();
            let old = std::mem::replace(&mut cx.state.visual_anchor, pos);
            extend(cx.helix.editor, pos, old);
            // the column of the other end is the one to aim for now
            cx.state.want_column = None;
        }),
    );
    for (key, run) in [
        ("x", registers::delete as fn(&mut Cx, &Region)),
        ("s", registers::change),
        ("u", operators::lower),
        ("U", operators::upper),
    ] {
        b.visual_operator(key, run);
    }
    for (key, cmd) in [
        ("X", Command::change(|cx| lines(cx, registers::delete))),
        ("D", Command::change(|cx| lines(cx, registers::delete))),
        ("Y", Command::new(|cx| lines(cx, registers::yank))),
        ("S", lines_changed()),
        ("C", Command::change(|cx| lines(cx, registers::change))),
        ("R", lines_changed()),
        ("J", Command::change(|cx| join(cx, false))),
        ("gJ", Command::change(|cx| join(cx, true))),
    ] {
        b.visual(key, cmd);
    }
}

/// `S` and `R`: the lines of the region are changed.
fn lines_changed() -> Command {
    Command {
        refused: Some(super::Refused::Lines),
        ..Command::change(|cx| lines(cx, registers::change))
    }
}

/// `I` and `A` on characters or lines. `I` inserts in column 0 of the first
/// line, or at the cursor if that is in a line above the one the region
/// was started in. `A` appends after the cursor (in column 0 it inserts
/// there, and where `$` went to before the last character), or inserts in
/// column 0 of the line the region was started in if the cursor is in a
/// line above it. A count types the text as often.
///
/// The dot command goes down as many lines as were selected and does the
/// same there from the column of the cursor: `I` inserts at the cursor,
/// `A` appends after that column of the last line, or inserts in it if
/// the text went into column 0 the first time.
fn insert_at_edge(cx: &mut Cx, after: bool) {
    let (head, anchor) = (cx.cursor(), cx.state.visual_anchor);
    let amount = cx.state.change.as_ref().and_then(|change| change.visual);
    let to_line_end = match amount {
        Some(amount) => amount.made_to_line_end(),
        None => cx.state.want_column == Some(usize::MAX),
    };
    let r = take_region(cx);
    let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
    let pos = cx.with_text(|t| {
        let (first, last) = (text::line_of(t, head), text::line_of(t, anchor));
        if let Some((from, to)) = r.repeated {
            if !after {
                return from;
            }
            let line = text::line_of(t, from.max(to));
            let made_upwards = amount.is_some_and(|amount| amount.upwards());
            let inserted = amount.is_some_and(|amount| amount.in_first_column());
            let column = text::column_of(t, from, tab_width);
            let at = text::at_column(t, line, column, tab_width);
            return if to_line_end {
                text::line_last_char(t, line)
            } else if text::is_empty_line(t, line) {
                text::line_start(t, line)
            } else if made_upwards || inserted {
                // the text went into column 0, before the cursor there
                at
            } else {
                next_grapheme_boundary(t, at)
            };
        }
        let upwards = first < last;
        match (after, upwards) {
            (false, true) => head,
            (false, false) => text::line_start(t, text::line_of(t, r.start)),
            (true, true) => text::line_start(t, last),
            // where `$` went to: before the last character
            (true, false) if to_line_end => text::line_last_char(t, first),
            // in column 0, and on a line break: there
            (true, false)
                if head == text::line_start(t, first) || head >= text::line_end(t, first) =>
            {
                head
            }
            (true, false) => next_grapheme_boundary(t, head),
        }
    });
    super::insert::start(cx, pos);
}

fn yank(cx: &mut Cx) {
    let head = cx.cursor();
    // the cursor stays where it is only in a line above the one the area
    // was started in
    let anchor = cx.state.visual_anchor;
    let reverse_line = cx.helix.editor.mode == Mode::VisualLine
        && cx.with_text(|t| text::line_of(t, head) < text::line_of(t, anchor));
    let r = take_region(cx);
    let newline_mark = cx.with_text(|t| {
        if r.kind != RegionKind::Charwise {
            None
        } else if r.end > r.start && text::coords(t, r.end).1 == 0 {
            Some(text::coords(
                t,
                text::line_last_char(t, text::line_of(t, r.end) - 1),
            ))
        } else if r.end == r.start && text::line_of(t, r.start) > 0 {
            // the empty last line has no line break to take: nothing is
            // yanked, and the mark `]` is the position before it
            Some(text::coords(
                t,
                text::line_last_char(t, text::line_of(t, r.start) - 1),
            ))
        } else {
            None
        }
    });
    registers::yank(cx, &r);
    if let Some(mark) = newline_mark {
        helix_view::doc_mut!(cx.helix.editor).change_marks[1] = Some(mark);
    }
    if reverse_line {
        cx.set_cursor(head);
        // More than two lines are reported, and the Oracle then takes the
        // column of the cursor before it is back on a character: from
        // after the last character of its line vertical Motions aim for
        // that column.
        let lines = cx.with_text(|t| r.lines(t));
        if lines.1 - lines.0 >= 2 {
            cx.state.want_column = past_line(cx, head);
        }
    }
}

/// The screen column of `head` if it is after the last character of a
/// line that has one: where the cursor of Visual mode can be and that of
/// Normal mode cannot.
fn past_line(cx: &Cx, head: usize) -> Option<usize> {
    let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
    cx.with_text(|t| {
        let line = text::line_of(t, head);
        (head == text::line_end(t, line) && head > text::line_start(t, line))
            .then(|| text::column_of(t, head, tab_width))
    })
}

/// Half-open positions of the selected characters; linewise extents do not
/// include the final line ending, which the replacement keeps.
fn extents(cx: &Cx, r: Region) -> (usize, usize) {
    if r.kind == RegionKind::Charwise {
        return (r.start, r.end);
    }
    cx.with_text(|t| {
        let (a, b) = r.lines(t);
        (text::line_start(t, a), text::line_end(t, b))
    })
}

fn number(cx: &mut Cx, add: bool, sequential: bool) {
    let r = take_region(cx);
    let (start, end) = extents(cx, r);
    let (a, b, first_col, last_col) = cx.with_text(|t| {
        let a = text::line_of(t, start);
        let b = text::line_of(t, end);
        (
            a,
            b,
            start - text::line_start(t, a),
            end - text::line_start(t, b),
        )
    });
    let step = cx.count1();
    let mut delta = step;
    let mut first_mark = None;
    // The lines are scanned from their starts, but undo remembers the
    // selected endpoint, not the start of the first scan.
    cx.begin_change(r.start);
    for line in a..=b {
        let (from, to) = cx.with_text(|t| {
            let s = text::line_start(t, line);
            (
                if line == a { s + first_col } else { s },
                if line == b {
                    s + last_col
                } else {
                    text::line_end(t, line)
                },
            )
        });
        cx.count = Some(delta);
        operators::number_in(cx, add, Some((from, to)));
        if !std::mem::take(&mut cx.state.failed) {
            let marks = helix_view::doc!(cx.helix.editor).change_marks;
            first_mark = first_mark.or(marks[0]);
            if sequential {
                delta = delta.saturating_add(step);
            }
        }
    }
    if first_mark.is_some() {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.change_marks[0] = first_mark;
        doc.marks.relocate_change(view.id, (a, 0));
    } else {
        // no number in the lines: they are saved for an undo all the same,
        // which is an undo step
        super::registers::step_of_nothing(cx, a, b);
    }
    // of lines, the cursor goes to the start of the first one
    cx.set_cursor(if r.kind == RegionKind::Linewise {
        cx.with_text(|t| text::line_start(t, a))
    } else {
        r.start
    });
}

fn replace(cx: &mut Cx) {
    let r = take_region(cx);
    let (from, to) = extents(cx, r);
    let c = cx.arg.unwrap();
    let replacement = cx.with_text(|t| {
        let mut s = String::new();
        let mut pos = from;
        while pos < to {
            let end = next_grapheme_boundary(t, pos);
            if pos == text::line_end(t, text::line_of(t, pos)) {
                s.push_str(&t.slice(pos..end).to_string());
            } else {
                s.push(c);
            }
            pos = end;
        }
        s
    });
    cx.begin_change(r.start);
    replace_text(cx, from, to, &replacement);
    // an undo and a redo exchange every line of the region, and with the
    // line break of an empty line the line below it
    let (a, b) = cx.with_text(|t| {
        (
            text::line_of(t, from),
            text::line_of(t, to) + usize::from(from == to),
        )
    });
    if a < b {
        cx.state.undo_lines = Some(helix_view::marks::UndoLines::Typed {
            first: a,
            undo_end: b,
            redo_end: b,
        });
    }
    if from == to {
        // an empty line has no character to replace, and the Oracle
        // records a change of it all the same
        let pos = cx.with_text(|t| text::coords(t, from));
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, pos, doc.text_width());
    }
    let end =
        cx.with_text(|t| prev_grapheme_boundary(t, from + replacement.chars().count()).max(from));
    // lines end in their last line, which may be empty
    let end = cx.with_text(|t| {
        let last = text::line_of(t, to);
        if r.kind == RegionKind::Linewise && text::line_of(t, end) < last {
            text::line_start(t, last)
        } else {
            end
        }
    });
    let mut marks = cx.with_text(|t| [text::coords(t, from), text::coords(t, end)]);
    if !replacement.is_empty() && cx.with_text(|t| end < text::line_end(t, text::line_of(t, end))) {
        // the mark `]` is on the last byte of the last character
        let last = cx.with_text(|t| t.char(end));
        marks[1].1 += last.len_utf8() - 1;
    }
    helix_view::doc_mut!(cx.helix.editor).change_marks = marks.map(Some);
    cx.set_cursor(from);
}

fn replace_text(cx: &mut Cx, start: usize, end: usize, new: &str) {
    let doc = helix_view::doc!(cx.helix.editor);
    let tx =
        helix_core::Transaction::change(doc.text(), [(start, end, Some(new.into()))].into_iter());
    cx.apply(&tx);
}

/// Dot repeats the deletion, not the insertion. `P` keeps the registers
/// even when the user gives `.` a register of its own.
fn repeat_put_as_delete(cx: &mut Cx, preserve: bool) {
    if let Some(change) = cx.state.change.as_mut() {
        change.keys = super::keys::parse(if preserve { "\"_d" } else { "d" });
        change.register = None;
        change.count = None;
    }
}

fn put(cx: &mut Cx, preserve: bool) {
    use helix_view::register::RegisterKind;
    let editor = &*cx.helix.editor;
    let content = editor.registers.content(cx.register, editor);
    let r = take_region(cx);
    let Some(content) = content else {
        // Nothing to insert, but the selected text is still deleted.
        repeat_put_as_delete(cx, preserve);
        cx.register = preserve.then_some('_');
        cx.set_cursor(r.start);
        registers::delete(cx, &r);
        if r.kind == RegionKind::Linewise {
            // A delete keeps its column. An empty put instead leaves the
            // cursor and both pairs of endpoints at the start of the line.
            let start = cx.with_text(|t| text::line_start(t, text::line_of(t, cx.cursor())));
            cx.set_cursor(start);
            let (view, doc) = helix_view::current!(cx.helix.editor);
            if doc.has_no_lines() {
                // The put's change position is below the remaining empty line.
                doc.marks.relocate_change(view.id, (1, 0));
            }
        }
        let at = cx.with_text(|t| text::coords(t, cx.cursor()));
        let doc = helix_view::doc_mut!(cx.helix.editor);
        doc.change_marks = [Some(at); 2];
        doc.marks.set_visual(at, at, r.kind == RegionKind::Linewise);
        return;
    };
    // the rows of a block take the place of lines as lines
    let content = match (content.kind, r.kind) {
        (RegisterKind::Blockwise { .. }, RegionKind::Linewise) => {
            helix_view::register::Content::new(content.text + "\n", RegisterKind::Linewise)
        }
        (RegisterKind::Blockwise { .. }, RegionKind::Charwise) => {
            return super::visual_block::put_over(cx, &r, content, preserve);
        }
        _ => content,
    };
    repeat_put_as_delete(cx, preserve);
    let (start, end) = extents(cx, r);
    let several_lines = cx.with_text(|t| text::line_of(t, start) != text::line_of(t, end));
    if !preserve {
        let (old, numbered) = registers::content_of(cx.helix.editor, &r);
        cx.register = None;
        registers::store_deleted(cx, old, numbered);
    }
    let linewise = content.kind == RegisterKind::Linewise;
    let split = linewise && r.kind == RegionKind::Charwise;
    let ending = helix_view::doc!(cx.helix.editor).line_ending.as_str();
    // characters put in the place of lines are a line each time
    let as_lines = !linewise && r.kind == RegionKind::Linewise && cx.count1() > 1;
    let mut new = if as_lines {
        (content.text + "\n").repeat(cx.count1())
    } else {
        content.text.repeat(cx.count1())
    };
    if (linewise && !split) || as_lines {
        new.pop();
    }
    if split {
        new.insert(0, '\n');
    }
    let new = new.replace('\n', ending);
    cx.begin_change(start);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let tx = helix_core::Transaction::change(
        doc.text(),
        [(start, end, Some(new.as_str().into()))].into_iter(),
    );
    if r.kind == RegionKind::Linewise {
        let (first, last) = r.lines(doc.text().slice(..));
        doc.apply_lines_exchange(&tx, view.id, first, last);
    } else if !new.contains('\n') {
        // The marks in the joined line see the delete first. Putting
        // characters at the join does not move them further along.
        doc.apply_characters_delete(&tx, view.id);
    } else {
        doc.apply(&tx, view.id);
    }
    let first = start + if split { ending.chars().count() } else { 0 };
    let last = cx.with_text(|t| {
        prev_grapheme_boundary(
            t,
            start + new.chars().count() - if split { ending.chars().count() } else { 0 },
        )
        .max(first)
    });
    let marks = cx.with_text(|t| [text::coords(t, first), text::coords(t, last)]);
    let mode = if linewise || r.kind == RegionKind::Linewise {
        Mode::VisualLine
    } else {
        Mode::Visual
    };
    let (view, doc) = helix_view::current!(cx.helix.editor);
    if split || several_lines {
        doc.marks.relocate_change(view.id, marks[0]);
    }
    doc.change_marks = marks.map(Some);
    doc.marks
        .set_visual(marks[0], marks[1], mode == Mode::VisualLine);
    cx.set_cursor(if mode == Mode::VisualLine || new.contains('\n') {
        first
    } else {
        last
    });
}

fn lines(cx: &mut Cx, run: fn(&mut Cx, &Region)) {
    // the dot command repeats it on as many lines
    if let Some(amount) = cx
        .state
        .change
        .as_mut()
        .and_then(|change| change.visual.as_mut())
    {
        amount.of_lines();
    }
    let mut r = take_region(cx);
    r.end = cx.with_text(|t| {
        if r.inclusive && r.end > r.start {
            prev_grapheme_boundary(t, r.end)
        } else {
            r.end
        }
    });
    // the lines of characters begin in column 0
    match r.repeated {
        // repeated, they begin where the cursor was
        Some((cursor, _)) => r.start = cursor,
        None if r.kind == RegionKind::Charwise => {
            r.start = cx.with_text(|t| text::line_start(t, text::line_of(t, r.start)));
        }
        None => {}
    }
    r.kind = RegionKind::Linewise;
    run(cx, &r);
}
fn join(cx: &mut Cx, raw: bool) {
    // an undo leaves the cursor where the region began: a block in its
    // upper left corner
    let corner =
        (cx.helix.editor.mode == Mode::VisualBlock).then(|| super::visual_block::corner(cx));
    let r = take_region(cx);
    let (first, last) = cx.with_text(|t| r.lines_of_text(t));
    cx.set_cursor(corner.unwrap_or(r.start));
    cx.count = Some(last - first + 1);
    operators::join(cx, raw);
}

pub(super) fn toggle(cx: &mut Cx, mode: Mode) {
    let current = cx.helix.editor.mode;
    if current == mode {
        leave(cx);
        return;
    }
    let pos = cx.cursor();
    if !current.is_visual() {
        cx.state.visual_anchor = pos;
    }
    let shape = cx
        .count
        .filter(|_| !current.is_visual())
        .and(cx.state.visual_shape);
    let mode = shape.map_or(mode, |s| s.mode);
    if mode == Mode::VisualBlock && !current.is_visual() {
        return super::visual_block::start(cx, shape.is_some());
    }
    cx.set_mode(mode);
    let want = cx.want_column();
    let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
    let mut moved = false;
    let end = cx.with_text(|t| {
        if current.is_visual() {
            return pos;
        }
        let count = cx.count1();
        let line = text::line_of(t, pos);
        let height = shape.map_or(1, |s| s.height);
        let width = shape.map_or(1, |s| s.width);
        if height > 1 || mode == Mode::VisualLine {
            let target =
                (line.saturating_add(height.saturating_mul(count) - 1)).min(text::last_line(t));
            if mode == Mode::VisualLine {
                // the lines a count selects are gone down as `j` goes: to
                // the column vertical Motions aim for, and after the last
                // character of a line that is too short
                if target == line {
                    return pos;
                }
                moved = true;
                let end = text::line_end(t, target);
                return if want >= text::column_of(t, end, tab_width) {
                    end
                } else {
                    text::at_column(t, target, want, tab_width)
                };
            }
            (text::line_start(t, target) + width.saturating_sub(1)).min(text::line_end(t, target))
        } else {
            helix_core::graphemes::nth_next_grapheme_boundary(
                t,
                pos,
                width.saturating_mul(count) - 1,
            )
            .min(text::line_end(t, line))
        }
    });
    extend(cx.helix.editor, cx.state.visual_anchor, end);
    if moved {
        cx.state.want_column = Some(want);
    }
}

pub(super) fn extend(editor: &mut Editor, anchor: usize, head: usize) {
    let (view, doc) = helix_view::current!(editor);
    let t = doc.text().slice(..);
    let head = head.min(text::line_end(t, text::last_line(t)));
    let anchor = anchor.min(text::line_end(t, text::last_line(t)));
    let (a, h) = if anchor <= head {
        (anchor, next_grapheme_boundary(t, head))
    } else {
        (next_grapheme_boundary(t, anchor), head)
    };
    doc.set_selection(view.id, Selection::single(a, h));
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Shape {
    mode: Mode,
    height: usize,
    width: usize,
}

impl Shape {
    pub(super) fn mode(&self) -> Mode {
        self.mode
    }
}

pub(super) fn take_region(cx: &mut Cx) -> Region {
    let mode = cx.helix.editor.mode;
    if mode == Mode::VisualBlock {
        super::visual_block::remember_shape(cx);
    }
    cx.state.visual_shape = Some(shape(cx));
    finish(cx)
}

/// How much is selected: what a count before `v` and the dot command
/// select again.
pub(super) fn shape(cx: &Cx) -> Shape {
    let mode = cx.helix.editor.mode;
    let head = cx.cursor();
    let anchor = cx.state.visual_anchor;
    cx.with_text(|t| {
        let lo = anchor.min(head);
        let hi = head.max(anchor);
        let line = text::line_of(t, hi);
        let height = line - text::line_of(t, lo) + 1;
        let start = if height == 1 {
            lo
        } else {
            text::line_start(t, line)
        };
        Shape {
            mode,
            height,
            width: 1 + t.slice(start..hi).graphemes().count(),
        }
    })
}

/// Where Visual mode is: its window, its buffer and its cursor. `None`
/// outside Visual mode.
pub(super) fn place(editor: &Editor) -> Option<(ViewId, DocumentId, usize, Mode)> {
    if !editor.mode.is_visual() {
        return None;
    }
    let (view, doc) = helix_view::current_ref!(editor);
    let head = doc
        .selection(view.id)
        .primary()
        .cursor(doc.text().slice(..));
    Some((view.id, doc.id(), head, editor.mode))
}

/// A command went from `place` to another window or buffer and left Visual
/// mode on: it ends, because it is of one window and its buffer. What was
/// selected is what `gv` brings back there.
pub(super) fn stay_behind(cx: &mut Cx, (view, doc, head, mode): (ViewId, DocumentId, usize, Mode)) {
    // going to another window ends the mode of the editor; a command that
    // stayed, or ended Visual mode itself, has done with it
    let finished = cx.state.visual_finished;
    let editor = &mut *cx.helix.editor;
    if finished || (editor.tree.focus, helix_view::view!(editor).doc) == (view, doc) {
        return;
    }
    let anchor = cx.state.visual_anchor;
    let shown = editor.tree.contains(view) && editor.tree.get(view).doc == doc;
    if shown && mode != Mode::VisualBlock && helix_view::view!(editor).doc == doc {
        // another window on the same buffer: Visual mode goes with the
        // cursor, and what was selected is selected there
        let to = editor.tree.focus;
        let document = helix_view::doc_mut!(editor);
        document.set_selection(view, Selection::point(head));
        document.set_selection(to, Selection::point(head));
        let want = cx.state.want_column;
        cx.helix.editor.mode = mode;
        extend(cx.helix.editor, anchor, head);
        cx.state.want_column = want;
        return;
    }
    if let Some(doc) = editor.documents.get_mut(&doc) {
        let text = doc.text().slice(..);
        let last = text.len_chars();
        let (anchor, head) = (anchor.min(last), head.min(last));
        let marks = [text::coords(text, anchor), text::coords(text, head)];
        if mode == Mode::VisualBlock {
            doc.marks.set_visual_block(marks[0], marks[1]);
        } else {
            doc.marks
                .set_visual(marks[0], marks[1], mode == Mode::VisualLine);
        }
        if shown {
            // the cursor it keeps is on a character
            let text = doc.text().slice(..);
            let at = super::resting(text, head, false);
            doc.set_selection(view, Selection::point(at));
        }
    }
    cx.set_mode(Mode::Normal);
    // the window the editor went to has a cursor, not a selection
    let cursor = cx.cursor();
    let want = cx.state.want_column;
    cx.set_cursor(cursor);
    cx.state.want_column = want;
}

/// Visual mode ends with nothing done to its region. The cursor goes back
/// onto a character, and the column it is in then is the one vertical
/// Motions aim for, whatever they aimed for before.
fn leave(cx: &mut Cx) {
    let want = cx.state.want_column;
    finish(cx);
    // in a closed fold the cursor is where the fold shows it, not where
    // the region ended: the column stays the one aimed for
    let cursor = cx.cursor();
    let line = cx.with_text(|t| text::line_of(t, cursor));
    cx.state.want_column = super::fold::closed_at(cx.helix.editor, line).and(want);
}

/// Ends Visual mode, if it is on, for a command that does not act on the
/// region and is not done with one: splitting the window, rotating the
/// windows, closing the others, a window moved to a tab page of its own.
pub(super) fn end(cx: &mut Cx) {
    if cx.helix.editor.mode.is_visual() {
        leave(cx);
    }
}

pub(super) fn finish(cx: &mut Cx) -> Region {
    cx.state.visual_finished = true;
    let mode = cx.helix.editor.mode;
    let head = cx.cursor();
    let anchor = cx.state.visual_anchor;
    let start = anchor.min(head);
    let last = anchor.max(head);
    let linewise = mode == Mode::VisualLine;
    if mode == Mode::VisualBlock {
        super::visual_block::leaving(cx);
    }
    let upwards = cx.with_text(|t| text::line_of(t, head) < text::line_of(t, anchor));
    let exclusive = !linewise && cx.helix.editor.options.selection == "exclusive" && start != last;
    let (marks, end) = cx.with_text(|t| {
        (
            [text::coords(t, anchor), text::coords(t, head)],
            if linewise || exclusive {
                last
            } else {
                next_grapheme_boundary(t, last).min(text::line_end(t, text::last_line(t)))
            },
        )
    });
    // what the dot command selected is no Visual region of the user's: the
    // marks `<` and `>` stay
    let repeated = std::mem::take(&mut cx.state.visual_repeated);
    let doc = helix_view::doc_mut!(cx.helix.editor);
    if repeated {
    } else if mode == Mode::VisualBlock {
        doc.marks.set_visual_block(marks[0], marks[1]);
    } else {
        doc.marks.set_visual(marks[0], marks[1], linewise);
    }
    cx.set_mode(Mode::Normal);
    // the column vertical Motions aim for stays what it is; with none
    // kept it is that of the cursor, also after the last character
    let want = cx.state.want_column.or_else(|| past_line(cx, head));
    cx.set_cursor(head);
    cx.state.want_column = want;
    Region {
        kind: if linewise {
            RegionKind::Linewise
        } else {
            RegionKind::Charwise
        },
        // lines selected downwards or in one line begin in column 0;
        // selected upwards, or made by the dot command, they begin where
        // the cursor is
        start: if linewise && !repeated && !upwards {
            cx.with_text(|t| text::line_start(t, text::line_of(t, start)))
        } else {
            start
        },
        end,
        end_adjusted: false,
        inclusive: !linewise && !exclusive,
        exclusive: false,
        exact: true,
        visual: true,
        repeated: repeated.then_some((anchor, head)),
    }
}

/// What a Text object does that selects its lines as linewise Visual mode
/// does, before the Operator runs on `region`: the cursor goes to the
/// first line in its column and jumps on to the last line, which leaves
/// the mark `'` in the first; the marks `<` and `>` are these two
/// positions.
pub(super) fn select_lines_of_object(editor: &mut Editor, region: &Region) {
    let pos = super::cursor(editor);
    let (anchor, head, on_last) = {
        let (_, doc) = helix_view::current_ref!(editor);
        let t = doc.text().slice(..);
        let column = pos - text::line_start(t, text::line_of(t, pos));
        let at = |line: usize| (text::line_start(t, line) + column).min(text::line_end(t, line));
        let (first, last) = (text::line_of(t, region.start), text::line_of(t, region.end));
        (at(first), at(last), text::line_last_char(t, last))
    };
    super::set_cursor(editor, anchor);
    super::jumps::set_pcmark(editor);
    let doc = helix_view::doc_mut!(editor);
    let t = doc.text().slice(..);
    let marks = [text::coords(t, anchor), text::coords(t, head)];
    doc.marks.set_visual(marks[0], marks[1], true);
    super::set_cursor(editor, head.min(on_last));
    // the jump to the last line is a command of its own: the mark `'` it
    // left stays, even where the Operator brings the cursor back to it,
    // unless the jump itself did not move
    super::jumps::check_pcmark_of_keys(editor);
}

pub(super) fn reselect(cx: &mut Cx) {
    let doc = helix_view::doc!(cx.helix.editor);
    let mode = if doc.marks.visual_is_blockwise() {
        Mode::VisualBlock
    } else if doc.marks.visual_is_linewise() {
        Mode::VisualLine
    } else {
        Mode::Visual
    };
    let [Some(anchor), Some(head)] = doc.marks.visual_endpoints() else {
        return cx.fail();
    };
    // the lines that were selected are deleted, and none took their place
    if cx.with_text(|t| anchor.0 > text::last_line(t)) {
        return cx.fail();
    }
    // the column vertical Motions aim for is not that of the region
    let want = cx.want_column();
    if cx.helix.editor.mode.is_visual() {
        finish(cx);
    }
    let (anchor, head) = cx.with_text(|t| (text::at_coords(t, anchor), text::at_coords(t, head)));
    cx.state.visual_anchor = anchor;
    cx.set_mode(mode);
    extend(cx.helix.editor, anchor, head);
    cx.state.want_column = Some(want);
    if mode == Mode::VisualBlock {
        super::visual_block::reselected(cx);
    }
}

/// Repeating a word/sentence/paragraph object advances to the next object;
/// repeating an enclosing object asks for the next larger extent instead.
pub(super) fn object_region(
    obj: super::TextObject,
    mut m: super::MotionCx,
    anchor: usize,
    kind: Option<char>,
) -> Result<Region, usize> {
    let r = (obj.run)(&m)?;
    if m.pos == anchor {
        return Ok(r);
    }
    let (lo, hi) = (anchor.min(m.pos), anchor.max(m.pos));
    let end = next_grapheme_boundary(m.text, hi);
    if r.start < lo || r.end > end {
        return Ok(r);
    }
    if matches!(kind, Some('w' | 'W' | 's' | 'p')) {
        m.pos = if m.pos < anchor {
            prev_grapheme_boundary(m.text, m.pos)
        } else {
            next_grapheme_boundary(m.text, m.pos)
        };
    } else {
        m.count = m.count.saturating_add(1);
    }
    (obj.run)(&m)
}

pub(super) fn object(editor: &mut Editor, anchor: &mut usize, region: Region) {
    let head = super::cursor(editor);
    let t = helix_view::doc!(editor).text().slice(..);
    let last = if region.kind == RegionKind::Linewise
        || region.start == region.end
        || editor.options.selection == "exclusive"
    {
        region.end
    } else {
        prev_grapheme_boundary(t, region.end)
    };
    let reverse = head < *anchor;
    if head == *anchor {
        if region.kind != RegionKind::Linewise
            || text::line_of(t, *anchor) != text::line_of(t, region.start)
        {
            *anchor = region.start;
        }
    } else if reverse {
        *anchor = (*anchor).max(last);
    } else {
        *anchor = (*anchor).min(region.start);
    }
    editor.mode = if region.kind == RegionKind::Linewise {
        Mode::VisualLine
    } else {
        Mode::Visual
    };
    extend(editor, *anchor, if reverse { region.start } else { last });
}
