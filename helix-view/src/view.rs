use crate::{
    align_view,
    annotations::diagnostics::InlineDiagnostics,
    document::{DocumentColorSwatches, DocumentInlayHints},
    editor::{GutterConfig, GutterType},
    graphics::Rect,
    handlers::diagnostics::DiagnosticsHandler,
    Align, Document, DocumentId, Theme, ViewId,
};

use helix_core::{
    char_idx_at_visual_offset,
    doc_formatter::TextFormat,
    text_annotations::{FoldedLines, TextAnnotations},
    visual_offset_from_anchor, visual_offset_from_block, Position, RopeSlice, Selection,
    VisualOffsetError::{PosAfterMaxRow, PosBeforeAnchorRow},
};

use std::fmt;

use crate::marks::{Anchor, Pos, LIST_SIZE};
use helix_core::line_ending::line_end_char_index;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub doc_id: DocumentId,
    selection: Selection,
    /// The history revision of the document `selection` belongs to.
    revision: usize,
    /// The changes that were not committed to the history when the jump was
    /// created: the history is held while a mapping or an executed register
    /// types. `selection` is one of the text with these changes.
    pending: Option<helix_core::ChangeSet>,
}

impl Jump {
    /// Creates a jump to `selection` in the current text of `doc`.
    pub fn new(doc: &Document, selection: Selection) -> Self {
        Self {
            doc_id: doc.id(),
            selection,
            revision: doc.current_revision(),
            pending: (!doc.changes().is_empty()).then(|| doc.changes().clone()),
        }
    }

    /// The selection of the jump in the current text of `doc`.
    pub fn selection(&self, doc: &Document) -> Selection {
        let Some(pending) = &self.pending else {
            return doc.map_selection_from_revision(&self.selection, self.revision);
        };
        if doc.current_revision() == self.revision && doc.changes() == pending {
            return self.selection.clone();
        }
        // The text changed since, and what changed cannot be told from
        // what was pending: the selection is kept where the text has it.
        let text = doc.buffer_text();
        let end = text.len_chars();
        self.selection
            .clone()
            .transform(|range| helix_core::Range::new(range.anchor.min(end), range.head.min(end)))
            .ensure_invariants(text)
    }
}

/// One entry of a jumplist: a position in a buffer, kept as a mark.
#[derive(Debug, Clone, Copy)]
pub struct JumpEntry {
    pub doc_id: DocumentId,
    anchor: Anchor,
    /// When the jump was made ([`crate::stamp::now`]).
    time: u64,
}

/// Two entries at the same place are the same entry, whenever they were
/// made.
impl PartialEq for JumpEntry {
    fn eq(&self, other: &Self) -> bool {
        self.doc_id == other.doc_id && self.anchor == other.anchor
    }
}

impl Eq for JumpEntry {}

impl JumpEntry {
    /// An entry at `pos`, a line and a byte column, of `doc`.
    pub fn new(doc: &Document, pos: Pos) -> Self {
        JumpEntry {
            doc_id: doc.id(),
            anchor: doc.marks.anchor(pos),
            time: crate::stamp::now(),
        }
    }

    /// An entry that was made at `time`, at `pos` of `doc`.
    pub fn made_at(doc: &Document, pos: Pos, time: u64) -> Self {
        JumpEntry {
            time,
            ..JumpEntry::new(doc, pos)
        }
    }

    /// An entry that was made at `time`, at `pos` of a file that is not
    /// open: `id` is [`crate::marks::Files::id_of`] the file.
    pub fn in_file(id: DocumentId, pos: Pos, time: u64) -> Self {
        JumpEntry {
            doc_id: id,
            anchor: Anchor::in_file(pos),
            time,
        }
    }

    /// When the jump was made.
    pub fn time(&self) -> u64 {
        self.time
    }

    /// Line and byte column of an entry in a file that is not open.
    pub fn pos_in_file(&self) -> Pos {
        self.anchor.pos_in_file()
    }

    /// Line and byte column of the entry in the current text of `doc`,
    /// which must be its buffer. An entry stays when its line is deleted.
    pub fn pos(&self, doc: &Document) -> Pos {
        debug_assert_eq!(doc.id(), self.doc_id);
        doc.marks.resolve(self.anchor, true).unwrap_or_default()
    }

    /// The entry as a selection in the current text of `doc`.
    pub fn selection(&self, doc: &Document) -> Selection {
        Selection::point(char_at(doc, self.pos(doc)))
    }
}

/// The character of `doc` at a line and a byte column, both brought into
/// the text if they are outside it.
fn char_at(doc: &Document, (line, column): Pos) -> usize {
    let text = doc.text().slice(..);
    let line = line.min(text.len_lines().saturating_sub(1));
    let start = text.line_to_byte(line);
    let end = text.char_to_byte(line_end_char_index(&text, line));
    text.byte_to_char((start + column).min(end))
}

/// Line and byte column of the cursor of `selection` in `doc`.
fn pos_of(doc: &Document, selection: &Selection) -> Pos {
    let text = doc.text().slice(..);
    let cursor = selection.primary().cursor(text);
    let line = text.char_to_line(cursor);
    (line, text.char_to_byte(cursor) - text.line_to_byte(line))
}

/// The jumplist of a window, with its mark `'`, as vim keeps them
/// (`:help jumplist`): every jump adds the position it left at the end,
/// `CTRL-O` and `CTRL-I` walk the list, and an entry in the line of a
/// later one is dropped.
#[derive(Debug, Clone, Default)]
pub struct JumpList {
    jumps: Vec<JumpEntry>,
    /// The entry the window is on; the length of the list after a jump.
    current: usize,
    /// The mark `'`: where the cursor was before the latest jump.
    pcmark: Option<JumpEntry>,
    /// What the mark `'` was before the jump of the command that runs, if
    /// that command jumped: it is put back if the cursor did not move.
    prev_pcmark: Option<Option<JumpEntry>>,
}

impl JumpList {
    /// A jump leaves `entry`: it is the mark `'` and the newest entry.
    pub fn push(&mut self, entry: JumpEntry) {
        self.prev_pcmark = Some(self.pcmark);
        self.pcmark = Some(entry);
        self.jumps.push(entry);
        if self.jumps.len() > LIST_SIZE {
            self.jumps.remove(0);
        }
        self.current = self.jumps.len();
    }

    /// The list a window starts with when the jumps of the run before are
    /// read back: `entries`, oldest first.
    pub fn restore(&mut self, entries: Vec<JumpEntry>) {
        self.jumps = entries;
        let over = self.jumps.len().saturating_sub(LIST_SIZE);
        self.jumps.drain(..over);
        self.current = self.jumps.len();
    }

    /// The file whose entries had the id `was` is open as the buffer `doc`.
    pub(crate) fn file_opened(&mut self, was: DocumentId, doc: DocumentId) {
        let entries = self.jumps.iter_mut().chain(self.pcmark.as_mut());
        for entry in entries.filter(|entry| entry.doc_id == was) {
            entry.doc_id = doc;
        }
    }

    /// The list inherited by a split that starts on another buffer.
    pub(crate) fn enter_buffer(&self, left: JumpEntry, doc: &mut Document) -> Self {
        let mut list = self.clone();
        list.push(left);
        list.buffer_context(doc);
        list
    }

    /// The window shows the buffer `doc`, which it did not before: its mark
    /// `'` is the start of the buffer, wherever the cursor is put.
    pub(crate) fn buffer_context(&mut self, doc: &mut Document) {
        self.set_pcmark(Some(JumpEntry::new(doc, (0, 0))));
        self.keep_pcmark();
    }

    /// The mark `'` is `pos` of `doc`, which need not be in its text: a
    /// command that shows another buffer leaves the place the cursor had
    /// in the buffer before as the mark.
    pub fn set_context(&mut self, doc: &Document, pos: Pos) {
        self.set_pcmark(Some(JumpEntry::new(doc, pos)));
        self.keep_pcmark();
    }

    /// The mark `'`.
    pub fn pcmark(&self) -> Option<JumpEntry> {
        self.pcmark
    }

    /// Sets the mark `'` and nothing else, as when marks are read back.
    pub fn set_pcmark(&mut self, entry: Option<JumpEntry>) {
        self.pcmark = entry;
    }

    /// The mark `'` stays what the last jump made it, even if the cursor
    /// does not move: `m'` asks for that.
    pub fn keep_pcmark(&mut self) {
        self.prev_pcmark = None;
    }

    /// A command ended with the cursor at `cursor`. If it jumped without
    /// moving the cursor, or the line of the mark `'` it left is gone, the
    /// mark is what it was before.
    pub fn check_pcmark(&mut self, cursor: JumpEntry, pos_of: impl Fn(&JumpEntry) -> Option<Pos>) {
        let Some(previous) = self.prev_pcmark.take() else {
            return;
        };
        if previous.as_ref().and_then(&pos_of).is_none() {
            return;
        }
        let unmoved = match self.pcmark {
            Some(mark) => {
                let pos = pos_of(&mark);
                pos.is_none() || (mark.doc_id == cursor.doc_id && pos == pos_of(&cursor))
            }
            None => true,
        };
        if unmoved {
            self.pcmark = previous;
        }
    }

    /// Forgets every entry, as `:clearjumps` does.
    pub fn clear(&mut self) {
        self.jumps.clear();
        self.current = 0;
    }

    /// Drops every entry that is in the same line of the same buffer as a
    /// later one. `lines` has the line each entry is in now. With the
    /// window after the last entry, that entry goes too if it is in
    /// `cursor`: the buffer and line of the cursor.
    pub fn cleanup(&mut self, lines: &[usize], cursor: Option<(DocumentId, usize)>) {
        let lines: Vec<(DocumentId, usize)> = self
            .jumps
            .iter()
            .zip(lines)
            .map(|(entry, &line)| (entry.doc_id, line))
            .collect();
        let at_end = self.current >= self.jumps.len();
        let mut kept = Vec::with_capacity(self.jumps.len());
        let mut current = self.current;
        for (from, entry) in self.jumps.iter().enumerate() {
            if self.current == from {
                current = kept.len();
            }
            if !lines[from + 1..].contains(&lines[from]) {
                kept.push(*entry);
            }
        }
        let last_line = lines.last().copied();
        self.jumps = kept;
        self.current = if at_end { self.jumps.len() } else { current };
        if at_end && !self.jumps.is_empty() && cursor.is_some() && cursor == last_line {
            self.jumps.pop();
            self.current -= 1;
        }
    }

    /// The index of the entry the window is on; the length of the list
    /// when it is after the last one.
    pub fn current(&self) -> usize {
        self.current
    }

    pub fn set_current(&mut self, current: usize) {
        self.current = current.min(self.jumps.len());
    }

    pub fn len(&self) -> usize {
        self.jumps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.jumps.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&JumpEntry> {
        self.jumps.get(index)
    }

    pub fn remove(&mut self, doc_id: &DocumentId) {
        // Keep `current` pointing at the same jump.
        let removed_before_current = self
            .jumps
            .iter()
            .take(self.current)
            .filter(|jump| jump.doc_id == *doc_id)
            .count();
        self.jumps.retain(|jump| jump.doc_id != *doc_id);
        self.current = self
            .current
            .saturating_sub(removed_before_current)
            .min(self.jumps.len());
        if self.pcmark.is_some_and(|mark| mark.doc_id == *doc_id) {
            self.pcmark = None;
        }
        if let Some(Some(mark)) = self.prev_pcmark {
            if mark.doc_id == *doc_id {
                self.prev_pcmark = None;
            }
        }
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &JumpEntry> {
        self.jumps.iter()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Copy, Default)]
pub struct ViewPosition {
    pub anchor: usize,
    pub horizontal_offset: usize,
    pub vertical_offset: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    doc: DocumentId,
    version: i32,
    line: usize,
    anchor: usize,
    area: Rect,
}

/// The place of the cursor line in a window relative to its height. A
/// window whose height changes shows the cursor line at the same relative
/// place afterwards, as in vim.
#[derive(Clone, Copy, Default)]
struct Fraction {
    /// The row of the cursor line as a part of the height, in units of
    /// 1 / [`Fraction::UNIT`].
    of_height: usize,
    /// The row the cursor line was put on when the height last changed. As
    /// long as it is still there, later changes keep `of_height`, so that
    /// rounding does not add up.
    row: usize,
    /// The height the window had when it was last looked at, once it has
    /// one.
    height: Option<usize>,
    /// The window is the new half of a split and has not got its height yet.
    split: bool,
}

impl Fraction {
    const UNIT: usize = 16384;
}

/// An LSP destination in the server's position encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageLocation {
    pub uri: helix_core::Uri,
    pub range: helix_lsp::lsp::Range,
    pub offset_encoding: helix_lsp::OffsetEncoding,
}

#[derive(Clone)]
pub struct TagEntry {
    pub name: String,
    pub origin: Jump,
    pub matches: std::sync::Arc<[LanguageLocation]>,
    pub selected: usize,
}

#[derive(Clone, Default)]
pub struct TagStack {
    pub entries: Vec<TagEntry>,
    /// Number of entries above the original location. Popping retains history for `:tags`.
    pub depth: usize,
}

#[derive(Clone)]
pub struct View {
    pub id: ViewId,
    pub area: Rect,
    /// Whether the last line of `area` is the status line of the window.
    /// The window layout says so: a window at the bottom has none when
    /// `laststatus` takes it away.
    pub status_line: bool,
    pub doc: DocumentId,
    pub jumps: JumpList,
    pub tags: TagStack,
    /// The number of the location lists of the window, if it has any:
    /// `Editor::locations` holds them.
    pub location: Option<usize>,
    // documents accessed from this view from the oldest one to last viewed one
    pub docs_access_history: Vec<DocumentId>,
    /// The alternate file, where it is no buffer the window showed: the
    /// file a `:write` wrote a copy to, or the one the buffer had before
    /// `:saveas`. It is the alternate file until the window shows another
    /// buffer.
    pub alternate_file: Option<std::path::PathBuf>,
    /// the last modified files before the current one
    /// ordered from most frequent to least frequent
    // uses two docs because we want to be able to swap between the
    // two last modified docs which we need to manually keep track of
    pub last_modified_docs: [Option<DocumentId>; 2],
    /// used to store previous selections of tree-sitter objects
    /// (document_id, version)
    pub object_selections: Vec<((DocumentId, i32), Selection)>,
    /// all gutter-related configuration settings, used primarily for gutter rendering
    pub gutters: GutterConfig,
    /// The values this window has for the vim options local to a window.
    pub options: crate::options::Local,
    placement: std::cell::Cell<Option<Placement>>,
    /// The last line the window showed before the command whose end it
    /// follows now, while it is not the one it shows: see
    /// [`View::ensure_cursor_in_view_from`].
    bottom_before: std::cell::Cell<Option<usize>>,
    /// Where the cursor line is in the window, for when its height changes.
    fraction: Fraction,
    // HACKS: there should really only be a global diagnostics handler (the
    // non-focused views should just not have different handling for the cursor
    // line). For that we would need accces to editor everywhere (we want to use
    // the positioning code) so this can only happen by refactoring View and
    // Document into entity component like structure. That is a huge refactor
    // left to future work. For now we treat all views as focused and give them
    // each their own handler.
    pub diagnostics_handler: DiagnosticsHandler,
}

impl fmt::Debug for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("id", &self.id)
            .field("area", &self.area)
            .field("doc", &self.doc)
            .finish()
    }
}

impl View {
    pub fn new(doc: DocumentId, gutters: GutterConfig) -> Self {
        Self {
            id: ViewId::default(),
            doc,
            area: Rect::default(), // will get calculated upon inserting into tree
            status_line: true,
            tags: TagStack::default(),
            location: None,
            jumps: JumpList::default(),
            docs_access_history: Vec::new(),
            alternate_file: None,
            last_modified_docs: [None, None],
            object_selections: Vec::new(),
            gutters,
            placement: Default::default(),
            bottom_before: Default::default(),
            fraction: Fraction::default(),
            options: Default::default(),
            diagnostics_handler: DiagnosticsHandler::new(),
        }
    }

    pub fn add_to_history(&mut self, id: DocumentId) {
        self.alternate_file = None;
        if let Some(pos) = self.docs_access_history.iter().position(|&doc| doc == id) {
            self.docs_access_history.remove(pos);
        }
        self.docs_access_history.push(id);
    }

    pub fn inner_area(&self, doc: &Document) -> Rect {
        self.area
            .clip_left(self.gutter_offset(doc))
            .clip_bottom(u16::from(self.status_line))
    }

    pub fn inner_height(&self) -> usize {
        self.area
            .clip_bottom(u16::from(self.status_line))
            .height
            .into()
    }

    pub fn inner_width(&self, doc: &Document) -> u16 {
        self.area.clip_left(self.gutter_offset(doc)).width
    }

    pub fn gutters(&self) -> &[GutterType] {
        &self.gutters.layout
    }

    pub fn gutter_offset(&self, doc: &Document) -> u16 {
        let total_width = self
            .gutters
            .layout
            .iter()
            .map(|gutter| gutter.width(self, doc) as u16)
            .sum();
        if total_width < self.area.width {
            total_width
        } else {
            0
        }
    }

    pub fn offset_coords_to_in_view_center<const CENTERING: bool>(
        &self,
        doc: &Document,
        scrolloff: usize,
    ) -> Option<ViewPosition> {
        // `scrolloff` is the global value, which this window may override
        let scrolloff = if self.options.is_set(crate::options::Opt::Scrolloff) {
            self.options.values.scrolloff()
        } else {
            scrolloff
        };
        let view_offset = doc.get_view_offset(self.id)?;
        let doc_text = doc.text().slice(..);
        let viewport = self.inner_area(doc);
        let vertical_viewport_end = view_offset.vertical_offset + viewport.height as usize;
        let text_fmt = doc.text_format(viewport.width, None);
        let annotations = self.text_annotations(doc, None);

        let (scrolloff_top, scrolloff_bottom) = if CENTERING {
            (0, 0)
        } else {
            (
                // - 1 from the top so we have at least one gap in the middle.
                scrolloff.min(viewport.height.saturating_sub(1) as usize / 2),
                scrolloff.min(viewport.height as usize / 2),
            )
        };
        let cursor = doc.selection(self.id).primary().cursor(doc_text);
        let mut offset = view_offset;
        let off = visual_offset_from_anchor(
            doc_text,
            offset.anchor,
            cursor,
            &text_fmt,
            &annotations,
            vertical_viewport_end,
        );

        let (new_anchor, at_top) = match off {
            Ok((visual_pos, _)) if visual_pos.row < scrolloff_top + offset.vertical_offset => {
                if CENTERING {
                    // cursor out of view
                    return None;
                }
                (true, true)
            }
            Ok((visual_pos, _)) if visual_pos.row + scrolloff_bottom >= vertical_viewport_end => {
                (true, false)
            }
            Ok((_, _)) => (false, false),
            Err(_) if CENTERING => return None,
            Err(PosBeforeAnchorRow) => (true, true),
            Err(PosAfterMaxRow) => (true, false),
        };

        if new_anchor {
            let v_off = if at_top {
                scrolloff_top as isize
            } else {
                viewport.height as isize - scrolloff_bottom as isize - 1
            };
            (offset.anchor, offset.vertical_offset) =
                char_idx_at_visual_offset(doc_text, cursor, -v_off, 0, &text_fmt, &annotations);
        }

        if !CENTERING {
            let geometry = self.viewport(doc);
            let line = doc_text.char_to_line(cursor).min(geometry.last);
            let top = doc_text
                .char_to_line(view_offset.anchor.min(doc_text.len_chars()))
                .min(geometry.last);
            if geometry.rows(line) <= geometry.height {
                let top = if self.placement.get()
                    == Some(self.placement(doc, line, view_offset.anchor))
                {
                    geometry.visible_line(top)
                } else {
                    geometry.following(top, line, scrolloff, self.bottom_before.get())
                };
                offset.anchor = doc_text.line_to_char(top);
                offset.vertical_offset = 0;
            }
        }
        if text_fmt.soft_wrap {
            offset.horizontal_offset = 0;
        } else {
            // determine the current visual column of the text
            let col = off
                .unwrap_or_else(|_| {
                    visual_offset_from_block(
                        doc_text,
                        offset.anchor,
                        cursor,
                        &text_fmt,
                        &annotations,
                    )
                })
                .0
                .col;

            let width = usize::from(viewport.width).max(1);
            let margin = (self.options.values.sidescrolloff.max(0) as usize).min((width - 1) / 2);
            let left = offset.horizontal_offset;
            let right = left.saturating_add(width - 1 - margin);
            let min_left = (col + margin + 1).saturating_sub(width);
            let max_left = col.saturating_sub(margin);
            if left > max_left || col > right {
                let step = self.options.values.sidescroll.max(0) as usize;
                let distance = left.abs_diff(left.clamp(min_left, max_left));
                offset.horizontal_offset = if step == 0 || distance >= width / 2 {
                    col.saturating_sub(width / 2)
                } else if left > max_left {
                    left.saturating_sub(distance.max(step))
                } else {
                    left.saturating_add(distance.max(step))
                };
            }
        }

        // if we are not centering return None if view position is unchanged
        if !CENTERING && offset == view_offset {
            return None;
        }

        Some(offset)
    }

    /// The start of a Visual deletion was above the window. Mapping the
    /// deleted top line through the edit loses how far back the cursor
    /// moved; use the old line number and the remaining text to follow it.
    pub fn follow_deleted_top(&self, doc: &mut Document, old_top: usize, scrolloff: usize) {
        let margin = if self.options.is_set(crate::options::Opt::Scrolloff) {
            self.options.values.scrolloff()
        } else {
            scrolloff
        };
        let text = doc.text().slice(..);
        let cursor = doc.selection(self.id).primary().cursor(text);
        let geometry = self.viewport(doc);
        let line = geometry.visible_line(text.char_to_line(cursor).min(geometry.last));
        let top = geometry.follow_above(old_top, line, margin);
        let mut offset = doc.view_offset(self.id);
        offset.anchor = text.line_to_char(top);
        offset.vertical_offset = 0;
        drop(geometry);
        doc.set_view_offset(self.id, offset);
        self.retain_topline(doc);
    }

    pub fn ensure_cursor_in_view(&self, doc: &mut Document, scrolloff: usize) {
        if let Some(offset) = self.offset_coords_to_in_view_center::<false>(doc, scrolloff) {
            doc.set_view_offset(self.id, offset);
        }
        self.retain_topline(doc);
    }

    /// As [`View::ensure_cursor_in_view`], after a command that put many
    /// lines below the cursor without the window following: how far the
    /// cursor went is measured from `bottom`, the last line the window
    /// showed before the command, as the Oracle does.
    pub fn ensure_cursor_in_view_from(&self, doc: &mut Document, scrolloff: usize, bottom: usize) {
        self.bottom_before.set(Some(bottom));
        self.ensure_cursor_in_view(doc, scrolloff);
        self.bottom_before.set(None);
    }

    pub fn ensure_cursor_in_view_center(&self, doc: &mut Document, scrolloff: usize) {
        if let Some(offset) = self.offset_coords_to_in_view_center::<true>(doc, scrolloff) {
            doc.set_view_offset(self.id, offset);
        } else {
            align_view(doc, self, Align::Center);
        }
    }

    /// Estimates the last visible document line on screen.
    /// This estimate is an upper bound obtained by calculating the first
    /// visible line and adding the viewport height.
    /// The actual last visible line may be smaller if softwrapping occurs
    /// or virtual text lines are visible
    #[inline]
    pub fn estimate_last_doc_line(&self, doc: &Document) -> usize {
        let doc_text = doc.text().slice(..);
        let line = doc_text.char_to_line(doc.view_offset(self.id).anchor.min(doc_text.len_chars()));
        // Saturating subs to make it inclusive zero indexing.
        (line + self.inner_height())
            .min(doc_text.len_lines())
            .saturating_sub(1)
    }

    /// Translates a document position to an absolute position in the terminal.
    /// Returns a (line, col) position if the position is visible on screen.
    // TODO: Could return width as well for the character width at cursor.
    pub fn screen_coords_at_pos(
        &self,
        doc: &Document,
        text: RopeSlice,
        pos: usize,
    ) -> Option<Position> {
        let view_offset = doc.view_offset(self.id);

        let viewport = self.inner_area(doc);
        let text_fmt = doc.text_format(viewport.width, None);
        let annotations = self.text_annotations(doc, None);

        let mut pos = visual_offset_from_anchor(
            text,
            view_offset.anchor,
            pos,
            &text_fmt,
            &annotations,
            viewport.height as usize,
        )
        .ok()?
        .0;
        if pos.row < view_offset.vertical_offset {
            return None;
        }
        pos.row -= view_offset.vertical_offset;
        if pos.row >= viewport.height as usize {
            return None;
        }
        pos.col = pos.col.saturating_sub(view_offset.horizontal_offset);

        Some(pos)
    }

    /// Which folds this window displays closed on `doc`: its options
    /// `foldenable`, `foldminlines` and `foldlevel`, and with
    /// `foldclose=all` the line of its cursor.
    pub fn folds_shown(&self, doc: &Document) -> crate::folds::Shown {
        let values = &self.options.values;
        let cursor = || {
            let text = doc.text().slice(..);
            text.char_to_line(doc.selection(self.id).primary().cursor(text))
        };
        crate::folds::Shown {
            enable: values.foldenable,
            min_lines: values.foldminlines.max(0) as usize,
            level: values.foldlevel.max(0) as usize,
            close_others: (values.foldclose == "all").then(cursor),
        }
    }

    /// Get the text annotations to display in the current view for the given document and theme.
    pub fn text_annotations<'a>(
        &self,
        doc: &'a Document,
        theme: Option<&Theme>,
    ) -> TextAnnotations<'a> {
        let mut text_annotations = TextAnnotations::default();

        if let Some(folds) = doc.folds(self.id) {
            let style = theme.and_then(|t| t.find_highlight("ui.virtual.fold"));
            let folded = folds.folded_lines(doc.text().slice(..), self.folds_shown(doc));
            text_annotations.set_folds(folded, style);
        }

        if let Some(labels) = doc.jump_labels.get(&self.id) {
            let style = theme.and_then(|t| t.find_highlight("ui.virtual.jump-label"));
            text_annotations.add_overlay(labels, style);
        }

        if let Some(DocumentInlayHints {
            id: _,
            type_inlay_hints,
            parameter_inlay_hints,
            other_inlay_hints,
            padding_before_inlay_hints,
            padding_after_inlay_hints,
        }) = doc.inlay_hints.get(&self.id)
        {
            let type_style = theme.and_then(|t| t.find_highlight("ui.virtual.inlay-hint.type"));
            let parameter_style =
                theme.and_then(|t| t.find_highlight("ui.virtual.inlay-hint.parameter"));
            let other_style = theme.and_then(|t| t.find_highlight("ui.virtual.inlay-hint"));

            // Overlapping annotations are ignored apart from the first so the order here is not random:
            // types -> parameters -> others should hopefully be the "correct" order for most use cases,
            // with the padding coming before and after as expected.
            text_annotations
                .add_inline_annotations(padding_before_inlay_hints, None)
                .add_inline_annotations(type_inlay_hints, type_style)
                .add_inline_annotations(parameter_inlay_hints, parameter_style)
                .add_inline_annotations(other_inlay_hints, other_style)
                .add_inline_annotations(padding_after_inlay_hints, None);
        };
        let config = doc.config.load();

        if config.lsp.display_color_swatches {
            if let Some(DocumentColorSwatches {
                color_swatches,
                colors,
                color_swatches_padding,
            }) = &doc.color_swatches
            {
                for (color_swatch, color) in color_swatches.iter().zip(colors) {
                    text_annotations
                        .add_inline_annotations(std::slice::from_ref(color_swatch), Some(*color));
                }

                text_annotations.add_inline_annotations(color_swatches_padding, None);
            }
        }

        let width = self.inner_width(doc);
        let enable_cursor_line = self
            .diagnostics_handler
            .show_cursorline_diagnostics(doc, self.id);
        let config = config.inline_diagnostics.prepare(width, enable_cursor_line);
        if !config.disabled() {
            let cursor = doc
                .selection(self.id)
                .primary()
                .cursor(doc.text().slice(..));
            text_annotations.add_line_annotation(InlineDiagnostics::new(
                doc,
                cursor,
                width,
                doc.view_offset(self.id).horizontal_offset,
                config,
            ));
        }

        text_annotations
    }

    pub fn text_pos_at_screen_coords(
        &self,
        doc: &Document,
        row: u16,
        column: u16,
        fmt: TextFormat,
        annotations: &TextAnnotations,
        ignore_virtual_text: bool,
    ) -> Option<usize> {
        let inner = self.inner_area(doc);
        // 1 for status
        if row < inner.top() || row >= inner.bottom() {
            return None;
        }

        if column < inner.left() || column > inner.right() {
            return None;
        }

        self.text_pos_at_visual_coords(
            doc,
            row - inner.y,
            column - inner.x,
            fmt,
            annotations,
            ignore_virtual_text,
        )
    }

    pub fn text_pos_at_visual_coords(
        &self,
        doc: &Document,
        row: u16,
        column: u16,
        text_fmt: TextFormat,
        annotations: &TextAnnotations,
        ignore_virtual_text: bool,
    ) -> Option<usize> {
        let text = doc.text().slice(..);
        let view_offset = doc.view_offset(self.id);

        let text_row = row as usize + view_offset.vertical_offset;
        let text_col = column as usize + view_offset.horizontal_offset;

        let (char_idx, virt_lines) = char_idx_at_visual_offset(
            text,
            view_offset.anchor,
            text_row as isize,
            text_col,
            &text_fmt,
            annotations,
        );

        // if the cursor is on a line with only virtual text return None
        if virt_lines != 0 && ignore_virtual_text {
            return None;
        }
        Some(char_idx)
    }

    /// Translates a screen position to position in the text document.
    /// Returns a usize typed position in bounds of the text if found in this view, None if out of view.
    pub fn pos_at_screen_coords(
        &self,
        doc: &Document,
        row: u16,
        column: u16,
        ignore_virtual_text: bool,
    ) -> Option<usize> {
        self.text_pos_at_screen_coords(
            doc,
            row,
            column,
            doc.text_format(self.inner_width(doc), None),
            &self.text_annotations(doc, None),
            ignore_virtual_text,
        )
    }

    pub fn pos_at_visual_coords(
        &self,
        doc: &Document,
        row: u16,
        column: u16,
        ignore_virtual_text: bool,
    ) -> Option<usize> {
        self.text_pos_at_visual_coords(
            doc,
            row,
            column,
            doc.text_format(self.inner_width(doc), None),
            &self.text_annotations(doc, None),
            ignore_virtual_text,
        )
    }

    /// Translates screen coordinates into coordinates on the gutter of the view.
    /// Returns a tuple of usize typed line and column numbers starting with 0.
    /// Returns None if coordinates are not on the gutter.
    pub fn gutter_coords_at_screen_coords(&self, row: u16, column: u16) -> Option<Position> {
        // 1 for status
        if row < self.area.top() || row >= self.area.bottom() {
            return None;
        }

        if column < self.area.left() || column > self.area.right() {
            return None;
        }

        Some(Position::new(
            (row - self.area.top()) as usize,
            (column - self.area.left()) as usize,
        ))
    }

    pub fn remove_document(&mut self, doc_id: &DocumentId) {
        self.jumps.remove(doc_id);
        self.docs_access_history.retain(|doc| doc != doc_id);
    }

    // pub fn traverse<F>(&self, text: RopeSlice, start: usize, end: usize, fun: F)
    // where
    //     F: Fn(usize, usize),
    // {
    //     let start = self.screen_coords_at_pos(text, start);
    //     let end = self.screen_coords_at_pos(text, end);

    //     match (start, end) {
    //         // fully on screen
    //         (Some(start), Some(end)) => {
    //             // we want to calculate ends of lines for each char..
    //         }
    //         // from start to end of screen
    //         (Some(start), None) => {}
    //         // from start of screen to end
    //         (None, Some(end)) => {}
    //         // not on screen
    //         (None, None) => return,
    //     }
    // }

    /// A jump is about to leave the cursor of `doc`: its position is the
    /// mark `'` and the newest entry of the jumplist (vim's `setpcmark`).
    pub fn push_jump(&mut self, doc: &mut Document) {
        self.jumps.push(self.cursor_entry(doc));
    }

    pub(crate) fn cursor_entry(&self, doc: &Document) -> JumpEntry {
        JumpEntry::new(doc, pos_of(doc, doc.selection(self.id)))
    }

    /// Like [`View::push_jump`] but for a selection other than the current one.
    pub fn push_jump_to(&mut self, doc: &mut Document, selection: Selection) {
        let pos = pos_of(doc, &selection);
        self.jumps.push(JumpEntry::new(doc, pos));
    }

    /// A command ended: a jump it made without moving the cursor leaves the
    /// mark `'` as it was (vim's `checkpcmark`).
    pub fn check_jump(&mut self, doc: &Document) {
        if doc.id() != self.doc {
            return self.jumps.keep_pcmark();
        }
        let cursor = JumpEntry::new(doc, pos_of(doc, doc.selection(self.id)));
        self.jumps.check_pcmark(cursor, |entry| {
            (entry.doc_id == doc.id())
                .then(|| doc.marks.resolve(entry.anchor, false))
                .flatten()
        });
    }

    /// The mark `'` in `doc`: line and byte column of the cursor before the
    /// latest jump. `None` if there was no jump in this buffer or the line
    /// is gone.
    pub fn pcmark(&self, doc: &Document) -> Option<Pos> {
        let mark = self.jumps.pcmark().filter(|mark| mark.doc_id == doc.id())?;
        doc.marks.resolve(mark.anchor, false)
    }
}

/// Document lines in the space available to a view. Scroll positions are
/// line starts; distances and margins are measured in *screen rows*.
pub struct Viewport<'a> {
    text: RopeSlice<'a>,
    format: TextFormat,
    annotations: TextAnnotations<'a>,
    pub height: usize,
    pub last: usize,
}

impl Viewport<'_> {
    fn folded(&self, line: usize) -> Option<&FoldedLines> {
        if self.annotations.has_folds() {
            self.annotations.fold_at(self.text.line_to_char(line))
        } else {
            None
        }
    }

    /// First document line of the screen line containing `line`.
    pub fn visible_line(&self, line: usize) -> usize {
        self.folded(line)
            .map_or(line, |fold| self.text.char_to_line(fold.start))
    }

    /// Document line after the entire displayed line, possibly past EOF.
    fn next_line(&self, line: usize) -> usize {
        self.folded(line)
            .map_or(line + 1, |fold| self.text.char_to_line(fold.end - 1) + 1)
    }

    pub fn rows(&self, line: usize) -> usize {
        if let Some(fold) = self.folded(line) {
            return usize::from(self.text.char_to_line(fold.start) == line);
        }
        if !self.format.soft_wrap {
            return 1;
        }
        let start = self.text.line_to_char(line);
        let end = helix_core::line_ending::line_end_char_index(&self.text, line);
        if end - start
            < usize::from(self.format.viewport_width) / usize::from(self.format.tab_width.max(2))
        {
            return 1;
        }
        visual_offset_from_block(
            self.text,
            start,
            end.saturating_sub(1).max(start),
            &self.format,
            &self.annotations,
        )
        .0
        .row + 1
    }

    /// Furthest whole line that fits in `budget` rows preceding `line`.
    pub fn before(&self, mut line: usize, mut budget: usize) -> usize {
        line = self.visible_line(line);
        while line > 0 {
            let previous = self.visible_line(line - 1);
            let Some(rest) = budget.checked_sub(self.rows(previous)) else {
                break;
            };
            line = previous;
            budget = rest;
        }
        line
    }

    /// Last complete line visible starting at `top`.
    pub fn bottom(&self, top: usize) -> usize {
        let top = self.visible_line(top);
        let mut next = self.next_line(top);
        let mut budget = self.height.saturating_sub(self.rows(top));
        while next <= self.last {
            let Some(rest) = budget.checked_sub(self.rows(next)) else {
                break;
            };
            next = self.next_line(next);
            budget = rest;
        }
        next - 1
    }

    pub fn ending_at(&self, line: usize) -> usize {
        self.before(line, self.height.saturating_sub(self.rows(line)))
    }

    pub fn center(&self, line: usize) -> usize {
        self.before(line, self.height.saturating_sub(self.rows(line)) / 2)
    }

    /// Move a row budget, landing on a line boundary. Even a single wrapped
    /// line taller than the budget must make progress when paging.
    pub fn advance(&self, mut line: usize, rows: usize, forward: bool) -> usize {
        line = self.visible_line(line);
        let start = line;
        let mut remaining = rows;
        while remaining > 0 && if forward { line < self.last } else { line > 0 } {
            let cost = self.rows(if forward {
                line
            } else {
                self.visible_line(line - 1)
            });
            if cost > remaining && start != line {
                break;
            }
            remaining = remaining.saturating_sub(cost);
            line = if forward {
                self.next_line(line).min(self.last)
            } else {
                self.visible_line(line - 1)
            };
        }
        self.visible_line(line)
    }

    /// Distance between line starts in screen rows, capped for far jumps.
    pub fn distance(&self, a: usize, b: usize, limit: usize) -> usize {
        let mut rows: usize = 0;
        let (a, b) = (self.visible_line(a), self.visible_line(b));
        let mut line = a.min(b);
        while line < a.max(b) {
            rows = rows.saturating_add(self.rows(line));
            if rows >= limit {
                return limit;
            }
            line = self.next_line(line);
        }
        rows
    }

    /// Character at a screen-row displacement from the cursor, retaining its
    /// horizontal goal within the destination row.
    pub fn move_rows(&self, pos: usize, delta: isize, want: usize) -> usize {
        let width = usize::from(self.format.viewport_width).max(1);
        let col = if want == usize::MAX {
            width - 1
        } else {
            want % width
        };
        char_idx_at_visual_offset(self.text, pos, delta, col, &self.format, &self.annotations).0
    }

    fn follow_above(&self, top: usize, line: usize, margin: usize) -> usize {
        if top.saturating_add(margin).saturating_sub(line)
            >= (self.height / 2).saturating_sub(1).max(2)
        {
            self.center(line).min(self.ending_at(self.last))
        } else {
            self.advance(line, margin.min((self.height - 1) / 2), false)
        }
    }

    /// The top line with which the window follows the cursor to `line`.
    /// `before` is the last line it showed when it last followed, if that is
    /// not `bottom(top)`.
    fn following(&self, top: usize, line: usize, margin: usize, before: Option<usize>) -> usize {
        let line = self.visible_line(line);
        let top = self.visible_line(top);
        let bottom = self.bottom(top);
        let near_top = self.advance(line, margin.min((self.height - 1) / 2), false);
        let near_bottom = self.ending_at(self.advance(line, margin.min(self.height / 2), true));
        if top > near_top {
            self.follow_above(top, line, margin)
        } else if bottom < self.last && near_bottom > top {
            let gap = line.saturating_sub(before.map_or(bottom, |before| before.min(bottom)));
            // the rows from below the window to the cursor line, and as many
            // below it as the buffer has
            let down = self.distance(bottom, line, self.height);
            let below = self.distance(line, self.last, self.height);
            if gap + margin > self.height + 1 {
                self.center(line).min(self.ending_at(self.last))
            } else if down + down.saturating_sub(1).min(below) > self.height {
                self.before(line, self.height / 2)
                    .min(self.ending_at(self.last))
            } else {
                near_bottom
            }
        } else {
            top
        }
    }
}

impl View {
    pub fn viewport<'a>(&self, doc: &'a Document) -> Viewport<'a> {
        let text = doc.text().slice(..);
        let mut last = text.len_lines() - 1;
        if last > 0 && text.line_to_char(last) == text.len_chars() {
            last -= 1;
        }
        Viewport {
            text,
            last,
            format: doc.text_format(self.inner_width(doc), None),
            annotations: self.text_annotations(doc, None),
            height: self.inner_height().max(1),
        }
    }

    fn placement(&self, doc: &Document, line: usize, anchor: usize) -> Placement {
        Placement {
            doc: doc.id(),
            version: doc.version(),
            line,
            anchor,
            area: self.inner_area(doc),
        }
    }

    /// The row of the cursor in the window and the rows of the cursor line
    /// above it, if the cursor is in a window of `height` rows.
    fn cursor_row(&self, doc: &Document, height: usize) -> Option<(usize, usize)> {
        let geometry = self.viewport(doc);
        let text = doc.text().slice(..);
        let cursor = doc.selection(self.id).primary().cursor(text);
        let line = text.char_to_line(cursor).min(geometry.last);
        let anchor = doc.get_view_offset(self.id)?.anchor;
        let top = text.char_to_line(anchor.min(text.len_chars()));
        let in_line = if geometry.format.soft_wrap {
            let start = text.line_to_char(line);
            let format = &geometry.format;
            visual_offset_from_block(text, start, cursor, format, &geometry.annotations)
                .0
                .row
        } else {
            0
        };
        if line < top {
            return None;
        }
        let row = geometry.distance(top, line, height) + in_line;
        (row < height).then_some((row, in_line))
    }

    /// Remembers how far down the window the cursor line is now, for the
    /// next change of the height. A split does it for both halves: call it
    /// on the window to split, clone that for the new window and call
    /// [`Self::split_off`] on the clone. The commands that scroll the cursor
    /// line to a place in the window (`zt`, `zz`, `zb`) do it too, as in vim,
    /// with the place the line had before.
    pub fn capture_fraction(&mut self, doc: &Document) {
        // a window of one line says nothing about where the line was
        let Some(height) = self.fraction.height.filter(|&height| height > 1) else {
            return;
        };
        if let Some((row, _)) = self.cursor_row(doc, height) {
            self.fraction.of_height = (row * Fraction::UNIT + Fraction::UNIT / 2) / height;
        }
    }

    /// Marks the window as the new half of a split.
    pub fn split_off(&mut self) {
        self.fraction.split = true;
    }

    /// The window moves to a new place in the layout, split off `beside`:
    /// it shows its cursor line as far down as `beside` shows its own.
    pub fn moved_beside(&mut self, beside: &View) {
        self.fraction.of_height = beside.fraction.of_height;
    }

    /// The window is now `height` rows high. If that is a change, the text
    /// scrolls so that the cursor line is as far down the window, in
    /// proportion, as it was before.
    pub fn height_changed(&mut self, doc: &mut Document, height: usize) {
        let split = std::mem::take(&mut self.fraction.split);
        let old = match self.fraction.height.replace(height) {
            // the new half of a split had no height
            _ if split => 0,
            Some(old) => old,
            // the first height of a window: nothing was shown before
            None => return,
        };
        if height == old || doc.get_view_offset(self.id).is_none() {
            return;
        }
        if old > 0 {
            // If the buffer or cursor was just installed, its line has no
            // established row in the old window to scale. Let the ordinary
            // cursor-following pass place it in the new window instead.
            let text = doc.text().slice(..);
            let cursor = doc.selection(self.id).primary().cursor(text);
            if !self.placement.get().is_some_and(|placed| {
                placed.doc == doc.id() && placed.line == text.char_to_line(cursor)
            }) {
                return;
            }
            let Some((row, _)) = self.cursor_row(doc, old) else {
                // the cursor was not in the window: nothing to keep
                return;
            };
            if self.fraction.row != row && old > 1 {
                self.fraction.of_height = (row * Fraction::UNIT + Fraction::UNIT / 2) / old;
            }
            // where the cursor line is, unless the text scrolls below
            self.fraction.row = row;
        }

        let geometry = self.viewport(doc);
        let text = doc.text().slice(..);
        let cursor = doc.selection(self.id).primary().cursor(text);
        let line = text.char_to_line(cursor).min(geometry.last);
        let offset = doc.view_offset(self.id);
        let mut top = text.char_to_line(offset.anchor.min(text.len_chars()));
        // a window that shows the whole buffer from its first line stays
        if height == 0 || (height > geometry.last && top == 0) {
            return;
        }
        let in_line = if geometry.format.soft_wrap {
            let start = text.line_to_char(line);
            let format = &geometry.format;
            visual_offset_from_block(text, start, cursor, format, &geometry.annotations)
                .0
                .row
        } else {
            0
        };

        let mut row = (self.fraction.of_height * height).saturating_sub(1) / Fraction::UNIT;
        let rows = geometry.rows(line);
        top = geometry.visible_line(line);
        if row < in_line {
            // the cursor line would begin above the window
            row = in_line;
        } else {
            // rows above the cursor line
            let mut above = row - in_line;
            if above + rows > height {
                // the whole cursor line is shown, if it fits
                let fitting = height.saturating_sub(rows);
                row = (row + fitting).saturating_sub(above);
                above = fitting;
            }
            while above > 0 && top > 0 {
                let previous = geometry.visible_line(top - 1);
                let rows = geometry.rows(previous);
                if rows > above {
                    // that line does not fit above
                    row -= above;
                    above = 0;
                    break;
                }
                top = previous;
                above -= rows;
            }
            // rows that stay empty above: the text begins higher
            row -= above;
        }
        drop(geometry);
        let anchor = doc.text().line_to_char(top);
        doc.set_view_offset(
            self.id,
            ViewPosition {
                anchor,
                vertical_offset: 0,
                ..offset
            },
        );
        if old > 0 {
            self.fraction.row = row;
        }
    }

    /// An explicit scroll puts the window first and the cursor second. Keep
    /// this placement until a motion or edit changes the line being shown.
    pub fn retain_topline(&self, doc: &Document) {
        let text = doc.text().slice(..);
        let line = text.char_to_line(doc.selection(self.id).primary().cursor(text));
        self.placement.set(Some(self.placement(
            doc,
            line,
            doc.view_offset(self.id).anchor,
        )));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use arc_swap::ArcSwap;
    use helix_core::{syntax, Rope, Transaction};

    // 1 diagnostic + 1 spacer + 3 linenr (< 1000 lines) + 1 spacer + 1 diff
    const DEFAULT_GUTTER_OFFSET: u16 = 7;

    // 1 diagnostics + 1 spacer + 1 gutter
    const DEFAULT_GUTTER_OFFSET_ONLY_DIAGNOSTICS: u16 = 3;

    use crate::document::Document;
    use crate::editor::{Config, GutterConfig, GutterLineNumbersConfig, GutterType};

    #[test]
    fn test_text_pos_at_screen_coords() {
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(40, 40, 40, 40);
        let rope = Rope::from_str("abc\n\tdef");
        let mut doc = Document::from(
            rope,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        doc.ensure_view_init(view.id);

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                2,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                41,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                0,
                2,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                0,
                49,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                0,
                41,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                81,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                78,
                41,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            None
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 3,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(3)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                80,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(3)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                41,
                40 + DEFAULT_GUTTER_OFFSET + 1,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(4)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                41,
                40 + DEFAULT_GUTTER_OFFSET + 4,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(5)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                41,
                40 + DEFAULT_GUTTER_OFFSET + 7,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(8)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                41,
                80,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(8)
        );
    }

    #[test]
    fn test_text_pos_at_screen_coords_without_line_numbers_gutter() {
        let mut view = View::new(
            DocumentId::default(),
            GutterConfig {
                layout: vec![GutterType::Diagnostics],
                line_numbers: GutterLineNumbersConfig::default(),
            },
        );
        view.area = Rect::new(40, 40, 40, 40);
        let rope = Rope::from_str("abc\n\tdef");
        let mut doc = Document::from(
            rope,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        doc.ensure_view_init(view.id);
        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                41,
                40 + DEFAULT_GUTTER_OFFSET_ONLY_DIAGNOSTICS + 1,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(4)
        );
    }

    #[test]
    fn test_text_pos_at_screen_coords_without_any_gutters() {
        let mut view = View::new(
            DocumentId::default(),
            GutterConfig {
                layout: vec![],
                line_numbers: GutterLineNumbersConfig::default(),
            },
        );
        view.area = Rect::new(40, 40, 40, 40);
        let rope = Rope::from_str("abc\n\tdef");
        let mut doc = Document::from(
            rope,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        doc.ensure_view_init(view.id);
        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                41,
                40 + 1,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(4)
        );
    }

    #[test]
    fn test_text_pos_at_screen_coords_cjk() {
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(40, 40, 40, 40);
        let rope = Rope::from_str("Hi! こんにちは皆さん");
        let mut doc = Document::from(
            rope,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        doc.ensure_view_init(view.id);

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(0)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 4,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(4)
        );
        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 5,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(4)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 6,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(5)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 7,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(5)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 8,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(6)
        );
    }

    #[test]
    fn test_text_pos_at_screen_coords_graphemes() {
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(40, 40, 40, 40);
        let rope = Rope::from_str("Hèl̀l̀ò world!");
        let mut doc = Document::from(
            rope,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        doc.ensure_view_init(view.id);

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(0)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 1,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(1)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 2,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(3)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 3,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(5)
        );

        assert_eq!(
            view.text_pos_at_screen_coords(
                &doc,
                40,
                40 + DEFAULT_GUTTER_OFFSET + 4,
                TextFormat::default(),
                &TextAnnotations::default(),
                true
            ),
            Some(7)
        );
    }

    #[test]
    fn jumplist_remove_adjusts_current() {
        let config = Arc::new(ArcSwap::new(Arc::new(Config::default())));
        let loader = Arc::new(ArcSwap::from_pointee(syntax::Loader::default()));
        let doc =
            |text: &str| Document::from(Rope::from_str(text), None, config.clone(), loader.clone());
        let (mut a, mut b) = (doc("a\na\na\na\na\n"), doc("b\nb\nb\nb\nb\n"));
        a.id = DocumentId::new(1);
        b.id = DocumentId::new(2);
        let (doc_a, doc_b) = (a.id(), b.id());

        let entries = |jumps: &JumpList| -> Vec<DocumentId> {
            jumps.iter().map(|jump| jump.doc_id).collect()
        };
        let make = |current: usize| -> JumpList {
            let mut jumps = JumpList::default();
            for (line, doc) in [&a, &b, &a, &b, &a].into_iter().enumerate() {
                jumps.push(JumpEntry::new(doc, (line, 0)));
            }
            jumps.set_current(current);
            jumps
        };

        let mut jumps = make(3);
        jumps.remove(&doc_a);
        assert_eq!(entries(&jumps), vec![doc_b, doc_b]);
        assert_eq!(jumps.current(), 1);
        assert_eq!(
            jumps.get(jumps.current()),
            Some(&JumpEntry::new(&b, (3, 0)))
        );

        let mut jumps = make(5);
        jumps.remove(&doc_a);
        assert_eq!(jumps.current(), 2);

        let mut jumps = make(3);
        jumps.remove(&doc_a);
        jumps.remove(&doc_b);
        assert_eq!(jumps.current(), 0);

        let mut jumps = make(0);
        jumps.remove(&doc_a);
        assert_eq!(jumps.current(), 0);
        assert_eq!(entries(&jumps), vec![doc_b, doc_b]);
    }

    #[test]
    fn jumps_follow_document_changes() {
        let config = Arc::new(ArcSwap::new(Arc::new(Config::default())));
        let loader = Arc::new(ArcSwap::from_pointee(syntax::Loader::default()));
        let mut doc = Document::from(Rope::from_str("ab"), None, config, loader);
        let mut view1 = View::new(doc.id(), GutterConfig::default());
        let mut view2 = View::new(doc.id(), GutterConfig::default());
        doc.ensure_view_init(view1.id);
        doc.ensure_view_init(view2.id);

        view1.push_jump_to(&mut doc, Selection::point(2));
        let jump_pos =
            |view: &View, doc: &Document| view.jumps.iter().next_back().unwrap().pos(doc);

        // Edits through another view.
        let insert = |doc: &Document, text: &str| {
            Transaction::change(doc.text(), std::iter::once((0, 0, Some(text.into()))))
        };
        doc.apply(&insert(&doc, "XXXX"), view2.id);
        doc.append_changes_to_history(&mut view2);
        assert_eq!(jump_pos(&view1, &doc), (0, 2));

        // Whole-line changes move the entry even before history is committed.
        doc.apply(&insert(&doc, "YY\n"), view2.id);
        assert_eq!(jump_pos(&view1, &doc), (1, 2));

        // Undo.
        doc.append_changes_to_history(&mut view2);
        doc.undo(&mut view2);
        assert_eq!(jump_pos(&view1, &doc), (0, 2));
    }
}
