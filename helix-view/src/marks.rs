//! Marks as vim keeps them.
//!
//! A mark is a line and a byte column. It does not follow the character it
//! was set on: it moves only when lines are inserted or deleted before it,
//! or when its line is joined to another one, and it goes when its line is
//! deleted (`:help mark-motions`).
//!
//! Every buffer has a [`Marks`]: its lowercase marks, the marks `^ . " < >`
//! and its changelist. It also keeps the [log](Marks::anchor) of the line
//! changes of the buffer, through which positions kept elsewhere follow
//! the text: the jumplist and the mark `'` of a window
//! ([`crate::view::JumpList`]) and the uppercase and numbered marks of the
//! editor ([`GlobalMarks`]).

use std::{collections::HashMap, path::PathBuf};

use helix_core::{ChangeSet, RopeSlice};

use crate::{DocumentId, ViewId};

/// A line, from 0, and a byte column in it.
pub type Pos = (usize, usize);

/// How many entries a jumplist and a changelist hold.
pub const LIST_SIZE: usize = 100;

/// The width within which changes in one line share an entry of the
/// changelist, when `textwidth` is 0.
const CHANGE_DISTANCE: usize = 79;

/// Byte offsets for a line consumed by a join. Marks in stripped indent
/// stop at the join rather than moving into the previous line's text.
#[derive(Debug, Copy, Clone)]
pub struct JoinedLine {
    pub join_at: usize,
    pub text_at: usize,
    pub stripped: usize,
}

/// The lines joined and then broken when a paragraph was formatted.
#[derive(Debug, Copy, Clone)]
pub struct Reflow {
    pub first: usize,
    pub joined: usize,
    pub breaks: usize,
}

pub(crate) enum MarkEdit<'a> {
    Text,
    Format(&'a [Reflow]),
    /// The same text is put where it was: no mark moves.
    Same,
    /// Characters deleted, also over lines: never whole lines.
    Characters,
    /// `:substitute` exchanged matches for strings: a line break in a
    /// string makes a line, and the lines a match goes on in are gone.
    Substituted,
    /// Whole lines inserted at a known boundary, even between identical empty lines.
    InsertedLines(usize, usize),
    SavedLines(usize, usize),
    /// The lines `first..=last` are exchanged for others, whatever their
    /// number: the marks in them are gone.
    Exchanged(usize, usize),
    /// The undo of a filter exchanges `gone` lines from `first` on for
    /// the `come` lines that were there before: `(first, gone, come)`.
    ExchangedBack(usize, usize, usize),
    Join(usize, &'a [JoinedLine]),
    /// The lines `first..=last` moved to before what was line `dest`.
    Move {
        first: usize,
        last: usize,
        dest: usize,
    },
    /// That move is undone, or after an undo made again.
    MoveAgain {
        first: usize,
        last: usize,
        dest: usize,
        undo: bool,
    },
}

/// One step by which the lines of a buffer changed, as vim tells its marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adjust {
    /// Marks in the lines `first..=last` move by `amount` lines, or are
    /// deleted if it is `None`; marks in later lines move by `after`.
    Lines {
        first: usize,
        last: usize,
        amount: Option<isize>,
        after: isize,
    },
    /// Marks in `line` move by `lines` lines and `columns` bytes: the line
    /// was joined to another one.
    Columns {
        line: usize,
        lines: isize,
        columns: isize,
        floor: usize,
    },
    /// Marks in `line` after byte `column` move to the next line, `column`
    /// bytes and the line break to the left and `indent` to the right: the
    /// line was broken there by formatting.
    Broken {
        line: usize,
        column: usize,
        indent: usize,
    },
}

impl Adjust {
    /// Where a mark at `pos` is after this step. A mark whose line was
    /// deleted goes, or with `keep` moves to the line that took its place.
    fn apply(self, (line, column): Pos, keep: bool) -> Option<Pos> {
        match self {
            Adjust::Lines {
                first,
                last,
                amount,
                after,
            } => {
                let line = if (first..=last).contains(&line) {
                    match amount {
                        Some(amount) => line.saturating_add_signed(amount),
                        None if keep => first,
                        None => return None,
                    }
                } else if line > last {
                    line.saturating_add_signed(after)
                } else {
                    line
                };
                Some((line, column))
            }
            Adjust::Columns {
                line: joined,
                lines,
                columns,
                floor,
            } if joined == line => Some((
                line.saturating_add_signed(lines),
                column.saturating_add_signed(columns).max(floor),
            )),
            Adjust::Columns { .. } => Some((line, column)),
            Adjust::Broken {
                line: broken,
                column: at,
                indent,
            } if broken == line && column > at => Some((line + 1, column - at - 1 + indent)),
            Adjust::Broken { .. } => Some((line, column)),
        }
    }
}

/// A position in a buffer that follows its line changes: resolve it with
/// [`Marks::resolve`] of the same buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    pos: Pos,
    /// How many line changes the buffer had seen when the position was
    /// taken.
    seen: usize,
}

impl Anchor {
    /// A position in a file that is not open, or was just read.
    pub(crate) fn in_file(pos: Pos) -> Anchor {
        Anchor { pos, seen: 0 }
    }

    /// The position as it was taken: where it is in a file that is not
    /// open.
    pub(crate) fn pos_in_file(self) -> Pos {
        self.pos
    }
}

/// The Visual area a buffer remembers: the marks `<` and `>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VisualMarks<T> {
    /// Where the area was started and where its cursor was; either can be
    /// deleted on its own.
    start: Option<T>,
    end: Option<T>,
    /// The area was linewise: `<` is in column 0 and `>` at the line end.
    pub linewise: bool,
    /// The area was a block: its endpoints are two of its corners.
    pub blockwise: bool,
}

impl<T> VisualMarks<T> {
    fn map<U>(self, mut position: impl FnMut(T) -> Option<U>) -> VisualMarks<U> {
        VisualMarks {
            start: self.start.and_then(&mut position),
            end: self.end.and_then(position),
            linewise: self.linewise,
            blockwise: self.blockwise,
        }
    }
}

/// The marks Vim saves when it opens an undo step. Positions here must not
/// follow intervening edits: undo restores them in the original buffer.
#[derive(Debug, Default, Clone)]
pub(crate) struct SavedMarks {
    named: Vec<(char, Pos)>,
    visual: Option<VisualMarks<Pos>>,
}

impl SavedMarks {
    fn is_empty(&self) -> bool {
        self.named.is_empty() && self.visual.is_none()
    }
}

/// The column vim gives the mark `>` of a linewise Visual area.
pub const END_OF_LINE: usize = 2_147_483_647;

/// Line operations of a revision that a character transaction alone cannot
/// distinguish. Used to place marks when undo exchanges its saved lines.
#[derive(Debug, Clone, Copy)]
pub enum UndoLines {
    Put {
        first: usize,
        /// The line an undo and a redo leave the mark `[` in: `first`,
        /// but the line after the cursor line where lines were put below
        /// a closed fold.
        top: usize,
        undo_end: usize,
        redo_end: usize,
        characterwise: bool,
        /// Lines inserted beside an empty final line: their position
        /// cannot be inferred from a run of identical line endings.
        at_empty_end: Option<(usize, usize)>,
    },
    /// Text typed in Insert mode. Vim saves the lines from `first` on that
    /// it is typed in: they end at `undo_end` before the step and at
    /// `redo_end` after it.
    Typed {
        first: usize,
        undo_end: usize,
        redo_end: usize,
    },
    /// Replace mode visited existing lines in order, not as a single range.
    /// Undo and redo leave the change mark on the line saved first and last
    /// respectively, independently of the range saved for `[` and `]`.
    TypedOver {
        first: usize,
        undo_end: usize,
        redo_end: usize,
        undo_changed: usize,
        redo_changed: usize,
    },
    /// Formatting saves the whole region as one block, even when a join
    /// and a wrap leave the same number of lines.
    Format {
        first: usize,
        undo_end: usize,
        redo_end: usize,
    },
    /// A linewise change saves the lines below the first separately from
    /// the first line where Insert runs.
    Change {
        first: usize,
        last: usize,
        /// Only the following lines were deleted; the first stayed intact.
        tail_only: bool,
    },
    /// Blockwise `I` or `A` typed in the line `first` and put what was
    /// typed into the lines below it, down to `last`. Vim saves the first
    /// line, and then the others apart from it, even where there are none:
    /// an undo is done with the first line last, a redo with the others.
    BlockInsert { first: usize, last: usize },
    /// A command saved no line, at the line `at`: an undo and a redo
    /// change nothing and leave the marks `[` and `]` there.
    Nothing { at: usize },
    /// Whole lines were added from line `first` on. Undo cannot tell them
    /// from the empty lines next to them.
    Added { first: usize },
    /// Several commands that a mapping or an executed register typed made
    /// the step. The last of them changed the line `last`: a redo leaves
    /// the mark `.` there, as an undo leaves it where the first one was.
    Scripted { first: Option<usize>, last: usize },
    /// An Ex command copied, moved or shifted whole lines: what an undo and
    /// a redo of it leave, as it was seen in the Oracle.
    Ex {
        undo: After,
        redo: After,
        /// What the command did to whole lines.
        block: ExBlock,
    },
}

/// The lines one command of an undo step changed, as vim saves them for
/// an undo: `before` lines from `first` on, which the command made `after`
/// lines of. The lines are numbered as they were when the command ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedLines {
    pub first: usize,
    pub before: usize,
    pub after: usize,
    /// How many of the lines, from the first on, the command left as they
    /// were: no more than there are both before and after.
    pub same: usize,
}

/// An undo step that several commands made, as `:global` makes one: an undo
/// goes through what each of them saved, from the last to the first, and a
/// redo from the first to the last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedStep {
    /// Where the cursor was when the first of the commands changed the
    /// text.
    pub cursor: Pos,
    pub commands: Vec<SavedLines>,
}

impl SavedStep {
    /// Whether undo replaces `line` in the current text. Work backwards
    /// over the exchanges so insertions and deletions above it count, but
    /// an untouched line between two edits does not.
    pub fn undoes_line(&self, mut line: usize) -> bool {
        for entry in self.commands.iter().rev() {
            if line >= entry.first {
                if line < entry.first + entry.after {
                    return true;
                }
                line = line - entry.after + entry.before;
            }
        }
        false
    }
}

/// What an Ex command did to whole lines that the change of the text does
/// not tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExBlock {
    None,
    /// `:move` moved the lines `first..=last` to before what was line
    /// `dest`. Vim copies the lines and deletes them where they were, and
    /// an undo or a redo does that again: the marks in the lines that go
    /// are gone.
    Moved(usize, usize, usize),
    /// The command exchanged a block of lines for another, as a filter
    /// does: its first line, and how many lines it had before the command
    /// and after it. An undo and a redo exchange the two again, and the
    /// marks in the lines that go are gone.
    Exchanged(usize, usize, usize),
    /// A filter exchanged a block of lines for what it wrote: the first
    /// line, and how many lines there were before and after. Vim reads the
    /// new lines below the block and deletes the block. An undo puts the
    /// block back above the new lines and deletes those: a mark in them
    /// that is kept is in the line below the block then. A redo is as
    /// that of [`ExBlock::Exchanged`].
    Filtered(usize, usize, usize),
}

/// What an undo or a redo of an Ex command leaves.
#[derive(Debug, Clone, Copy)]
pub struct After {
    pub cursor: CursorAfter,
    pub changed: ChangedAfter,
    /// The marks `[` and `]`, each as line from 0 and byte column, if they
    /// are not what the change of the text tells.
    pub marks: Option<[Pos; 2]>,
}

/// Where an undo or a redo of an Ex command leaves the mark `.`.
#[derive(Debug, Clone, Copy)]
pub enum ChangedAfter {
    /// Where the change of the text tells.
    Text,
    /// Where it is.
    Keep,
    At(Pos),
}

/// Where an undo or a redo of an Ex command puts the cursor.
#[derive(Debug, Clone, Copy)]
pub enum CursorAfter {
    /// Where the history puts it.
    Keep,
    /// At this line and byte column.
    At(Pos),
    /// In this line, in the column vertical Motions aim for, or with
    /// `startofline` on its first character that is no blank.
    Line(usize),
}

/// The marks of one buffer.
#[derive(Debug, Clone, Default)]
pub struct Marks {
    log: Vec<Adjust>,
    named: [Option<Anchor>; 26],
    /// When each lowercase mark was set ([`crate::stamp::now`]).
    named_at: [u64; 26],
    /// `^`: where Insert mode was left last.
    last_insert: Option<Anchor>,
    /// `.`: where the last change was made.
    last_change: Option<Anchor>,
    /// `"`: where the cursor was when the buffer was left last.
    last_cursor: LastCursor,
    visual: Option<VisualMarks<Anchor>>,
    changelist: Vec<Anchor>,
    /// Where each window is in the changelist.
    changelist_at: HashMap<ViewId, usize>,
    /// The next change begins a new undo step.
    new_change: bool,
    /// The lowercase marks as they were before the undo step that led to a
    /// history revision.
    before_revision: HashMap<usize, SavedMarks>,
    /// The lowercase marks as they were before the undo step being made.
    before_change: Option<SavedMarks>,
}

/// The mark `"`. A buffer that was never left has it at the start of its
/// first line, and there it stays whatever lines come and go: only a mark
/// that is somewhere else follows the lines, and goes with its line.
#[derive(Debug, Clone, Copy)]
struct LastCursor(Option<Anchor>);

impl Default for LastCursor {
    fn default() -> Self {
        LastCursor(Some(Anchor {
            pos: (0, 0),
            seen: 0,
        }))
    }
}

fn index(name: char) -> Option<usize> {
    name.is_ascii_lowercase()
        .then(|| name as usize - 'a' as usize)
}

impl Marks {
    /// `pos` as a position that follows the line changes from now on.
    pub fn anchor(&self, pos: Pos) -> Anchor {
        Anchor {
            pos,
            seen: self.log.len(),
        }
    }

    /// Where `anchor` is now. `None` if its line was deleted; with `keep`
    /// it is then in the line that took the place of the deleted ones.
    pub fn resolve(&self, anchor: Anchor, keep: bool) -> Option<Pos> {
        self.log[anchor.seen.min(self.log.len())..]
            .iter()
            .try_fold(anchor.pos, |pos, adjust| adjust.apply(pos, keep))
    }

    /// Whether the last Visual region was linewise. Manually setting a
    /// pair of endpoints without an earlier region creates a charwise one.
    pub fn visual_is_linewise(&self) -> bool {
        self.visual.is_some_and(|area| area.linewise)
    }

    /// The directed Visual endpoints: what `gv` restores and `getmarklist()`
    /// reports. This is not necessarily the order of the mark Motions.
    pub fn visual_endpoints(&self) -> [Option<Pos>; 2] {
        self.visual.map_or([None; 2], |visual| {
            [visual.start, visual.end].map(|anchor| self.resolve(anchor?, true))
        })
    }

    /// `:marks` prints the endpoints in buffer order, with their original
    /// columns even for a linewise region.
    pub fn visual_bounds(&self) -> [Option<Pos>; 2] {
        match self.visual_endpoints() {
            [Some(a), Some(b)] => [Some(a.min(b)), Some(a.max(b))],
            ends => ends,
        }
    }

    /// The mark `name`, one of `a`–`z ^ . " < >`.
    pub fn get(&self, name: char) -> Option<Pos> {
        let resolve = |anchor: Option<Anchor>| self.resolve(anchor?, false);
        match name {
            'a'..='z' => resolve(self.named[index(name)?]),
            '^' => resolve(self.last_insert),
            '.' => resolve(self.last_change),
            '"' => self.last_cursor(),
            '<' | '>' => {
                let visual = self.visual?;
                let [first, last] = self.visual_bounds();
                match (name, visual.linewise) {
                    ('<', true) => first.map(|(line, _)| (line, 0)),
                    ('<', false) => first,
                    (_, true) => last.map(|(line, _)| (line, END_OF_LINE)),
                    (_, false) => last,
                }
            }
            _ => None,
        }
    }

    /// Where the mark `"` is now.
    fn last_cursor(&self) -> Option<Pos> {
        let anchor = self.last_cursor.0?;
        let mut pos = anchor.pos;
        for adjust in &self.log[anchor.seen.min(self.log.len())..] {
            if pos == (0, 0) {
                break;
            }
            // a line that is joined to another takes the mark with it
            if matches!(adjust, Adjust::Columns { line, lines, .. } if *line == pos.0 && *lines != 0)
            {
                return None;
            }
            pos = adjust.apply(pos, false)?;
        }
        Some(pos)
    }

    /// Sets the mark `name`, one of `a`–`z ^ . " < >`. Returns whether
    /// there is such a mark.
    pub fn set(&mut self, name: char, pos: Pos) -> bool {
        let anchor = self.anchor(pos);
        match name {
            'a'..='z' => {
                self.named[name as usize - 'a' as usize] = Some(anchor);
                self.named_at[name as usize - 'a' as usize] = crate::stamp::now();
            }
            '^' => self.last_insert = Some(anchor),
            '.' => self.last_change = Some(anchor),
            '"' => self.last_cursor = LastCursor(Some(anchor)),
            '<' | '>' => {
                let mut visual = self.visual.unwrap_or(VisualMarks {
                    start: None,
                    end: None,
                    linewise: false,
                    blockwise: false,
                });
                if name == '<' {
                    visual.start = Some(anchor);
                } else {
                    visual.end = Some(anchor);
                }
                self.visual = Some(visual);
            }
            _ => return false,
        }
        true
    }

    /// Remembers the Visual area that ended: the marks `<` and `>`.
    pub fn set_visual(&mut self, start: Pos, end: Pos, linewise: bool) {
        self.visual = Some(VisualMarks {
            start: Some(self.anchor(start)),
            end: Some(self.anchor(end)),
            linewise,
            blockwise: false,
        });
    }

    /// Remembers the block of blockwise Visual mode that ended, by the
    /// corner it was started in and the corner of its cursor.
    pub fn set_visual_block(&mut self, start: Pos, end: Pos) {
        self.set_visual(start, end, false);
        if let Some(visual) = self.visual.as_mut() {
            visual.blockwise = true;
        }
    }

    /// Whether the last Visual region was a block.
    pub fn visual_is_blockwise(&self) -> bool {
        self.visual.is_some_and(|area| area.blockwise)
    }

    /// Deletes the mark `name`, one of `a`–`z ^ . " < >`.
    pub fn delete(&mut self, name: char) {
        match name {
            'a'..='z' => self.named[name as usize - 'a' as usize] = None,
            '^' => self.last_insert = None,
            '.' => self.last_change = None,
            '"' => self.last_cursor = LastCursor(None),
            '<' | '>' => {
                if let Some(visual) = self.visual.as_mut() {
                    if name == '<' {
                        visual.start = None;
                    } else {
                        visual.end = None;
                    }
                }
            }
            _ => {}
        }
    }

    /// Deletes every mark of the buffer and its changelist, as `:delmarks!`
    /// does. The Visual area stays.
    pub fn clear(&mut self) {
        self.named = [None; 26];
        self.last_insert = None;
        self.last_change = None;
        self.last_cursor = LastCursor(Some(self.anchor((0, 0))));
        self.changelist.clear();
        self.changelist_at.clear();
    }

    /// The lowercase marks that are set, in the order of their names.
    pub fn named(&self) -> Vec<(char, Pos)> {
        ('a'..='z')
            .filter_map(|name| Some((name, self.get(name)?)))
            .collect()
    }

    // ----- what a file keeps while it is not open --------------------------------

    /// The marks as they are kept for the file of the buffer while it is not
    /// open. `cursor` is where the cursor is in the buffer, if a window
    /// shows it: it is the mark `"` then.
    pub fn for_file(&self, cursor: Option<Pos>) -> FileMarks {
        FileMarks {
            time: crate::stamp::now(),
            cursor: cursor.or_else(|| self.get('"')),
            named: ('a'..='z')
                .zip(self.named_at)
                .filter_map(|(name, time)| Some((name, self.get(name)?, time)))
                .collect(),
            last_insert: self.get('^'),
            last_change: self.get('.'),
            changelist: self.changelist(),
            changed: [None; 2],
        }
    }

    /// Gives the buffer of a file that was just read the marks kept for
    /// the file.
    pub fn restore_file(&mut self, file: &FileMarks) {
        for &(name, pos, time) in &file.named {
            if let Some(index) = index(name) {
                self.named[index] = Some(self.anchor(pos));
                self.named_at[index] = time;
            }
        }
        self.last_cursor = LastCursor(file.cursor.map(|pos| self.anchor(pos)));
        self.last_insert = file.last_insert.map(|pos| self.anchor(pos));
        self.last_change = file.last_change.map(|pos| self.anchor(pos));
        self.changelist = file
            .changelist
            .iter()
            .map(|&pos| self.anchor(pos))
            .collect();
        self.changelist_at.clear();
    }

    // ----- the changelist ---------------------------------------------------

    /// The positions of the changelist, oldest first.
    pub fn changelist(&self) -> Vec<Pos> {
        self.changelist
            .iter()
            .filter_map(|&anchor| self.resolve(anchor, true))
            .collect()
    }

    /// Where `view` is in the changelist: the index of the entry it went to
    /// last, or the length of the list after a change.
    pub fn changelist_at(&self, view: ViewId) -> usize {
        self.changelist_at
            .get(&view)
            .copied()
            .unwrap_or(self.changelist.len())
            .min(self.changelist.len())
    }

    /// Moves `view` by `count` entries in the changelist, to older ones if
    /// it is negative, and returns the position it is on then. `Err` says
    /// whether the list is empty.
    pub fn changelist_move(&mut self, view: ViewId, count: isize) -> Result<Pos, bool> {
        let len = self.changelist.len();
        if len == 0 {
            return Err(true);
        }
        let at = self.changelist_at(view);
        let to = match at.checked_add_signed(count) {
            None if at == 0 => return Err(false),
            None => 0,
            Some(to) if to >= len && at == len - 1 => return Err(false),
            Some(to) => to.min(len - 1),
        };
        self.changelist_at.insert(view, to);
        self.resolve(self.changelist[to], true).ok_or(false)
    }

    /// A window closed: its place in the changelist is forgotten.
    pub fn remove_view(&mut self, view: ViewId) {
        self.changelist_at.remove(&view);
    }

    /// The text changed at `pos`, through `view`: the mark `.` and the
    /// changelist take it. `textwidth` is the option.
    pub fn changed(&mut self, view: ViewId, pos: Pos, textwidth: usize) {
        let anchor = self.anchor(pos);
        self.last_change = Some(anchor);

        let last = self
            .changelist
            .last()
            .and_then(|&last| self.resolve(last, true));
        let add = match last {
            None => true,
            // A change in the line of the last one and not far from it
            // takes its entry: typing `xxxxx` leaves one entry.
            Some(last) if self.new_change => {
                let distance = if textwidth == 0 {
                    CHANGE_DISTANCE
                } else {
                    textwidth
                };
                last.0 != pos.0 || last.1.abs_diff(pos.1) > distance
            }
            Some(_) => false,
        };
        if add {
            self.new_change = false;
            let len = self.changelist.len();
            if len == LIST_SIZE {
                self.changelist.remove(0);
                for at in self.changelist_at.values_mut() {
                    *at = at.saturating_sub(1);
                }
            } else {
                // a window at the end of the list stays at the end
                for at in self.changelist_at.values_mut() {
                    if *at == len {
                        *at += 1;
                    }
                }
            }
            self.changelist.push(anchor);
        } else if let Some(last) = self.changelist.last_mut() {
            *last = anchor;
        }
        // the window that changes is after the last change, so that `g;`
        // goes to it
        self.changelist_at.insert(view, self.changelist.len());
    }

    /// A multi-key edit's final position can differ from the location of
    /// its last individual transaction (notably ASCII Insert typeahead).
    pub fn relocate_change(&mut self, view: ViewId, pos: Pos) {
        let mark = self.anchor(pos);
        self.last_change = Some(mark);
        if let Some(last) = self.changelist.last_mut() {
            *last = mark;
            self.changelist_at.insert(view, self.changelist.len());
        }
    }

    // ----- undo -------------------------------------------------------------

    pub(crate) fn snapshot(&self) -> SavedMarks {
        SavedMarks {
            named: self.named(),
            visual: self
                .visual
                .map(|v| v.map(|anchor| self.resolve(anchor, true)))
                .filter(|v| v.start.is_some()),
        }
    }

    /// The first change of an undo step is about to be made.
    pub fn change_begins(&mut self) {
        self.new_change = true;
        self.before_change = Some(self.snapshot());
    }

    /// The marks are again where `kept` has them: a change of the text
    /// moved them that they were not to follow. What the undo step being
    /// made saved of them stays.
    pub fn put_back(&mut self, mut kept: Marks) {
        kept.before_change = self.before_change.take();
        *self = kept;
    }

    /// The undo step being made became the history revision `revision`.
    pub fn change_committed(&mut self, revision: usize) {
        if let Some(marks) = self.before_change.take() {
            if !marks.is_empty() {
                self.before_revision.insert(revision, marks);
            }
        }
    }

    /// The history revision `revision` was undone or redone: the lowercase
    /// marks that were set before it was made, or before it was undone, are
    /// where they were then.
    pub(crate) fn revision_toggled(&mut self, revision: usize, mut before: SavedMarks) {
        let restored = self.before_revision.remove(&revision).unwrap_or_default();
        for (name, pos) in restored.named {
            self.set(name, pos);
        }
        if let Some(area) = restored.visual {
            self.visual = Some(area.map(|pos| Some(self.anchor(pos))));
        } else {
            // Only a step saved with a Visual start swaps Visual areas.
            before.visual = None;
        }
        if !before.is_empty() {
            self.before_revision.insert(revision, before);
        }
    }

    // ----- following the text -------------------------------------------------

    /// Each line was joined onto `first`, then all the consumed lines
    /// disappeared together. Move their marks before shifting later lines.
    pub(crate) fn join(&mut self, first: usize, parts: &[JoinedLine]) {
        for (i, part) in parts.iter().enumerate() {
            let distance = i + 1;
            self.log.push(Adjust::Columns {
                line: first + distance,
                lines: -(distance as isize),
                columns: part.text_at as isize - part.stripped as isize,
                floor: part.join_at,
            });
        }
        self.log.push(Adjust::Lines {
            first: first + 1,
            last: first + parts.len(),
            amount: None,
            after: -(parts.len() as isize),
        });
    }

    /// The lines `first..=last` moved to before what was line `dest`, which
    /// is none of them: their marks go with them, and the marks of the lines
    /// they passed make room.
    pub(crate) fn moved(&mut self, first: usize, last: usize, dest: usize) {
        // out of the way first, to where no line is
        const AWAY: usize = 1 << 40;
        let count = (last - first + 1) as isize;
        let lines = |first, last, amount| Adjust::Lines {
            first,
            last,
            amount: Some(amount),
            after: 0,
        };
        self.log.push(lines(first, last, AWAY as isize));
        let new_first = if dest > last {
            self.log.push(lines(last + 1, dest - 1, -count));
            dest - (last - first + 1)
        } else {
            self.log.push(lines(dest, first - 1, count));
            dest
        };
        self.log.push(lines(
            first + AWAY,
            last + AWAY,
            new_first as isize - (first + AWAY) as isize,
        ));
    }

    /// A move of the lines `first..=last` to before what was line `dest` is
    /// undone, or after an undo made again: the marks of the lines that
    /// move are gone, those of the lines they pass make room.
    pub(crate) fn moved_again(&mut self, first: usize, last: usize, dest: usize, undo: bool) {
        let count = last - first + 1;
        let down = dest > last;
        let new_first = if down { dest - count } else { dest };
        let (gone, passed, amount) = match (undo, down) {
            (true, true) => (new_first, (first, new_first - 1), count as isize),
            (true, false) => (new_first, (new_first + count, last), -(count as isize)),
            (false, true) => (first, (last + 1, dest - 1), -(count as isize)),
            (false, false) => (first, (dest, first - 1), count as isize),
        };
        // gone first, to where no line is: a mark that is deleted while
        // lines after it stay would move the marks after it
        const AWAY: usize = 1 << 40;
        let lines = |first, last, amount| Adjust::Lines {
            first,
            last,
            amount,
            after: 0,
        };
        self.log
            .push(lines(gone, gone + count - 1, Some(AWAY as isize)));
        self.log.push(lines(passed.0, passed.1, Some(amount)));
        self.log
            .push(lines(gone + AWAY, gone + count - 1 + AWAY, None));
    }

    /// `line` was joined to the line before it and broken off again where it
    /// was, as formatting does: the marks in what the join took away, the
    /// first `floor` bytes of the line, are after it now.
    pub fn rejoined(&mut self, line: usize, floor: usize) {
        self.log.push(Adjust::Columns {
            line,
            lines: 0,
            columns: 0,
            floor,
        });
    }

    /// Formatting broke `line` after byte `column` and began the next line
    /// with `indent` bytes: the marks that were joined to the line after
    /// that column are in the next line now.
    pub fn broken(&mut self, line: usize, column: usize, indent: usize) {
        self.log.push(Adjust::Broken {
            line,
            column,
            indent,
        });
    }

    /// Undo exchanges a range of saved lines, rather than joining the
    /// characters on its two sides. A size change invalidates local marks
    /// anywhere inside that range (including its first line).
    pub fn replace_saved_lines(&mut self, first: usize, last: usize, delta: isize) {
        if delta != 0 {
            self.log.push(Adjust::Lines {
                first,
                last,
                amount: None,
                after: delta,
            });
        }
    }

    /// An undo or a redo exchanges `gone` lines from `first` on for `come`
    /// others, as one command of a [`SavedStep`] saved them: where their
    /// number changes, the marks in the lines that go are gone, and those
    /// of later lines move.
    pub(crate) fn saved_lines_exchanged(&mut self, first: usize, gone: usize, come: usize) {
        if gone == come {
            return;
        }
        self.log.push(if gone == 0 {
            Adjust::Lines {
                first,
                last: usize::MAX,
                amount: Some(come as isize),
                after: 0,
            }
        } else {
            Adjust::Lines {
                first,
                last: first + gone - 1,
                amount: None,
                after: come as isize - gone as isize,
            }
        });
    }

    /// An undo exchanges `gone` lines from `first` on for the `come` lines
    /// that a filter had exchanged for them. Vim puts the lines back above
    /// the ones that go and then deletes those: a mark in them is gone, and
    /// one that is kept is in the line below the lines put back.
    pub(crate) fn exchanged_back(&mut self, first: usize, gone: usize, come: usize) {
        self.log.push(Adjust::Lines {
            first,
            last: usize::MAX,
            amount: Some(come as isize),
            after: 0,
        });
        if gone > 0 {
            self.log.push(Adjust::Lines {
                first: first + come,
                last: first + come + gone - 1,
                amount: None,
                after: -(gone as isize),
            });
        }
    }

    /// The lines `first..=last` are exchanged for others, `delta` lines more
    /// of them: the marks in them are gone, and those of later lines move.
    /// With `first` after `last` no line goes.
    pub fn exchange_lines(&mut self, first: usize, last: usize, delta: isize) {
        self.log.push(Adjust::Lines {
            first,
            last,
            amount: None,
            after: delta,
        });
    }

    /// The text `old` is about to change by `changes`: the marks follow.
    /// Returns where vim sees the change, for [`Marks::changed`].
    ///
    /// Vim moves marks where it edits lines, so two edits with the same
    /// result can move them differently. Here the edit is read off the
    /// change itself: whole lines deleted or inserted, lines joined, or text
    /// changed inside lines.
    pub fn adjust(&mut self, old: RopeSlice, changes: &ChangeSet) -> Option<Pos> {
        self.adjust_as(old, changes, false)
    }

    /// As [`Marks::adjust`] for a delete of characters. Over several lines
    /// that is always the first line cut short, the lines between deleted
    /// and the rest of the last line joined to the first, even where the
    /// same change of the text could be whole lines deleted.
    pub(crate) fn characters_deleted(
        &mut self,
        old: RopeSlice,
        changes: &ChangeSet,
    ) -> Option<Pos> {
        self.adjust_as(old, changes, true)
    }

    /// As [`Marks::adjust`] for the substitutions of a `:substitute`. A
    /// mark in the line a match begins in stays where it is; where the
    /// string breaks the line, the marks of the lines after it make room;
    /// the lines the match goes on in are deleted, and the marks in them.
    pub(crate) fn substituted(&mut self, old: RopeSlice, changes: &ChangeSet) -> Option<Pos> {
        let mut changed = None;
        let all: Vec<_> = changes.changes_iter().collect();
        for (from, to, inserted) in all.into_iter().rev() {
            let (first, last) = (old.char_to_line(from), old.char_to_line(to));
            let column = old.char_to_byte(from) - old.line_to_byte(first);
            let removed = last - first;
            let added = inserted.as_deref().unwrap_or("").matches('\n').count();
            if removed > 0 {
                self.log.push(Adjust::Lines {
                    first: first + 1,
                    last,
                    amount: None,
                    after: added as isize - removed as isize,
                });
            } else if added > 0 {
                self.log.push(Adjust::Lines {
                    first: first + 1,
                    last: usize::MAX,
                    amount: Some(added as isize),
                    after: 0,
                });
            }
            changed = Some((first, column));
        }
        changed
    }

    fn adjust_as(&mut self, old: RopeSlice, changes: &ChangeSet, characters: bool) -> Option<Pos> {
        let coords = |pos: usize| {
            let line = old.char_to_line(pos);
            (line, old.char_to_byte(pos) - old.line_to_byte(line))
        };
        let line_len = |line: usize| {
            let start = old.line_to_char(line);
            let end = helix_core::line_ending::line_end_char_index(&old, line);
            old.char_to_byte(end) - old.char_to_byte(start)
        };
        let mut changed = None;
        // from the last change to the first: the lines before a change are
        // still numbered as in `old`
        let all: Vec<_> = changes.changes_iter().collect();
        for (from, to, inserted) in all.into_iter().rev() {
            let inserted = inserted.as_deref().unwrap_or("");
            let (first, column) = coords(from);
            let (last, end_column) = coords(to);
            let removed = last - first;
            let added = inserted.matches('\n').count();
            let whole_lines = column == 0 && end_column == 0;

            if removed > 0 && added == 0 {
                if whole_lines && inserted.is_empty() && !characters {
                    self.log.push(Adjust::Lines {
                        first,
                        last: last - 1,
                        amount: None,
                        after: -(removed as isize),
                    });
                    changed = Some((first, 0));
                    continue;
                }
                // The text of the first line that stays takes that of the
                // last one. Nothing stays of a last line deleted to its end
                // from the start of the first: those are lines changed.
                let removes_tail = inserted.is_empty()
                    && end_column == line_len(last)
                    && column == line_len(first)
                    && last + 2 == old.len_lines();
                let keeps_last =
                    characters || !(removes_tail || column == 0 && end_column == line_len(last));
                if removed > 1 || !keeps_last {
                    self.log.push(Adjust::Lines {
                        first: first + 1,
                        last: if keeps_last { last - 1 } else { last },
                        amount: None,
                        after: -((removed - usize::from(keeps_last)) as isize),
                    });
                    if !keeps_last && first == 0 && column == 0 && last + 2 == old.len_lines() {
                        // every line of the buffer is gone: the marks
                        // that stay are in the one line there is now
                        self.log.push(Adjust::Lines {
                            first: 1,
                            last: 1,
                            amount: Some(-1),
                            after: 0,
                        });
                    }
                }
                if keeps_last {
                    // After a delete the marks of the joined line are as far
                    // from the join as they were from the line start; after
                    // a join they stay on their characters.
                    // Joining consumes the joined line in full. Deleting to
                    // the middle of it (even from a preceding empty line)
                    // leaves its marks at their original byte columns.
                    let joins =
                        !characters && column == line_len(first) && end_column == line_len(last);
                    let columns = if characters || inserted.is_empty() && !joins {
                        column as isize
                    } else {
                        (column + inserted.len()) as isize - end_column as isize
                    };
                    self.log.push(Adjust::Columns {
                        line: first + 1,
                        lines: -1,
                        columns,
                        floor: 0,
                    });
                    self.log.push(Adjust::Lines {
                        first: first + 1,
                        last: first + 1,
                        amount: None,
                        after: -1,
                    });
                }
                changed = Some((first + 1, 0));
            } else if removed == 0 && added > 0 {
                let before_line = from == to && column == 0 && inserted.ends_with('\n');
                self.log.push(Adjust::Lines {
                    first: if before_line { first } else { first + 1 },
                    last: usize::MAX,
                    amount: Some(added as isize),
                    after: 0,
                });
                let after_line = column == line_len(first) && inserted.starts_with('\n');
                changed = Some(if before_line {
                    (first, 0)
                } else if after_line {
                    (first + 1, 0)
                } else {
                    (first, column)
                });
            } else if removed > 0 {
                // lines replaced by lines: those that have no counterpart
                // are deleted or inserted after the ones that have
                if removed > added {
                    self.log.push(Adjust::Lines {
                        first: first + added + 1,
                        last,
                        amount: None,
                        after: added as isize - removed as isize,
                    });
                } else if added > removed {
                    self.log.push(Adjust::Lines {
                        first: last + 1,
                        last: usize::MAX,
                        amount: Some((added - removed) as isize),
                        after: 0,
                    });
                }
                changed = Some((first, column));
            } else {
                changed = Some((first, column));
            }
        }
        changed
    }
}

/// The marks of a file while it is not open: what the state file keeps of
/// it, and what a buffer that closes leaves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileMarks {
    /// When the file was left ([`crate::stamp::now`]).
    pub time: u64,
    /// The mark `"`: where the cursor was when the file was left.
    pub cursor: Option<Pos>,
    /// The lowercase marks, each with the time it was set at.
    pub named: Vec<(char, Pos, u64)>,
    /// The mark `^`.
    pub last_insert: Option<Pos>,
    /// The mark `.`.
    pub last_change: Option<Pos>,
    /// The changelist, oldest first.
    pub changelist: Vec<Pos>,
    /// The marks `[` and `]`. A buffer that closes leaves them; the state
    /// file does not keep them.
    pub changed: [Option<Pos>; 2],
}

/// Where a window is and was: what the state file keeps of the window a
/// run ends in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowPlaces {
    /// The file of its buffer, if that has one, and where the cursor is.
    pub cursor: Option<(PathBuf, Pos)>,
    /// The entries of its jumplist that are in files, oldest first, each
    /// with the time the jump was made at.
    pub jumps: Vec<(PathBuf, Pos, u64)>,
}

/// What is known of files that are not open.
#[derive(Debug, Default)]
pub struct Files {
    /// The current window that was closed last, as it was then: when the
    /// last window is closed, that is where the run ends.
    pub left: Option<WindowPlaces>,
    /// Where the cursor was in each file when a window on it was closed:
    /// its mark `"`, until a window leaves the file in another way.
    pub closed_at: HashMap<PathBuf, Pos>,
    /// The marks of each file.
    pub marks: HashMap<PathBuf, FileMarks>,
    /// The files that entries of a jumplist are in: such an entry has an
    /// id no buffer has, until its file is opened.
    unopened: HashMap<DocumentId, PathBuf>,
    /// How many such ids were given.
    given: usize,
}

impl Files {
    /// The id the jumplist entries in the file `path` have while it is not
    /// open.
    pub fn id_of(&mut self, path: &std::path::Path) -> DocumentId {
        if let Some((&id, _)) = self.unopened.iter().find(|(_, file)| *file == path) {
            return id;
        }
        // counted down from the last number: buffers count up from the first
        let id = DocumentId(
            std::num::NonZeroUsize::new(usize::MAX - self.given)
                .unwrap_or(std::num::NonZeroUsize::MAX),
        );
        self.given += 1;
        self.unopened.insert(id, path.to_path_buf());
        id
    }

    /// The file of the jumplist entries with the id `id`, if it is the id
    /// of a file that is not open.
    pub fn path_of(&self, id: DocumentId) -> Option<&std::path::Path> {
        self.unopened.get(&id).map(PathBuf::as_path)
    }

    /// The file `path` is opened: the id its jumplist entries had.
    pub(crate) fn opened(&mut self, path: &std::path::Path) -> Option<DocumentId> {
        let id = *self.unopened.iter().find(|(_, file)| *file == path)?.0;
        self.unopened.remove(&id);
        Some(id)
    }
}

/// An uppercase or numbered mark: a position in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalMark {
    /// When the mark was set ([`crate::stamp::now`]).
    pub time: u64,
    /// The buffer of the file, while it is open.
    pub doc: Option<DocumentId>,
    /// The file. A buffer that has none loses its mark when it closes.
    pub path: Option<PathBuf>,
    anchor: Anchor,
}

/// The marks `A`–`Z` and `0`–`9`, which belong to the editor.
#[derive(Debug, Clone, Default)]
pub struct GlobalMarks {
    marks: HashMap<char, GlobalMark>,
}

impl GlobalMarks {
    pub fn is_name(name: char) -> bool {
        name.is_ascii_uppercase() || name.is_ascii_digit()
    }

    /// Sets the mark `name` at `pos` of the buffer `doc` with the marks
    /// `marks`, whose file is `path`.
    pub fn set(
        &mut self,
        name: char,
        doc: DocumentId,
        path: Option<PathBuf>,
        marks: &Marks,
        pos: Pos,
    ) {
        self.marks.insert(
            name,
            GlobalMark {
                time: crate::stamp::now(),
                doc: Some(doc),
                path,
                anchor: marks.anchor(pos),
            },
        );
    }

    /// Sets the mark `name` in a file that is not open, as when marks are
    /// read back at startup.
    pub fn set_in_file(&mut self, name: char, path: PathBuf, pos: Pos, time: u64) {
        self.marks.insert(
            name,
            GlobalMark {
                time,
                doc: None,
                path: Some(path),
                anchor: Anchor { pos, seen: 0 },
            },
        );
    }

    pub fn get(&self, name: char) -> Option<&GlobalMark> {
        self.marks.get(&name)
    }

    pub fn delete(&mut self, name: char) {
        self.marks.remove(&name);
    }

    /// The marks that are set, uppercase before numbered, each in the order
    /// of the names.
    pub fn iter(&self) -> impl Iterator<Item = (char, &GlobalMark)> {
        ('A'..='Z')
            .chain('0'..='9')
            .filter_map(|name| Some((name, self.marks.get(&name)?)))
    }

    /// The buffer `doc`, whose marks are `marks`, closes: its marks stay
    /// with the file, where they are now.
    pub fn buffer_closed(&mut self, doc: DocumentId, marks: &Marks) {
        self.marks.retain(|_, mark| {
            if mark.doc != Some(doc) {
                return true;
            }
            let pos = mark.pos(marks);
            mark.doc = None;
            mark.anchor = Anchor { pos, seen: 0 };
            mark.path.is_some()
        });
    }

    /// The file `path` was opened as the buffer `doc`: the marks in the
    /// file are marks of the buffer.
    pub fn buffer_opened(&mut self, doc: DocumentId, path: &std::path::Path) {
        for mark in self.marks.values_mut() {
            if mark.doc.is_none() && mark.path.as_deref() == Some(path) {
                mark.doc = Some(doc);
            }
        }
    }
}

impl GlobalMark {
    /// Where the mark is. `marks` are those of its buffer; they are not
    /// looked at for a mark whose file is not open.
    pub fn pos(&self, marks: &Marks) -> Pos {
        if self.doc.is_none() {
            return self.anchor.pos;
        }
        // such a mark stays when its line is deleted
        marks.resolve(self.anchor, true).unwrap_or(self.anchor.pos)
    }

    /// Where the mark was put in a file that is not open.
    pub fn pos_in_file(&self) -> Pos {
        self.anchor.pos
    }
}
