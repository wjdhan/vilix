//! Text objects that grow a Visual region.
//!
//! When a region is already selected, `aw iw aW iW`, `as is` and `ap ip` do not
//! select the object under the cursor again: they move the end of the
//! region the cursor is on over `count` more objects, forwards if the cursor
//! is at the end of the region and backwards if it is at its start. The
//! other end stays. On a region of one character they select anew, see
//! [`super::objects`], which walks the buffer with the types of this module.
//!
//! Written independently, from observations of the Oracle only: every rule
//! here was fitted to what `nvim --clean` selects, as pinned by the cases of
//! `conformance/cases/visual/grow.toml` and `grow-sentences*.toml`. No
//! source of the Oracle was consulted for this module.

use helix_core::RopeSlice;
use helix_view::document::Mode;

use super::{motions::Classes, text, MotionCx};

/// A region after a Text object grew it.
pub(super) struct Grown {
    /// Where the other end of the region is now.
    pub anchor: usize,
    /// Where the cursor end of the region is now.
    pub head: usize,
    /// The mode the region is in now.
    pub mode: Mode,
    /// The buffer ended before the count did.
    pub failed: bool,
}

/// What the Text object with the last key `kind` (`include` for its `a`
/// form) makes of the region `anchor`–`head` by growing it. `None` if the
/// object does not grow this region but selects anew: the region is one
/// character (for paragraphs: within one line), or the object or the mode
/// is not one this module knows.
pub(super) fn grow(
    cx: &MotionCx,
    anchor: usize,
    head: usize,
    include: bool,
    kind: Option<char>,
) -> Option<Grown> {
    let mode = cx.editor.mode;
    if !matches!(mode, Mode::Visual | Mode::VisualLine)
        || cx.editor.options.selection == "exclusive"
    {
        return None;
    }
    if kind == Some('p') {
        return paragraphs(cx, anchor, head, include);
    }
    if anchor == head {
        return None;
    }
    let backwards = head < anchor;
    let mut grown = Grown {
        anchor,
        head,
        mode,
        failed: false,
    };
    let step: Box<dyn Fn(usize) -> Result<usize, usize> + '_> = match kind? {
        'w' | 'W' => {
            let words = Words {
                stops: Stops(cx.text),
                classes: Classes::new(cx, kind == Some('W')),
            };
            // a region of lines becomes one of characters
            grown.mode = Mode::Visual;
            Box::new(move |head| {
                if backwards {
                    words.back(head, include)
                } else {
                    words.forth(head, include)
                }
            })
        }
        's' => {
            let sentences = Sentences {
                cx,
                stops: Stops(cx.text),
            };
            let head = if backwards {
                sentences.back(head, include)
            } else {
                sentences.forth(head, include)
            };
            return Some(Grown {
                anchor,
                head,
                mode,
                failed: false,
            });
        }
        _ => return None,
    };
    for _ in 0..cx.count {
        match step(grown.head) {
            Ok(pos) => grown.head = pos,
            Err(pos) => {
                grown.head = pos;
                grown.failed = true;
                // a region of lines stays one
                grown.mode = mode;
                break;
            }
        }
    }
    Some(grown)
}

/// `ap ip` on the region `anchor`–`head`, by lines. A region within one line
/// is grown only if it is a region of lines and the object selected anew
/// would start in that line: its paragraph, or the blank lines between two,
/// starts there and takes no blank lines before it. Any other is selected
/// anew, as is that one if the buffer ends before the count does.
fn paragraphs(cx: &MotionCx, anchor: usize, head: usize, include: bool) -> Option<Grown> {
    let text = cx.text;
    let (from, line) = (text::line_of(text, anchor), text::line_of(text, head));
    if from == line {
        // The object is selected anew first: only if that starts in this
        // very line does the region grow instead.
        let anew = super::objects::paragraph(cx, include).ok()?;
        if cx.editor.mode != Mode::VisualLine || anew.lines(text).0 != line {
            return None;
        }
        // all of the count, or the region is selected anew; blank lines
        // need the paragraph after them
        let runs = Runs(cx);
        let mut end = line;
        for _ in 0..cx.count {
            let next = runs.beyond(end, false)?;
            let (last, both) = runs.object(next, include, false);
            if include && !both && runs.is_blank(next) {
                return None;
            }
            end = last;
        }
        return Some(Grown {
            anchor,
            head: text::line_start(text, end),
            mode: cx.editor.mode,
            failed: false,
        });
    }
    let backwards = line < from;
    let mut grown = Grown {
        anchor,
        head,
        mode: cx.editor.mode,
        failed: false,
    };
    for _ in 0..cx.count {
        match paragraph(cx, grown.head, include, backwards) {
            Some(pos) => grown.head = pos,
            None => {
                // at the end of the buffer the cursor still goes to the
                // start of its line
                grown.head = text::line_start(text, text::line_of(text, grown.head));
                grown.failed = true;
                break;
            }
        }
    }
    Some(grown)
}

/// The lines of the buffer as runs: a paragraph, or the blank lines between
/// two. A line that an nroff macro starts begins a paragraph of its own.
#[derive(Clone, Copy)]
pub(super) struct Runs<'a, 'b>(pub(super) &'b MotionCx<'a>);

impl Runs<'_, '_> {
    /// Whether `line` holds nothing but blanks.
    pub(super) fn is_blank(&self, line: usize) -> bool {
        let text = self.0.text;
        (text::line_start(text, line)..text::line_end(text, line))
            .all(|pos| matches!(text.char(pos), ' ' | '\t'))
    }

    /// Whether `line` is the first of its run.
    pub(super) fn starts(&self, line: usize) -> bool {
        line == 0
            || self.is_blank(line - 1) != self.is_blank(line)
            || (!self.is_blank(line) && super::motions::starts_paragraph(self.0, line))
    }

    /// The line after `line`, or before it, if the buffer has one.
    fn beyond(&self, line: usize, backwards: bool) -> Option<usize> {
        if backwards {
            line.checked_sub(1)
        } else {
            Some(line + 1).filter(|&line| line <= text::last_line(self.0.text))
        }
    }

    /// The last line of the run that `line` is in, or its first.
    pub(super) fn end(&self, mut line: usize, backwards: bool) -> usize {
        loop {
            let ends = if backwards {
                self.starts(line)
            } else {
                line == text::last_line(self.0.text) || self.starts(line + 1)
            };
            if ends {
                return line;
            }
            line = if backwards { line - 1 } else { line + 1 };
        }
    }

    /// The far line of the object that starts at `line`: its run for `ip`;
    /// for `ap` also the run beyond it if that is of the other kind, the
    /// blank lines beyond a paragraph or the paragraph beyond blank lines.
    /// With it, whether `ap` found that second run.
    pub(super) fn object(&self, line: usize, include: bool, backwards: bool) -> (usize, bool) {
        let end = self.end(line, backwards);
        if include {
            if let Some(next) = self
                .beyond(end, backwards)
                .filter(|&next| self.is_blank(next) != self.is_blank(line))
            {
                return (self.end(next, backwards), true);
            }
        }
        (end, false)
    }
}

/// `ap ip` from the line of `head`: the start of the last line of the next
/// run of lines, or of the first line of the run before; `ap` takes two
/// runs. `None` if the buffer ends at the line of `head`.
fn paragraph(cx: &MotionCx, head: usize, include: bool, backwards: bool) -> Option<usize> {
    let runs = Runs(cx);
    let line = runs.beyond(text::line_of(cx.text, head), backwards)?;
    let (end, _) = runs.object(line, include, backwards);
    Some(text::line_start(cx.text, end))
}

/// The buffer as a row of stops: every character, and after the last
/// character of each line one more stop that holds no character. An empty
/// line is a single stop.
#[derive(Clone, Copy)]
pub(super) struct Stops<'a>(pub(super) RopeSlice<'a>);

impl Stops<'_> {
    pub(super) fn line(&self, pos: usize) -> usize {
        text::line_of(self.0, pos)
    }

    pub(super) fn line_end(&self, pos: usize) -> usize {
        text::line_end(self.0, self.line(pos))
    }

    pub(super) fn line_start(&self, pos: usize) -> usize {
        text::line_start(self.0, self.line(pos))
    }

    /// The character at `pos`; a stop after a line holds none.
    pub(super) fn char(&self, pos: usize) -> Option<char> {
        (pos < self.line_end(pos)).then(|| self.0.char(pos))
    }

    pub(super) fn is_blank(&self, pos: usize) -> bool {
        matches!(self.char(pos), Some(' ' | '\t'))
    }

    pub(super) fn on_empty_line(&self, pos: usize) -> bool {
        self.line_start(pos) == self.line_end(pos)
    }

    /// Whether `pos` is the stop after the last character of a line that
    /// has characters.
    pub(super) fn after_line(&self, pos: usize) -> bool {
        pos == self.line_end(pos) && pos > self.line_start(pos)
    }

    /// The next stop. `None` at the end of the buffer.
    pub(super) fn next(&self, pos: usize) -> Option<usize> {
        let line = self.line(pos);
        if pos < text::line_end(self.0, line) {
            Some(text::next_char(self.0, pos))
        } else if line < text::last_line(self.0) {
            Some(text::line_start(self.0, line + 1))
        } else {
            None
        }
    }

    /// The stop before. `None` at the start of the buffer.
    pub(super) fn prev(&self, pos: usize) -> Option<usize> {
        let line = self.line(pos);
        if pos > text::line_start(self.0, line) {
            Some(text::prev_char(self.0, pos))
        } else if line > 0 {
            Some(text::line_end(self.0, line - 1))
        } else {
            None
        }
    }

    /// The stop before that is a character or an empty line.
    pub(super) fn prev_on_text(&self, pos: usize) -> Option<usize> {
        let prev = self.prev(pos)?;
        if self.after_line(prev) {
            self.prev(prev)
        } else {
            Some(prev)
        }
    }
}

/// The word objects.
pub(super) struct Words<'a> {
    pub(super) stops: Stops<'a>,
    pub(super) classes: Classes,
}

impl Words<'_> {
    fn line(&self, pos: usize) -> usize {
        self.stops.line(pos)
    }

    fn line_start(&self, pos: usize) -> usize {
        self.stops.line_start(pos)
    }

    /// The class of the character at `pos`: 0 for a blank and for a stop
    /// that holds no character.
    pub(super) fn class(&self, pos: usize) -> u32 {
        self.classes.of(self.stops.char(pos))
    }

    fn on_empty_line(&self, pos: usize) -> bool {
        self.stops.on_empty_line(pos)
    }

    fn after_line(&self, pos: usize) -> bool {
        self.stops.after_line(pos)
    }

    fn next(&self, pos: usize) -> Option<usize> {
        self.stops.next(pos)
    }

    fn prev(&self, pos: usize) -> Option<usize> {
        self.stops.prev(pos)
    }

    /// One object forwards from the end of the region at `head`. What comes
    /// right after the region decides: `aw` takes a word with the blanks
    /// after it, or blanks with the word after them; `iw` takes a word or a
    /// run of blanks.
    pub(super) fn forth(&self, head: usize, include: bool) -> Result<usize, usize> {
        let mut pos = self.next(head).ok_or(head)?;
        if self.after_line(pos) {
            pos = self.next(pos).ok_or(pos)?;
        }
        self.from(pos, include).map(|(end, _)| end)
    }

    /// [`Words::forth`], with whether the object ends before the stop.
    pub(super) fn forth_from(&self, head: usize, include: bool) -> Result<(usize, bool), usize> {
        let mut pos = self.stops.next(head).ok_or(head)?;
        if self.after_line(pos) {
            pos = self.next(pos).ok_or(pos)?;
        }
        self.from(pos, include)
    }

    /// One object that starts at `pos`: where it ends, and whether it ends
    /// before that stop instead of on it, which is then the first of a
    /// line. `Err` with the stop the buffer ended at.
    pub(super) fn from(&self, mut pos: usize, include: bool) -> Result<(usize, bool), usize> {
        let class = self.class(pos);
        if include != (class == 0) {
            // up to the character before the next word, within the line
            let line = self.line(pos);
            let left_line = |pos: usize| self.line(pos) != line || self.after_line(pos);
            let Some(next) = self.next(pos) else {
                // the empty line that ends the buffer
                return Ok((pos, true));
            };
            pos = next;
            if !left_line(pos) {
                let mut stopped = false;
                while class != 0 && self.class(pos) == class {
                    pos = self.next(pos).unwrap_or(pos);
                    if left_line(pos) {
                        stopped = true;
                        break;
                    }
                }
                while !stopped && self.class(pos) == 0 && !self.on_empty_line(pos) {
                    pos = self.next(pos).unwrap_or(pos);
                    if left_line(pos) {
                        break;
                    }
                }
            }
            // The first character of a line stays: the object ends before
            // it.
            if pos > self.line_start(pos) {
                Ok((text::prev_char(self.stops.0, pos), false))
            } else {
                Ok((pos, true))
            }
        } else {
            // up to the end of the word, after the blanks before it; an
            // empty line among the blanks ends the object
            let mut class = class;
            pos = self.next(pos).ok_or(pos)?;
            if class == 0 {
                while self.class(pos) == 0 {
                    if self.on_empty_line(pos) {
                        return Ok((pos, false));
                    }
                    pos = self.next(pos).ok_or(pos)?;
                }
                class = self.class(pos);
            }
            while self.class(pos) == class {
                pos = self.next(pos).ok_or(pos)?;
            }
            Ok((self.prev(pos).unwrap_or(pos), false))
        }
    }

    /// One object backwards from the start of the region at `head`: the
    /// mirror image of [`Words::forth`], decided by what comes right before
    /// the region.
    pub(super) fn back(&self, head: usize, include: bool) -> Result<usize, usize> {
        let mut pos = self.prev(head).ok_or(head)?;
        if self.after_line(pos) {
            pos = self.prev(pos).unwrap_or(pos);
        }
        let class = self.class(pos);
        if include == (class != 0) {
            // back to the end of the word before, within the line, and
            // then to the stop after it
            let step = |pos: &mut usize| match self.prev(*pos) {
                Some(prev) => {
                    let crossed = self.line(prev) != self.line(*pos);
                    *pos = prev;
                    Some(crossed)
                }
                None => None,
            };
            let mut crossed = step(&mut pos).ok_or(pos)?;
            if !crossed && class != 0 {
                while self.class(pos) == class {
                    match step(&mut pos) {
                        Some(true) => {
                            crossed = true;
                            break;
                        }
                        Some(false) => {}
                        // A word that starts the buffer loses its first
                        // character, as in the Oracle.
                        None => return Ok(self.next(pos).unwrap_or(pos)),
                    }
                }
            }
            while !crossed && self.class(pos) == 0 && !self.on_empty_line(pos) {
                match step(&mut pos) {
                    Some(now) => crossed = now,
                    None => break,
                }
            }
            pos = self.next(pos).unwrap_or(pos);
            if self.after_line(pos) {
                pos = self.next(pos).unwrap_or(pos);
            }
            Ok(pos)
        } else {
            // back over the blanks, also of the lines before, to the
            // start of the word before them; an empty line ends the
            // object
            while self.class(pos) == 0 {
                let Some(prev) = self.prev(pos) else {
                    break;
                };
                pos = prev;
                if self.on_empty_line(pos) {
                    break;
                }
            }
            let class = self.class(pos);
            while let Some(prev) = self.prev(pos) {
                if self.line(prev) != self.line(pos) || self.class(prev) != class {
                    break;
                }
                pos = prev;
            }
            Ok(pos)
        }
    }
}

/// The sentence objects. Where a sentence starts is what the Motions `)`
/// and `(` say, and the Oracle's cursor goes there by these Motions: each
/// one leaves the mark `'` where it started.
pub(super) struct Sentences<'a, 'b> {
    pub(super) cx: &'b MotionCx<'a>,
    pub(super) stops: Stops<'a>,
}

impl Sentences<'_, '_> {
    /// Where `)` or `(` goes from `from`, which is where it stays if the
    /// Motion cannot move. Forwards from the last sentence of the buffer
    /// that is the stop after its last character.
    pub(super) fn jump(&self, from: usize, forward: bool) -> usize {
        self.cx.record_jump(from);
        let mut cx = self.cx.clone();
        cx.pos = from;
        cx.count = 1;
        cx.has_count = false;
        match super::motions::boundary(&cx, if forward { ')' } else { '(' }) {
            // the Motion rests on the last character of a line in place
            // of the stop after it
            Some(target) if target.kind == super::MotionKind::Inclusive => {
                self.stops.line_end(target.pos)
            }
            Some(target) => target.pos,
            None => from,
        }
    }

    /// The next stop that is a character or an empty line; at the end of
    /// the buffer the stop after its last character, or `pos`.
    pub(super) fn after(&self, pos: usize) -> usize {
        match self.stops.next(pos) {
            Some(next) if self.stops.after_line(next) => self.stops.next(next).unwrap_or(next),
            Some(next) => next,
            None => pos,
        }
    }

    /// The stop before that is a character or an empty line. `None` at the
    /// start of the buffer.
    pub(super) fn before(&self, pos: usize) -> Option<usize> {
        self.stops.prev_on_text(pos)
    }

    /// The first of the blanks before `pos`, also those of the lines
    /// before; `pos` itself if there is none.
    pub(super) fn first_blank(&self, pos: usize) -> usize {
        let mut first = pos;
        while let Some(prev) = self.before(first) {
            if !self.stops.is_blank(prev) {
                break;
            }
            first = prev;
        }
        first
    }

    /// Whether a character that is no blank is at a stop from `from` up to
    /// but without `to`.
    fn text_between(&self, from: usize, to: usize) -> bool {
        let mut pos = from;
        while pos < to {
            if !self.stops.is_blank(pos) {
                return true;
            }
            let next = self.after(pos);
            if next == pos {
                break;
            }
            pos = next;
        }
        false
    }

    /// `units` objects forwards from `cursor`: sentences and the blanks
    /// between them take turns, a sentence first if `sentence`. The last
    /// stop of the last one.
    pub(super) fn forwards(&self, mut cursor: usize, units: usize, mut sentence: bool) -> usize {
        for unit in 0..units {
            cursor = self.jump(cursor, true);
            if sentence {
                cursor = self.first_blank(cursor);
            }
            if sentence || unit + 1 == units {
                cursor = self.before(cursor).unwrap_or(cursor);
            }
            sentence = !sentence;
        }
        cursor
    }

    /// `count` objects forwards from the end of the region at `head`; `as`
    /// takes a sentence and blanks for each.
    fn forth(&self, head: usize, include: bool) -> usize {
        let next_start = self.jump(head, true);
        self.grow(self.after(head), next_start, head, include)
    }

    /// `count` objects forwards for a region that ends before `next`, with
    /// the cursor at `cursor`. Where the cursor is decides what is first:
    /// at `next`, the sentence that starts there; after text, all of the
    /// sentence it is in; else the blanks from `rest` that lead to the
    /// next sentence.
    pub(super) fn grow(&self, next: usize, cursor: usize, rest: usize, include: bool) -> usize {
        let (cursor, sentence) = if next == cursor {
            (cursor, true)
        } else if self.text_between(next, cursor) {
            (self.jump(cursor, false), true)
        } else {
            (rest, false)
        };
        let units = self.cx.count * if include { 2 } else { 1 };
        self.forwards(cursor, units, sentence)
    }

    /// `count` objects backwards from the start of the region at `head`.
    /// First come the blanks `head` is in or after, or the rest of the
    /// sentence `head` is in.
    fn back(&self, head: usize, include: bool) -> usize {
        let next_start = self.jump(head, true);
        let mut cursor = head;
        let mut blanks = true;
        if self.text_between(self.before(head).unwrap_or(head), next_start) {
            let start = self.jump(next_start, false);
            if start != head {
                // inside a sentence: from the start of the next one, which
                // is looked for anew from the start of this one
                cursor = self.jump(start, true);
                blanks = false;
            }
        }
        let units = self.cx.count * if include { 2 } else { 1 };
        for _ in 0..units {
            if blanks {
                cursor = self.first_blank(cursor);
            }
            // `is` at a sentence with no blanks before it takes the
            // sentence before in their place
            if !blanks || (!include && !self.stops.is_blank(cursor)) {
                cursor = self.jump(cursor, false);
            }
            blanks = !blanks;
        }
        cursor
    }
}
