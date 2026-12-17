//! The character searches `f F t T` and their repeats `;` and `,`.

use super::Run;
use crate::vim::{text, Arg, Bindings, Motion, MotionCx, MotionKind, Target};

pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("f", "Find character forward"),
        ("F", "Find character backward"),
        ("t", "Before next character"),
        ("T", "After previous character"),
        (";", "Repeat character find"),
        (",", "Reverse character find"),
    ]);
    let searches: &[(&str, Run)] = &[
        ("f", |cx| search(cx, true, false)),
        ("F", |cx| search(cx, false, false)),
        ("t", |cx| search(cx, true, true)),
        ("T", |cx| search(cx, false, true)),
    ];
    for (keys, run) in searches {
        bindings.motion(
            keys,
            Motion {
                run: *run,
                arg: Arg::Digraph,
                jump: false,
            },
        );
    }
    bindings.motion(";", Motion::new(|cx| repeat(cx, false)));
    bindings.motion(",", Motion::new(|cx| repeat(cx, true)));
}

/// A character search, as `;` and `,` repeat it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Find {
    char: char,
    forward: bool,
    /// `t` and `T`: the cursor stops one character before the one found.
    till: bool,
}

fn search(cx: &MotionCx, forward: bool, till: bool) -> Option<Target> {
    let find = Find {
        char: cx.arg?,
        forward,
        till,
    };
    // remembered even if the character is not found
    cx.last_find.set(Some(find));
    run(cx, find, false)
}

/// `;` repeats the last search, `,` in the other direction.
fn repeat(cx: &MotionCx, reverse: bool) -> Option<Target> {
    let find = cx.last_find.get()?;
    let find = Find {
        forward: find.forward != reverse,
        ..find
    };
    run(cx, find, true)
}

/// Searches the line of the cursor for the `count`th occurrence.
fn run(cx: &MotionCx, find: Find, repeated: bool) -> Option<Target> {
    let line = text::line_of(cx.buffer_text(), cx.pos);
    let (start, end) = (
        text::line_start(cx.buffer_text(), line),
        text::line_end(cx.buffer_text(), line),
    );
    let mut pos = cx.pos;
    // A repeated `t` would find the character it already stands before:
    // that one is passed over, unless a count says which one is meant.
    let mut accept = !(repeated && find.till && cx.count == 1);
    for _ in 0..cx.count {
        loop {
            if find.forward {
                pos = text::next_char(cx.buffer_text(), pos);
                if pos >= end {
                    return None;
                }
            } else {
                if pos == start {
                    return None;
                }
                pos = text::prev_char(cx.buffer_text(), pos);
            }
            if cx.text.char(pos) == find.char && accept {
                break;
            }
            accept = true;
        }
    }
    let (pos, kind) = match (find.forward, find.till) {
        (true, false) => (pos, MotionKind::Inclusive),
        (true, true) => (
            text::prev_char(cx.buffer_text(), pos),
            MotionKind::Inclusive,
        ),
        (false, false) => (pos, MotionKind::Exclusive),
        (false, true) => (
            text::next_char(cx.buffer_text(), pos),
            MotionKind::Exclusive,
        ),
    };
    Some(super::target(pos, kind))
}
