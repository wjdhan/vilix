//! Vim pattern searches. Search lines and repeats produce ordinary Motion
//! targets, so searching after an Operator uses the same region rules.

use helix_core::{
    movement::Direction,
    search::{self, LastPattern, Offset, Pattern, Preview, Report, Search, Start},
    vim_pattern::PatternOptions,
    LineEnding, RopeSlice,
};
use helix_view::{
    document::Mode,
    input::KeyEvent,
    options::{Opt, Value},
    view::Jump,
    Document, Editor,
};
use std::sync::Arc;

use super::{
    jumps, motions, text, visual, Arg, Bindings, Command, Cx, Motion, MotionCx, MotionKind, Target,
};
use crate::{
    commands,
    compositor::EventResult,
    ui::{EditorView, Prompt, PromptEvent},
};

pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("/", "Search forward"),
        ("?", "Search backward"),
        ("n", "Repeat search"),
        ("N", "Reverse search"),
        ("*", "Search for word forward"),
        ("#", "Search for word backward"),
        ("gd", "Local textual declaration"),
        ("gD", "Global textual declaration"),
        ("g*", "Search forward for partial word"),
        ("g#", "Search backward for partial word"),
        ("gn", "Select next match"),
        ("gN", "Select previous match"),
    ]);
    for (prompt, key) in [('/', "/"), ('?', "?")] {
        bindings.motion(
            key,
            Motion {
                arg: Arg::Line(prompt),
                jump: true,
                run: if prompt == '/' {
                    |cx| typed(cx, true)
                } else {
                    |cx| typed(cx, false)
                },
            },
        );
    }
    bindings.motion("n", Motion::jump(|cx| repeat(cx, false)));
    bindings.motion("N", Motion::jump(|cx| repeat(cx, true)));
    for (key, run) in [
        ("*", star as fn(&MotionCx) -> Option<Target>),
        ("#", hash),
        ("g*", gstar),
        ("g#", ghash),
    ] {
        bindings.motion(key, Motion::jump(run));
    }
    bindings.motion("gd", Motion::jump(|cx| declaration(cx, true)));
    bindings.motion("gD", Motion::jump(|cx| declaration(cx, false)));
    bindings.text_object(
        "gn",
        super::TextObject {
            doc: "Next search match",
            run: |cx| match_region(cx, true),
        },
    );
    bindings.text_object(
        "gN",
        super::TextObject {
            doc: "Previous search match",
            run: |cx| match_region(cx, false),
        },
    );
    for (key, command) in [
        ("gn", Command::new(|cx| select_match(cx, true))),
        ("gN", Command::new(|cx| select_match(cx, false))),
    ] {
        bindings.normal(key, command);
        bindings.visual(key, command);
    }
    bindings.visual("*", Command::new(|cx| selected_text(cx, true)));
    bindings.visual("#", Command::new(|cx| selected_text(cx, false)));
}

/// `gd` and `gD`: after an Operator that they give up (the cursor is on the
/// declaration) they have set the search pattern and they set the mark `'`.
pub(super) fn gives_up_operator(keys: &[KeyEvent]) -> bool {
    matches!(
        keys,
        [g, d] if g.unmodified_char() == Some('g') && matches!(d.unmodified_char(), Some('d' | 'D'))
    )
}

pub(super) fn deletes_into_register_one(keys: &[KeyEvent]) -> bool {
    let chars: Vec<Option<char>> = keys.iter().map(|key| key.unmodified_char()).collect();
    // `g*` and `g#` are searches as `*` and `#` are
    matches!(
        chars.as_slice(),
        [Some('g'), Some('*' | '#')] | [Some('/' | '?' | 'n' | 'N' | '*' | '#'), ..]
    )
}

pub(crate) fn report(editor: &mut Editor) {
    let (report, history, selected, again) = {
        let state = editor.search.get_mut();
        (
            state.report.take(),
            std::mem::take(&mut state.history),
            state.selected.take(),
            std::mem::take(&mut state.again),
        )
    };
    if again {
        // The second search of `n` was a jump from where the first one
        // ended: the cursor is the mark `'` if it is where it was, and the
        // mark is the place it left otherwise.
        jumps::set_pcmark(editor);
    }
    if !std::mem::take(&mut editor.search.get_mut().marked) {
        mark_selected_as(editor, selected);
    }
    for pattern in history {
        editor.cmdline_history.search.add(&pattern);
    }
    match report {
        Some(Report::Info(msg)) => editor.set_status(msg),
        Some(Report::Error(msg)) => editor.set_error(msg),
        None => {}
    }
}

/// The match an Operator is about to take with `gn` or `gN` was a Visual
/// area: its ends are the marks `<` and `>` before the Operator changes
/// the text, which moves them as it moves any mark.
pub(super) fn mark_selected(editor: &mut Editor) {
    // the Operator still asks whether it got a match (`!gn`)
    let state = editor.search.get_mut();
    let selected = state.selected;
    state.marked = selected.is_some();
    mark_selected_as(editor, selected);
}

fn mark_selected_as(editor: &mut Editor, selected: Option<[(usize, usize); 2]>) {
    if let Some([anchor, head]) = selected {
        let focus = editor.tree.focus;
        if editor.tree.contains(focus) {
            helix_view::doc_mut!(editor)
                .marks
                .set_visual(anchor, head, false);
        }
    }
}

fn direction(forward: bool) -> Direction {
    if forward {
        Direction::Forward
    } else {
        Direction::Backward
    }
}

/// Compiles the pattern for a search of the current buffer.
fn compile(editor: &Editor, last: &LastPattern) -> Result<Arc<Pattern>, String> {
    compile_for(editor, helix_view::doc!(editor), last)
}

/// Compiles the pattern for a search of `doc`: its `iskeyword` and its line
/// endings say what the pattern matches.
fn compile_for(
    editor: &Editor,
    doc: &Document,
    last: &LastPattern,
) -> Result<Arc<Pattern>, String> {
    let Value::String(iskeyword) = doc.option(Opt::Iskeyword) else {
        unreachable!("iskeyword is a string option")
    };
    let compiled = editor.search.borrow_mut().compile(
        &last.pattern,
        &PatternOptions {
            ignorecase: editor.options.ignorecase,
            smartcase: editor.options.smartcase && !last.no_smartcase,
            magic: last.magic,
            last_substitute: None,
            iskeyword: Some(&iskeyword),
            crlf: doc.line_ending == LineEnding::Crlf,
            composing: search::may_compose(doc.text().slice(..)),
        },
    );
    // After these three messages of the pattern a search says what it
    // searched for, as the Oracle does.
    compiled.map_err(|message| {
        if ["E866:", "E867:", "E869:"]
            .iter()
            .any(|number| message.starts_with(number))
        {
            format!("{message}\nE383: Invalid search string: {}", last.pattern)
        } else {
            message
        }
    })
}

/// The line a pattern address of the Ex line stands for, from 0: the next
/// line after `line` in which the pattern matches (`/pattern/`), or the
/// line before it (`?pattern?`). The pattern becomes the last search
/// pattern; with none it is the last search pattern that is looked for.
pub(crate) fn address(
    editor: &mut Editor,
    pattern: Option<&str>,
    line: usize,
    forward: bool,
) -> Result<usize, String> {
    let magic = editor.options.magic;
    let last = {
        let state = editor.search.get_mut();
        state.forward = forward;
        state.highlight = true;
        if let Some(pattern) = pattern {
            state.history.push(pattern.to_string());
            state.last = Some(LastPattern {
                pattern: pattern.to_string(),
                magic,
                no_smartcase: false,
            });
        }
        state.last.clone()
    };
    let found = match last {
        None => Err("E35: No previous regular expression".to_string()),
        Some(last) => address_of(editor, &last, line, forward),
    };
    // the pattern goes into the search history
    report(editor);
    found
}

/// The next line after `line`, from 0, in which `last` matches, or the line
/// before it: what a pattern address stands for. `\&` looks for the last
/// substitute pattern so, and the last search pattern stays what it is.
pub(crate) fn address_of(
    editor: &Editor,
    last: &LastPattern,
    line: usize,
    forward: bool,
) -> Result<usize, String> {
    let compiled = compile(editor, last)?;
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let start = if forward {
        text::line_end(text, line)
    } else {
        text::line_start(text, line)
    };
    search::find(
        text,
        &compiled,
        Start::At(start),
        &Search {
            direction: direction(forward),
            count: 1,
            wrap: editor.options.wrapscan,
            accept_start: false,
            to_end: false,
        },
    )
    .map(|found| text::line_of(text, found.start))
    .ok_or_else(|| {
        if editor.options.wrapscan {
            format!("E486: Pattern not found: {}", last.pattern)
        } else if forward {
            format!(
                "E385: Search hit BOTTOM without match for: {}",
                last.pattern
            )
        } else {
            format!("E384: Search hit TOP without match for: {}", last.pattern)
        }
    })
}

fn shifted(text: RopeSlice, mut pos: usize, offset: i64) -> Start {
    // A character offset counts cursor positions: after the last character
    // comes the first of the next line, not the intervening newline.
    for _ in 0..offset.unsigned_abs() {
        let line = text::line_of(text, pos);
        if offset > 0 {
            if pos < text::line_last_char(text, line) {
                pos = text::next_char(text, pos);
            } else if line < text::last_line(text) {
                pos = text::line_start(text, line + 1);
            } else {
                return Start::AfterBuffer;
            }
        } else if pos > text::line_start(text, line) {
            pos = text::prev_char(text, pos);
        } else if line != 0 {
            pos = text::line_last_char(text, line - 1);
        } else {
            return Start::BeforeBuffer;
        }
    }
    Start::At(pos)
}

fn target(pos: usize, kind: MotionKind) -> Target {
    Target {
        pos,
        kind,
        want_column: None,
        takes_line_break: false,
        failed: false,
    }
}

fn lookup(
    editor: &Editor,
    text: RopeSlice,
    pos: usize,
    count: usize,
    forward: bool,
    last: &LastPattern,
    offset: Offset,
) -> Result<(Target, bool), String> {
    let compiled = compile(editor, last)?;
    let start = if offset.line {
        Start::At(pos)
    } else {
        shifted(text, pos, -offset.count)
    };
    let found = search::find(
        text,
        &compiled,
        start,
        &Search {
            direction: direction(forward),
            count,
            wrap: editor.options.wrapscan,
            accept_start: false,
            to_end: offset.end,
        },
    )
    .ok_or_else(|| {
        if editor.options.wrapscan {
            format!("E486: Pattern not found: {}", last.pattern)
        } else if forward {
            format!(
                "E385: Search hit BOTTOM without match for: {}",
                last.pattern
            )
        } else {
            format!("E384: Search hit TOP without match for: {}", last.pattern)
        }
    })?;
    let (pos, kind) = if offset.line {
        let line = (text::line_of(text, found.pos) as i128 + i128::from(offset.count))
            .clamp(0, text::last_line(text) as i128) as usize;
        (text::line_start(text, line), MotionKind::Linewise)
    } else {
        let pos = match shifted(text, found.pos, offset.count) {
            Start::At(pos) => pos,
            Start::BeforeBuffer => 0,
            Start::AfterBuffer => text::line_end(text, text::last_line(text)),
        };
        // a match at the end of a line is one on its last character
        let pos = text::on_character(text, pos);
        (
            pos,
            if offset.end {
                MotionKind::Inclusive
            } else {
                MotionKind::Exclusive
            },
        )
    };
    Ok((target(pos, kind), found.wrapped))
}

fn error(cx: &MotionCx, message: String) -> Option<Target> {
    cx.editor.search.borrow_mut().report = Some(Report::Error(message));
    None
}

fn perform(cx: &MotionCx, pos: usize, forward: bool) -> Option<Target> {
    perform_count(cx, pos, forward, cx.count)
}

fn perform_count(cx: &MotionCx, pos: usize, forward: bool, count: usize) -> Option<Target> {
    searched(cx, pos, forward, count).map(|(target, _)| target)
}

/// One search for the last pattern: where it ends, and whether it went on
/// at the other end of the buffer.
fn searched(cx: &MotionCx, pos: usize, forward: bool, count: usize) -> Option<(Target, bool)> {
    let (last, offset) = {
        let mut state = cx.editor.search.borrow_mut();
        state.highlight = true;
        (state.last.clone(), state.offset)
    };
    let Some(last) = last else {
        error(cx, "E35: No previous regular expression".into());
        return None;
    };
    match lookup(cx.editor, cx.text, pos, count, forward, &last, offset) {
        Ok((target, wrapped)) => {
            if wrapped {
                cx.editor.search.borrow_mut().report = Some(Report::Info(
                    if forward {
                        "search hit BOTTOM, continuing at TOP"
                    } else {
                        "search hit TOP, continuing at BOTTOM"
                    }
                    .into(),
                ));
            }
            Some((target, wrapped))
        }
        Err(message) => {
            error(cx, message);
            None
        }
    }
}

fn typed(cx: &MotionCx, forward: bool) -> Option<Target> {
    let line = cx.editor.search.borrow_mut().line.take()?;
    let stepped = cx.editor.search.borrow_mut().stepped.take();
    if !line.is_empty() {
        cx.editor.search.borrow_mut().history.push(line.clone());
    }
    let (commands, invalid) = search::parse_line(&line, forward, cx.editor.options.magic);
    let mut pos = cx.pos;
    let mut result = None;
    for cmd in commands {
        {
            let mut state = cx.editor.search.borrow_mut();
            state.forward = cmd.forward;
            if let Some(offset) = cmd.offset {
                state.offset = offset;
            }
            if !cmd.pattern.is_empty() {
                state.last = Some(LastPattern {
                    pattern: cmd.pattern,
                    magic: cx.editor.options.magic,
                    no_smartcase: false,
                });
            }
        }
        let t = perform(cx, pos, cmd.forward)?;
        pos = t.pos;
        result = Some(t);
    }
    if let Some(message) = invalid {
        return error(cx, message);
    }
    if let (Some(chosen), Some(ref mut target)) = (stepped, &mut result) {
        let offset = cx.editor.search.borrow().offset;
        if offset == Offset::default() {
            target.pos = chosen.start;
        }
    }
    result
}

/// `n` and `N`. A search that ends where it began without going round the
/// buffer (the cursor is on the last character of the buffer, and the
/// match is after it) is made again for one match more.
fn repeat(cx: &MotionCx, reverse: bool) -> Option<Target> {
    let forward = cx.editor.search.borrow().forward != reverse;
    let (target, wrapped) = searched(cx, cx.pos, forward, cx.count)?;
    if target.pos == cx.pos && !wrapped && target.kind != MotionKind::Linewise {
        cx.editor.search.borrow_mut().again = true;
        return perform_count(cx, cx.pos, forward, cx.count.saturating_add(1));
    }
    Some(target)
}

/// The first keyword under or after the cursor; where the rest of the line
/// has none, the first run of punctuation instead.
fn identifier(cx: &MotionCx) -> Option<(usize, String, bool)> {
    identifier_at(cx.text, cx.pos, motions::classifier(cx))
}

/// [`identifier`] at `pos` in `text`, by the classes of characters `class`
/// gives: where it starts, its text, and whether it is a keyword.
pub(super) fn identifier_at(
    text: RopeSlice,
    pos: usize,
    class: impl Fn(char) -> u32,
) -> Option<(usize, String, bool)> {
    let line = text::line_of(text, pos);
    let end = text::line_end(text, line);
    let at = (pos..end)
        .find(|&p| class(text.char(p)) >= 2)
        .or_else(|| (pos..end).find(|&p| class(text.char(p)) == 1))?;
    let kind = class(text.char(at));
    let mut first = at;
    while first > text::line_start(text, line) && class(text.char(first - 1)) == kind {
        first -= 1;
    }
    let until = (at + 1..end)
        .find(|&p| class(text.char(p)) != kind)
        .unwrap_or(end);
    Some((first, text.slice(first..until).to_string(), kind >= 2))
}

/// The pattern that finds `word` as a whole word in the current buffer, in
/// the case `ignorecase` and `smartcase` say. It is no search: the last
/// search pattern stays what it is.
pub(super) fn whole_word(editor: &Editor, word: &str) -> Result<Pattern, String> {
    let doc = helix_view::doc!(editor);
    let Value::String(iskeyword) = doc.option(Opt::Iskeyword) else {
        unreachable!("iskeyword is a string option")
    };
    Pattern::new(
        &format!(r"\V\<{}\>", word.replace('\\', "\\\\")),
        &PatternOptions {
            ignorecase: editor.options.ignorecase,
            smartcase: editor.options.smartcase,
            magic: true,
            last_substitute: None,
            iskeyword: Some(&iskeyword),
            crlf: doc.line_ending == LineEnding::Crlf,
            composing: search::may_compose(doc.text().slice(..)),
        },
    )
}

fn word_pattern(cx: &MotionCx, bounded: bool, forward: bool) -> Option<(usize, LastPattern)> {
    let (start, word, keyword) = identifier(cx)?;
    let mut pattern = String::new();
    if bounded && keyword {
        pattern.push_str(r"\<");
    }
    for c in word.chars() {
        if c == '\\'
            || c == '^'
            || c == '$'
            || (cx.editor.options.magic && ".*[~".contains(c))
            || (forward && c == '/')
        {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    if bounded && keyword {
        pattern.push_str(r"\>");
    }
    Some((
        start,
        LastPattern {
            pattern,
            magic: cx.editor.options.magic,
            no_smartcase: true,
        },
    ))
}

fn word(cx: &MotionCx, forward: bool, bounded: bool) -> Option<Target> {
    let Some((start, last)) = word_pattern(cx, bounded, forward) else {
        return error(cx, "E348: No string under cursor".into());
    };
    {
        let mut state = cx.editor.search.borrow_mut();
        state.history.push(last.pattern.clone());
        state.last = Some(last);
        state.offset = Offset::default();
        state.forward = forward;
    }
    // A search that fails leaves the cursor at the start of the word.
    perform(cx, start, forward).or(Some(Target {
        failed: true,
        ..target(start, MotionKind::Exclusive)
    }))
}
fn star(cx: &MotionCx) -> Option<Target> {
    word(cx, true, true)
}
fn hash(cx: &MotionCx) -> Option<Target> {
    word(cx, false, true)
}
fn gstar(cx: &MotionCx) -> Option<Target> {
    word(cx, true, false)
}
fn ghash(cx: &MotionCx) -> Option<Target> {
    word(cx, false, false)
}

/// The match `gn` or `gN` takes from the cursor at `pos`: the one the
/// cursor is in, else the next one that way. A count chooses the Nth match,
/// not a region spanning N matches.
///
/// It is found by two searches, as the Oracle's results at the ends of
/// lines show: one against the direction that does not go round the
/// buffer, to step off the match the cursor is in, and from there the
/// search in the direction. The search that goes backward looks for the
/// end of a match, unless the pattern matches nothing at the cursor.
fn nth_match(
    editor: &Editor,
    text: RopeSlice,
    pos: usize,
    count: usize,
    forward: bool,
) -> Result<search::Match, String> {
    match_from(editor, text, pos, pos, StepOff::Always, count, forward)
}

/// Whether `gn` and `gN` first search against their direction, to step off
/// the match the cursor is in.
#[derive(Clone, Copy, PartialEq)]
enum StepOff {
    Always,
    /// Where that search finds no match of a pattern that matches nothing
    /// at the cursor, the search in the direction starts where it started.
    FromThere,
    Never,
}

/// [`nth_match`] for a cursor at `pos`, with the searches starting at
/// `start`: in Visual mode that is one position on from the cursor in the
/// direction.
fn match_from(
    editor: &Editor,
    text: RopeSlice,
    pos: usize,
    start: usize,
    step_off: StepOff,
    count: usize,
    forward: bool,
) -> Result<search::Match, String> {
    let Some(last) = editor.search.borrow().last.clone() else {
        return Err("E35: No previous regular expression".into());
    };
    let pattern = compile(editor, &last)?;
    let wrap = editor.options.wrapscan;
    let search = |start: Start, forward: bool, count: usize, wrap: bool, accept: bool, end| {
        search::find(
            text,
            &pattern,
            start,
            &Search {
                direction: direction(forward),
                count,
                wrap,
                accept_start: accept,
                to_end: end,
            },
        )
    };
    let not_found = || format!("E486: Pattern not found: {}", last.pattern);
    let at_cursor = search(Start::At(pos), true, 1, true, true, false).ok_or_else(not_found)?;
    let to_end = at_cursor.start != at_cursor.end;
    let stepped = if step_off != StepOff::Never {
        // backward from a line break, a match of nothing at that line
        // break is one before it
        // (from the first column the search is of the lines before)
        let line = text::line_of(text, start);
        let at_break = forward
            && !to_end
            && start != pos
            // There is no following line to step back from at EOF.
            && line != text::last_line(text)
            && start == text::line_end(text, line)
            && start != text::line_start(text, line);
        search(
            Start::At(start),
            !forward,
            1,
            false,
            at_break,
            forward && to_end,
        )
        .map(Some)
    } else {
        Some(None)
    };
    let from = match stepped {
        Some(Some(found)) => Start::At(found.pos),
        Some(None) => Start::At(start),
        None if step_off == StepOff::FromThere && !to_end => Start::At(start),
        None if forward => Start::BeforeBuffer,
        // from the end of the last line: a match that ends with its line
        // break does not end before it
        None => Start::At(text::line_end(text, text::last_line(text))),
    };
    let found = search(from, forward, count, wrap, false, !forward && to_end);
    // not a match that begins after the last line break (`\n\zs`): the
    // search goes on from it
    let end = text::line_end(text, text::last_line(text));
    let found = match found {
        Some(found) if !forward && found.start > end => search(
            Start::At(found.start),
            forward,
            1,
            wrap,
            false,
            !forward && to_end,
        ),
        found => found,
    };
    let found = found.ok_or_else(|| {
        if wrap {
            not_found()
        } else if forward {
            format!(
                "E385: Search hit BOTTOM without match for: {}",
                last.pattern
            )
        } else {
            format!("E384: Search hit TOP without match for: {}", last.pattern)
        }
    })?;
    Ok(search::Match {
        start: found.start,
        end: found.end,
    })
}

/// The last character of a match, which for an empty match is where it is.
fn last_char(text: RopeSlice, m: &search::Match) -> usize {
    if m.end > m.start {
        // the line break of a match that ends with one
        helix_core::graphemes::prev_grapheme_boundary(text, m.end)
    } else {
        m.start
    }
}

/// `gn` and `gN` after an Operator: the match is its region, and was a
/// Visual area with the cursor at the end the key searches towards.
fn match_region(cx: &MotionCx, forward: bool) -> Result<super::Region, usize> {
    let m = nth_match(cx.editor, cx.text, cx.pos, cx.count, forward).map_err(|_| cx.pos)?;
    let ends = [m.start, last_char(cx.text, &m)].map(|pos| text::coords(cx.text, pos));
    cx.editor.search.borrow_mut().selected = Some(if forward { ends } else { [ends[1], ends[0]] });
    // An empty match is selected as the character it is at, and the last
    // line break of the buffer is not part of any region.
    let end = m
        .end
        .max(helix_core::graphemes::next_grapheme_boundary(
            cx.text, m.start,
        ))
        .min(text::line_end(cx.text, text::last_line(cx.text)));
    Ok(super::Region {
        kind: super::RegionKind::Charwise,
        // a match that begins inside a character (after `\zs`) is taken
        // from where the character begins
        start: helix_core::graphemes::ensure_grapheme_boundary_prev(cx.text, m.start),
        end,
        end_adjusted: false,
        // At the final break the region contains no character: an
        // Operator acts as it does on an empty exclusive Motion.
        inclusive: m.start < end,
        exclusive: false,
        exact: true,
        visual: false,
        repeated: None,
    })
}

/// `gn` and `gN` with no Operator. In Normal mode they start Visual mode on
/// the match, the cursor at the end the key searches towards. In Visual
/// mode they move the cursor of the area, which becomes charwise.
///
/// Where the Oracle puts that cursor is taken from probes of every pair of
/// area start and cursor on one line: `gN` goes to the start of the match
/// before the cursor. `gn` takes the first match that ends after the cursor
/// (with the cursor before the start of the area: that starts more than one
/// character after it) and goes to its last character, but to its start if
/// the cursor was before the start of the area or the match ends before
/// it, and to the position after the match where the area starts there.
fn select_match(cx: &mut Cx, forward: bool) {
    let was_visual = cx.helix.editor.mode.is_visual();
    let pos = cx.cursor();
    let anchor = if was_visual {
        cx.state.visual_anchor
    } else {
        pos
    };
    let count = cx.count1();
    let editor = &*cx.helix.editor;
    let found = cx.with_text(|text| {
        if !was_visual {
            let m = nth_match(editor, text, pos, count, forward)?;
            let last = last_char(text, &m);
            return Ok(if forward {
                (m.start, last)
            } else {
                (last, m.start)
            });
        }
        // in Visual mode the search goes on from the position after the
        // cursor, or before it, a line break being a position
        let end = text::line_end(text, text::last_line(text));
        let from = if forward {
            (pos + 1).min(end)
        } else {
            pos.saturating_sub(1)
        };
        // with the cursor before the start of the area the search is
        // one search forward
        let step_off = if !forward {
            StepOff::Always
        } else if pos >= anchor {
            StepOff::FromThere
        } else {
            StepOff::Never
        };
        let m = match_from(editor, text, pos, from, step_off, count, forward)?;
        if !forward {
            return Ok((anchor, m.start));
        }
        let head = if anchor == m.end {
            m.end
        } else if anchor > m.end || pos < anchor {
            // A match beginning beyond the buffer has no first character:
            // its start is displayed on the last character of the last line.
            if m.start > end {
                text::on_character(text, end)
            } else {
                m.start
            }
        } else {
            // The position before the end of the match: its last
            // character, and for a match of nothing the character or the
            // line break before it.
            helix_core::graphemes::prev_grapheme_boundary(text, m.end)
        };
        Ok((anchor, head))
    });
    cx.helix.editor.search.borrow_mut().highlight = true;
    match found {
        Ok((anchor, head)) => {
            cx.state.visual_anchor = anchor;
            cx.set_mode(Mode::Visual);
            visual::extend(cx.helix.editor, anchor, head);
            cx.state.want_column = None;
        }
        Err(message) => {
            cx.helix.editor.search.borrow_mut().report = Some(Report::Error(message));
            cx.fail();
        }
    }
}

/// Visual `*` and `#`: searches for the selected text, taken literally,
/// from the cursor. The rows of a block are searched for as lines that
/// follow each other.
///
/// Backwards, the first match before a cursor that is not where the
/// selected text begins is that text itself: the search goes one match
/// further, whether the text is found there or not.
fn selected_text(cx: &mut Cx, forward: bool) {
    let mut count = cx.count1();
    let linewise = cx.helix.editor.mode == Mode::VisualLine;
    let (start, mut selected) = if cx.helix.editor.mode == Mode::VisualBlock {
        super::visual_block::searched(cx)
    } else {
        let (view, doc) = helix_view::current_ref!(cx.helix.editor);
        let text = doc.text().slice(..);
        let ranges = doc.selection(view.id).ranges();
        let fragments: Vec<String> = ranges
            .iter()
            .map(|range| text.slice(range.from()..range.to()).to_string())
            .collect();
        let start = ranges.iter().map(|range| range.from()).min();
        (start.unwrap_or_default(), fragments.join("\n"))
    };
    let head = cx.cursor();
    let blockwise = cx.helix.editor.mode == Mode::VisualBlock;
    let region = visual::finish(cx);
    if !blockwise && !linewise && selected.ends_with('\n') {
        // the line break the area ends on, after `$` or in an empty line,
        // is not searched for
        selected.pop();
    }
    // the cursor is on a character again
    cx.set_cursor(head);
    let mut start = start;
    if linewise {
        (start, selected) = cx.with_text(|text| {
            let (first, last) = region.lines(text);
            let lines = text::line_start(text, first)..text::line_end(text, last);
            (lines.start, text.slice(lines).to_string())
        });
    }
    if selected.is_empty() {
        // nothing is selected in an empty line: there is no search
        return;
    }
    let from = cx.cursor();
    if !forward && from != start {
        count += 1;
    }
    let mut pattern = String::from(r"\V");
    for c in selected.chars() {
        match c {
            '\\' => pattern.push_str(r"\\"),
            '\n' => pattern.push_str(r"\n"),
            '\r' => {}
            c => pattern.push(c),
        }
    }
    let last = LastPattern {
        pattern,
        magic: cx.helix.editor.options.magic,
        no_smartcase: false,
    };
    {
        let mut state = cx.helix.editor.search.borrow_mut();
        state.history.push(last.pattern.clone());
        state.last = Some(last.clone());
        state.offset = Offset::default();
        state.forward = forward;
        state.highlight = true;
    }
    let editor = &*cx.helix.editor;
    let found =
        cx.with_text(|text| lookup(editor, text, from, count, forward, &last, Offset::default()));
    match found {
        Ok((target, wrapped)) => {
            if wrapped {
                cx.helix.editor.search.borrow_mut().report = Some(Report::Info(
                    if forward {
                        "search hit BOTTOM, continuing at TOP"
                    } else {
                        "search hit TOP, continuing at BOTTOM"
                    }
                    .into(),
                ));
            }
            jumps::set_pcmark(cx.helix.editor);
            cx.set_cursor(target.pos);
        }
        Err(message) => {
            cx.helix.editor.search.borrow_mut().report = Some(Report::Error(message));
            cx.fail();
        }
    }
}

fn declaration(cx: &MotionCx, local: bool) -> Option<Target> {
    // only a keyword is an identifier: other characters are not searched for
    let (word_start, ident, true) = identifier(cx)? else {
        return None;
    };
    let ident = ident.replace('\\', "\\\\");
    let last = LastPattern {
        pattern: format!(r"\V\<{ident}\>"),
        magic: cx.editor.options.magic,
        no_smartcase: true,
    };
    cx.editor.search.borrow_mut().last = Some(last.clone());
    let pattern = compile(cx.editor, &last).ok()?;
    let mut first = if local { motions::section_start(cx) } else { 0 };
    let brace = first;
    while local && first > 0 && !text::is_empty_line(cx.text, first - 1) {
        first -= 1;
    }
    let mut near = None;
    for m in pattern
        .matches(cx.text, first)
        .take_while(|m| m.start <= cx.pos)
    {
        let line = text::line_of(cx.text, m.start);
        let content = cx.text.line(line).to_string();
        if ["//", "/*", "*", "#", "%"]
            .iter()
            .any(|prefix| content.trim_start().starts_with(prefix))
        {
            continue;
        }
        if cx.has_count && motions::block_end(cx, m.start).is_some_and(|end| end < cx.pos) {
            continue;
        }
        if near.is_some() && line >= brace {
            break;
        }
        near = Some(m.start);
        if !local || line >= brace {
            break;
        }
    }
    // On the declaration itself the cursor stays where it is, and an
    // Operator is given up.
    let p = near?;
    let stays = p == word_start && cx.pos >= word_start;
    if stays && cx.operator {
        return None;
    }
    Some(target(
        if stays { cx.pos } else { p },
        MotionKind::Exclusive,
    ))
}

pub(super) fn read_line(cx: &mut commands::Context, delimiter: char, count: Option<usize>) {
    read_line_at(cx, delimiter, count, None);
}

/// [`read_line`] with a line that is on the command line already, as if it
/// was typed there, and the byte of it the cursor is at.
pub(super) fn read_line_at(
    cx: &mut commands::Context,
    delimiter: char,
    count: Option<usize>,
    typed: Option<(String, usize)>,
) {
    cx.editor.search.get_mut().stepped = None;
    let forward = delimiter == '/';
    let (view, doc) = helix_view::current!(cx.editor);
    doc.append_changes_to_history(view);
    let saved = Jump::new(doc, doc.selection(view.id).clone());
    let offset = doc.view_offset(view.id);
    let prompt = Prompt::new(
        delimiter.to_string().into(),
        Some('/'),
        |_, _| Vec::new(),
        move |cx, line, event| {
            let editor = &mut *cx.editor;
            let (view, doc) = helix_view::current!(editor);
            if doc.id() != saved.doc_id {
                return;
            }
            let saved_sel = saved.selection(doc);
            let pos = saved_sel.primary().cursor(doc.text().slice(..));
            doc.set_selection(view.id, saved_sel);
            let mut offset = offset;
            offset.anchor = offset.anchor.min(doc.text().len_chars());
            doc.set_view_offset(view.id, offset);
            editor.search.get_mut().preview = None;
            if event == PromptEvent::Update {
                editor.search.get_mut().stepped = None;
            }
            if event == PromptEvent::Update && editor.options.incsearch && !line.is_empty() {
                let (cmds, _) = search::parse_line(line, forward, editor.options.magic);
                let Some(cmd) = cmds.first() else {
                    return;
                };
                let last = LastPattern {
                    pattern: cmd.pattern.clone(),
                    magic: editor.options.magic,
                    no_smartcase: false,
                };
                let Ok(pattern) = compile(editor, &last) else {
                    return;
                };
                let text = helix_view::doc!(editor).text().slice(..);
                if let Some(m) = search::find(
                    text,
                    &pattern,
                    Start::At(pos),
                    &Search {
                        direction: direction(forward),
                        count: count.unwrap_or(1),
                        wrap: editor.options.wrapscan,
                        accept_start: false,
                        to_end: false,
                    },
                ) {
                    editor.search.get_mut().preview = Some(Preview {
                        pattern,
                        current: search::Match {
                            start: m.start,
                            end: m.end,
                        },
                    });
                    super::set_cursor(editor, m.pos);
                    editor.ensure_cursor_in_view(editor.tree.focus);
                }
            }
        },
    );
    let prompt = match typed {
        Some((line, cursor)) => prompt.with_line(line, cx.editor).typed_with_cursor(cursor),
        None => prompt,
    };
    cx.push_layer(Box::new(prompt));
}

pub(crate) fn step_preview(editor: &mut Editor, forward: bool) {
    let Some(preview) = editor.search.get_mut().preview.clone() else {
        return;
    };
    let text = helix_view::doc!(editor).text().slice(..);
    if let Some(m) = search::find(
        text,
        &preview.pattern,
        Start::At(preview.current.start),
        &Search {
            direction: direction(forward),
            count: 1,
            wrap: editor.options.wrapscan,
            accept_start: false,
            to_end: false,
        },
    ) {
        let current = search::Match {
            start: m.start,
            end: m.end,
        };
        editor.search.get_mut().stepped = Some(current);
        editor.search.get_mut().preview = Some(Preview { current, ..preview });
        super::set_cursor(editor, m.pos);
        editor.ensure_cursor_in_view(editor.tree.focus);
    }
}

pub(crate) fn finish_line(line: Option<String>) -> EventResult {
    EventResult::Consumed(Some(Box::new(move |compositor, cx| {
        compositor.pop();
        if let Some(view) = compositor.find::<EditorView>() {
            if let EventResult::Consumed(Some(callback)) = view.line_read(line, cx) {
                callback(compositor, cx);
            }
        }
    })))
}

pub(crate) fn nohlsearch(
    cx: &mut crate::compositor::Context,
    _: helix_core::command_line::Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        cx.editor.search.get_mut().highlight = false;
    }
    Ok(())
}

/// Search highlighting sits below the cursor/Visual region, even in an
/// unfocused window. An incsearch preview does not replace the last pattern.
pub(crate) fn highlights(
    editor: &Editor,
    view: &helix_view::View,
    doc: &helix_view::Document,
    overlays: &mut Vec<helix_core::syntax::OverlayHighlights>,
) {
    use helix_core::syntax::OverlayHighlights;
    let state = editor.search.borrow();
    let preview = state.preview.clone();
    let last = state.last.clone();
    let show = editor.options.hlsearch && (state.highlight || preview.is_some());
    drop(state);
    if show {
        let pattern = preview
            .as_ref()
            .map(|p| p.pattern.clone())
            .or_else(|| compile_for(editor, doc, last.as_ref()?).ok());
        let style = editor
            .theme
            .find_highlight("ui.highlight.search")
            .or_else(|| editor.theme.find_highlight("ui.selection"));
        if let (Some(pattern), Some(highlight)) = (pattern, style) {
            let text = doc.text().slice(..);
            let first = text::line_of(text, doc.view_offset(view.id).anchor);
            let last = view.estimate_last_doc_line(doc);
            let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
            for m in pattern
                .matches(text, first)
                .take_while(|m| text::line_of(text, m.start) <= last)
            {
                let end = m.end.max(m.start + 1).min(text.len_chars());
                if let Some(prior) = ranges.last_mut().filter(|range| range.end >= m.start) {
                    prior.end = prior.end.max(end);
                } else {
                    ranges.push(m.start..end);
                }
            }
            overlays.push(OverlayHighlights::Homogeneous { highlight, ranges });
        }
    }
    if view.id == editor.tree.focus {
        if let (Some(preview), Some(highlight)) =
            (preview, editor.theme.find_highlight("ui.cursor.match"))
        {
            let m = preview.current;
            overlays.push(OverlayHighlights::single(highlight, m.start..m.end));
        }
    }
}
