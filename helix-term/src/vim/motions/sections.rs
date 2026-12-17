//! Motions over sentences, paragraphs and sections: `( ) { } [[ ]] [] ][`.
//!
//! All of them read the text only. A paragraph starts at an empty line, a
//! section at a line that starts with `{` (or ends at one that starts with
//! `}`); the nroff macros the Oracle knows start them as well.

use super::{settle, target, Run, Step, Walker};
use crate::vim::{text, Bindings, Motion, MotionCx, MotionKind, Target};

pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        (")", "Next sentence"),
        ("(", "Previous sentence"),
        ("}", "Next paragraph"),
        ("{", "Previous paragraph"),
        ("[[", "Previous section start"),
        ("[]", "Previous section end"),
        ("]]", "Next section start"),
        ("][", "Next section end"),
    ]);
    let motions: &[(&str, Run)] = &[
        (")", |cx| sentence(cx, true)),
        ("(", |cx| sentence(cx, false)),
        ("}", |cx| paragraph(cx, true)),
        ("{", |cx| paragraph(cx, false)),
        ("]]", |cx| section(cx, true, '{')),
        ("][", |cx| section(cx, true, '}')),
        ("[[", |cx| section(cx, false, '{')),
        ("[]", |cx| section(cx, false, '}')),
    ];
    for (keys, run) in motions {
        bindings.motion(keys, Motion::new(*run));
    }
}

/// The nroff macros that start a paragraph and a section: the Oracle's
/// values of `paragraphs` and `sections`, two characters each.
const PARAGRAPH_MACROS: &str = "IPLPPPQPP TPHPLIPpLpItpplpipbp";
const SECTION_MACROS: &str = "SHNHH HUnhsh";

/// Whether the text after a `.` in column 0 is one of `macros`. A blank in
/// a macro name also matches the end of the line.
fn is_macro(macros: &str, after_dot: &[char]) -> bool {
    let at = |index: usize| after_dot.get(index).copied().unwrap_or('\0');
    let names: Vec<char> = macros.chars().collect();
    names.chunks(2).any(|name| {
        let first = name[0];
        let second = name.get(1).copied().unwrap_or('\0');
        (first == at(0) || (first == ' ' && matches!(at(0), '\0' | ' ')))
            && (second == at(1)
                || (matches!(second, '\0' | ' ') && (at(0) == '\0' || matches!(at(1), '\0' | ' '))))
    })
}

/// Whether `line` starts a paragraph: an empty line, or one that an nroff
/// macro or a form feed starts.
pub(in crate::vim) fn starts_paragraph(cx: &MotionCx, line: usize) -> bool {
    starts(cx, line, None, false)
}

/// Whether `line` starts a paragraph (`what` is `None`: an empty line) or a
/// section (a line that starts with `what`; with `both` also with `}`).
fn starts(cx: &MotionCx, line: usize, what: Option<char>, both: bool) -> bool {
    let start = text::line_start(cx.buffer_text(), line);
    let end = text::line_end(cx.buffer_text(), line);
    let chars: Vec<char> = cx.text.slice(start..end).chars().take(3).collect();
    match chars.first().copied() {
        None => what.is_none(),
        Some('\x0c') => true,
        Some('}') if both => true,
        Some('.') => {
            is_macro(SECTION_MACROS, &chars[1..])
                || (what.is_none() && is_macro(PARAGRAPH_MACROS, &chars[1..]))
        }
        first => first == what,
    }
}

const SENTENCE_END: &str = ".!?";
const AFTER_SENTENCE_END: &str = ")]\"'";

fn is_in(set: &str, c: Option<char>) -> bool {
    c.is_some_and(|c| set.contains(c))
}

/// `)` and `(`: `count` sentences forward or backward. A sentence ends at
/// `.`, `!` or `?` followed by the end of the line or a blank, with any of
/// `)]"'` between; paragraph and section starts end one too.
pub(super) fn sentence(cx: &MotionCx, forward: bool) -> Option<Target> {
    let mut pos = Walker::new(cx);
    let step = |walker: &mut Walker| {
        if forward {
            walker.forward_over_line_end()
        } else {
            walker.backward_over_line_end()
        }
    };
    let mut noskip = false;
    for remaining in (0..cx.count).rev() {
        'found: {
            if pos.char().is_none() {
                // on an empty line: to the next line that is not
                while step(&mut pos) != Step::Stuck && pos.char().is_none() {}
                if forward {
                    break 'found;
                }
            } else if forward && pos.column() == 0 && starts(cx, pos.line(), None, false) {
                // on the start of a paragraph or section: the next line
                if pos.line() == text::last_line(cx.buffer_text()) {
                    return None;
                }
                pos.pos = text::line_start(cx.buffer_text(), pos.line() + 1);
                break 'found;
            } else if !forward {
                pos.backward_over_line_end();
            }

            // back to the last character that is no blank and no punctuation
            let mut found_dot = false;
            while let Some(c) = pos.char() {
                if !(matches!(c, ' ' | '\t')
                    || SENTENCE_END.contains(c)
                    || AFTER_SENTENCE_END.contains(c))
                {
                    break;
                }
                let mut before = pos;
                if before.backward_over_line_end() == Step::Stuck
                    || (before.on_empty_line() && forward)
                    || found_dot
                {
                    break;
                }
                if SENTENCE_END.contains(c) {
                    found_dot = true;
                }
                if AFTER_SENTENCE_END.contains(c)
                    && !is_in(SENTENCE_END, before.char())
                    && !is_in(AFTER_SENTENCE_END, before.char())
                {
                    break;
                }
                pos.backward_over_line_end();
            }

            // the end of the sentence
            let start_line = pos.line();
            loop {
                let c = pos.char();
                if c.is_none() || (pos.column() == 0 && starts(cx, pos.line(), None, false)) {
                    if !forward && pos.line() != start_line {
                        pos.pos = text::line_start(cx.buffer_text(), pos.line() + 1);
                    }
                    break;
                }
                if is_in(SENTENCE_END, c) {
                    let mut after = pos;
                    let mut stuck;
                    loop {
                        stuck = after.forward() == Step::Stuck;
                        if stuck || !is_in(AFTER_SENTENCE_END, after.char()) {
                            break;
                        }
                    }
                    if stuck || matches!(after.char(), None | Some(' ' | '\t')) {
                        pos = after;
                        if pos.char().is_none() {
                            pos.forward();
                        }
                        break;
                    }
                }
                if step(&mut pos) == Step::Stuck {
                    if remaining > 0 {
                        return None;
                    }
                    noskip = true;
                    break;
                }
            }
        }
        // the blanks before the next sentence
        while !noskip && matches!(pos.char(), Some(' ' | '\t')) {
            if pos.forward_over_line_end() == Step::Stuck {
                break;
            }
        }
    }
    Some(settle(cx, pos.pos, MotionKind::Exclusive))
}

/// The line `count` paragraph or section starts away from the cursor. If
/// the buffer ends before the last one, its first or last line.
fn boundary(cx: &MotionCx, forward: bool, what: Option<char>, both: bool) -> Option<usize> {
    let last = text::last_line(cx.buffer_text());
    let mut line = text::line_of(cx.buffer_text(), cx.pos);
    for remaining in (0..cx.count).rev() {
        // lines without text right at the start are passed over
        let mut seen_text = false;
        let mut first = true;
        loop {
            if !text::is_empty_line(cx.buffer_text(), line) {
                seen_text = true;
            }
            if !first && seen_text && starts(cx, line, what, both) {
                break;
            }
            if first {
                // a closed fold the step starts in is left as one line
                if let Some((start, end)) = crate::vim::fold::closed_at(cx.editor, line) {
                    line = if forward { end } else { start };
                }
            }
            first = false;
            if (forward && line == last) || (!forward && line == 0) {
                if remaining > 0 {
                    return None;
                }
                break;
            }
            line = if forward { line + 1 } else { line - 1 };
        }
    }
    Some(line)
}

/// Where a paragraph or section Motion ends in `line`: in its first column,
/// or on the last character of the last line of the buffer, which the
/// Motion then includes.
fn in_boundary(cx: &MotionCx, line: usize, forward: bool, at_end: bool) -> Target {
    let start = text::line_start(cx.buffer_text(), line);
    if forward
        && at_end
        && line == text::last_line(cx.buffer_text())
        && !text::is_empty_line(cx.buffer_text(), line)
    {
        target(
            text::line_last_char(cx.buffer_text(), line),
            MotionKind::Inclusive,
        )
    } else {
        target(start, MotionKind::Exclusive)
    }
}

/// The line of the section start before the cursor, as `[[` finds it: the
/// first line if there is none.
pub(in crate::vim) fn section_start(cx: &MotionCx) -> usize {
    let one = MotionCx {
        count: 1,
        ..cx.clone()
    };
    boundary(&one, false, Some('{'), false).unwrap_or(0)
}

/// `}` and `{`: `count` paragraphs forward or backward.
pub(super) fn paragraph(cx: &MotionCx, forward: bool) -> Option<Target> {
    let line = boundary(cx, forward, None, false)?;
    Some(in_boundary(cx, line, forward, true))
}

/// `]]` `[[` (`what` is `{`) and `][` `[]` (`}`): `count` sections forward
/// or backward.
fn section(cx: &MotionCx, forward: bool, what: char) -> Option<Target> {
    // `]]` after an Operator also stops at a `}` in the first column
    let both = cx.operator && forward && what == '{';
    let mut line = boundary(cx, forward, Some(what), both)?;
    if both
        && cx.text.get_char(text::line_start(cx.buffer_text(), line)) == Some('}')
        && line < text::last_line(cx.buffer_text())
    {
        // the line of the `}` is taken too
        line += 1;
    }
    let found = in_boundary(cx, line, forward, what != '}');
    if cx.operator {
        Some(found)
    } else {
        Some(target(
            text::first_nonblank(cx.buffer_text(), line),
            MotionKind::Exclusive,
        ))
    }
}
