//! The word, sentence and paragraph Text objects where nothing is selected
//! yet: `iw aw iW aW`, `is as`, `ip ap` after an Operator, and in Visual mode
//! on a region of one character. On a longer region they grow it, see
//! [`super::visual_objects`].
//!
//! Written from observations of the Oracle only: every rule here was fitted
//! to what `nvim --clean` selects, as pinned by the Goldens of
//! `conformance/cases/textobjects/` and `conformance/cases/visual/`. No source
//! of the Oracle was consulted for this module.
//!
//! An object is found as the Oracle's cursor finds it: by walking over the
//! stops of the buffer ([`Stops`]). It can end on the stop after the last
//! character of a line, and it can end *before* the first stop of a line;
//! both show in what an Operator takes and in where a failed object leaves
//! the cursor.

use helix_view::document::Mode;

use super::{
    motions::Classes,
    text,
    visual_objects::{Grown, Runs, Sentences, Stops, Words},
    MotionCx, MotionKind, Region, RegionKind, Target,
};

type Object = Result<Region, usize>;

/// What an object selected.
struct Found {
    /// The first stop of the object.
    start: usize,
    /// The last stop of the object. It is before `start` in the one case
    /// where the Oracle's cursor steps back out of the empty line that ends
    /// the buffer.
    end: usize,
    /// The object ends before `end`, which is the first stop of a line.
    before: bool,
    /// The buffer ended before the count did: `end` is where the cursor got
    /// to.
    failed: bool,
}

impl Found {
    /// What an Operator takes.
    fn region(&self, cx: &MotionCx) -> Object {
        if self.failed {
            return Err(self.end);
        }
        let kind = if self.before {
            MotionKind::Exclusive
        } else {
            MotionKind::Inclusive
        };
        let target = Target {
            pos: self.end,
            kind,
            want_column: None,
            takes_line_break: false,
            failed: false,
        };
        Ok(Region::of_motion(cx.buffer_text(), self.start, &target))
    }

    /// The Visual region of characters. A region of lines stays one if the
    /// object failed.
    fn selected(&self, cx: &MotionCx) -> Grown {
        Grown {
            anchor: self.start,
            head: self.end,
            mode: if self.failed {
                cx.editor.mode
            } else {
                Mode::Visual
            },
            failed: self.failed,
        }
    }
}

/// The object with the last key `kind` (`include` for its `a` form) selected
/// anew in Visual mode: on a region of one character at the cursor, for
/// paragraphs on a region within one line, whose other end is `anchor`.
/// `None` if there is no such object, or the object or the mode is not one
/// this module selects in.
pub(super) fn select(
    cx: &MotionCx,
    anchor: usize,
    include: bool,
    kind: Option<char>,
) -> Option<Grown> {
    if !matches!(cx.editor.mode, Mode::Visual | Mode::VisualLine)
        || cx.editor.options.selection == "exclusive"
    {
        return None;
    }
    match kind? {
        'w' | 'W' => Some(words(cx, include, kind == Some('W'), true).selected(cx)),
        's' => {
            let found = sentences(cx, include);
            if found.start != found.end {
                return Some(found.selected(cx));
            }
            // An object of the one stop it starts on would never get
            // further: the region grows from it by the same count, blanks
            // first, and keeps its other end and its mode.
            let sentences = Sentences {
                cx,
                stops: Stops(cx.text),
            };
            let mut next = cx.pos;
            while sentences.stops.is_blank(next) {
                next = sentences.after(next);
            }
            Some(Grown {
                anchor: cx.pos,
                head: sentences.grow(sentences.after(next), found.end, found.start, include),
                mode: cx.editor.mode,
                failed: false,
            })
        }
        'p' => {
            // lines, downwards; the other end keeps its place in a line
            // it stays in
            let (first, last) = paragraph(cx, include).ok()?.lines(cx.text);
            Some(Grown {
                anchor: if text::line_of(cx.text, anchor) == first {
                    anchor
                } else {
                    text::line_start(cx.text, first)
                },
                head: text::line_start(cx.text, last),
                mode: Mode::VisualLine,
                failed: false,
            })
        }
        _ => None,
    }
}

pub(super) fn word(cx: &MotionCx, include: bool, bigword: bool) -> Object {
    words(cx, include, bigword, false).region(cx)
}

/// `count` words from the one under the cursor. `aw` takes a word with the
/// blanks after it, or blanks with the word after them; `iw` takes a word
/// or a run of blanks.
fn words(cx: &MotionCx, include: bool, bigword: bool, visual: bool) -> Found {
    let words = Words {
        stops: Stops(cx.text),
        classes: Classes::new(cx, bigword),
    };
    let stops = words.stops;
    // the run of characters of one class the cursor is in
    let class = words.class(cx.pos);
    let mut start = cx.pos;
    let line_start = stops.line_start(start);
    while start > line_start && words.class(text::prev_char(cx.text, start)) == class {
        start = text::prev_char(cx.text, start);
    }
    let mut found = Found {
        start,
        end: start,
        before: false,
        failed: false,
    };
    match words.from(start, include) {
        // The first object never ends before a line: the cursor steps back
        // over the line break, and out of an empty line that ends the buffer.
        Ok((end, true)) => found.end = stops.prev_on_text(end).unwrap_or(end),
        Ok((end, false)) => found.end = end,
        Err(pos) => {
            // nothing is selected: a Visual region stays at the cursor
            found.start = cx.pos;
            found.end = pos;
            found.failed = true;
            return found;
        }
    }
    for _ in 1..cx.count {
        let next = if visual && found.end < found.start {
            words.back(found.end, include).map(|end| (end, false))
        } else {
            words.forth_from(found.end, include)
        };
        match next {
            Ok((end, before)) => {
                found.end = end;
                found.before = before;
            }
            Err(pos) => {
                found.end = pos;
                found.failed = true;
                return found;
            }
        }
    }
    // A word that got no blanks after it takes the ones before it, but
    // not the indent.
    if include && class != 0 && !found.before && words.class(found.end) != 0 {
        let mut first = start;
        while first > line_start && words.class(text::prev_char(cx.text, first)) == 0 {
            first = text::prev_char(cx.text, first);
        }
        if first > line_start {
            found.start = first;
        }
    }
    found
}

pub(super) fn sentence(cx: &MotionCx, include: bool) -> Object {
    let found = sentences(cx, include);
    // An Operator takes up to the next character, by the rules of a
    // Motion that ends before it.
    let sentences = Sentences {
        cx,
        stops: Stops(cx.text),
    };
    let next = sentences.after(found.end);
    if next == found.end {
        found
    } else {
        Found {
            end: next,
            before: true,
            ..found
        }
    }
    .region(cx)
}

/// `count` sentences from the one under the cursor. Sentences and the
/// blanks between them take turns: `is` takes `count` of them, `as` a
/// sentence and blanks for each. On blanks that lead to a sentence the
/// object starts with them.
fn sentences(cx: &MotionCx, include: bool) -> Found {
    let sentences = Sentences {
        cx,
        stops: Stops(cx.text),
    };
    let stops = sentences.stops;
    let next_start = sentences.jump(cx.pos, true);
    let mut after_blanks = cx.pos;
    while stops.is_blank(after_blanks) {
        after_blanks = sentences.after(after_blanks);
    }
    let on_blanks = after_blanks == next_start;
    let mut start = if on_blanks {
        sentences.first_blank(cx.pos)
    } else {
        sentences.jump(next_start, false)
    };
    let units = if include {
        cx.count * 2
    } else {
        cx.count - usize::from(on_blanks)
    };
    let mut end = if units > 0 {
        sentences.forwards(if on_blanks { next_start } else { start }, units, true)
    } else {
        sentences.before(next_start).unwrap_or(next_start)
    };
    if include {
        if on_blanks {
            // the blanks before the sentences are taken: none after them
            end = sentences.first_blank(end);
            if stops.is_blank(end) {
                end = sentences.before(end).unwrap_or(end);
            }
        } else if !stops.is_blank(end) {
            // no blanks after the sentences: the ones before them
            start = sentences.first_blank(start);
        }
    }
    Found {
        start,
        end,
        before: false,
        failed: false,
    }
}

/// `count` paragraphs from the one the cursor is in, as whole lines. A
/// paragraph and the blank lines between two take turns: `ip` takes `count`
/// of them, `ap` a paragraph with the blank lines after it, or blank lines
/// with the paragraph after them, for each. Nothing is taken if the buffer
/// ends before the count does.
pub(super) fn paragraph(cx: &MotionCx, include: bool) -> Object {
    let runs = Runs(cx);
    let last = text::last_line(cx.text);
    let first = runs.end(text::line_of(cx.text, cx.pos), true);
    let on_blanks = runs.is_blank(first);
    let (mut start, mut end) = (first, first);
    let mut complete = true;
    for unit in 0..cx.count {
        let line = if unit == 0 { first } else { end + 1 };
        if line > last {
            return Err(cx.pos);
        }
        (end, complete) = runs.object(line, include, false);
        // blank lines need the paragraph after them
        if include && !complete && runs.is_blank(line) {
            return Err(cx.pos);
        }
    }
    // A paragraph that got no blank lines after it takes the ones before
    // it.
    if include && !on_blanks && !complete && start > 0 && runs.is_blank(start - 1) {
        start = runs.end(start - 1, true);
    }
    Ok(Region {
        kind: RegionKind::Linewise,
        start: text::line_start(cx.text, start),
        end: text::line_start(cx.text, end),
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    })
}
