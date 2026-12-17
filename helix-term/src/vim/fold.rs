//! Family `fold` (ticket 27): folding.
//!
//! Here are the commands that make and delete the folds of
//! `foldmethod=manual` (`zf`, `zF`, `zd`, `zD`, `zE` and `:fold`), those
//! that open and close folds (`zo zO zc zC za zA zv zx zX`, `:foldopen`,
//! `:foldclose`), those that set `foldlevel` and `foldenable`
//! (`zm zM zr zR zn zN zi`), the Motions over folds (`zj zk [z ]z`), and
//! `:folddoopen` and `:folddoclosed`. Here is also what the other
//! commands ask about folds: the closed fold a line is in, which an
//! Operator takes whole, and the commands that open the folds at the
//! cursor as `foldopen` says. The folds themselves, how
//! `foldmethod=indent` computes them, how they follow the lines that come
//! and go, and what displays a closed one as one line, are in
//! [`helix_view::folds`].

use helix_core::command_line::Args;
use helix_view::{
    document::Mode,
    editor::SetScope,
    folds::Reach,
    options::{Opt, Value},
    Editor,
};

use helix_view::{folds::Folds, folds::Shown, input::KeyEvent};

use super::{
    ex, ex::line, keys, text, visual, Bindings, Command, Cx, Motion, MotionCx, MotionKind,
    Operator, Region, RegionKind, Target,
};
use crate::{compositor, ui::PromptEvent};

const NO_CREATE: &str = "E350: Cannot create fold with current 'foldmethod'";
const NO_DELETE: &str = "E351: Cannot delete fold with current 'foldmethod'";
const NO_ERASE: &str = "E352: Cannot erase folds with current 'foldmethod'";
const NO_FOLD: &str = "E490: No fold found";

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_visual(&[
        ("zf", "Fold selection"),
        ("zd", "Delete folds in selection"),
        ("zD", "Delete folds recursively in selection"),
    ]);
    bindings.describe_normal(&[
        ("zf", "Create fold over motion"),
        ("zF", "Fold counted lines"),
        ("zd", "Delete fold"),
        ("zD", "Delete fold recursively"),
        ("zE", "Eliminate all folds"),
        ("zo", "Open fold"),
        ("zO", "Open folds recursively"),
        ("zc", "Close fold"),
        ("zC", "Close folds recursively"),
        ("za", "Toggle fold"),
        ("zA", "Toggle folds recursively"),
        ("zv", "Open folds to reveal line"),
        ("zx", "Reapply fold level and reveal line"),
        ("zX", "Reapply fold level"),
        ("zm", "Decrease fold level"),
        ("zM", "Close all folds"),
        ("zr", "Increase fold level"),
        ("zR", "Open all folds"),
        ("zn", "Disable folding"),
        ("zN", "Enable folding"),
        ("zi", "Toggle folding"),
        ("zj", "Next fold start"),
        ("zk", "Previous fold end"),
        ("[z", "Start of current fold"),
        ("]z", "End of current fold"),
    ]);
    bindings.operator(
        "zf",
        Some("Create fold over lines"),
        Operator {
            typed: Some(typed_create),
            ..Operator::new(create)
        },
    );
    bindings.normal("zF", Command::new(create_lines));
    bindings.normal("zd", Command::new(|cx| delete(cx, false)));
    bindings.normal("zD", Command::new(|cx| delete(cx, true)));
    bindings.normal("zE", Command::new(eliminate));
    // in Visual mode `zE` leaves what is selected as it is
    bindings.visual("zE", Command::new(eliminate));
    bindings.visual("zf", Command::new(visual_create));
    bindings.visual("zd", Command::new(|cx| visual_delete(cx, false)));
    bindings.visual("zD", Command::new(|cx| visual_delete(cx, true)));

    bindings.normal("zo", Command::new(|cx| open(cx, false)));
    bindings.normal("zO", Command::new(|cx| open(cx, true)));
    bindings.normal("zc", Command::new(|cx| close(cx, false)));
    bindings.normal("zC", Command::new(|cx| close(cx, true)));
    bindings.normal("za", Command::new(|cx| toggle(cx, false)));
    bindings.normal("zA", Command::new(|cx| toggle(cx, true)));
    bindings.normal("zv", Command::new(view_line));
    bindings.normal("zx", Command::new(|cx| update(cx, true)));
    bindings.normal("zX", Command::new(|cx| update(cx, false)));
    bindings.normal("zm", Command::new(more));
    bindings.normal("zM", Command::new(close_all));
    bindings.normal("zr", Command::new(reduce));
    bindings.normal("zR", Command::new(open_all));
    bindings.normal("zn", Command::new(|cx| set_enable(cx.helix.editor, false)));
    bindings.normal("zN", Command::new(|cx| set_enable(cx.helix.editor, true)));
    bindings.normal("zi", Command::new(invert_enable));
    bindings.visual("zo", Command::new(|cx| visual_set(cx, true, false)));
    bindings.visual("zO", Command::new(|cx| visual_set(cx, true, true)));
    bindings.visual("zc", Command::new(|cx| visual_set(cx, false, false)));
    bindings.visual("zC", Command::new(|cx| visual_set(cx, false, true)));

    bindings.motion(
        "zj",
        Motion::jump(|cx| {
            let step: Step = |folds, line, shown| folds.next_start(line, shown);
            over_folds(cx, step, MotionKind::Linewise)
        }),
    );
    bindings.motion(
        "zk",
        Motion::jump(|cx| {
            let step: Step = |folds, line, shown| folds.previous_end(line, shown);
            over_folds(cx, step, MotionKind::Linewise)
        }),
    );
    // these two give an Operator the lines before the one they end in
    bindings.motion(
        "[z",
        Motion::jump(|cx| {
            let step: Step = |folds, line, shown| folds.open_edge(line, false, shown);
            over_folds(cx, step, MotionKind::Exclusive)
        }),
    );
    bindings.motion(
        "]z",
        Motion::jump(|cx| {
            let step: Step = |folds, line, shown| folds.open_edge(line, true, shown);
            over_folds(cx, step, MotionKind::Exclusive)
        }),
    );
}

/// Where a Motion over folds goes from a line.
type Step = fn(&Folds, usize, Shown) -> Option<usize>;

/// `zj`, `zk`, `[z` and `]z`: `count` times to the line `step` gives, as
/// far as it gives one. The cursor goes to the start of the line, and the
/// column vertical Motions aim for stays what it is.
fn over_folds(cx: &MotionCx, step: Step, kind: MotionKind) -> Option<Target> {
    let (view, doc) = helix_view::current_ref!(cx.editor);
    let shown = view.folds_shown(doc);
    let folds = doc.folds(view.id)?;
    let from = text::line_of(cx.text, cx.pos);
    let mut line = from;
    for _ in 0..cx.count {
        match step(folds, line, shown) {
            Some(next) => line = next,
            None => break,
        }
    }
    let line = line.min(text::last_line(cx.text));
    (line != from).then(|| Target {
        pos: text::line_start(cx.text, line),
        kind,
        want_column: Some(cx.want_column),
        takes_line_break: false,
        failed: false,
    })
}

/// The first and the last line of the closed fold the current window
/// displays in place of `line`.
pub(crate) fn closed_at(editor: &Editor, line: usize) -> Option<(usize, usize)> {
    let (view, doc) = helix_view::current_ref!(editor);
    let folds = doc.folds(view.id)?;
    folds.closed_at(line, view.folds_shown(doc))
}

/// Whether the current window displays a closed fold.
pub(super) fn any_closed(editor: &Editor) -> bool {
    let (view, doc) = helix_view::current_ref!(editor);
    doc.folds(view.id)
        .is_some_and(|folds| !folds.closed(view.folds_shown(doc)).is_empty())
}

/// The region an Operator works on where it was given `region`: a closed
/// fold the region starts or ends in is taken whole.
///
/// A region of no characters stays what it is.
pub(super) fn whole(editor: &Editor, mut region: Region) -> Region {
    if region.kind == RegionKind::Charwise && region.start == region.end {
        return region;
    }
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let last = match region.kind {
        // the position after the last character may be in the next line
        RegionKind::Charwise if region.end > region.start => region.end - 1,
        _ => region.end,
    };
    let (first, last) = (text::line_of(text, region.start), text::line_of(text, last));
    if let Some((start, _)) = closed_at(editor, first) {
        region.start = text::line_start(text, start);
    }
    if let Some((_, end)) = closed_at(editor, last) {
        region.end = match region.kind {
            RegionKind::Linewise => text::line_start(text, end),
            // what was selected up to the line break keeps it
            RegionKind::Charwise => region.end.max(text::line_end(text, end)),
        };
    }
    region
}

/// The region between the cursor and the target of a charwise Motion,
/// where closed folds are taken whole as the Oracle takes them: only by a
/// Motion that goes forward. The region then starts at the start of the
/// fold the cursor is in, and ends at the end of the fold the target is
/// in, unless the Motion is exclusive and its target is in column 0.
/// Gives that region, and the one the Motion gives where nothing is
/// folded.
pub(super) fn of_motion(editor: &Editor, cursor: usize, target: &Target) -> (Region, Region) {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.buffer_text();
    let given = Region::of_motion(text, cursor, target);
    if target.kind == MotionKind::Linewise || target.pos <= cursor {
        return (given, given);
    }
    let inclusive = target.kind == MotionKind::Inclusive;
    let start = match closed_at(editor, text::line_of(text, cursor)) {
        Some((first, _)) => text::line_start(text, first),
        None => cursor,
    };
    let last = text::line_of(text, target.pos);
    let in_line = inclusive || target.pos > text::line_start(text, last);
    let region = match closed_at(editor, last).filter(|_| in_line) {
        Some((_, end)) => Region {
            start,
            end: text::line_end(text, end),
            // the line was not given up: the Motion ended in it
            end_adjusted: false,
            exclusive: false,
            ..given
        },
        None => Region::of_motion(text, start, target),
    };
    (region, given)
}

/// The last line of the closed fold that a region of characters was made
/// to end at the end of, from `cursor` on.
pub(super) fn end_marked(editor: &Editor, region: &Region, cursor: usize) -> Option<usize> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let forward = region.kind == RegionKind::Charwise && region.end > cursor;
    let line = ends_in(editor, region).filter(|_| forward)?;
    (region.end == text::line_end(text, line)).then_some(line)
}

/// The last line of the closed fold that the charwise `region` ends in.
pub(super) fn ends_in(editor: &Editor, region: &Region) -> Option<usize> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let last = text::line_of(text, region.end.saturating_sub(1).max(region.start));
    closed_at(editor, last).map(|(_, end)| end)
}

/// What follows an Operator on a charwise region that was made to end at
/// the end of `line`, the last line of a closed fold: where the Operator
/// left the mark `]` on the last character of that line, the mark goes
/// after it, as in the Oracle.
pub(super) fn mark_end(editor: &mut Editor, line: usize) {
    let doc = helix_view::doc_mut!(editor);
    let text = doc.text().slice(..);
    if line > text::last_line(text) {
        return;
    }
    let (last, end) = (text::line_last_char(text, line), text::line_end(text, line));
    if last < end && doc.change_marks[1] == Some(text::coords(text, last)) {
        doc.change_marks[1] = Some(text::coords(text, end));
    }
}

/// What follows a command in charwise and linewise Visual mode: the area
/// takes a closed fold whole. An end of the area that is in one goes to
/// the start of its first line, if it is the first of the two ends, or
/// to the end of its last line. The column vertical Motions aim for
/// stays what it is.
pub(super) fn settle_visual(state: &mut super::State, editor: &mut Editor) {
    // what the dot command selects again is as many lines or characters
    // as before, whatever is folded
    if !editor.mode.is_visual() || state.visual_repeated {
        return;
    }
    let (head, anchor) = (super::cursor(editor), state.visual_anchor);
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let whole = |pos: usize, first: bool| match closed_at(editor, text::line_of(text, pos)) {
        Some((start, _)) if first => text::line_start(text, start),
        Some((_, end)) => text::line_end(text, end),
        None => pos,
    };
    let forward = head >= anchor;
    let (new_anchor, new_head) = (whole(anchor, forward), whole(head, !forward));
    if (new_anchor, new_head) != (anchor, head) {
        let column = state
            .want_column
            .or_else(|| Some(text::column_of(text, head, doc.tab_width())));
        state.visual_anchor = new_anchor;
        visual::extend(editor, new_anchor, new_head);
        state.want_column = column;
    }
}

/// Puts the cursor at the start of the first line of `region` if that is
/// the first line of a closed fold the cursor is in below it: an
/// Operator that takes the fold whole starts from there.
pub(super) fn start_at_fold(editor: &mut Editor, region: &Region) {
    let pos = super::cursor(editor);
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let (line, first) = (text::line_of(text, pos), text::line_of(text, region.start));
    if line > first && closed_at(editor, line).is_some_and(|(start, _)| start == first) {
        let start = text::line_start(text, first);
        super::set_cursor(editor, start);
    }
}

/// The region of a doubled Operator such as `dd`: `count` lines from the
/// line of the cursor, where the lines of a closed fold count as one
/// line. `None` if a count asks for lines after the last one.
pub(super) fn doubled(editor: &Editor, cursor: usize, count: usize) -> Option<Region> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let first = text::line_of(text, cursor);
    if count > 1 && counted(editor, first, 1) >= text::last_line(text) {
        return None;
    }
    let lines = Region::of_lines(text, cursor, 1)?;
    Some(Region {
        end: text::line_start(text, counted(editor, first, count)),
        ..lines
    })
}

/// What `foldopen` calls the command with the keys `keys`: the item of
/// the option that makes the command open the folds at the cursor.
fn opened_by(keys: &[KeyEvent]) -> Option<&'static str> {
    let is = |names: &[&str]| names.iter().any(|name| keys::parse(name) == keys);
    // a command and the character or the line it takes
    let starts =
        |names: &[&str]| is(names) || names.iter().any(|name| keys::parse(name) == keys[..1]);
    if keys.is_empty() {
        None
    } else if is(&[
        "h", "l", "0", "^", "$", "<Left>", "<Right>", "<BS>", "<Space>", "<End>", "<C-h>", ";",
        ",", "w", "b", "e", "W", "B", "E",
    ]) || (starts(&["f", "F", "t", "T"]) && keys.len() == 2)
    {
        Some("hor")
    } else if is(&[
        "(", ")", "{", "}", "[[", "]]", "[]", "][", "[(", "[{", "])", "]}", "[m", "]m", "[M", "]M",
    ]) {
        Some("block")
    } else if is(&["G", "gg"]) {
        Some("jump")
    } else if is(&["%"]) {
        Some("percent")
    } else if starts(&["/", "?"]) || is(&["n", "N", "*", "#", "g*", "g#"]) {
        Some("search")
    } else if (starts(&["'", "`"]) && keys.len() == 2) || is(&["g;", "g,", "<C-o>", "<Tab>"]) {
        Some("mark")
    } else if is(&["u", "<C-r>", "<Undo>"]) {
        Some("undo")
    } else if is(&["<C-]>", "<C-t>"]) {
        Some("tag")
    } else {
        None
    }
}

/// Whether `keys` are a Motion that aims for the screen column it ends in
/// from then on, also where the cursor is in a closed fold and counts as
/// in the first column: `g$` and `gm`.
pub(super) fn sets_column(keys: &[KeyEvent]) -> bool {
    ["g$", "g<End>", "gm"]
        .iter()
        .any(|name| keys::parse(name) == keys)
}

/// Whether `keys` are a command that undoes or redoes.
pub(super) fn is_undo(keys: &[KeyEvent]) -> bool {
    opened_by(keys) == Some("undo") || keys == keys::parse("U")
}

/// What follows a Normal-mode command with the keys `keys`: the folds at
/// the cursor open if `foldopen` names the command.
/// `changed` says whether the command changed the text: undo that had
/// nothing to undo opens none.
pub(super) fn after_command(editor: &mut Editor, keys: &[KeyEvent], changed: bool) {
    let Value::String(items) = editor.option(Opt::Foldopen) else {
        return;
    };
    let named = |item: &str| items.split(',').any(|named| named == item);
    let item = opened_by(keys).filter(|&item| item != "undo" || changed);
    if item.is_some_and(named) {
        view_cursor(editor);
    }
}

/// A command that `foldopen` calls `item` put the cursor somewhere: the
/// folds at the cursor open if the option names the item. For the
/// commands that are no keys, or that end after their keys: the jumps of
/// the quickfix lists and those to a tag.
pub(crate) fn open_for(editor: &mut Editor, item: &str) {
    let named = match editor.option(Opt::Foldopen) {
        Value::String(items) => items.split(',').any(|named| named == item),
        _ => false,
    };
    if named {
        view_cursor(editor);
    }
}

/// What follows a command when no key is typed ahead, in Normal and in
/// Visual mode: with `all` in `foldopen` the folds at the cursor open.
/// Keys typed ahead, of a mapping or a macro too, see them closed.
pub(super) fn before_waiting(editor: &mut Editor) {
    let all = match editor.option(Opt::Foldopen) {
        Value::String(items) => items.split(',').any(|item| item == "all"),
        _ => false,
    };
    if all {
        view_cursor(editor);
    }
}

/// Whether the Motion with the keys `keys`, typed in a closed fold,
/// leaves it from its end or its start: the Motions over words, to which
/// its lines are one line, and a search, which finds nothing in it. Gives
/// whether the Motion goes forward.
pub(super) fn leaves_fold(editor: &Editor, keys: &[KeyEvent]) -> Option<bool> {
    let is = |names: &[&str]| names.iter().any(|name| keys::parse(name) == keys);
    let starts = |name: &str| keys.first() == keys::parse(name).first();
    // the direction of the last search
    let forward = editor.search.borrow().forward;
    if let Some(forward) = leaves_fold_by_words(keys) {
        Some(forward)
    } else if starts("/") {
        Some(true)
    } else if starts("?") {
        Some(false)
    } else if is(&["n"]) {
        Some(forward)
    } else if is(&["N"]) {
        Some(!forward)
    } else {
        None
    }
}

/// Whether `keys` are a Motion over words, to which the lines of a closed
/// fold are one line at each of its steps, and whether it goes forward.
pub(super) fn leaves_fold_by_words(keys: &[KeyEvent]) -> Option<bool> {
    let is = |names: &[&str]| names.iter().any(|name| keys::parse(name) == keys);
    if is(&["w", "W", "e", "E"]) {
        Some(true)
    } else {
        is(&["b", "B"]).then_some(false)
    }
}

/// Where the Motion with the keys `keys` starts from in place of the
/// cursor at `pos`, if that is in a closed fold and the Motion leaves it
/// (see [`leaves_fold`]): the last character of the fold, or its first.
pub(super) fn motion_start(editor: &Editor, keys: &[KeyEvent], pos: usize) -> Option<usize> {
    let forward = leaves_fold(editor, keys)?;
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let (first, last) = closed_at(editor, text::line_of(text, pos))?;
    Some(if forward {
        text::line_last_char(text, last)
    } else {
        text::line_start(text, first)
    })
}

/// What follows a key of Insert mode: the folds at the cursor open when
/// Insert mode starts and when the text changes, after every key if
/// `foldopen` says `insert`, and after a key that moves the cursor in its
/// line (`in_line`) if it says `hor`.
pub(super) fn after_insert_key(editor: &mut Editor, changed: bool, in_line: bool) {
    let always = match editor.option(Opt::Foldopen) {
        Value::String(items) => items
            .split(',')
            .any(|item| item == "insert" || item == "all" || (in_line && item == "hor")),
        _ => false,
    };
    if changed || always {
        view_cursor(editor);
    }
}

/// Puts the cursor in the first line of the closed fold it is in, in its
/// column, if it is no longer in the line `before` but in the last line of
/// the buffer.
pub(super) fn rest_at_start(editor: &mut Editor, before: usize) {
    let pos = super::cursor(editor);
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let (line, column) = text::coords(text, pos);
    // the lines that went were the last ones, and the cursor came up
    let came_up = line == text::last_line(text) && line != before;
    let Some((first, _)) = closed_at(editor, line).filter(|&(first, _)| came_up && line != first)
    else {
        return;
    };
    let pos = (text::line_start(text, first) + column).min(text::line_last_char(text, first));
    super::set_cursor(editor, pos);
}

/// Opens the folds that hide the line of the cursor, as `zv` does.
pub(crate) fn view_cursor(editor: &mut Editor) {
    let (view, doc) = helix_view::current!(editor);
    // An insert or undo may have just changed which indent fold hides
    // the cursor. Open that fold, not the one at the old line number.
    if view.options.values.foldmethod == "indent" {
        doc.sync_folds(view.id, true);
    }
    view_before_update(editor);
}

/// Shifting reveals the cursor before the indent levels are updated.
pub(crate) fn view_before_update(editor: &mut Editor) {
    let pos = super::cursor(editor);
    let (view, doc) = helix_view::current!(editor);
    if doc.folds(view.id).is_none() {
        return;
    }
    let line = text::line_of(doc.text().slice(..), pos);
    let shown = view.folds_shown(doc);
    doc.folds_mut(view.id).view(line, shown);
}

/// The commands that always refuse non-manual folds.
pub(super) fn requires_manual(path: &[KeyEvent]) -> bool {
    matches!(path, [z, key] if z.unmodified_char() == Some('z') && matches!(key.unmodified_char(), Some('f' | 'F' | 'd' | 'D' | 'E')))
}

/// Whether folds are made by hand in the current window.
pub(super) fn manual(editor: &Editor) -> bool {
    editor.option(Opt::Foldmethod) == Value::String("manual".into())
}

/// Says why the command cannot run, and gives it up.
fn refuse(cx: &mut Cx, message: &'static str) {
    cx.helix.editor.set_error(message);
    cx.fail();
}

/// Sets `foldenable` in the current window, as `zf` and `zF` do as soon
/// as they are typed: also where no fold comes of it.
fn enable(editor: &mut Editor) {
    set_enable(editor, true);
}

/// What `zf` does as soon as it is typed: it sets `foldenable`. Where
/// folds are not made by hand it gives up, before it reads a Motion: the
/// keys after it are commands of their own.
fn typed_create(editor: &mut Editor) -> bool {
    if !manual(editor) {
        editor.set_error(NO_CREATE);
        return false;
    }
    enable(editor);
    true
}

/// `zn` and `zN`: sets `foldenable` in the current window.
fn set_enable(editor: &mut Editor, enable: bool) {
    editor.set_option(Opt::Foldenable, Value::Bool(enable), SetScope::Local);
}

/// `zi`: inverts `foldenable`.
fn invert_enable(cx: &mut Cx) {
    let enabled = helix_view::view!(cx.helix.editor).options.values.foldenable;
    set_enable(cx.helix.editor, !enabled);
}

/// The line of the cursor.
fn cursor_line(cx: &Cx) -> usize {
    cx.with_text(|t| text::line_of(t, cx.cursor()))
}

/// How far `zo` and `zc` go, and `zO` and `zC` (`all`).
fn reach(cx: &Cx, all: bool) -> Reach {
    if all {
        Reach::All
    } else {
        Reach::Levels(cx.count1())
    }
}

/// Opens folds at `line` of the current window, or closes them. Says
/// whether the line is in a fold.
fn set_at(editor: &mut Editor, line: usize, open: bool, reach: Reach) -> bool {
    let (view, doc) = helix_view::current!(editor);
    let shown = view.folds_shown(doc);
    let folds = doc.folds_mut(view.id);
    if open {
        folds.open(line, reach, shown)
    } else {
        folds.close(line, reach, shown)
    }
}

/// `zo` and `zO`: opens the closed fold at the cursor, with a count that
/// many of them, with `all` every one.
fn open(cx: &mut Cx, all: bool) {
    let (line, reach) = (cursor_line(cx), reach(cx, all));
    if !set_at(cx.helix.editor, line, true, reach) {
        refuse(cx, NO_FOLD);
    }
}

/// `zc` and `zC`: closes the fold at the cursor, with a count that many
/// around it, with `all` every one. `foldenable` is set, also where there
/// is no fold.
fn close(cx: &mut Cx, all: bool) {
    let (line, reach) = (cursor_line(cx), reach(cx, all));
    let found = set_at(cx.helix.editor, line, false, reach);
    enable(cx.helix.editor);
    if !found {
        refuse(cx, NO_FOLD);
    }
}

/// `za` and `zA`: on a fold that is displayed closed `zo` and `zO`,
/// elsewhere `zc` and `zC`.
fn toggle(cx: &mut Cx, all: bool) {
    let line = cursor_line(cx);
    let (view, doc) = helix_view::current_ref!(cx.helix.editor);
    let closed = doc
        .folds(view.id)
        .and_then(|folds| folds.closed_at(line, view.folds_shown(doc)));
    if closed.is_some() {
        open(cx, all);
    } else {
        close(cx, all);
    }
}

/// `zv`: opens the folds that hide the line of the cursor.
fn view_line(cx: &mut Cx) {
    view_cursor(cx.helix.editor);
}

/// `zX`, and `zx` with `view`: every fold is again as `foldlevel` says,
/// `foldenable` is set, and `zx` then does `zv`.
fn update(cx: &mut Cx, and_view: bool) {
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.folds_mut(view.id).reset();
    enable(cx.helix.editor);
    if and_view {
        view_line(cx);
    }
}

/// The `foldlevel` of the current window, and how many folds the line
/// that is in most folds is in.
fn levels(editor: &Editor) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(editor);
    let depth = doc.folds(view.id).map_or(0, |folds| folds.depth());
    (view.options.values.foldlevel.max(0) as usize, depth)
}

/// Sets `foldlevel` in the current window: every fold is then as it says.
fn set_level(editor: &mut Editor, level: usize) {
    editor.set_option(Opt::Foldlevel, Value::Number(level as i64), SetScope::Local);
}

/// `zm`: takes the count from `foldlevel` and sets `foldenable`.
fn more(cx: &mut Cx) {
    let (level, _) = levels(cx.helix.editor);
    set_level(cx.helix.editor, level.saturating_sub(cx.count1()));
    enable(cx.helix.editor);
}

/// `zM`: sets `foldlevel` to 0 and sets `foldenable`.
fn close_all(cx: &mut Cx) {
    set_level(cx.helix.editor, 0);
    enable(cx.helix.editor);
}

/// `zr`: adds the count to `foldlevel`, up to the level of the deepest
/// fold. Where that changes nothing the folds stay as they are.
fn reduce(cx: &mut Cx) {
    let (level, depth) = levels(cx.helix.editor);
    let new = level.saturating_add(cx.count1()).min(depth);
    if new != level {
        set_level(cx.helix.editor, new);
    }
}

/// `zR`: sets `foldlevel` to the level of the deepest fold.
fn open_all(cx: &mut Cx) {
    let (_, depth) = levels(cx.helix.editor);
    set_level(cx.helix.editor, depth);
}

/// Opens or closes folds at the lines `first` to `last` of the current
/// window, one level of them or with `all` every one. Says whether there
/// was a fold.
fn set_in(editor: &mut Editor, lines: (usize, usize), open: bool, all: bool) -> bool {
    let (view, doc) = helix_view::current!(editor);
    let shown = view.folds_shown(doc);
    doc.folds_mut(view.id).set_in(lines, open, all, shown)
}

/// `zo`, `zO`, `zc` and `zC` in Visual mode: opens or closes the folds at
/// the lines selected. Closing sets `foldenable`.
fn visual_set(cx: &mut Cx, open: bool, all: bool) {
    let (first, last, pos) = visual_lines(cx);
    let found = set_in(cx.helix.editor, (first, last), open, all);
    if !open {
        enable(cx.helix.editor);
    }
    cx.set_cursor(pos);
    if !found {
        refuse(cx, NO_FOLD);
    }
}

/// The first and the last line of the region of a Motion.
fn lines_of(cx: &Cx, region: &Region) -> (usize, usize) {
    cx.with_text(|t| {
        let last = match region.kind {
            // the position after the last character may be in the next line
            RegionKind::Charwise if region.end > region.start => region.end - 1,
            _ => region.end,
        };
        (text::line_of(t, region.start), text::line_of(t, last))
    })
}

/// The last of `count` lines from the line `first` on, where the lines of
/// a closed fold count as one line.
pub(super) fn counted(editor: &Editor, first: usize, count: usize) -> usize {
    let (_, doc) = helix_view::current_ref!(editor);
    let end_of = |line: usize| closed_at(editor, line).map_or(line, |(_, last)| last);
    let last_line = text::last_line(doc.text().slice(..));
    let mut line = end_of(first);
    for _ in 1..count {
        if line >= last_line {
            break;
        }
        line = end_of(line + 1);
    }
    line.min(last_line)
}

/// Where a command that works on lines from `first` on leaves the cursor
/// that would go to `pos`: a closed fold that holds the line is taken
/// whole, and the cursor goes to the start of its first line.
fn start_of(cx: &Cx, first: usize, pos: usize) -> usize {
    let (view, doc) = helix_view::current_ref!(cx.helix.editor);
    let closed = doc
        .folds(view.id)
        .and_then(|folds| folds.closed_at(first, view.folds_shown(doc)));
    match closed {
        Some((start, _)) => text::line_start(doc.text().slice(..), start),
        None => pos,
    }
}

/// Makes a closed fold of the lines `first` to `last` in the current
/// window.
fn fold_lines(editor: &mut Editor, first: usize, last: usize) {
    let (view, doc) = helix_view::current!(editor);
    let shown = view.folds_shown(doc);
    doc.folds_mut(view.id).create(first, last, shown);
}

/// `zf{motion}`: makes a closed fold of the lines of the region. The
/// cursor goes to the start of the region.
fn create(cx: &mut Cx, region: &Region) {
    if !manual(cx.helix.editor) {
        return refuse(cx, NO_CREATE);
    }
    let (first, mut last) = lines_of(cx, region);
    let mut pos = region.start;
    if cx.state.doubled {
        last = counted(cx.helix.editor, first, cx.count1());
        pos = start_in(cx, first, last, pos);
    }
    make(cx, first, last, pos);
}

/// What follows the making of a fold with `zf` or `zF`: if the cursor is
/// in a closed fold now, the column vertical Motions aim for is the first
/// one, wherever in its line the cursor stays. A fold of one line is not
/// closed, and leaves the column what it is.
fn aim_for_column_0_in_closed_fold(cx: &mut Cx) {
    let line = cursor_line(cx);
    if closed_at(cx.helix.editor, line).is_some() {
        cx.state.want_column = Some(0);
    }
}

/// Where `zF` and `zfzf` start from with the cursor at `pos`. On one line
/// they are `zf_`: the region starts at the first character of the line
/// that is no blank, if the cursor is after it.
fn start_in(cx: &Cx, first: usize, last: usize, pos: usize) -> usize {
    if first == last {
        pos.min(cx.with_text(|t| text::first_nonblank(t, first)))
    } else {
        pos
    }
}

/// Makes the fold of `zf` and leaves the cursor at `pos`, or at the start
/// of the closed fold the first line was in.
fn make(cx: &mut Cx, first: usize, last: usize, pos: usize) {
    let pos = start_of(cx, first, pos);
    fold_lines(cx.helix.editor, first, last);
    cx.set_cursor(pos);
    aim_for_column_0_in_closed_fold(cx);
}

/// `{count}zF`: makes a fold of `count` lines, as `zfzf` does. Unlike
/// `zf` it counts the lines before it sets `foldenable`.
fn create_lines(cx: &mut Cx) {
    let cursor = cx.cursor();
    let count = cx.count1();
    let region = cx.with_text(|t| Region::of_lines(t, cursor, count));
    let first = cx.with_text(|t| text::line_of(t, cursor));
    let last = counted(cx.helix.editor, first, count);
    if !manual(cx.helix.editor) {
        return refuse(cx, NO_CREATE);
    }
    enable(cx.helix.editor);
    if region.is_none() {
        return cx.fail();
    }
    let pos = start_in(cx, first, last, cursor);
    make(cx, first, last, pos);
}

/// Ends Visual mode. Gives the first and the last line of what was
/// selected, and where a command that works on these lines leaves the
/// cursor.
fn visual_lines(cx: &mut Cx) -> (usize, usize, usize) {
    let mode = cx.helix.editor.mode;
    let head = cx.cursor();
    let anchor = cx.state.visual_anchor;
    let region = visual::take_region(cx);
    let (first, last) = cx.with_text(|t| {
        let last = match mode {
            // What is selected up to the end of a line takes its line
            // break: it ends before the first character of the next
            // line, and that line is the last one, as in the Oracle.
            Mode::Visual => region.end,
            _ => anchor.max(head),
        };
        (text::line_of(t, anchor.min(head)), text::line_of(t, last))
    });
    let pos = cx.with_text(|t| match mode {
        // the cursor stays where it is in a line above the one the area
        // was started in
        Mode::VisualLine if text::line_of(t, head) < text::line_of(t, anchor) => head,
        // the corner of the block that is first in both directions
        Mode::VisualBlock => {
            let tab = helix_view::current_ref!(cx.helix.editor).1.tab_width();
            let column = text::column_of(t, anchor, tab).min(text::column_of(t, head, tab));
            text::at_column(t, first, column, tab)
        }
        _ => region.start,
    });
    (first, last, start_of(cx, first, pos))
}

/// `zf` in Visual mode: makes a closed fold of the lines selected.
fn visual_create(cx: &mut Cx) {
    // where it cannot make one, what is selected stays selected
    if !manual(cx.helix.editor) {
        return refuse(cx, NO_CREATE);
    }
    let (first, last, pos) = visual_lines(cx);
    enable(cx.helix.editor);
    fold_lines(cx.helix.editor, first, last);
    cx.set_cursor(pos);
    aim_for_column_0_in_closed_fold(cx);
}

/// `zd` and `zD`: deletes the fold at the cursor, with `recursive` the
/// folds in it too.
fn delete(cx: &mut Cx, recursive: bool) {
    if !manual(cx.helix.editor) {
        return refuse(cx, NO_DELETE);
    }
    let line = cx.with_text(|t| text::line_of(t, cx.cursor()));
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let shown = view.folds_shown(doc);
    if doc
        .folds_mut(view.id)
        .delete(line, recursive, shown)
        .is_none()
    {
        refuse(cx, NO_FOLD);
    }
}

/// `zd` and `zD` in Visual mode: deletes the folds at the lines selected,
/// one level of them or with `recursive` all.
fn visual_delete(cx: &mut Cx, recursive: bool) {
    if !manual(cx.helix.editor) {
        return refuse(cx, NO_DELETE);
    }
    let (first, last, pos) = visual_lines(cx);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    let shown = view.folds_shown(doc);
    let found = doc
        .folds_mut(view.id)
        .delete_in((first, last), recursive, shown);
    cx.set_cursor(pos);
    if !found {
        refuse(cx, NO_FOLD);
    }
}

/// `zE`: deletes every fold of the window.
fn eliminate(cx: &mut Cx) {
    if !manual(cx.helix.editor) {
        return refuse(cx, NO_ERASE);
    }
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.folds_mut(view.id).clear();
}

/// `:{range}fo[ld]`: makes a closed fold of the lines of the range. The
/// cursor stays where it is, and `foldenable` what it is.
pub fn fold(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let rest = args.first().unwrap_or_default().trim();
    if !rest.is_empty() {
        cx.editor
            .set_error(format!("E488: Trailing characters: {rest}"));
    } else if !manual(cx.editor) {
        cx.editor.set_error(NO_CREATE);
    } else {
        let (first, last) = line::lines(cx.editor);
        fold_lines(cx.editor, first, last);
    }
    Ok(())
}

/// `:{range}foldo[pen][!]` and `:{range}foldc[lose][!]`: opens or closes
/// one level of the folds at the lines of the range, with `!` (`all`)
/// every one.
pub fn set(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    open: bool,
    all: bool,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let rest = args.first().unwrap_or_default().trim();
    if !rest.is_empty() {
        cx.editor
            .set_error(format!("E488: Trailing characters: {rest}"));
    } else if !set_in(cx.editor, line::lines(cx.editor), open, all) {
        cx.editor.set_error(NO_FOLD);
    }
    Ok(())
}

/// `:[range]foldd[oopen] {cmd}` and `:[range]folddoc[losed] {cmd}`: runs
/// an Ex command at every line of the range (the buffer, if none is given)
/// that is not in a closed fold, or with `closed` that is in one. The
/// lines are found first, as `:global` finds them: what the command does
/// to the folds does not change where it runs.
pub fn each(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    closed: bool,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let command = args.first().unwrap_or_default().trim().to_string();
    if command.is_empty() {
        cx.editor.set_error("E471: Argument required");
        return Ok(());
    }
    let given = cx.editor.ex.range.is_some();
    let two = cx.editor.ex.range.is_some_and(|range| range.addresses >= 2);
    let lines = line::lines_given(cx.editor);
    let found: Vec<usize> = {
        let (view, doc) = helix_view::current_ref!(cx.editor);
        let shown = view.folds_shown(doc);
        let folds = doc.folds(view.id);
        let closed_at = |line: usize| folds.and_then(|folds| folds.closed_at(line, shown));
        let (first, last) = if two {
            // a closed fold at an end of a range of two addresses is
            // taken whole
            (
                closed_at(lines.0).map_or(lines.0, |(first, _)| first),
                closed_at(lines.1).map_or(lines.1, |(_, last)| last),
            )
        } else if given {
            lines
        } else {
            (0, text::last_line(doc.text().slice(..)))
        };
        (first..=last)
            .filter(|&line| closed_at(line).is_some() == closed)
            .collect()
    };
    // as `:global`: the place the cursor leaves is the context mark, what
    // the commands change is one undo step, and an error ends it
    if cx.editor.ex.global.is_some() {
        // inside a `:global` the command runs at the lines as they are
        for line in found {
            let pos = {
                let text = helix_view::doc!(cx.editor).text().slice(..);
                text::line_start(text, line.min(text::last_line(text)))
            };
            super::set_cursor(cx.editor, pos);
            line::execute(cx, &command, false)?;
            if cx.editor.is_err() {
                break;
            }
        }
    } else if found.is_empty() {
        super::jumps::set_pcmark(cx.editor);
    } else {
        ex::global::run_at_lines(cx, found, command, true);
    }
    Ok(())
}
