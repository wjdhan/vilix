//! Boundaries in a buffer with a known in-memory line ending. A literal CR
//! before an LF terminator and a DOS terminator have the same rope bytes.
use crate::{graphemes, line_ending, LineEnding, RopeSlice};

#[derive(Clone, Copy, Debug)]
pub struct DocumentText<'a> {
    pub raw: RopeSlice<'a>,
    lf: bool,
}

impl<'a> DocumentText<'a> {
    pub fn new(raw: RopeSlice<'a>, ending: LineEnding) -> Self {
        Self {
            raw,
            lf: ending == LineEnding::LF,
        }
    }

    pub fn line_end(self, line: usize) -> usize {
        let end = self.line_to_char(line + 1);
        if self.lf && end > self.line_to_char(line) && self.char(end - 1) == '\n' {
            end - 1
        } else {
            line_ending::line_end_char_index(&self.raw, line)
        }
    }

    /// Whether an insertion starts with a line break rather than line content.
    pub fn starts_with_break(self, inserted: &str) -> bool {
        inserted.starts_with('\n') || (!self.lf && inserted.starts_with("\r\n"))
    }

    pub fn floor(self, pos: usize) -> usize {
        if pos == self.len_chars() {
            pos
        } else {
            self.prev(pos + 1)
        }
    }

    pub fn ceil(self, pos: usize) -> usize {
        if pos == 0 {
            0
        } else {
            self.next(pos - 1)
        }
    }

    pub fn prev(self, pos: usize) -> usize {
        if self.lf && pos > 0 && self.char(pos - 1) == '\n' {
            pos - 1
        } else {
            graphemes::prev_grapheme_boundary(self.raw, pos)
        }
    }

    pub fn next(self, pos: usize) -> usize {
        if self.lf && self.get_char(pos) == Some('\r') {
            pos + 1
        } else {
            graphemes::next_grapheme_boundary(self.raw, pos)
        }
    }
}

impl<'a> std::ops::Deref for DocumentText<'a> {
    type Target = RopeSlice<'a>;
    fn deref(&self) -> &Self::Target {
        &self.raw
    }
}

/// With no document, use ordinary Unicode segmentation and recognize CRLF.
impl<'a> From<RopeSlice<'a>> for DocumentText<'a> {
    fn from(raw: RopeSlice<'a>) -> Self {
        Self { raw, lf: false }
    }
}
