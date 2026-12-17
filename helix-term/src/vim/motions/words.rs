//! The word Motions `w b e ge` and their WORD forms `W B E gE`.
//!
//! A word is a run of characters of one class: keyword characters as
//! `iskeyword` names them, other characters that are not blank, or one of
//! the scripts that are words of their own. An empty line is a word too. A
//! WORD is any run of characters that are not blank.

use helix_view::options::Opt;

use super::{option, settle, target, Run, Step, Walker};
use crate::vim::{text, Bindings, Motion, MotionCx, MotionKind, Target};

pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("w", "Next word"),
        ("<S-Right>", "Next word"),
        ("W", "Next WORD"),
        ("<C-Right>", "Next WORD"),
        ("b", "Previous word"),
        ("<S-Left>", "Previous word"),
        ("B", "Previous WORD"),
        ("<C-Left>", "Previous WORD"),
        ("e", "Word end"),
        ("E", "WORD end"),
        ("ge", "Previous word end"),
        ("gE", "Previous WORD end"),
    ]);
    let motions: &[(&str, Run)] = &[
        ("w", |cx| forward(cx, false)),
        ("<S-Right>", |cx| forward(cx, false)),
        ("W", |cx| forward(cx, true)),
        ("<C-Right>", |cx| forward(cx, true)),
        ("b", |cx| backward(cx, false)),
        ("<S-Left>", |cx| backward(cx, false)),
        ("B", |cx| backward(cx, true)),
        ("<C-Left>", |cx| backward(cx, true)),
        ("e", |cx| end(cx, false, false)),
        ("E", |cx| end(cx, true, false)),
        ("ge", |cx| backward_end(cx, false)),
        ("gE", |cx| backward_end(cx, true)),
    ];
    for (keys, run) in motions {
        bindings.motion(keys, Motion::new(*run));
    }
}

/// The class of a character under the value of `iskeyword` in effect: 0 for
/// a blank, 1 for punctuation, 2 for a keyword character, more for a script
/// that is a word of its own.
pub(in crate::vim) fn classifier(cx: &MotionCx) -> impl Fn(char) -> u32 {
    classifier_of(cx.editor)
}

/// [`classifier`] for what is no Motion.
pub(in crate::vim) fn classifier_of(editor: &helix_view::Editor) -> impl Fn(char) -> u32 {
    let keyword = Keyword::parse(&match editor.option(Opt::Iskeyword) {
        helix_view::options::Value::String(value) => value,
        _ => String::new(),
    });
    move |c| class_of(c, &keyword)
}

/// The characters below U+0100 that `iskeyword` names.
struct Keyword([bool; 256]);

impl Keyword {
    fn parse(value: &str) -> Keyword {
        Keyword(helix_core::vim_pattern::keyword_table(value))
    }
}

/// Ranges of characters and the class of each, for the characters from
/// U+0100: 0 for a blank, 1 for punctuation, a larger number for a script
/// that is a word of its own. As in the Oracle (`utf_class`).
// Contiguous ranges with a non-keyword class, measured with Neovim 0.11's
// `charclass(nr2char(n))` for Unicode scalar values n >= 256.
const CLASSES: &[(u32, u32, u32)] = &[
    (0x37e, 0x37e, 1),
    (0x387, 0x387, 1),
    (0x55a, 0x55f, 1),
    (0x589, 0x589, 1),
    (0x5be, 0x5be, 1),
    (0x5c0, 0x5c0, 1),
    (0x5c3, 0x5c3, 1),
    (0x5f3, 0x5f4, 1),
    (0x60c, 0x60c, 1),
    (0x61b, 0x61b, 1),
    (0x61f, 0x61f, 1),
    (0x66a, 0x66d, 1),
    (0x6d4, 0x6d4, 1),
    (0x700, 0x70d, 1),
    (0x964, 0x965, 1),
    (0x970, 0x970, 1),
    (0xdf4, 0xdf4, 1),
    (0xe4f, 0xe4f, 1),
    (0xe5a, 0xe5b, 1),
    (0xf04, 0xf12, 1),
    (0xf3a, 0xf3d, 1),
    (0xf85, 0xf85, 1),
    (0x104a, 0x104f, 1),
    (0x10fb, 0x10fb, 1),
    (0x1361, 0x1368, 1),
    (0x166d, 0x166e, 1),
    (0x1680, 0x1680, 0),
    (0x169b, 0x169c, 1),
    (0x16eb, 0x16ed, 1),
    (0x1735, 0x1736, 1),
    (0x17d4, 0x17dc, 1),
    (0x1800, 0x180a, 1),
    (0x2000, 0x200b, 0),
    (0x200c, 0x2027, 1),
    (0x2028, 0x2029, 0),
    (0x202a, 0x202e, 1),
    (0x202f, 0x202f, 0),
    (0x2030, 0x203b, 1),
    (0x203c, 0x203c, 3),
    (0x203d, 0x2048, 1),
    (0x2049, 0x2049, 3),
    (0x204a, 0x205e, 1),
    (0x205f, 0x205f, 0),
    (0x2060, 0x206f, 1),
    (0x2070, 0x207f, 8304),
    (0x2080, 0x2094, 8320),
    (0x20a0, 0x2121, 1),
    (0x2122, 0x2122, 3),
    (0x2123, 0x2138, 1),
    (0x2139, 0x2139, 3),
    (0x213a, 0x2193, 1),
    (0x2194, 0x2199, 3),
    (0x219a, 0x21a8, 1),
    (0x21a9, 0x21aa, 3),
    (0x21ab, 0x2319, 1),
    (0x231a, 0x231b, 3),
    (0x231c, 0x2327, 1),
    (0x2328, 0x2328, 3),
    (0x2329, 0x2387, 1),
    (0x2388, 0x2388, 3),
    (0x2389, 0x23ce, 1),
    (0x23cf, 0x23cf, 3),
    (0x23d0, 0x23e8, 1),
    (0x23e9, 0x23f3, 3),
    (0x23f4, 0x23f7, 1),
    (0x23f8, 0x23fa, 3),
    (0x23fb, 0x24c1, 1),
    (0x24c2, 0x24c2, 3),
    (0x24c3, 0x25a9, 1),
    (0x25aa, 0x25ab, 3),
    (0x25ac, 0x25b5, 1),
    (0x25b6, 0x25b6, 3),
    (0x25b7, 0x25bf, 1),
    (0x25c0, 0x25c0, 3),
    (0x25c1, 0x25fa, 1),
    (0x25fb, 0x25fe, 3),
    (0x25ff, 0x25ff, 1),
    (0x2600, 0x2605, 3),
    (0x2606, 0x2606, 1),
    (0x2607, 0x2612, 3),
    (0x2613, 0x2613, 1),
    (0x2614, 0x2685, 3),
    (0x2686, 0x268f, 1),
    (0x2690, 0x2705, 3),
    (0x2706, 0x2707, 1),
    (0x2708, 0x2712, 3),
    (0x2713, 0x2713, 1),
    (0x2714, 0x2714, 3),
    (0x2715, 0x2715, 1),
    (0x2716, 0x2716, 3),
    (0x2717, 0x271c, 1),
    (0x271d, 0x271d, 3),
    (0x271e, 0x2720, 1),
    (0x2721, 0x2721, 3),
    (0x2722, 0x2727, 1),
    (0x2728, 0x2728, 3),
    (0x2729, 0x2732, 1),
    (0x2733, 0x2734, 3),
    (0x2735, 0x2743, 1),
    (0x2744, 0x2744, 3),
    (0x2745, 0x2746, 1),
    (0x2747, 0x2747, 3),
    (0x2748, 0x274b, 1),
    (0x274c, 0x274c, 3),
    (0x274d, 0x274d, 1),
    (0x274e, 0x274e, 3),
    (0x274f, 0x2752, 1),
    (0x2753, 0x2755, 3),
    (0x2756, 0x2756, 1),
    (0x2757, 0x2757, 3),
    (0x2758, 0x2762, 1),
    (0x2763, 0x2767, 3),
    (0x2768, 0x2794, 1),
    (0x2795, 0x2797, 3),
    (0x2798, 0x27a0, 1),
    (0x27a1, 0x27a1, 3),
    (0x27a2, 0x27af, 1),
    (0x27b0, 0x27b0, 3),
    (0x27b1, 0x27be, 1),
    (0x27bf, 0x27bf, 3),
    (0x27c0, 0x27ff, 1),
    (0x2800, 0x28ff, 10240),
    (0x2900, 0x2933, 1),
    (0x2934, 0x2935, 3),
    (0x2936, 0x2998, 1),
    (0x29d8, 0x29db, 1),
    (0x29fc, 0x29fd, 1),
    (0x2b05, 0x2b07, 3),
    (0x2b1b, 0x2b1c, 3),
    (0x2b50, 0x2b50, 3),
    (0x2b55, 0x2b55, 3),
    (0x2e00, 0x2e7f, 1),
    (0x3000, 0x3000, 0),
    (0x3001, 0x3020, 1),
    (0x3030, 0x3030, 3),
    (0x303d, 0x303d, 3),
    (0x3040, 0x309f, 12352),
    (0x30a0, 0x30ff, 12448),
    (0x3297, 0x3297, 3),
    (0x3299, 0x3299, 3),
    (0x3300, 0x9fff, 19968),
    (0xac00, 0xd7a3, 44032),
    (0xf900, 0xfaff, 19968),
    (0xfd3e, 0xfd3f, 1),
    (0xfe30, 0xfe6b, 1),
    (0xff00, 0xff0f, 1),
    (0xff1a, 0xff20, 1),
    (0xff3b, 0xff40, 1),
    (0xff5b, 0xff65, 1),
    (0x1d000, 0x1d24f, 1),
    (0x1d400, 0x1d7ff, 1),
    (0x1f000, 0x1f02b, 3),
    (0x1f02c, 0x1f02f, 1),
    (0x1f030, 0x1f093, 3),
    (0x1f094, 0x1f09f, 1),
    (0x1f0a0, 0x1f0ae, 3),
    (0x1f0af, 0x1f0b0, 1),
    (0x1f0b1, 0x1f0bf, 3),
    (0x1f0c0, 0x1f0c0, 1),
    (0x1f0c1, 0x1f0cf, 3),
    (0x1f0d0, 0x1f0d0, 1),
    (0x1f0d1, 0x1f0f5, 3),
    (0x1f0f6, 0x1f10c, 1),
    (0x1f10d, 0x1f10f, 3),
    (0x1f110, 0x1f12e, 1),
    (0x1f12f, 0x1f12f, 3),
    (0x1f130, 0x1f16b, 1),
    (0x1f16c, 0x1f171, 3),
    (0x1f172, 0x1f17d, 1),
    (0x1f17e, 0x1f17f, 3),
    (0x1f180, 0x1f18d, 1),
    (0x1f18e, 0x1f18e, 3),
    (0x1f18f, 0x1f190, 1),
    (0x1f191, 0x1f19a, 3),
    (0x1f19b, 0x1f1ac, 1),
    (0x1f1ad, 0x1f1ad, 3),
    (0x1f1ae, 0x1f1e5, 1),
    (0x1f1e6, 0x1f1ff, 3),
    (0x1f200, 0x1f200, 1),
    (0x1f201, 0x1f202, 3),
    (0x1f203, 0x1f219, 1),
    (0x1f21a, 0x1f21a, 3),
    (0x1f21b, 0x1f22e, 1),
    (0x1f22f, 0x1f22f, 3),
    (0x1f230, 0x1f231, 1),
    (0x1f232, 0x1f23a, 3),
    (0x1f23b, 0x1f24f, 1),
    (0x1f250, 0x1f251, 3),
    (0x1f252, 0x1f25f, 1),
    (0x1f260, 0x1f265, 3),
    (0x1f266, 0x1f2ff, 1),
    (0x1f300, 0x1f3fa, 3),
    (0x1f3fb, 0x1f3ff, 1),
    (0x1f400, 0x1f53d, 3),
    (0x1f53e, 0x1f545, 1),
    (0x1f546, 0x1f64f, 3),
    (0x1f650, 0x1f67f, 1),
    (0x1f680, 0x1f6d7, 3),
    (0x1f6d8, 0x1f6db, 1),
    (0x1f6dc, 0x1f6ec, 3),
    (0x1f6ed, 0x1f6ef, 1),
    (0x1f6f0, 0x1f6fc, 3),
    (0x1f6fd, 0x1f773, 1),
    (0x1f774, 0x1f776, 3),
    (0x1f777, 0x1f77a, 1),
    (0x1f77b, 0x1f77f, 3),
    (0x1f780, 0x1f7d4, 1),
    (0x1f7d5, 0x1f7d9, 3),
    (0x1f7da, 0x1f7df, 1),
    (0x1f7e0, 0x1f7eb, 3),
    (0x1f7ec, 0x1f7ef, 1),
    (0x1f7f0, 0x1f7f0, 3),
    (0x1f7f1, 0x1f8af, 1),
    (0x1f8b0, 0x1f8bb, 3),
    (0x1f8bc, 0x1f8bf, 1),
    (0x1f8c0, 0x1f8c1, 3),
    (0x1f8c2, 0x1f90b, 1),
    (0x1f90c, 0x1f93a, 3),
    (0x1f93b, 0x1f93b, 1),
    (0x1f93c, 0x1f945, 3),
    (0x1f946, 0x1f946, 1),
    (0x1f947, 0x1fa53, 3),
    (0x1fa60, 0x1fa6d, 3),
    (0x1fa70, 0x1fa7c, 3),
    (0x1fa80, 0x1fa89, 3),
    (0x1fa8f, 0x1fac6, 3),
    (0x1face, 0x1fadc, 3),
    (0x1fadf, 0x1fae9, 3),
    (0x1faf0, 0x1faf8, 3),
    (0x20000, 0x2a6df, 19968),
    (0x2a700, 0x2b81f, 19968),
    (0x2f800, 0x2fa1f, 19968),
];

/// The class of a character: 0 for a blank, 1 for punctuation, 2 for a
/// keyword character, 3 for an emoji, more for a script of its own.
fn class_of(c: char, keyword: &Keyword) -> u32 {
    let code = c as u32;
    if code < 0x100 {
        return match c {
            ' ' | '\t' | '\0' | '\u{a0}' => 0,
            _ if keyword.0[code as usize] => 2,
            _ => 1,
        };
    }
    let index = CLASSES.partition_point(|&(_, end, _)| end < code);
    CLASSES
        .get(index)
        .filter(|&&(start, _, _)| start <= code)
        .map_or(2, |&(_, _, class)| class)
}

/// The classes of characters by the `iskeyword` of the current buffer, for
/// what looks at words outside the word Motions.
pub(in crate::vim) struct Classes {
    keyword: Keyword,
    /// WORDs: every character that is not a blank is of one class.
    big: bool,
}

impl Classes {
    pub(in crate::vim) fn new(cx: &MotionCx, big: bool) -> Self {
        Classes {
            keyword: Keyword::parse(&option(cx, Opt::Iskeyword)),
            big,
        }
    }

    /// The class of `c`; no character, as at the end of a line, is a blank.
    pub(in crate::vim) fn of(&self, c: Option<char>) -> u32 {
        let class = c.map_or(0, |c| class_of(c, &self.keyword));
        if self.big {
            class.min(1)
        } else {
            class
        }
    }
}

/// A [`Walker`] that knows the class of the character under it.
struct Words<'a> {
    walker: Walker<'a>,
    keyword: Keyword,
    /// WORDs: every character that is not a blank is of one class.
    big: bool,
}

impl<'a> Words<'a> {
    fn new(cx: &MotionCx<'a>, big: bool) -> Self {
        Words {
            walker: Walker::new(cx),
            keyword: Keyword::parse(&option(cx, Opt::Iskeyword)),
            big,
        }
    }

    /// The class of the character under the walker; the end of a line is a
    /// blank.
    fn class(&self) -> u32 {
        let class = self.walker.char().map_or(0, |c| class_of(c, &self.keyword));
        if self.big {
            class.min(1)
        } else {
            class
        }
    }

    /// Steps over the characters of `class`. True if the buffer ended.
    fn skip(&mut self, class: u32, forward: bool) -> bool {
        while self.class() == class {
            let step = if forward {
                self.walker.forward()
            } else {
                self.walker.backward()
            };
            if step == Step::Stuck {
                return true;
            }
        }
        false
    }
}

/// `w`: the start of the `count`th word after the cursor.
fn forward(cx: &MotionCx, big: bool) -> Option<Target> {
    let mut words = Words::new(cx, big);
    // `cw` on a word changes to its end, as `ce` does: the blanks after the
    // word stay. The walker may have started at the end of a closed fold;
    // a blank under the actual cursor still asks for `w`, not `e`.
    if cx.operator_char == Some('c')
        && cx
            .text
            .get_char(crate::vim::cursor(cx.editor))
            .is_some_and(|c| class_of(c, &words.keyword) != 0)
        && words.class() != 0
    {
        return end(cx, big, true);
    }
    let mut failed = false;
    'words: for remaining in (0..cx.count).rev() {
        // an Operator stops at the end of the line of the last word
        let stop_at_line_end = cx.operator && remaining == 0;
        let class = words.class();
        let on_last_line = words.walker.line() == text::last_line(cx.buffer_text());
        let step = words.walker.forward();
        if step == Step::Stuck || (step != Step::Moved && on_last_line) {
            failed = true;
            break;
        }
        if step != Step::Moved && stop_at_line_end {
            break;
        }
        if class != 0 {
            while words.class() == class {
                let step = words.walker.forward();
                if step == Step::Stuck || (step != Step::Moved && stop_at_line_end) {
                    break 'words;
                }
            }
        }
        while words.class() == 0 {
            // an empty line is a word
            if words.walker.on_empty_line() {
                break;
            }
            let step = words.walker.forward();
            if step == Step::Stuck || (step != Step::Moved && stop_at_line_end) {
                break 'words;
            }
        }
    }
    Some(finish(
        cx,
        words.walker,
        MotionKind::Exclusive,
        // without an Operator, failing is not moving as far as asked
        failed && !cx.operator,
    ))
}

/// A forward word Motion that ended where `walker` is.
fn finish(cx: &MotionCx, walker: Walker, kind: MotionKind, failed: bool) -> Target {
    let moved = if walker.pos > cx.pos {
        settle(cx, walker.pos, kind)
    } else {
        target(walker.pos, kind)
    };
    Target { failed, ..moved }
}

/// `b`: the start of the `count`th word before the cursor.
fn backward(cx: &MotionCx, big: bool) -> Option<Target> {
    let mut words = Words::new(cx, big);
    let mut failed = false;
    'words: for _ in 0..cx.count {
        if words.walker.backward() == Step::Stuck {
            failed = true;
            break;
        }
        while words.class() == 0 {
            if words.walker.on_empty_line() {
                continue 'words;
            }
            if words.walker.backward() == Step::Stuck {
                break 'words;
            }
        }
        if words.skip(words.class(), false) {
            break;
        }
        // overshot by one
        words.walker.forward();
    }
    Some(Target {
        failed,
        ..target(words.walker.pos, MotionKind::Exclusive)
    })
}

/// `e`: the end of the `count`th word from the cursor. With `stay` the end
/// of the word under the cursor counts when the cursor is on it, as for
/// `cw`.
fn end(cx: &MotionCx, big: bool, mut stay: bool) -> Option<Target> {
    let mut words = Words::new(cx, big);
    let mut failed = false;
    for _ in 0..cx.count {
        let class = words.class();
        if words.walker.forward() == Step::Stuck {
            failed = true;
            break;
        }
        if words.class() == class && class != 0 {
            // in the middle of a word: its end
            if words.skip(class, true) {
                failed = true;
                break;
            }
        } else if !stay || class == 0 {
            while words.class() == 0 {
                if words.walker.forward() == Step::Stuck {
                    failed = true;
                    break;
                }
            }
            if failed || words.skip(words.class(), true) {
                failed = true;
                break;
            }
        }
        // overshot by one
        words.walker.backward();
        stay = false;
    }
    Some(finish(
        cx,
        words.walker,
        MotionKind::Inclusive,
        failed && !cx.operator,
    ))
}

/// `ge`: the end of the `count`th word before the cursor.
fn backward_end(cx: &MotionCx, big: bool) -> Option<Target> {
    let mut words = Words::new(cx, big);
    let mut failed = false;
    'words: for _ in 0..cx.count {
        let class = words.class();
        if words.walker.backward() == Step::Stuck {
            failed = true;
            break;
        }
        // to before the start of this word
        if class != 0 {
            while words.class() == class {
                if words.walker.backward() == Step::Stuck {
                    break 'words;
                }
            }
        }
        // to the end of the word before it
        while words.class() == 0 {
            if words.walker.on_empty_line() {
                break;
            }
            if words.walker.backward() == Step::Stuck {
                break 'words;
            }
        }
    }
    Some(Target {
        failed,
        ..target(words.walker.pos, MotionKind::Inclusive)
    })
}
