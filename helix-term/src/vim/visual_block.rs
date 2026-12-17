//! Family `visual-block` (ticket 15): blockwise Visual mode.
//!
//! A block is the rectangle of screen columns between two corners: where
//! Visual mode started and where the cursor is. After `$` it reaches the
//! end of every line instead. The editor shows it as one selection range
//! per line; the range of the cursor is the primary one.
//!
//! What a command does with a character the edge of the block cuts (a tab,
//! a wide character) follows the Oracle's `block_prep`: [`prep`].

use helix_core::{
    graphemes::{grapheme_width, next_grapheme_boundary, prev_grapheme_boundary},
    Range, RopeSlice, Selection, Tendril, Transaction,
};
use helix_view::{
    document::Mode,
    marks::UndoLines,
    options::{Opt, Value},
    register::{self, Content, RegisterKind},
    Editor,
};

use super::{
    insert, modifiable, operators, registers, text, visual, Arg, Bindings, Command, Cx, Operator,
    Region, RegionKind, State, VirtualSpace,
};

/// Registers the bindings of this family.
pub(super) fn register(b: &mut Bindings) {
    b.describe_block(&[
        ("zy", "Yank block, trim trailing blanks"),
        ("gu", "Lowercase block"),
        ("gU", "Uppercase block"),
        ("g~", "Swap case in block"),
        ("g?", "ROT13 block"),
    ]);
    b.describe_visual(&[("zy", "Yank selection")]);
    b.describe_normal(&[
        ("zy", "Yank over motion"),
        ("zp", "Put after without block padding"),
        ("zP", "Put before without block padding"),
    ]);
    b.normal("<C-v>", Command::new(toggle));
    b.visual("<C-v>", Command::new(toggle));
    b.visual("O", Command::new(other_end));

    b.visual_block("o", Command::new(other_corner));
    b.visual_block("O", Command::new(other_side));

    for key in ["d", "x", "X", "<Del>"] {
        b.visual_block(key, Command::change(|cx| with_block(cx, delete)));
    }
    b.visual_block("D", Command::change(|cx| with_block_to_end(cx, delete)));
    for key in ["y", "Y"] {
        b.visual_block(
            key,
            Command::new(|cx| with_block(cx, |cx, b| yank(cx, b, false))),
        );
    }
    b.visual_block(
        "zy",
        Command::new(|cx| with_block(cx, |cx, b| yank(cx, b, true))),
    );
    for key in ["c", "s"] {
        b.visual_block(key, Command::change(|cx| with_block(cx, change)));
    }
    b.visual_block("C", Command::change(|cx| with_block_to_end(cx, change)));
    // the Oracle starts these two even where no change can be made: what
    // is typed then fails
    b.visual_block(
        "I",
        Command {
            repeat: true,
            ..Command::new(|cx| with_block(cx, insert_before))
        },
    );
    b.visual_block(
        "A",
        Command {
            repeat: true,
            ..Command::new(|cx| with_block(cx, append))
        },
    );
    b.visual_block(
        "r",
        Command {
            arg: Arg::Literal,
            ..Command::change(|cx| with_block(cx, replace))
        },
    );
    for key in ["~", "g~"] {
        b.visual_block(key, Command::change(|cx| with_block(cx, swap_case)));
    }
    for key in ["u", "gu"] {
        b.visual_block(key, Command::change(|cx| with_block(cx, lower_case)));
    }
    for key in ["U", "gU"] {
        b.visual_block(key, Command::change(|cx| with_block(cx, upper_case)));
    }
    b.visual_block("g?", Command::change(|cx| with_block(cx, rot13)));
    b.visual_block(
        ">",
        Command::change(|cx| {
            with_block(cx, |cx, b| shift(cx, b, false));
            // a shift opens the folds at the cursor, as that of lines does
            super::fold::view_before_update(cx.helix.editor);
        }),
    );
    b.visual_block(
        "<lt>",
        Command::change(|cx| {
            with_block(cx, |cx, b| shift(cx, b, true));
            // a shift opens the folds at the cursor, as that of lines does
            super::fold::view_before_update(cx.helix.editor);
        }),
    );
    b.visual_block(
        "p",
        Command::change(|cx| with_block(cx, |cx, b| put(cx, b, false))).put(),
    );
    b.visual_block(
        "P",
        Command::change(|cx| with_block(cx, |cx, b| put(cx, b, true))).put(),
    );
    b.visual_block(
        "<C-a>",
        Command::change(|cx| with_block(cx, |cx, b| number(cx, b, true, false))),
    );
    b.visual_block(
        "<C-x>",
        Command::change(|cx| with_block(cx, |cx, b| number(cx, b, false, false))),
    );
    b.visual_block(
        "g<C-a>",
        Command::change(|cx| with_block(cx, |cx, b| number(cx, b, true, true))),
    );
    b.visual_block(
        "g<C-x>",
        Command::change(|cx| with_block(cx, |cx, b| number(cx, b, false, true))),
    );

    b.operator("zy", Some("Yank lines"), Operator::new(registers::yank));
    b.normal(
        "zp",
        Command::change(|cx| registers::put_block_inner(cx, false)),
    );
    b.normal(
        "zP",
        Command::change(|cx| registers::put_block_inner(cx, true)),
    );
}

// ----- what is remembered -------------------------------------------------------

/// What blockwise Visual mode remembers between keys.
#[derive(Default)]
pub(super) struct Memory {
    /// The screen column of the corner where Visual mode started, when
    /// `virtualedit` puts it where no character is.
    anchor_col: Option<usize>,
    /// The same for the corner of the cursor.
    head_col: Option<usize>,
    /// The Motion that `CTRL-V` forced blockwise did not include its end:
    /// a yank leaves the mark `]` one character before it.
    exclusive_end: bool,
    /// The block is that of a Motion `CTRL-V` forced blockwise.
    forced: bool,
    /// The block Visual mode was left with, for `gv`.
    last: Option<Last>,
    /// Lines and screen columns of the block of the last Visual operation,
    /// for a count before `CTRL-V`. The columns are `usize::MAX` after `$`.
    shape: Option<(usize, usize)>,
    /// The first and the last screen column of the block the dot command
    /// made: it has exactly these, whatever characters its corners are on.
    columns: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
struct Last {
    to_end: bool,
    anchor_col: Option<usize>,
    head_col: Option<usize>,
}

/// The typed text of an Insert-mode session goes to the other lines of a
/// block when the session ends.
#[derive(Debug, Clone, Copy)]
pub struct Insert {
    kind: InsertKind,
    block: Block,
    /// Where the text of the block began in its first line when the session
    /// began, and how long it was, in characters.
    text_col: usize,
    text_len: usize,
    /// How many characters the first line had after where the session
    /// began.
    after: isize,
    /// Where the cursor goes when the session ends, in characters from the
    /// start of the first line.
    cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InsertKind {
    Before,
    After,
    Change,
}

// ----- the block ----------------------------------------------------------------

/// A block: lines from 0 and screen columns from 0, all inclusive.
#[derive(Debug, Clone, Copy)]
struct Block {
    first: usize,
    last: usize,
    left: usize,
    /// After `$`, the width of the longest line.
    right: usize,
    /// The block reaches the end of every line (`$`).
    to_end: bool,
    /// `virtualedit` lets the block be where no character is.
    virtual_space: bool,
    /// See [`Memory::exclusive_end`].
    exclusive_end: bool,
    /// The block is that of a Motion `CTRL-V` forced blockwise.
    forced: bool,
}

fn virtual_space(editor: &Editor) -> bool {
    VirtualSpace::of(editor) == VirtualSpace::All
}

/// The screen columns of `line` its characters fill.
fn line_width(text: RopeSlice, line: usize, tab_width: usize) -> usize {
    text::cells(text, line, tab_width)
        .last()
        .map_or(0, |(_, start, width)| start + width)
}

/// The first and the last screen column a corner of the block at `pos`
/// fills. `column` is where `virtualedit` put it in a tab or after the end
/// of the line.
fn span(
    text: RopeSlice,
    pos: usize,
    column: Option<usize>,
    virtual_space: bool,
    tab_width: usize,
) -> (usize, usize) {
    let line = text::line_of(text, pos);
    let mut width = 0;
    for (at, start, cell) in text::cells(text, line, tab_width) {
        if at == pos {
            if virtual_space && text.char(at) == '\t' {
                let column = column
                    .filter(|column| (start..start + cell).contains(column))
                    .unwrap_or(start);
                return (column, column);
            }
            return (start, start + cell.max(1) - 1);
        }
        width = start + cell;
    }
    // after the last character
    let column = column
        .filter(|&column| virtual_space && column > width)
        .unwrap_or(width);
    (column, column)
}

/// The position in `line` at screen column `column`, as the Oracle's
/// `coladvance` finds it in Visual mode: after the last character if the
/// line is shorter. With `virtualedit`, also the column itself where it is
/// in a tab or after the end of the line.
fn advance(
    text: RopeSlice,
    line: usize,
    column: usize,
    virtual_space: bool,
    tab_width: usize,
) -> (usize, Option<usize>) {
    for (at, start, cell) in text::cells(text, line, tab_width) {
        if column < start + cell {
            let inside = virtual_space && text.char(at) == '\t';
            return (at, inside.then_some(column));
        }
    }
    (text::line_end(text, line), virtual_space.then_some(column))
}

/// The block between the corner where Visual mode started and `head`.
fn block_of(state: &State, editor: &Editor, head: usize) -> Block {
    block_between(state, editor, head, state.want_column == Some(usize::MAX))
}

/// The same; `to_end` is whether the block reaches the end of every line.
fn block_between(state: &State, editor: &Editor, head: usize, to_end: bool) -> Block {
    let virtual_space = virtual_space(editor);
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let tab_width = doc.tab_width();
    let end = text::line_end(text, text::last_line(text));
    let (anchor, head) = (state.visual_anchor.min(end), head.min(end));
    let a = span(
        text,
        anchor,
        state.block.anchor_col,
        virtual_space,
        tab_width,
    );
    let h = span(text, head, state.block.head_col, virtual_space, tab_width);
    let (first, last) = {
        let (a, h) = (text::line_of(text, anchor), text::line_of(text, head));
        (a.min(h), a.max(h))
    };
    let (left, right) = state.block.columns.unwrap_or((a.0.min(h.0), a.1.max(h.1)));
    let right = if to_end {
        (first..=last)
            .map(|line| line_width(text, line, tab_width))
            .max()
            .unwrap_or(0)
            .max(left)
    } else {
        right
    };
    Block {
        first,
        last,
        left,
        right,
        to_end,
        virtual_space,
        exclusive_end: false,
        forced: false,
    }
}

/// The actual characters touched on one row, excluding cursor-only cells.
fn touched(
    block: &Block,
    text: RopeSlice,
    line: usize,
    tab_width: usize,
) -> Option<(usize, usize)> {
    let mut cells = text::cells(text, line, tab_width).filter(|&(_, start, cell)| {
        start + cell.max(1) > block.left && (block.to_end || start <= block.right)
    });
    let first = cells.next()?.0;
    let last = cells.last().map_or(first, |cell| cell.0);
    Some((first, next_grapheme_boundary(text, last)))
}

pub(super) fn range_scope(cx: &Cx) -> Option<Selection> {
    let head = cx.cursor();
    let block = block_of(cx.state, cx.helix.editor, head);
    let doc = helix_view::doc!(cx.helix.editor);
    let text = doc.text().slice(..);
    let mut ranges = Vec::new();
    let mut primary = 0;
    for line in block.first..=block.last {
        if let Some((from, to)) = touched(&block, text, line, doc.tab_width()) {
            if line == text.char_to_line(head) {
                primary = ranges.len();
            }
            ranges.push(Range::new(from, to));
        }
    }
    (!ranges.is_empty()).then(|| Selection::new(ranges.into(), primary))
}

/// Shows the block between the corner where Visual mode started and
/// `head`, and puts the cursor on `head`.
fn place(state: &State, editor: &mut Editor, head: usize) {
    let block = block_of(state, editor, head);
    let (view, doc) = helix_view::current!(editor);
    let text = doc.text().slice(..);
    let tab_width = doc.tab_width();
    let head = head.min(text::line_end(text, text::last_line(text)));
    let head_line = text::line_of(text, head);
    let mut ranges = Vec::new();
    let mut primary = 0;
    for line in block.first..=block.last {
        // the characters the block touches
        let touched = touched(&block, text, line, tab_width);
        if line != head_line {
            ranges.extend(touched.map(|(from, to)| Range::new(from, to)));
            continue;
        }
        // the range of the cursor ends at it, on one side or the other
        let next = next_grapheme_boundary(text, head);
        primary = ranges.len();
        match touched {
            Some((from, to)) if from < head => {
                ranges.push(Range::new(from, next));
                if to > next {
                    ranges.push(Range::new(next, to));
                }
            }
            Some((from, to)) if from == head && to > next => ranges.push(Range::new(to, head)),
            Some((from, to)) if from > head => {
                ranges.push(Range::new(head, next.min(from)));
                ranges.push(Range::new(from, to));
            }
            _ => ranges.push(Range::new(head, next)),
        }
    }
    doc.set_selection(view.id, Selection::new(ranges.into(), primary));
}

/// The cursor of blockwise Visual mode moved to `pos`.
pub(super) fn moved(state: &mut State, editor: &mut Editor, pos: usize) {
    state.block.columns = None;
    state.block.head_col = state
        .want_column
        .filter(|&column| column != usize::MAX && virtual_space(editor));
    place(state, editor, pos);
}

/// A Text object extended the block: words, sentences and paragraphs leave
/// it a block, the others made it charwise.
pub(super) fn object(state: &mut State, editor: &mut Editor, kind: Option<char>) {
    if matches!(kind, Some('w' | 'W' | 's' | 'p')) {
        editor.mode = Mode::VisualBlock;
        state.block.head_col = None;
        let head = super::cursor(editor);
        place(state, editor, head);
    }
}

/// Blockwise Visual mode is left: `gv` brings this block back.
pub(super) fn leaving(cx: &mut Cx) {
    cx.state.block.last = Some(Last {
        to_end: cx.state.want_column == Some(usize::MAX),
        anchor_col: cx.state.block.anchor_col,
        head_col: cx.state.block.head_col,
    });
    cx.state.block.columns = None;
}

/// The Operator whose Motion `CTRL-V` forced blockwise does not run.
pub(super) fn unforce(cx: &mut Cx) {
    cx.state.block.exclusive_end = false;
    cx.state.block.forced = false;
}

/// A Visual operation takes the block: a count before `CTRL-V` selects as
/// much again.
pub(super) fn remember_shape(cx: &mut Cx) {
    cx.state.block.shape = Some(shape(cx));
}

/// The lines and columns of the block; the columns are `usize::MAX` where
/// it reaches the ends of its lines.
pub(super) fn shape(cx: &Cx) -> (usize, usize) {
    let block = block_of(cx.state, cx.helix.editor, cx.cursor());
    let width = if block.to_end {
        usize::MAX
    } else {
        block.right - block.left + 1
    };
    (block.last - block.first + 1, width)
}

// ----- starting, switching, the corners -----------------------------------------

/// `CTRL-V`: starts blockwise Visual mode, makes Visual mode blockwise, or
/// leaves blockwise Visual mode.
fn toggle(cx: &mut Cx) {
    let current = cx.helix.editor.mode;
    if current == Mode::VisualBlock {
        visual::finish(cx);
    } else if current.is_visual() {
        // the corners are the ends of the region
        cx.state.block.columns = None;
        cx.state.block.anchor_col = None;
        cx.state.block.head_col = None;
        let head = cx.cursor();
        cx.set_mode(Mode::VisualBlock);
        place(cx.state, cx.helix.editor, head);
    } else {
        visual::toggle(cx, Mode::VisualBlock);
    }
}

/// Starts blockwise Visual mode from another mode with the cursor as both
/// corners; with `counted`, with a block as large as that of the last
/// Visual operation, times the count.
pub(super) fn start(cx: &mut Cx, counted: bool) {
    let pos = cx.cursor();
    cx.state.visual_anchor = pos;
    cx.state.block.columns = None;
    cx.state.block.anchor_col = None;
    cx.state.block.head_col = None;
    cx.set_mode(Mode::VisualBlock);
    let virtual_space = virtual_space(cx.helix.editor);
    let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
    let shape = cx.state.block.shape.filter(|_| counted);
    let Some((height, width)) = shape else {
        if virtual_space && cx.state.want_column != Some(usize::MAX) {
            // The column vertical Motions aim for is also where the cursor
            // is in virtual space: it is on a character now.
            cx.state.want_column = None;
        }
        // a count selects that many characters
        let head = match cx.count {
            Some(count) if count > 1 => {
                cx.state.want_column = None;
                cx.with_text(|text| {
                    let end = text::line_end(text, text::line_of(text, pos));
                    helix_core::graphemes::nth_next_grapheme_boundary(text, pos, count - 1).min(end)
                })
            }
            _ => pos,
        };
        place(cx.state, cx.helix.editor, head);
        return;
    };
    let count = cx.count1();
    let (head, column, want) = cx.with_text(|text| {
        let line = text::line_of(text, pos);
        let target = line
            .saturating_add(height.saturating_mul(count) - 1)
            .min(text::last_line(text));
        if width == usize::MAX {
            return (text::line_end(text, target), None, usize::MAX);
        }
        let want =
            text::column_of(text, pos, tab_width).saturating_add(width.saturating_mul(count) - 1);
        let (head, column) = advance(text, target, want, virtual_space, tab_width);
        (head, column, want)
    });
    cx.state.want_column = Some(want);
    cx.state.block.head_col = column;
    place(cx.state, cx.helix.editor, head);
}

/// The dot command starts blockwise Visual mode with a block of `shape`
/// from the cursor. The block has exactly as many screen columns from the
/// one the character of the cursor begins in, whatever its lines hold
/// there: a tab or a wide character is cut, a short line is not reached.
/// It goes to the ends of its lines if the first block did, or if the
/// cursor came to the end of its line by `$`.
pub(super) fn repeat(cx: &mut Cx, (height, width): (usize, usize)) {
    let pos = cx.cursor();
    let to_end = width == usize::MAX || cx.state.want_column == Some(usize::MAX);
    // the column vertical Motions aim for stays what it is
    let want = cx.want_column();
    cx.state.visual_anchor = pos;
    cx.state.block.anchor_col = None;
    cx.set_mode(Mode::VisualBlock);
    let virtual_space = virtual_space(cx.helix.editor);
    let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
    let (head, column, left, right) = cx.with_text(|text| {
        let target = text::line_of(text, pos)
            .saturating_add(height.max(1) - 1)
            .min(text::last_line(text));
        let left = span(text, pos, None, false, tab_width).0;
        let right = left.saturating_add(width.max(1) - 1);
        if to_end {
            return (text::line_end(text, target), None, left, right);
        }
        let (head, column) = advance(text, target, right, virtual_space, tab_width);
        (head, column, left, right)
    });
    cx.state.want_column = Some(if to_end { usize::MAX } else { want });
    cx.state.block.head_col = column;
    cx.state.block.columns = Some((left, right));
    place(cx.state, cx.helix.editor, head);
}

/// `gv` selected a block again: it comes back as it was, to the ends of
/// its lines after `$`.
pub(super) fn reselected(cx: &mut Cx) {
    let last = cx.state.block.last;
    cx.state.block.columns = None;
    cx.state.block.anchor_col = last.and_then(|last| last.anchor_col);
    cx.state.block.head_col = last.and_then(|last| last.head_col);
    if last.is_some_and(|last| last.to_end) {
        cx.state.want_column = Some(usize::MAX);
    }
    let head = cx.cursor();
    place(cx.state, cx.helix.editor, head);
}

/// Makes the cursor and `head` the corners of a block for the Operator
/// whose Motion `CTRL-V` forced blockwise.
pub(super) fn force(cx: &mut Cx, anchor: usize, head: usize, to_end: bool, inclusive: bool) {
    cx.state.visual_anchor = anchor;
    cx.state.block.columns = None;
    cx.state.block.anchor_col = None;
    cx.state.block.head_col = None;
    cx.state.block.exclusive_end = !inclusive;
    cx.state.block.forced = true;
    cx.state.want_column = to_end.then_some(usize::MAX);
    cx.helix.editor.mode = Mode::VisualBlock;
    place(cx.state, cx.helix.editor, head);
}

/// `O` in the other Visual modes: the cursor goes to the other end, as by
/// `o`.
fn other_end(cx: &mut Cx) {
    let pos = cx.cursor();
    let old = std::mem::replace(&mut cx.state.visual_anchor, pos);
    visual::extend(cx.helix.editor, pos, old);
}

/// `o`: the cursor goes to the opposite corner.
fn other_corner(cx: &mut Cx) {
    let head = cx.cursor();
    let anchor = std::mem::replace(&mut cx.state.visual_anchor, head);
    let memory = &mut cx.state.block;
    std::mem::swap(&mut memory.anchor_col, &mut memory.head_col);
    cx.state.want_column = cx.state.block.head_col;
    place(cx.state, cx.helix.editor, anchor);
}

/// `O`: the cursor goes to the other corner of its line.
fn other_side(cx: &mut Cx) {
    let head = cx.cursor();
    let anchor = cx.state.visual_anchor;
    let virtual_space = virtual_space(cx.helix.editor);
    let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
    let memory = &cx.state.block;
    let (new_anchor, new_head, want) = cx.with_text(|text| {
        let a = span(text, anchor, memory.anchor_col, virtual_space, tab_width);
        let h = span(text, head, memory.head_col, virtual_space, tab_width);
        let (left, right) = (a.0.min(h.0), a.1.max(h.1));
        let (anchor_line, head_line) = (text::line_of(text, anchor), text::line_of(text, head));
        let to = |line, column| advance(text, line, column, virtual_space, tab_width);
        let new_head = to(head_line, right);
        let same_column =
            !virtual_space || span(text, new_head.0, new_head.1, true, tab_width).0 == h.0;
        if new_head.0 == head && same_column {
            (to(anchor_line, right), to(head_line, left), left)
        } else {
            (to(anchor_line, left), new_head, right)
        }
    });
    cx.state.visual_anchor = new_anchor.0;
    cx.state.block.anchor_col = new_anchor.1;
    cx.state.block.head_col = new_head.1;
    cx.state.want_column = Some(want);
    place(cx.state, cx.helix.editor, new_head.0);
}

// ----- block_prep ---------------------------------------------------------------

/// The Operator a line of the block is prepared for, where it matters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Other,
    Insert,
    Append,
    Replace,
    ShiftLeft,
}

/// What a block covers in one line: the Oracle's `block_prep`.
#[derive(Default, Debug, Clone, Copy)]
struct Prep {
    /// The characters of the text, as indexes into the cells of the line.
    first_cell: usize,
    end_cell: usize,
    /// The text, as positions in the buffer.
    from: usize,
    to: usize,
    /// For an Operator that deletes: the columns a cut character has
    /// outside the block. Otherwise: the columns it has inside.
    start_spaces: usize,
    end_spaces: usize,
    /// The line ends before the right edge of the block.
    is_short: bool,
    /// One character fills the block and more.
    is_one_char: bool,
    /// The column after the character that crosses the left edge.
    start_vcol: usize,
    /// The column after the last character of the text.
    end_vcol: usize,
    /// The widths of the characters at the edges.
    start_char_vcols: usize,
    end_char_vcols: usize,
    /// Columns and number of the blanks before the text.
    pre_whitesp: usize,
    pre_whitesp_c: usize,
}

type Cell = (usize, usize, usize);

fn cells_of(text: RopeSlice, line: usize, tab_width: usize) -> Vec<Cell> {
    text::cells(text, line, tab_width).collect()
}

fn is_blank(text: RopeSlice, cell: Cell) -> bool {
    matches!(text.char(cell.0), ' ' | '\t')
}

fn prep(
    text: RopeSlice,
    line: usize,
    block: &Block,
    is_del: bool,
    op: Op,
    tab_width: usize,
) -> Prep {
    let cells = cells_of(text, line, tab_width);
    let (left, right) = (block.left, block.right);
    let mut p = Prep::default();
    let mut incr = 0;
    let mut first = 0;
    let mut prev_first = 0;
    while p.start_vcol < left && first < cells.len() {
        incr = cells[first].2;
        p.start_vcol += incr;
        if is_blank(text, cells[first]) {
            p.pre_whitesp += incr;
            p.pre_whitesp_c += 1;
        } else {
            p.pre_whitesp = 0;
            p.pre_whitesp_c = 0;
        }
        prev_first = first;
        first += 1;
    }
    p.start_char_vcols = incr;
    let mut end = first;
    if p.start_vcol < left {
        // the line ends before the block
        p.end_vcol = p.start_vcol;
        p.is_short = true;
        if !is_del || op == Op::Append {
            p.end_spaces = right - left + 1;
        }
    } else {
        p.start_spaces = p.start_vcol - left;
        if is_del && p.start_spaces > 0 {
            p.start_spaces = p.start_char_vcols - p.start_spaces;
        }
        p.end_vcol = p.start_vcol;
        if p.end_vcol > right {
            p.is_one_char = true;
            match op {
                Op::Insert => p.end_spaces = p.start_char_vcols.saturating_sub(p.start_spaces),
                Op::Append => {
                    p.start_spaces += right - left + 1;
                    p.end_spaces = p.start_char_vcols.saturating_sub(p.start_spaces);
                }
                _ => {
                    p.start_spaces = right - left + 1;
                    if is_del && op != Op::ShiftLeft {
                        p.start_spaces = p.start_char_vcols - (p.start_vcol - left);
                        p.end_spaces = p.end_vcol - right - 1;
                    }
                }
            }
        } else {
            let mut prev_end = end;
            while p.end_vcol <= right && end < cells.len() {
                prev_end = end;
                incr = cells[end].2;
                p.end_vcol += incr;
                end += 1;
            }
            if p.end_vcol <= right && (!is_del || op == Op::Append || op == Op::Replace) {
                p.is_short = true;
                p.end_spaces = if op == Op::Append || block.virtual_space {
                    right - p.end_vcol + 1
                } else {
                    0
                };
            } else if p.end_vcol > right {
                p.end_spaces = p.end_vcol - right - 1;
                if !is_del && p.end_spaces > 0 {
                    p.end_spaces = incr - p.end_spaces;
                    if end != first {
                        end = prev_end;
                    }
                }
            }
        }
        p.end_char_vcols = incr;
        if is_del && p.start_spaces > 0 {
            first = prev_first;
        }
    }
    let line_end = text::line_end(text, line);
    let at = |cell: usize| cells.get(cell).map_or(line_end, |cell| cell.0);
    p.first_cell = first;
    p.end_cell = end;
    p.from = at(first);
    p.to = at(end);
    p
}

// ----- helpers of the commands --------------------------------------------------

/// Leaves Visual mode and runs `run` on the block it had.
fn with_block(cx: &mut Cx, run: fn(&mut Cx, Block)) {
    let mut block = block_of(cx.state, cx.helix.editor, cx.cursor());
    block.exclusive_end = std::mem::take(&mut cx.state.block.exclusive_end);
    block.forced = std::mem::take(&mut cx.state.block.forced);
    visual::take_region(cx);
    run(cx, block);
}

/// The upper left corner of the block Visual mode has: the first line, at
/// the screen column the block begins in.
pub(super) fn corner(cx: &Cx) -> usize {
    let block = block_of(cx.state, cx.helix.editor, cx.cursor());
    ends(cx, &block).0
}

/// What Visual `*` and `#` search for, and where the block begins: the
/// rows of the block as a yank takes them, with a line break between
/// them. The block is the one between its two corners, also after `$`,
/// which left the cursor after the end of its line.
pub(super) fn searched(cx: &Cx) -> (usize, String) {
    let block = block_between(cx.state, cx.helix.editor, cx.cursor(), false);
    let (start, _) = ends(cx, &block);
    (start, content_of(cx, &block, false).text)
}

/// The same with the block reaching the end of every line, as after `$`.
fn with_block_to_end(cx: &mut Cx, run: fn(&mut Cx, Block)) {
    cx.state.want_column = Some(usize::MAX);
    with_block(cx, run);
}

fn tab_width(cx: &Cx) -> usize {
    helix_view::doc!(cx.helix.editor).tab_width()
}

/// Where the block starts in its first line and ends in its last, as the
/// Oracle's Operators get it.
fn ends(cx: &Cx, block: &Block) -> (usize, usize) {
    let tab_width = tab_width(cx);
    cx.with_text(|text| {
        let to = |line, column| advance(text, line, column, block.virtual_space, tab_width).0;
        let end = if block.to_end {
            text::line_end(text, block.last)
        } else {
            to(block.last, block.right)
        };
        (to(block.first, block.left), end)
    })
}

/// The mark `]` of an Operator that leaves it on the end of the block at
/// `end`: on the last byte of the character there, or one character before
/// it after a Motion that did not include its end.
fn end_mark(cx: &Cx, end: usize, exclusive: bool) -> (usize, usize) {
    cx.with_text(|text| {
        let line = text::line_of(text, end);
        if exclusive {
            let before = if end > text::line_start(text, line) {
                prev_grapheme_boundary(text, end)
            } else if line > 0 {
                text::line_last_char(text, line - 1)
            } else {
                end
            };
            return text::coords(text, before);
        }
        let (line, column) = text::coords(text, end);
        let bytes = if end < text::line_end(text, line) {
            let next = next_grapheme_boundary(text, end);
            text.char_to_byte(next) - text.char_to_byte(end)
        } else {
            1
        };
        (line, column + bytes - 1)
    })
}

/// Puts the cursor where an Operator leaves it: on `pos`. With
/// `virtualedit` the Oracle leaves it after the end of a line the block
/// began after, in the column where the block began.
fn rest(cx: &mut Cx, block: &Block, pos: usize) {
    let after_end = cx.with_text(|text| pos == text::line_end(text, text::line_of(text, pos)));
    if block.virtual_space && after_end {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.set_selection(view.id, Selection::point(pos));
        cx.state.want_column = Some(block.left);
    } else {
        cx.set_cursor(pos);
    }
}

/// The mark `.` goes where the Oracle leaves it after a Change of a block,
/// which is not where the first of its edits is.
fn changed_at(cx: &mut Cx, pos: (usize, usize)) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.marks.relocate_change(view.id, pos);
}

fn version(cx: &Cx) -> i32 {
    helix_view::doc!(cx.helix.editor).version()
}

fn apply_changes(cx: &mut Cx, changes: Vec<(usize, usize, Option<Tendril>)>) {
    if changes.is_empty() {
        return;
    }
    let transaction = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        Transaction::change(doc.text(), changes.into_iter())
    };
    cx.apply(&transaction);
}

fn set_marks(cx: &mut Cx, start: (usize, usize), end: (usize, usize)) {
    helix_view::doc_mut!(cx.helix.editor).change_marks = [Some(start), Some(end)];
}

/// The Oracle saves every line of the block for an undo, whether the
/// command changes it or not: an undo and a redo leave the marks `.` and
/// `[` in the first of them and the mark `]` in the last.
///
/// With `step` the command is an undo step even if it changed nothing
/// since the text had the version `before`.
fn saved(cx: &mut Cx, block: &Block, before: i32, step: bool) {
    if version(cx) == before {
        if !step {
            return;
        }
        same_text(cx, block);
    }
    cx.state.undo_lines = Some(UndoLines::Typed {
        first: block.first,
        undo_end: block.last,
        redo_end: block.last,
    });
}

/// Puts the text of the lines of the block where it is: an edit that
/// changes nothing, and so an undo step.
fn same_text(cx: &mut Cx, block: &Block) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let text = doc.text().slice(..);
    let start = text::line_start(text, block.first);
    let mut end = text::line_end(text, block.last);
    if start == end {
        // an empty line has its line break
        end = (end + 1).min(text.len_chars());
    }
    if start == end {
        return;
    }
    let same = Tendril::from(text.slice(start..end).to_string());
    let transaction = Transaction::change(doc.text(), [(start, end, Some(same))].into_iter());
    doc.apply_same_text(&transaction, view.id);
}

fn spaces(count: usize) -> String {
    " ".repeat(count)
}

/// The characters of `line`, without its line ending.
fn line_len(text: RopeSlice, line: usize) -> usize {
    text::line_end(text, line) - text::line_start(text, line)
}

// ----- yank and delete ----------------------------------------------------------

/// The text of the block as a Register holds it. With `trim`, without the
/// blanks its rows end with (`zy`).
fn content_of(cx: &Cx, block: &Block, trim: bool) -> Content {
    let tab_width = tab_width(cx);
    let rows: Vec<String> = cx.with_text(|text| {
        (block.first..=block.last)
            .map(|line| {
                let p = prep(text, line, block, false, Op::Other, tab_width);
                let mut row = spaces(p.start_spaces);
                row.extend(text.slice(p.from..p.to).chars());
                row.push_str(&spaces(p.end_spaces));
                if trim {
                    // as the Oracle does it: by what the line holds there
                    let rest = text
                        .slice(p.from..text::line_end(text, line))
                        .to_string()
                        .into_bytes();
                    let mut len = text.slice(p.from..p.to).len_bytes() + p.end_spaces;
                    while len > 0 && matches!(rest.get(len - 1), Some(b' ' | b'\t')) {
                        len -= 1;
                        row.pop();
                    }
                }
                row
            })
            .collect()
    });
    let width = if block.to_end && block.right > block.left {
        block.right - block.left
    } else {
        block.right - block.left + 1
    };
    Content::new(rows.join("\n"), RegisterKind::Blockwise { width })
}

/// `y`: copies the block into a register.
fn yank(cx: &mut Cx, block: Block, trim: bool) {
    let (start, end) = ends(cx, &block);
    if cx.register != Some('_') {
        // only a block of Visual mode loses its trailing blanks
        let content = content_of(cx, &block, trim && !block.forced);
        let editor = &mut *cx.helix.editor;
        let clipboard = editor.options.clipboard.clone();
        if !editor.registers.yank(cx.register, content, &clipboard) {
            return cx.fail();
        }
        let from = cx.with_text(|text| text::coords(text, start));
        let to = end_mark(cx, end, block.exclusive_end);
        set_marks(cx, from, to);
    }
    rest(cx, &block, start);
}

fn read_only(cx: &Cx) -> bool {
    cx.register.is_some_and(|name| !register::is_writable(name))
}

/// Deletes the block into a register and returns where its text was in the
/// first line.
fn delete_block(cx: &mut Cx, block: &Block, change: bool) -> usize {
    let tab_width = tab_width(cx);
    let (start, end) = ends(cx, block);
    if block.exclusive_end && start == end {
        // A forced exclusive Motion that stayed put contributes no character.
        return start;
    }
    // A delete takes nothing from an empty line.
    let (empty_line, mark) = cx.with_text(|text| {
        (
            block.first == block.last && text::is_empty_line(text, block.first),
            text::coords(text, start),
        )
    });
    if empty_line && !change {
        cx.begin_change(start);
        if block.virtual_space {
            set_marks(cx, mark, mark);
        }
        return start;
    }
    let content = content_of(cx, block, false);
    let (changes, cursor, mark) = cx.with_text(|text| {
        let mut changes = Vec::new();
        let mut cursor = start;
        for line in block.first..=block.last {
            let p = prep(text, line, block, true, Op::Other, tab_width);
            if p.from == p.to {
                continue;
            }
            if line == block.first {
                cursor = p.from + p.start_spaces;
            }
            let fill = spaces(p.start_spaces + p.end_spaces);
            changes.push((p.from, p.to, (!fill.is_empty()).then(|| fill.into())));
        }
        (changes, cursor, text::coords(text, start))
    });
    registers::store_deleted(cx, content, block.last > block.first);
    cx.begin_change(start);
    let before = version(cx);
    apply_changes(cx, changes);
    // a block of more lines than one is an undo step even where it holds
    // nothing
    saved(cx, block, before, change || block.last > block.first);
    set_marks(cx, mark, (block.last, mark.1));
    // where the cursor rests when the text is gone, even if there was none
    let at = cx.with_text(|text| {
        let at = if block.virtual_space {
            cursor.min(text::line_end(text, block.first))
        } else {
            text::on_character(text, cursor)
        };
        text::coords(text, at)
    });
    changed_at(cx, at);
    cursor
}

/// `d`: deletes the block.
fn delete(cx: &mut Cx, block: Block) {
    if read_only(cx) {
        return cx.fail();
    }
    let cursor = delete_block(cx, &block, false);
    rest(cx, &block, cursor);
}

// ----- insert, append, change ---------------------------------------------------

/// Starts the Insert-mode session of `I`, `A` or `c` at `pos` in the first
/// line of the block. The text of the block is `text` there, as position
/// and length; `after` characters of the line are not part of what is
/// typed.
fn begin_insert(
    cx: &mut Cx,
    pos: usize,
    kind: InsertKind,
    block: Block,
    text: (usize, usize),
    after: isize,
    cursor: usize,
) {
    let start = cx.with_text(|text| text::line_start(text, block.first));
    insert::start(cx, pos);
    if let Some(session) = cx.state.insert.as_mut() {
        session.block = Some(Insert {
            kind,
            block,
            text_col: text.0 - start,
            text_len: text.1,
            after,
            cursor: cursor - start,
        });
    }
}

/// Fills the first line of the block with blanks up to screen column
/// `column`, as typing in virtual space does. Says whether that could be
/// done: where no change can be made it fails.
fn fill_to(cx: &mut Cx, block: &Block, column: usize) -> bool {
    let tab_width = tab_width(cx);
    let (end, width) = cx.with_text(|text| {
        (
            text::line_end(text, block.first),
            line_width(text, block.first, tab_width),
        )
    });
    if column > width {
        if modifiable::is_off(cx.helix.editor) {
            refuse_fill(cx, end);
            return false;
        }
        cx.begin_change(end);
        apply_changes(cx, vec![(end, end, Some(spaces(column - width).into()))]);
    }
    true
}

/// The blanks that fill a line cannot be put after its end at `end`: the
/// command fails, and the cursor stays after the line.
fn refuse_fill(cx: &mut Cx, end: usize) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.set_selection(view.id, Selection::point(end));
    modifiable::refuse_at(cx);
}

/// `I`: inserts before the block, in every line that reaches it.
fn insert_before(cx: &mut Cx, block: Block) {
    let tab_width = tab_width(cx);
    if block.virtual_space && !fill_to(cx, &block, block.left) {
        return;
    }
    let (start, _) = ends(cx, &block);
    let (from, len, after) = cx.with_text(|text| {
        let p = prep(text, block.first, &block, true, Op::Insert, tab_width);
        let col = p.from - text::line_start(text, block.first);
        let after = line_len(text, block.first) as isize - col as isize;
        (p.from, p.to - p.from, after)
    });
    begin_insert(
        cx,
        start,
        InsertKind::Before,
        block,
        (from, len),
        after,
        start,
    );
}

/// `A`: appends after the block in every line; a line that ends before is
/// filled with blanks, unless the block reaches the ends of the lines.
fn append(cx: &mut Cx, block: Block) {
    let tab_width = tab_width(cx);
    if block.virtual_space && !block.to_end && !fill_to(cx, &block, block.right + 1) {
        return;
    }
    let (start, _) = ends(cx, &block);
    let (from, to, fill, after) = cx.with_text(|text| {
        let p = prep(text, block.first, &block, true, Op::Append, tab_width);
        let fill = if p.is_short && !block.to_end {
            p.end_spaces
        } else {
            0
        };
        let after = text::line_end(text, block.first) - p.to;
        (p.from, p.to, fill, after as isize)
    });
    if fill > 0 && modifiable::is_off(cx.helix.editor) {
        return refuse_fill(cx, to);
    }
    if fill > 0 {
        cx.begin_change(to);
        apply_changes(cx, vec![(to, to, Some(spaces(fill).into()))]);
        // the blanks are typed one by one
        let last = cx.with_text(|text| text::coords(text, to + fill - 1));
        changed_at(cx, last);
    }
    let text = (from, to - from + fill);
    begin_insert(cx, to + fill, InsertKind::After, block, text, after, start);
}

/// `c`: deletes the block and inserts in every line that reached it.
fn change(cx: &mut Cx, block: Block) {
    if read_only(cx) {
        return cx.fail();
    }
    let cursor = delete_block(cx, &block, true);
    if block.virtual_space {
        fill_to(cx, &block, block.left);
    }
    let (pos, len) = cx.with_text(|text| {
        (
            cursor.min(text::line_end(text, block.first)),
            line_len(text, block.first),
        )
    });
    // the count was the Operator's
    cx.count = None;
    begin_insert(
        cx,
        pos,
        InsertKind::Change,
        block,
        (pos, 0),
        len as isize,
        pos,
    );
}

/// What the Insert-mode session added to the first line of the block, by
/// the Oracle's arithmetic: the line got longer, and what is new begins
/// where the text of the block is now, or ends for `A`. Where a tab is cut
/// by the edge of the block this is not what was typed.
///
/// Where `A` finds a wide character cut by the right edge, the Oracle's
/// arithmetic begins at the last byte of that character: a byte that is no
/// text, which the other lines get in front of what was typed. Here it is
/// U+FFFD (a stated deviation, t86-01/A1).
fn typed(cx: &Cx, insert: &Insert) -> Option<String> {
    let Insert {
        kind,
        block,
        mut text_col,
        mut text_len,
        mut after,
        ..
    } = *insert;
    let tab_width = tab_width(cx);
    let mut cut = false;
    cx.with_text(|text| {
        let start = text::line_start(text, block.first);
        let len = line_len(text, block.first) as isize;
        let add = match kind {
            InsertKind::Change => {
                // `after` is the length of the whole line here
                let typed = len - after;
                let from = start + text_col;
                return (typed > 0).then(|| text.slice(from..from + typed as usize).to_string());
            }
            InsertKind::Before | InsertKind::After => {
                let op = if kind == InsertKind::Before {
                    Op::Insert
                } else {
                    Op::Append
                };
                let now = prep(text, block.first, &block, true, op, tab_width);
                let mut now_len = now.to - now.from;
                if !block.to_end || now_len < text_len {
                    if kind == InsertKind::After {
                        after += now_len as isize - text_len as isize;
                        if now.end_spaces > 0 {
                            now_len = now_len.saturating_sub(1);
                            // the Oracle takes one byte less: of a wide
                            // character that leaves its last byte
                            cut = now.to > now.from && text.char(now.to - 1).len_utf8() > 1;
                        }
                    }
                    text_col = now.from - start;
                    text_len = now_len;
                }
                if kind == InsertKind::After {
                    text_col + text_len
                } else {
                    text_col
                }
            }
        };
        let add = (add as isize).min(len);
        let typed = len - add - after;
        let from = start + add as usize;
        (after >= 0 && typed > 0).then(|| {
            let typed = text.slice(from..from + typed as usize).to_string();
            if cut {
                let mut chars = typed.chars();
                chars.next();
                format!("{}{}", char::REPLACEMENT_CHARACTER, chars.as_str())
            } else {
                typed
            }
        })
    })
}

/// The Insert-mode session of `I`, `A` or `c` on a block ended: what it
/// added to the first line goes to the other lines.
pub(super) fn insert_ended(cx: &mut Cx, insert: Insert) {
    let Insert {
        kind,
        block,
        cursor,
        ..
    } = insert;
    let tab_width = tab_width(cx);
    let on_first_line = cx.with_text(|text| text::line_of(text, cx.cursor()) == block.first);
    if kind != InsertKind::Change && !on_first_line {
        return;
    }
    let Some(typed) = typed(cx, &insert) else {
        return;
    };
    // where no change can be made nothing was typed, but the Oracle's
    // arithmetic may find text all the same: the other lines stay, and the
    // cursor goes back
    if modifiable::is_off(cx.helix.editor) {
        let pos = cx.with_text(|text| text::line_start(text, block.first) + cursor);
        return cx.set_cursor(pos);
    }
    let mut end_mark = None;
    let changes = cx.with_text(|text| {
        let mut changes = Vec::new();
        for line in block.first + 1..=block.last {
            let op = match kind {
                InsertKind::Before => Op::Insert,
                InsertKind::After => Op::Append,
                InsertKind::Change => Op::Other,
            };
            let p = prep(text, line, &block, true, op, tab_width);
            let byte = |pos: usize| text.char_to_byte(pos) - text.line_to_byte(line);
            let change = match kind {
                InsertKind::Change => {
                    if p.is_short && !block.virtual_space {
                        continue;
                    }
                    let fill = if p.is_short {
                        block.left.saturating_sub(line_width(text, line, tab_width))
                    } else {
                        0
                    };
                    (p.from, p.from, format!("{}{typed}", spaces(fill)))
                }
                InsertKind::Before | InsertKind::After => {
                    if p.is_short && kind == InsertKind::Before {
                        continue;
                    }
                    // the blanks before the text, the width of a character
                    // the edge cuts, and where the text goes
                    let (fill, char_vcols, at) = if kind == InsertKind::Before {
                        (p.start_spaces, p.start_char_vcols, p.from)
                    } else if p.is_short {
                        // the blanks reach the right edge of the block
                        let fill = if block.to_end {
                            0
                        } else {
                            block.right - p.end_vcol + 1
                        };
                        (fill, 0, p.to)
                    } else if p.end_spaces != 0 {
                        // a cut character is the last one of the text
                        let fill = p.end_char_vcols.saturating_sub(p.end_spaces);
                        let at = if fill != 0 {
                            prev_grapheme_boundary(text, p.to)
                        } else {
                            p.to
                        };
                        (fill, p.end_char_vcols, at)
                    } else {
                        (0, 0, p.to)
                    };
                    let mut new = format!("{}{typed}", spaces(fill));
                    let mut to = at;
                    if fill > 0 && !p.is_short && text.get_char(at) == Some('\t') {
                        // a cut tab becomes blanks around the text
                        new.push_str(&spaces(char_vcols.saturating_sub(fill)));
                        to = at + 1;
                    }
                    let mark = byte(at) + new.len();
                    if line == block.last {
                        end_mark = Some((line, mark));
                    }
                    (at, to, new)
                }
            };
            changes.push((change.0, change.1, Some(Tendril::from(change.2))));
        }
        changes
    });
    // the lines after the first count as changed, whether there are any
    // and whether they reach the block
    apply_changes(cx, changes);
    if kind != InsertKind::Change || block.last > block.first {
        changed_at(cx, (block.first + 1, 0));
    }
    if kind == InsertKind::Change {
        return;
    }
    cx.state.undo_lines = Some(UndoLines::BlockInsert {
        first: block.first,
        last: block.last,
    });
    if let Some(mark) = end_mark {
        helix_view::doc_mut!(cx.helix.editor).change_marks[1] = Some(mark);
    }
    let pos = cx.with_text(|text| text::line_start(text, block.first) + cursor);
    cx.set_cursor(pos);
}

// ----- replace, case, shift, numbers --------------------------------------------

/// `r{char}`: every character of the block becomes `char`.
fn replace(cx: &mut Cx, block: Block) {
    let c = cx.arg.unwrap_or(' ');
    let tab_width = tab_width(cx);
    let wide = grapheme_width(&c.to_string()) > 1;
    let (start, end) = ends(cx, &block);
    let (changes, marks) = cx.with_text(|text| {
        let mut changes = Vec::new();
        for line in block.first..=block.last {
            let mut p = prep(text, line, &block, true, Op::Replace, tab_width);
            let keeps_short = !block.virtual_space || block.to_end;
            if p.from == p.to && keeps_short {
                continue;
            }
            if block.virtual_space && p.is_short && p.from == text::line_end(text, line) {
                // the block begins after the end of the line
                p.start_spaces += block.left.saturating_sub(line_width(text, line, tab_width));
            }
            let mut count = block.right - block.left + 1;
            if p.is_short && keeps_short {
                count = count.saturating_sub(block.right - p.end_vcol + 1);
            }
            if wide {
                // a wide character takes two columns: an odd one is a blank
                if count % 2 == 1 && !p.is_short {
                    p.end_spaces += 1;
                }
                count /= 2;
            }
            let mut new = spaces(p.start_spaces);
            new.extend(std::iter::repeat_n(c, count));
            if !p.is_short {
                new.push_str(&spaces(p.end_spaces));
            }
            changes.push((p.from, p.to, Some(Tendril::from(new))));
        }
        (changes, text::coords(text, start))
    });
    let end = end_mark(cx, end, false);
    cx.begin_change(start);
    let before = version(cx);
    apply_changes(cx, changes);
    saved(cx, &block, before, true);
    set_marks(cx, marks, end);
    changed_at(cx, marks);
    rest(cx, &block, start);
}

fn swap_case(cx: &mut Cx, block: Block) {
    case(cx, block, operators::swap);
}

fn lower_case(cx: &mut Cx, block: Block) {
    case(cx, block, operators::lower);
}

fn upper_case(cx: &mut Cx, block: Block) {
    case(cx, block, operators::upper);
}

fn rot13(cx: &mut Cx, block: Block) {
    case(cx, block, operators::rot13);
}

/// `~`, `u`, `U` and `g?`: the case of the characters wholly in the block.
fn case(cx: &mut Cx, block: Block, run: fn(&mut Cx, &Region)) {
    let tab_width = tab_width(cx);
    let (start, end) = ends(cx, &block);
    let (rows, marks) = cx.with_text(|text| {
        let rows: Vec<(usize, usize)> = (block.first..=block.last)
            .map(|line| prep(text, line, &block, false, Op::Other, tab_width))
            .map(|p| (p.from, p.to))
            .collect();
        (rows, text::coords(text, start))
    });
    let end = end_mark(cx, end, false);
    // text that has that case already is put where it was: that is an
    // edit, and no change
    let before = helix_view::doc!(cx.helix.editor).text().clone();
    cx.begin_change(start);
    let version_before = version(cx);
    for (from, to) in rows {
        if from == to {
            continue;
        }
        // the conversion keeps the number of characters
        run(
            cx,
            &Region {
                kind: RegionKind::Charwise,
                start: from,
                end: to,
                end_adjusted: false,
                inclusive: true,
                exclusive: false,
                exact: true,
                visual: false,
                repeated: None,
            },
        );
    }
    saved(cx, &block, version_before, true);
    set_marks(cx, marks, end);
    if *helix_view::doc!(cx.helix.editor).text() != before {
        changed_at(cx, (block.first, 0));
    }
    rest(cx, &block, start);
}

/// `>` and `<`: shifts what is right of the left edge of the block by
/// `count` times `shiftwidth`: the Oracle's `shift_block`.
fn shift(cx: &mut Cx, block: Block, left: bool) {
    let tab_width = tab_width(cx);
    let number = |opt| match cx.helix.editor.option(opt) {
        Value::Number(n) => n as usize,
        _ => 0,
    };
    let tabstop = number(Opt::Tabstop).max(1);
    let shiftwidth = match number(Opt::Shiftwidth) {
        0 => tabstop,
        n => n,
    };
    let expandtab = cx.helix.editor.option(Opt::Expandtab) == Value::Bool(true);
    let amount = cx.count1().saturating_mul(shiftwidth);
    let (start, _) = ends(cx, &block);
    let (changes, origin) = cx.with_text(|text| {
        let mut changes = Vec::new();
        for line in block.first..=block.last {
            if text::is_empty_line(text, line) {
                continue;
            }
            let cells = cells_of(text, line, tab_width);
            let line_end = text::line_end(text, line);
            let at = |cell: usize| cells.get(cell).map_or(line_end, |cell| cell.0);
            let blank = |cell: usize| cells.get(cell).is_some_and(|&cell| is_blank(text, cell));
            let op = if left { Op::ShiftLeft } else { Op::Other };
            let p = prep(text, line, &block, true, op, tab_width);
            if p.is_short {
                continue;
            }
            if !left {
                let mut total = amount + p.pre_whitesp;
                let mut ws_vcol = p.start_vcol - p.pre_whitesp;
                let mut text_start = p.first_cell;
                let mut start_spaces = p.start_spaces;
                if start_spaces > 0 {
                    if text.char(at(text_start)).len_utf8() == 1
                        && at(text_start + 1) == at(text_start) + 1
                    {
                        text_start += 1;
                    } else {
                        ws_vcol = 0;
                        start_spaces = 0;
                    }
                }
                while blank(text_start) {
                    total += cells[text_start].2;
                    text_start += 1;
                }
                let (tabs, blanks) = if expandtab {
                    (0, total)
                } else {
                    let mut blanks = total;
                    let mut tabs = 0;
                    let to_stop = tabstop - ws_vcol % tabstop;
                    if blanks >= to_stop {
                        blanks -= to_stop;
                        tabs += 1;
                    }
                    tabs += blanks / tabstop;
                    (tabs, blanks % tabstop)
                };
                let before = p.pre_whitesp_c - usize::from(start_spaces != 0);
                let from = at(p.first_cell) - before;
                let new = "\t".repeat(tabs) + &spaces(blanks)[..];
                changes.push((from, at(text_start), Some(Tendril::from(new))));
            } else {
                let mut non_white = p.first_cell;
                if p.start_spaces > 0 {
                    non_white += 1;
                }
                let mut non_white_col = p.start_vcol;
                while blank(non_white) {
                    non_white_col += cells[non_white].2;
                    non_white += 1;
                }
                let block_space_width = non_white_col - block.left;
                let destination = non_white_col - block_space_width.min(amount);
                let mut copy_end = p.first_cell;
                let mut copy_width = p.start_vcol;
                if p.start_spaces > 0 {
                    copy_width -= p.start_char_vcols;
                }
                while copy_width < destination && copy_end < cells.len() {
                    let incr = cells[copy_end].2;
                    if copy_width + incr > destination {
                        break;
                    }
                    copy_width += incr;
                    copy_end += 1;
                }
                let fill = spaces(destination.saturating_sub(copy_width));
                if at(copy_end) != at(non_white) || !fill.is_empty() {
                    changes.push((at(copy_end), at(non_white), Some(Tendril::from(fill))));
                }
            }
        }
        (changes, text::coords(text, start))
    });
    cx.begin_change(start);
    let before = version(cx);
    apply_changes(cx, changes);
    saved(cx, &block, before, true);
    changed_at(cx, (block.first, 0));
    let end = cx.with_text(|text| {
        let column = text::coords(text, text::line_end(text, block.last)).1;
        (block.last, column.saturating_sub(1))
    });
    set_marks(cx, origin, end);
    let pos = cx.with_text(|text| text::at_coords(text, origin));
    cx.set_cursor(pos);
}

/// `CTRL-A`, `CTRL-X` and their `g` forms: the first number of every row of
/// the block.
fn number(cx: &mut Cx, block: Block, add: bool, sequential: bool) {
    let tab_width = tab_width(cx);
    let (start, _) = ends(cx, &block);
    let step = cx.count1();
    let mut delta = step;
    let mut first_mark = None;
    // an undo step whether there is a number or not, and an undo puts the
    // cursor where the block began
    cx.begin_change(start);
    same_text(cx, &block);
    let before = version(cx);
    for line in block.first..=block.last {
        let (from, to) = cx.with_text(|text| {
            let p = prep(text, line, &block, false, Op::Other, tab_width);
            (p.from, p.to)
        });
        if from == to {
            continue;
        }
        cx.count = Some(delta);
        cx.set_cursor(from);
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
        helix_view::doc_mut!(cx.helix.editor).change_marks[0] = first_mark;
    }
    if version(cx) != before {
        changed_at(cx, (block.first, 0));
    }
    cx.state.undo_lines = Some(UndoLines::Typed {
        first: block.first,
        undo_end: block.last,
        redo_end: block.last,
    });
    rest(cx, &block, start);
}

// ----- put ----------------------------------------------------------------------

/// `p` and `P`: the text of a register takes the place of the block. `P`
/// leaves the registers as they are.
fn put(cx: &mut Cx, block: Block, preserve: bool) {
    let editor = &*cx.helix.editor;
    let content = editor.registers.content(cx.register, editor);
    // the dot command repeats only that the block went: as large a block
    // is deleted from the cursor, into no register after `P` whatever
    // register `.` is given
    if let Some(change) = cx.state.change.as_mut() {
        change.keys = super::keys::parse(if preserve { "\"_d" } else { "d" });
        change.register = None;
        change.count = None;
    }
    let (start, _) = ends(cx, &block);
    cx.register = preserve.then_some('_');
    let before = version(cx);
    let cursor = delete_block(cx, &block, false);
    cx.register = None;
    cx.set_cursor(cursor);
    // the block goes even if the register holds nothing to put
    let Some(content) = content else {
        if version(cx) == before {
            // nothing went and nothing came: the Oracle saves no line,
            // below the block, and that is an undo step
            saved(cx, &block, before, true);
            cx.state.undo_lines = Some(UndoLines::Nothing {
                at: block.first + 1,
            });
        }
        let at = cx.with_text(|text| text::coords(text, cx.cursor()));
        set_marks(cx, at, at);
        return reselect_put(cx, Mode::VisualBlock);
    };
    // where the block reached the end of its line, the text goes after
    // what is left of the line
    let before = cx.cursor() >= start;
    match content.kind {
        RegisterKind::Linewise if !preserve => {
            // below the block
            let pos = cx.with_text(|text| text::line_start(text, block.last));
            cx.set_cursor(pos);
            registers::put_text(cx, content, false);
        }
        RegisterKind::Charwise if !content.text.contains('\n') => {
            put_in_lines(cx, &block, &content.text, before)
        }
        _ => registers::put_text(cx, content, before),
    }
    reselect_put(cx, Mode::VisualBlock);
}

/// `gv` after a put in Visual mode selects what was put.
fn reselect_put(cx: &mut Cx, mode: Mode) {
    let doc = helix_view::doc_mut!(cx.helix.editor);
    if let [Some(start), Some(end)] = doc.change_marks {
        if mode == Mode::VisualBlock {
            doc.marks.set_visual_block(start, end);
        } else {
            doc.marks.set_visual(start, end, false);
        }
    }
}

/// One line of charwise text goes into every line of the block, at the
/// screen column it has in the first.
fn put_in_lines(cx: &mut Cx, block: &Block, row: &str, before: bool) {
    let tab_width = tab_width(cx);
    let new = row.repeat(cx.count1());
    if new.is_empty() {
        return;
    }
    let cursor = cx.cursor();
    let (changes, first, last_change) = cx.with_text(|text| {
        let first = if before {
            cursor
        } else {
            text::next_char(text, cursor)
        };
        let column = text::cells(text, block.first, tab_width)
            .find(|&(at, ..)| at == first)
            .map_or_else(|| line_width(text, block.first, tab_width), |cell| cell.1);
        let mut changes = vec![(first, first, Some(Tendril::from(new.as_str())))];
        let mut last = text::coords(text, first);
        for line in block.first + 1..=block.last {
            if line_width(text, line, tab_width) < column {
                continue;
            }
            let at = advance(text, line, column, false, tab_width).0;
            changes.push((at, at, Some(Tendril::from(new.as_str()))));
            last = text::coords(text, at);
        }
        (changes, first, last)
    });
    cx.begin_change(cursor);
    apply_changes(cx, changes);
    changed_at(cx, last_change);
    let last = first + new.chars().count();
    let (start, end, pos) = cx.with_text(|text| {
        let pos = prev_grapheme_boundary(text, last).max(first);
        (text::coords(text, first), text::coords(text, pos), pos)
    });
    set_marks(cx, start, end);
    cx.set_cursor(pos);
}

/// `p` and `P` with blockwise text over a charwise Visual region: the
/// region goes, and the block is put where it was.
pub(super) fn put_over(cx: &mut Cx, region: &Region, content: Content, preserve: bool) {
    cx.register = preserve.then_some('_');
    let count = cx.count;
    registers::delete(cx, region);
    cx.count = count;
    cx.register = None;
    let before = cx.cursor() >= region.start;
    registers::put_text(cx, content, before);
    reselect_put(cx, Mode::Visual);
}
