//! Inherited motions and edits that no Vim key does (parity ticket 17).
//!
//! Each is an Ex command of [`leader::COMMANDS`](super::leader::COMMANDS)
//! and a key of the Leader menu. The keys of Vim keep what they do: `w`
//! goes by words and `f` stays in its line.
//!
//! - sub-words: the parts of a word that capitals and underscores make;
//! - a character found on a later or an earlier line;
//! - the last search pattern, made a whole word;
//! - a date or a time counted on, as `CTRL-A` does a number.
//!
//! In Visual mode a motion of these moves the end of the area, so an
//! Operator works on what it reaches: `v<Leader>ued`.

use helix_core::{
    increment,
    search::{LastPattern, Report},
    RopeSlice, Tendril, Transaction,
};
use helix_view::document::Mode;

use super::{leader, motions, text, visual, Cx};

/// Goes to where `pos` is for the mode, as a motion that is no jump does:
/// the cursor in Normal mode, the end of the area in Visual mode.
fn move_to(cx: &mut Cx, pos: usize) {
    match cx.helix.editor.mode {
        Mode::VisualBlock => {
            super::visual_block::moved(cx.state, cx.helix.editor, pos);
        }
        mode if mode.is_visual() => {
            visual::extend(cx.helix.editor, cx.state.visual_anchor, pos);
            cx.state.want_column = None;
        }
        _ => cx.set_cursor(pos),
    }
}

// ----- sub-words ---------------------------------------------------------------

/// Whether a sub-word ends between `a` and the `b` that follows it: where
/// a word does, at an underscore, and before the capital that follows a
/// small letter (`fooBar`, not `HTTPServer`). `class` is the one of the
/// word Motions.
fn sub_word_boundary(class: &impl Fn(char) -> u32, a: char, b: char) -> bool {
    class(a) != class(b) || (a == '_') != (b == '_') || (a.is_lowercase() && b.is_uppercase())
}

/// The cursor goes to the start (or to the last character) of the
/// count-th sub-word after it or before it. With fewer of them it goes to
/// the last one there is.
pub(super) fn sub_word(cx: &mut Cx, forward: bool, start: bool) {
    let from = cx.cursor();
    let count = cx.count1();
    let keyword = motions::classifier_of(cx.helix.editor);
    // a line break is a blank here: no sub-word has one
    let class = move |c: char| match c {
        '\n' | '\r' => 0,
        c => keyword(c),
    };
    let target = cx.with_text(|text| {
        let len = text.len_chars();
        let part = |c: char| class(c) != 0 && c != '_';
        // whether a sub-word starts, or ends, on the character at `pos`
        let is_target = |pos: usize| {
            let c = text.char(pos);
            if !part(c) {
                return false;
            }
            if start {
                pos == 0 || sub_word_boundary(&class, text.char(pos - 1), c)
            } else {
                pos + 1 >= len || sub_word_boundary(&class, c, text.char(pos + 1))
            }
        };
        let mut pos = from;
        let mut found = None;
        for _ in 0..count {
            let next = if forward {
                (pos + 1..len).find(|&pos| is_target(pos))
            } else {
                (0..pos.min(len)).rev().find(|&pos| is_target(pos))
            };
            let Some(next) = next else { break };
            pos = next;
            found = Some(next);
        }
        found
    });
    match target {
        Some(target) => move_to(cx, target),
        None => cx.fail(),
    }
}

// ----- a character on another line ---------------------------------------------

/// A character search that does not stop at the end of the line, as
/// [`repeat_find`] does it again. It is not the search `;` and `,` repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WideFind {
    char: char,
    forward: bool,
    /// The cursor stops one character before the one found.
    till: bool,
}

/// Waits for a character and goes to the count-th one after the cursor,
/// or before it, on whichever line it is. `<CR>` is the end of a line.
pub(super) fn find(cx: &mut Cx, forward: bool, till: bool) {
    let count = cx.count1();
    cx.read_char_with_label(crate::guidance::FIND_CHARACTER, move |cx, char| {
        let find = WideFind {
            char,
            forward,
            till,
        };
        // remembered even if the character is not found
        cx.state.last_wide_find = Some(find);
        run_find(cx, find, count, false);
    });
}

/// Does the last [`find`] again, or in the other direction.
pub(super) fn repeat_find(cx: &mut Cx, reverse: bool) {
    let Some(find) = cx.state.last_wide_find else {
        return cx.fail();
    };
    let find = WideFind {
        forward: find.forward != reverse,
        ..find
    };
    run_find(cx, find, cx.count1(), true);
}

fn run_find(cx: &mut Cx, find: WideFind, count: usize, repeated: bool) {
    let from = cx.cursor();
    let target = cx.with_text(|text| {
        let len = text.len_chars();
        let mut pos = from;
        // A repeated search that stops before its character would find
        // the one it already stands before: that one is passed over,
        // unless a count says which one is meant.
        let mut accept = !(repeated && find.till && count == 1);
        for _ in 0..count {
            loop {
                if find.forward {
                    pos += 1;
                    if pos >= len {
                        return None;
                    }
                } else {
                    pos = pos.checked_sub(1)?;
                }
                if text.char(pos) == find.char && accept {
                    break;
                }
                accept = true;
            }
        }
        Some(match (find.forward, find.till) {
            (_, false) => pos,
            (true, true) => pos - 1,
            (false, true) => pos + 1,
        })
    });
    match target {
        Some(target) => move_to(cx, target),
        None => cx.fail(),
    }
}

// ----- the search pattern as a whole word --------------------------------------

/// `pattern` with the start and the end of a word around it. A pattern
/// that has them stays as it is.
fn word_bounded(pattern: &str) -> String {
    if pattern.starts_with(r"\<") && pattern.ends_with(r"\>") {
        return pattern.to_string();
    }
    // after `\v` a `\>` is the character `>`: `\m` ends that
    let back = if pattern.contains(r"\v") { r"\m" } else { "" };
    if pattern.contains('|') {
        // each branch is inside the word
        format!(r"\<\%({pattern}{back}\)\>")
    } else {
        format!(r"\<{pattern}{back}\>")
    }
}

/// The last search pattern becomes one that matches whole words only:
/// `n` and `N` go on with it, and it is the newest of the search history.
pub(super) fn search_word_bounded(cx: &mut Cx) {
    let mut state = cx.helix.editor.search.borrow_mut();
    let Some(last) = state.last.clone() else {
        state.report = Some(Report::Error("E35: No previous regular expression".into()));
        drop(state);
        return cx.fail();
    };
    let pattern = word_bounded(&last.pattern);
    state.report = Some(Report::Info(format!("/{pattern}")));
    if pattern != last.pattern {
        state.history.push(pattern.clone());
        state.last = Some(LastPattern { pattern, ..last });
    }
    state.highlight = true;
}

// ----- dates and times -----------------------------------------------------------

/// The longest date or time the line has around the cursor at `pos`, as
/// the characters it is from and to, and what it is `amount` on.
fn date_time_at(text: RopeSlice, pos: usize, amount: i64) -> Option<(usize, usize, String)> {
    // the longest format is `2021-11-24 07:12:23`
    const REACH: usize = 24;
    let line = text::line_of(text, pos);
    let (first, end) = (text::line_start(text, line), text::line_end(text, line));
    let from = pos.saturating_sub(REACH).max(first);
    let to = (pos + REACH + 1).min(end);
    let mut best: Option<(usize, usize, String)> = None;
    for start in from..=pos {
        for end in (pos + 1..=to).rev() {
            if best.as_ref().is_some_and(|(s, e, _)| e - s >= end - start) {
                break;
            }
            let candidate = text.slice(start..end).to_string();
            if let Some(new) = increment::date_time(&candidate, amount) {
                best = Some((start, end, new));
                break;
            }
        }
    }
    best
}

/// Counts on by the count, or back: in Visual mode what is selected, if
/// it is a number or a date or a time as Helix reads them; else the date
/// or the time the cursor is in, a date by days and a time by minutes.
/// Where the cursor is in neither, it is `CTRL-A` or `CTRL-X`.
pub(super) fn increment(cx: &mut Cx, forward: bool) {
    let amount = cx.count1() as i64 * if forward { 1 } else { -1 };
    let change = if cx.helix.editor.mode.is_visual() {
        if cx.helix.editor.mode != Mode::Visual {
            // lines and blocks have `CTRL-A` for their numbers
            return leader::typed(cx, if forward { "<C-a>" } else { "<C-x>" });
        }
        let range = leader::selected(cx);
        let found = cx.with_text(|text| {
            let selected = text.slice(range.from()..range.to()).to_string();
            [increment::integer, increment::date_time]
                .iter()
                .find_map(|count_on| count_on(&selected, amount))
        });
        let Some(new) = found else {
            cx.set_cursor(range.from());
            cx.helix
                .editor
                .set_error("No date, time or number is selected");
            return cx.fail();
        };
        (range.from(), range.to(), new)
    } else {
        let pos = cx.cursor();
        match cx.with_text(|text| date_time_at(text, pos, amount)) {
            Some(change) => change,
            None => return leader::typed(cx, if forward { "<C-a>" } else { "<C-x>" }),
        }
    };
    if super::modifiable::is_off(cx.helix.editor) {
        cx.helix
            .editor
            .set_error("E21: Cannot make changes, 'modifiable' is off");
        return cx.fail();
    }
    let (start, end, new) = change;
    cx.begin_change(cx.cursor());
    let transaction = {
        let doc = helix_view::doc!(cx.helix.editor);
        Transaction::change(
            doc.text(),
            [(start, end, Some(Tendril::from(new.as_str())))].into_iter(),
        )
    };
    cx.apply(&transaction);
    // as after `CTRL-A`: on the last character of what was counted on
    cx.set_cursor(start + new.chars().count().saturating_sub(1));
}
