//! Family `motions` (ticket 07): the cursor Motions.
//!
//! Every Motion is a function from the cursor to where it ends
//! ([`Target`]), the same in Normal mode and after an Operator. The rules
//! are the Oracle's and all textual: no Motion here asks tree-sitter.
//!
//! - [`lines`]: characters, columns and lines (`h l j k 0 ^ $ | gg G` …)
//! - [`words`]: `w b e ge` and their WORD forms, by `iskeyword`
//! - [`find`]: `f F t T ; ,`
//! - [`sections`]: sentences, paragraphs and sections (`( ) { } [[ ]]` …)
//! - [`brackets`]: `%` and the unmatched-bracket Motions (`[( ]} [# ]/ ]m` …)
//! - [`screen`]: the window and its screen lines (`H M L gj gk g0 g$ gm` …)

mod brackets;
mod find;
mod lines;
mod screen;
mod sections;
mod words;

pub(super) use sections::starts_paragraph;
pub(super) use words::Classes;

use helix_core::DocumentText;
use helix_view::options::{Opt, Value};

use super::{text, Bindings, MotionCx, MotionKind, Target};

pub use find::Find;

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    lines::register(bindings);
    words::register(bindings);
    find::register(bindings);
    sections::register(bindings);
    brackets::register(bindings);
    screen::register(bindings);
}

type Run = fn(&MotionCx) -> Option<Target>;

/// Where the sentence or paragraph Motion `key`, one of `( ) { }`, ends:
/// the marks of those names are these positions.
pub(super) fn boundary(cx: &MotionCx, key: char) -> Option<Target> {
    match key {
        '(' | ')' => sections::sentence(cx, key == ')'),
        _ => sections::paragraph(cx, key == '}'),
    }
}
/// What the search family (`*`, `gd`) shares with the Motions: the class of
/// a character as words see it, the line where the section of the cursor
/// starts, and the `}` that ends the block a position is in.
pub(super) use {
    brackets::{block_end, closing},
    sections::section_start,
    words::{classifier, classifier_of},
};

fn target(pos: usize, kind: MotionKind) -> Target {
    Target {
        pos,
        kind,
        want_column: None,
        takes_line_break: false,
        failed: false,
    }
}

/// The value in effect of a string option.
fn option(cx: &MotionCx, opt: Opt) -> String {
    match cx.editor.option(opt) {
        Value::String(value) => value,
        _ => String::new(),
    }
}

/// The value in effect of a boolean option.
fn flag(cx: &MotionCx, opt: Opt) -> bool {
    cx.editor.option(opt) == Value::Bool(true)
}

/// The value in effect of a number option, negative values as 0.
fn number(cx: &MotionCx, opt: Opt) -> usize {
    match cx.editor.option(opt) {
        Value::Number(value) => value.max(0) as usize,
        _ => 0,
    }
}

/// Where a Motion that goes to a line and no column ends: in the column
/// vertical Motions aim for, or with `startofline` on the first character
/// of the line that is not a blank.
fn in_line(cx: &MotionCx, line: usize) -> Target {
    if flag(cx, Opt::Startofline) {
        target(
            text::first_nonblank(cx.buffer_text(), line),
            MotionKind::Linewise,
        )
    } else {
        Target {
            want_column: Some(cx.want_column),
            ..target(in_wanted_column(cx, line), MotionKind::Linewise)
        }
    }
}

/// The position in `line` of the column vertical Motions aim for. Where
/// the cursor can rest after the last character, a line that is too short
/// puts it there: in Visual mode always, with `virtualedit` unless the
/// cursor aims for the end of the line.
fn in_wanted_column(cx: &MotionCx, line: usize) -> usize {
    let past_end = if cx.editor.mode.is_visual() {
        cx.editor.options.selection != "old"
    } else {
        cx.virtual_space != crate::vim::VirtualSpace::None && cx.want_column != usize::MAX
    };
    text::at_wanted_column(
        cx.buffer_text(),
        line,
        cx.want_column,
        cx.tab_width,
        past_end,
    )
}

/// `count` lines below `line`, as far as the buffer goes, where the lines
/// of a closed fold count as one line: the first of them. `None` if `line`
/// is the last one and lines below it were asked for.
fn lines_down(cx: &MotionCx, line: usize, count: usize) -> Option<usize> {
    let last = text::last_line(cx.buffer_text());
    let closed = |line: usize| crate::vim::fold::closed_at(cx.editor, line);
    let mut at = line;
    for step in 0..count {
        let end = closed(at).map_or(at, |(_, end)| end);
        if end >= last {
            if step == 0 {
                return None;
            }
            break;
        }
        at = end + 1;
    }
    if at == line {
        return Some(line);
    }
    Some(closed(at).map_or(at, |(start, _)| start))
}

/// `count` lines above `line`, as far as the buffer goes, where the lines
/// of a closed fold count as one line: the first of them. `None` if `line`
/// is the first one.
fn lines_up(cx: &MotionCx, line: usize, count: usize) -> Option<usize> {
    let start_of =
        |line: usize| crate::vim::fold::closed_at(cx.editor, line).map_or(line, |(start, _)| start);
    let mut at = start_of(line);
    if at == 0 {
        return None;
    }
    for _ in 0..count {
        if at == 0 {
            break;
        }
        at = start_of(at - 1);
    }
    Some(at)
}

/// A Motion that ended at `pos`, which may be the position after the last
/// character of a line: there the cursor rests on that character and the
/// Motion includes it.
fn settle(cx: &MotionCx, pos: usize, kind: MotionKind) -> Target {
    let line = text::line_of(cx.buffer_text(), pos);
    if pos == text::line_end(cx.buffer_text(), line)
        && !text::is_empty_line(cx.buffer_text(), line)
        && cx.virtual_space == super::VirtualSpace::None
    {
        target(
            text::line_last_char(cx.buffer_text(), line),
            MotionKind::Inclusive,
        )
    } else {
        target(pos, kind)
    }
}

/// What a step of a [`Walker`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Moved to a character of the same line.
    Moved,
    /// Moved to the position after the last character of the line.
    LineEnd,
    /// Moved to another line.
    LineChanged,
    /// Could not move: the buffer ends here.
    Stuck,
}

/// A position that walks the buffer as vim's cursor does inside a Motion: it
/// also stops on the position after the last character of each line.
#[derive(Clone, Copy)]
struct Walker<'a> {
    text: DocumentText<'a>,
    pos: usize,
}

impl<'a> Walker<'a> {
    fn new(cx: &MotionCx<'a>) -> Self {
        Walker {
            text: cx.buffer_text(),
            pos: cx.pos,
        }
    }

    fn line(&self) -> usize {
        text::line_of(self.text, self.pos)
    }

    fn column(&self) -> usize {
        self.pos - text::line_start(self.text, self.line())
    }

    fn at_line_end(&self) -> bool {
        self.pos >= text::line_end(self.text, self.line())
    }

    fn on_empty_line(&self) -> bool {
        text::is_empty_line(self.text, self.line())
    }

    /// The character under the walker, `None` after the last one of a line.
    fn char(&self) -> Option<char> {
        (!self.at_line_end()).then(|| self.text.char(self.pos))
    }

    fn forward(&mut self) -> Step {
        let line = self.line();
        if !self.at_line_end() {
            self.pos = text::next_char(self.text, self.pos);
            if self.at_line_end() {
                Step::LineEnd
            } else {
                Step::Moved
            }
        } else if line < text::last_line(self.text) {
            self.pos = text::line_start(self.text, line + 1);
            Step::LineChanged
        } else {
            Step::Stuck
        }
    }

    fn backward(&mut self) -> Step {
        let line = self.line();
        if self.pos > text::line_start(self.text, line) {
            self.pos = text::prev_char(self.text, self.pos);
            Step::Moved
        } else if line > 0 {
            self.pos = text::line_end(self.text, line - 1);
            Step::LineChanged
        } else {
            Step::Stuck
        }
    }

    /// A step forward that does not rest after the last character of a
    /// line with characters.
    fn forward_over_line_end(&mut self) -> Step {
        match self.forward() {
            Step::LineEnd => self.forward(),
            step => step,
        }
    }

    /// A step backward that does not rest after the last character of a
    /// line with characters.
    fn backward_over_line_end(&mut self) -> Step {
        match self.backward() {
            Step::LineChanged if !self.on_empty_line() => self.backward(),
            step => step,
        }
    }
}
