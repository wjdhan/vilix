//! Family `surround` (ticket 34): surround. Tree-sitter Text objects are in [`super::ts_objects`].
//!
//! `ys{motion}{char}` and `yss{char}` add a pair, `ds{char}` deletes one,
//! `cs{old}{new}` replaces one. They are Inherited features: the Oracle
//! binds none of these keys, because `s` is no Motion and no Text object.
//!
//! A bracket names its pair from either side: `(` and `)` both stand for
//! `(`…`)`. Any other character pairs with itself; `<CR>` puts a line
//! break before and after. Where a pair is looked
//! for, `m` stands for the nearest pair of any kind, and a count for the
//! count-th pair around the cursor.

use helix_core::{match_brackets::get_pair, surround, RopeSlice, Tendril, Transaction};

use super::{text, Arg, Bindings, Command, Cx, Operator, Region, RegionKind};

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("ds", "Remove surrounding pair"),
        ("cs", "Change surrounding pair"),
        ("ys", "Surround over motion"),
    ]);
    // `yss` is this Operator doubled: the engine reads the last key of an
    // Operator of several keys, typed again, as its doubled form
    bindings.operator_after_operator("ys", "Surround line text", Operator::change(add));
    let with_char = |run| Command {
        arg: Arg::Char(&[("delimiter", "Old surrounding pair (m: nearest)")]),
        ..Command::change(run)
    };
    bindings.command_after_operator("ds", with_char(delete));
    bindings.command_after_operator("cs", with_char(replace));
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The text `ys` puts a pair around: the region without the blanks it ends
/// in and, if it is linewise, without the indent of its first line and the
/// line break of its last.
fn extent(text: RopeSlice, region: &Region) -> (usize, usize) {
    let (start, mut end) = match region.kind {
        RegionKind::Charwise => (region.start, region.end.max(region.start)),
        RegionKind::Linewise => {
            let (first, last) = region.lines(text);
            let start = text::first_nonblank(text, first);
            (start, text::line_end(text, last).max(start))
        }
    };
    while end > start && is_blank(text.char(end - 1)) {
        end -= 1;
    }
    (start, end)
}

/// Makes the two edits of a surround command as one Change: the text from
/// the first position to the second becomes the character, or nothing. A
/// line break is the one of the buffer.
fn edit(cx: &mut Cx, changes: [(usize, usize, Option<char>); 2]) {
    cx.begin_change(cx.cursor());
    let doc = helix_view::doc!(cx.helix.editor);
    let changes = changes.map(|(from, to, ch)| {
        let text = ch.map(|ch| match ch {
            '\n' => Tendril::from(doc.line_ending.as_str()),
            ch => Tendril::from_iter([ch]),
        });
        (from, to, text)
    });
    let transaction = Transaction::change(doc.text(), changes.into_iter());
    cx.apply(&transaction);
}

/// `ys{motion}`: waits for the character that names the pair.
pub(super) fn add(cx: &mut Cx, region: &Region) {
    let region = *region;
    cx.read_char_with_label(crate::guidance::NEW_PAIR, move |cx, ch| {
        let (open, close) = get_pair(ch);
        let (start, end) = cx.with_text(|text| extent(text, &region));
        edit(cx, [(start, start, Some(open)), (end, end, Some(close))]);
        // on the pair, or after a line break on the text it is around
        let line_break = helix_view::doc!(cx.helix.editor).line_ending.len_chars();
        cx.set_cursor(start + if open == '\n' { line_break } else { 0 });
    });
}

/// Where the count-th pair of `ch` around the cursor opens and closes.
/// Says why and fails if there is none.
fn find(cx: &mut Cx, ch: char, count: usize) -> Option<(usize, usize)> {
    // `m`: the nearest pair of any kind
    let ch = (ch != 'm').then_some(ch);
    let (view, doc) = helix_view::current_ref!(cx.helix.editor);
    let (text, selection) = (doc.text().slice(..), doc.selection(view.id));
    match surround::get_surround_pos(doc.syntax(), text, selection, ch, count) {
        Ok(found) => Some((found[0], found[1])),
        Err(error) => {
            cx.helix.editor.set_error(error.to_string());
            cx.fail();
            None
        }
    }
}

/// `ds{char}`: deletes the pair. The cursor stays on its character.
fn delete(cx: &mut Cx) {
    let Some(ch) = cx.arg else { return };
    let Some((open, close)) = find(cx, ch, cx.count1()) else {
        return;
    };
    let cursor = cx.cursor();
    edit(cx, [(open, open + 1, None), (close, close + 1, None)]);
    cx.set_cursor(cursor - usize::from(open < cursor) - usize::from(close < cursor));
}

/// `cs{old}`: waits for the character that names the new pair.
fn replace(cx: &mut Cx) {
    let (Some(old), count) = (cx.arg, cx.count1()) else {
        return;
    };
    cx.read_char_with_label(crate::guidance::NEW_PAIR, move |cx, new| {
        let Some((open, close)) = find(cx, old, count) else {
            return;
        };
        let cursor = cx.cursor();
        let (new_open, new_close) = get_pair(new);
        edit(
            cx,
            [
                (open, open + 1, Some(new_open)),
                (close, close + 1, Some(new_close)),
            ],
        );
        cx.set_cursor(cursor);
    });
}
