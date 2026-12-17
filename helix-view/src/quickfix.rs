//! Quickfix lists: the entries a search found, the list they are in, and
//! the stack of the ten lists made last.
//!
//! A [`Stack`] is all a set of commands needs: the quickfix commands use
//! the one of the editor, and the location lists of a window are a
//! [`Stack`] the window names by a number ([`Which`]). A window that is
//! split off another gets a copy of its location lists; the window that
//! shows the lists shares them.
//!
//! An entry keeps pointing at its text when lines are put in or taken out
//! above it: the buffer of its file moves the line of every entry it was
//! told of ([`Tracked`]), and the entry and the buffer share that line.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Weak,
    },
};

use helix_core::{ChangeSet, RopeSlice};

use crate::{DocumentId, ViewId};

/// How many lists a stack keeps.
pub const LISTS: usize = 10;

/// Which list a command works on: the quickfix list, or the location list
/// of that number. A window names its location list by the number; the
/// lists themselves are the editor's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Which {
    Quickfix,
    Location(usize),
}

/// One place a search found.
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    /// The line, from 0. The buffer of the file moves it.
    line: Arc<AtomicUsize>,
    /// The byte column in the line, from 0.
    pub col: usize,
    /// Where the match ended when it was found: the line from 0, and the
    /// byte column after its last byte. It is only shown.
    pub end: Option<(usize, usize)>,
    /// The text of the line when it was found, or what is said of the
    /// place.
    pub text: String,
    /// What kind of place it is, for an entry that has a kind: `E` an
    /// error, `W` a warning, `I` an information, `N` a note.
    pub kind: Option<char>,
    /// The line was taken out of the buffer.
    deleted: Arc<AtomicUsize>,
}

impl Entry {
    pub fn new(
        path: PathBuf,
        line: usize,
        col: usize,
        end: Option<(usize, usize)>,
        text: String,
    ) -> Self {
        Entry {
            path,
            line: Arc::new(AtomicUsize::new(line)),
            col,
            end,
            text,
            kind: None,
            deleted: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// The entry with the kind `kind` (`E`, `W`, `I` or `N`).
    pub fn with_kind(mut self, kind: char) -> Self {
        self.kind = Some(kind);
        self
    }

    /// The name of the kind of the entry, as the lists show it.
    pub fn kind_name(&self) -> Option<&'static str> {
        match self.kind? {
            'E' => Some("error"),
            'W' => Some("warning"),
            'I' => Some("info"),
            'N' => Some("note"),
            _ => None,
        }
    }

    /// The text in one line: a line break in it is shown as a blank.
    pub fn text_line(&self) -> String {
        self.text.trim_start().replace('\n', " ")
    }

    /// The line, from 0.
    pub fn line(&self) -> usize {
        self.line.load(Ordering::Relaxed)
    }

    /// Whether the line was taken out of its buffer.
    pub fn line_deleted(&self) -> bool {
        self.deleted.load(Ordering::Relaxed) != 0
    }

    /// The line of the quickfix window that shows the entry, `name` being
    /// how its file is shown. The text is shown without its indent, and
    /// the kind of the entry after the column.
    pub fn shown(&self, name: &str) -> String {
        let line = self.line() + 1;
        let lines = match self.end {
            Some((end, _)) if end + 1 != line => format!("{line}-{}", end + 1),
            _ => line.to_string(),
        };
        let cols = match self.end {
            // a match of no character has no end to show
            Some((_, end)) if end != self.col => format!("{}-{}", self.col + 1, end + 1),
            _ => (self.col + 1).to_string(),
        };
        let kind = self
            .kind_name()
            .map_or_else(String::new, |kind| format!(" {kind}"));
        format!("{name}|{lines} col {cols}{kind}| {}", self.text_line())
    }
}

/// One list of entries.
#[derive(Debug, Clone, Default)]
pub struct List {
    /// The command that made it.
    pub title: String,
    pub entries: Vec<Entry>,
    /// The current entry, from 0.
    pub current: usize,
}

/// The lists made last, the oldest first, and which of them is the current
/// one.
#[derive(Debug, Clone, Default)]
pub struct Stack {
    lists: Vec<List>,
    current: usize,
}

impl Stack {
    /// A stack with no list.
    pub const fn new() -> Self {
        Stack {
            lists: Vec::new(),
            current: 0,
        }
    }

    /// The current list.
    pub fn list(&self) -> Option<&List> {
        self.lists.get(self.current)
    }

    pub fn list_mut(&mut self) -> Option<&mut List> {
        self.lists.get_mut(self.current)
    }

    /// The lists, the oldest first.
    pub fn lists(&self) -> &[List] {
        &self.lists
    }

    /// The number of the current list, from 0.
    pub fn current(&self) -> usize {
        self.current
    }

    /// `list` becomes the current list, after the one that was: the lists
    /// that were newer than that one are forgotten, and of more than ten
    /// the oldest.
    pub fn push(&mut self, list: List) {
        if !self.lists.is_empty() {
            self.lists.truncate(self.current + 1);
        }
        if self.lists.len() == LISTS {
            self.lists.remove(0);
        }
        self.lists.push(list);
        self.current = self.lists.len() - 1;
    }

    /// The number, from 0, of the newest list with the title `title`.
    pub fn titled(&self, title: &str) -> Option<usize> {
        self.lists.iter().rposition(|list| list.title == title)
    }

    /// The list `index`, from 0, becomes the current list, if there is
    /// one of that number.
    pub fn select(&mut self, index: usize) {
        if index < self.lists.len() {
            self.current = index;
        }
    }

    /// Goes `count` lists towards the older ones, or the newer ones, as
    /// far as there are lists. Returns whether there were that many.
    pub fn go(&mut self, count: usize, older: bool) -> bool {
        let last = self.lists.len().saturating_sub(1);
        let (target, whole) = if older {
            (self.current.saturating_sub(count), count <= self.current)
        } else {
            (
                self.current.saturating_add(count).min(last),
                count <= last - self.current.min(last),
            )
        };
        self.current = target;
        whole
    }

    /// Every entry of every list.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.lists.iter().flat_map(|list| list.entries.iter())
    }
}

/// The quickfix window: the window and the buffer that lists the entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub view: ViewId,
    pub doc: DocumentId,
}

/// What the editor knows of the quickfix lists, or of the location lists
/// of one window.
#[derive(Debug, Default)]
pub struct Quickfix {
    pub stack: Stack,
    pub window: Option<Window>,
    /// The line the cursor of the quickfix window was seen in last, from 0.
    pub cursor_line: usize,
    /// The line the cursor was in when the quickfix window was closed: its
    /// buffer is entered there when the window is opened again.
    pub left_at: Option<usize>,
}

/// The lines of entries a buffer moves with its text.
#[derive(Debug, Default)]
pub struct Tracked {
    lines: Vec<(Weak<AtomicUsize>, Weak<AtomicUsize>)>,
}

impl Tracked {
    /// The buffer of the file of `entry` moves its line from now on.
    pub fn track(&mut self, entry: &Entry) {
        let known = self
            .lines
            .iter()
            .any(|(line, _)| line.as_ptr() == Arc::as_ptr(&entry.line));
        if !known {
            self.lines
                .push((Arc::downgrade(&entry.line), Arc::downgrade(&entry.deleted)));
        }
    }

    /// The text `old` is about to change by `changes`. Lines put in above
    /// an entry move it down and lines taken out above it move it up; an
    /// entry whose own line is taken out stays at its number.
    pub fn follow(&mut self, old: RopeSlice, changes: &ChangeSet) {
        self.lines.retain(|(line, _)| line.strong_count() > 0);
        if self.lines.is_empty() {
            return;
        }
        // what each change does to the lines: `(first, removed, added)`,
        // the lines from `first` on being the ones that move
        let mut edits: Vec<(usize, usize, usize)> = Vec::new();
        for (from, to, inserted) in changes.changes_iter() {
            let line = old.char_to_line(from);
            let at_start = old.line_to_char(line) == from;
            if to > from {
                let removed = old.char_to_line(to) - line;
                if removed > 0 {
                    let whole = at_start && old.line_to_char(old.char_to_line(to)) == to;
                    edits.push((if whole { line } else { line + 1 }, removed, 0));
                }
            }
            if let Some(text) = inserted {
                let added = text.bytes().filter(|byte| *byte == b'\n').count();
                if added > 0 {
                    let above = at_start && to == from && text.ends_with('\n');
                    edits.push((if above { line } else { line + 1 }, 0, added));
                }
            }
        }
        if edits.is_empty() {
            return;
        }
        for (tracked, deleted) in &self.lines {
            let (Some(tracked), Some(deleted)) = (tracked.upgrade(), deleted.upgrade()) else {
                continue;
            };
            let line = tracked.load(Ordering::Relaxed);
            let mut moved = line as isize;
            for &(first, removed, added) in &edits {
                if removed > 0 {
                    if line >= first + removed {
                        moved -= removed as isize;
                    } else if line >= first {
                        deleted.store(1, Ordering::Relaxed);
                    }
                } else if line >= first {
                    moved += added as isize;
                }
            }
            tracked.store(moved.max(0) as usize, Ordering::Relaxed);
        }
    }

    /// The lines `first..=last` moved to before what was line `dest`,
    /// which is none of them: the entries in them go with them, and those
    /// in the lines they passed make room.
    pub fn moved(&mut self, first: usize, last: usize, dest: usize) {
        self.lines.retain(|(line, _)| line.strong_count() > 0);
        let count = last - first + 1;
        for (tracked, _) in &self.lines {
            let Some(tracked) = tracked.upgrade() else {
                continue;
            };
            let line = tracked.load(Ordering::Relaxed);
            let moved = if (first..=last).contains(&line) {
                if dest > last {
                    line + (dest - last - 1)
                } else {
                    line - (first - dest)
                }
            } else if dest > last && line > last && line < dest {
                line - count
            } else if dest < first && line >= dest && line < first {
                line + count
            } else {
                line
            };
            tracked.store(moved, Ordering::Relaxed);
        }
    }
}
