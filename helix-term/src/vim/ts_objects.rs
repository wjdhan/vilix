//! Text objects that ask the syntax tree, the diff or the nearest pair, of
//! family `surround` (ticket 34, and ticket 23 of the Helix parity run).
//!
//! After an Operator and in Visual mode. They are Inherited features on keys
//! the Oracle leaves unbound:
//!
//! | keys | object | Helix |
//! |---|---|---|
//! | `af` `if` | a function | `maf` `mif` |
//! | `ac` `ic` | a class or type | `mat` `mit` |
//! | `aa` `ia` | an argument or parameter | `maa` `mia` |
//! | `aC` `iC` | a comment | `mac` `mic` |
//! | `aT` `iT` | a test | `maT` `miT` |
//! | `ae` `ie` | an entry of a data structure | `mae` `mie` |
//! | `ax` `ix` | an (X)HTML element | `max` `mix` |
//! | `am` `im` | the nearest pair of brackets | `mam` `mim` |
//! | `ag` `ig` | a change against the diff base | `mag` `mig` |
//!
//! What each of the first seven covers is what the textobject queries of the
//! buffer's language capture. `c` is the class here, since ticket 34, and
//! `t` is the Oracle's tag: so the comment has `C`.
//!
//! A count takes the count-th such object around the cursor, counted
//! outwards. In a buffer with no grammar, or where nothing of the kind is
//! around the cursor, the object finds nothing.

use helix_core::{graphemes::next_grapheme_boundary, surround, Range};
use helix_view::document::Mode;

use super::{text, Bindings, MotionCx, Region, RegionKind, TextObject};

/// Registers the bindings of this module.
pub(super) fn register(bindings: &mut Bindings) {
    let mut bind = |keys: &str, doc, run| bindings.text_object(keys, TextObject { doc, run });
    bind("af", "Around function", |cx| object(cx, "function.around"));
    bind("if", "Inner function", |cx| object(cx, "function.inside"));
    bind("ac", "Around class", |cx| object(cx, "class.around"));
    bind("ic", "Inner class", |cx| object(cx, "class.inside"));
    bind("aa", "Around argument", |cx| object(cx, "parameter.around"));
    bind("ia", "Inner argument", |cx| object(cx, "parameter.inside"));
    bind("aC", "Around comment", |cx| object(cx, "comment.around"));
    bind("iC", "Inner comment", |cx| object(cx, "comment.inside"));
    bind("aT", "Around test", |cx| object(cx, "test.around"));
    bind("iT", "Inner test", |cx| object(cx, "test.inside"));
    bind("ae", "Around entry", |cx| object(cx, "entry.around"));
    bind("ie", "Inner entry", |cx| object(cx, "entry.inside"));
    bind("ax", "Around (X)HTML element", |cx| {
        object(cx, "xml-element.around")
    });
    bind("ix", "Inner (X)HTML element", |cx| {
        object(cx, "xml-element.inside")
    });
    bind("am", "Around nearest pair", |cx| pair(cx, true));
    bind("im", "Inner nearest pair", |cx| pair(cx, false));
    bind("ag", "Around change", change);
    bind("ig", "Inner change", change);
}

/// The region of an object, as its tree or its diff gives it: no Motion
/// made it.
fn region(kind: RegionKind, start: usize, end: usize) -> Region {
    Region {
        kind,
        start,
        end,
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    }
}

/// The count-th smallest capture named `capture` that holds the cursor.
fn object(cx: &MotionCx, capture: &str) -> Result<Region, usize> {
    let doc = helix_view::doc!(cx.editor);
    let syntax = doc.syntax().ok_or(cx.pos)?;
    let loader = cx.editor.syn_loader.load();
    let at = cx.text.char_to_byte(cx.pos);
    let at_layer = at as u32;

    // every language layer at the cursor: an object of the host language
    // is around a cursor inside an injection, too
    let mut found: Vec<(usize, usize)> = Vec::new();
    for layer in syntax.layers_for_byte_range(at_layer, at_layer) {
        let layer = syntax.layer(layer);
        let (Some(query), Some(tree)) = (loader.textobject_query(layer.language), layer.tree())
        else {
            continue;
        };
        let Some(nodes) = query.capture_nodes(capture, &tree.root_node(), cx.text) else {
            continue;
        };
        found.extend(
            nodes
                .map(|node| node.byte_range())
                .filter(|range| range.contains(&at) && range.end <= cx.text.len_bytes())
                .map(|range| (range.start, range.end)),
        );
    }
    found.sort_unstable_by_key(|&(start, end)| (end - start, start));
    found.dedup();

    let &(start, end) = found.get(cx.count - 1).ok_or(cx.pos)?;
    Ok(region(
        RegionKind::Charwise,
        cx.text.byte_to_char(start),
        cx.text.byte_to_char(end),
    ))
}

/// The count-th pair of brackets around the cursor, the nearest first: with
/// the pair, or what is between it. In a buffer with a grammar the pairs are
/// those of the syntax tree: the quotes of a string are one, and a bracket
/// inside a string is none. In Visual mode the pair is around all of the
/// area.
fn pair(cx: &MotionCx, include: bool) -> Result<Region, usize> {
    let (view, doc) = helix_view::current_ref!(cx.editor);
    let around = match cx.editor.mode {
        Mode::Visual => doc.selection(view.id).primary(),
        _ => Range::new(cx.pos, next_grapheme_boundary(cx.text, cx.pos)),
    };
    let (open, close) =
        surround::find_nth_closest_pairs_pos(doc.syntax(), cx.text, around, cx.count)
            .map_err(|_| cx.pos)?;
    let (open, close) = (open.min(close), open.max(close));
    let (start, end) = if include {
        (open, next_grapheme_boundary(cx.text, close))
    } else {
        (next_grapheme_boundary(cx.text, open), close)
    };
    Ok(region(RegionKind::Charwise, start, end))
}

/// The lines of the change against the diff base (the file as the last
/// commit has it) that the cursor is in. Lines that were removed are no
/// text to take.
fn change(cx: &MotionCx) -> Result<Region, usize> {
    let doc = helix_view::doc!(cx.editor);
    let Some(handle) = doc.diff_handle() else {
        cx.error
            .set(Some("Diff is not available in current buffer"));
        return Err(cx.pos);
    };
    let diff = handle.load();
    let line = text::line_of(cx.text, cx.pos) as u32;
    let hunk = diff.hunk_at(line, false).ok_or(cx.pos)?;
    let lines = diff.nth_hunk(hunk).after;
    // the diff is computed in the background: it may be older than the
    // last edit
    let last = text::last_line(cx.text);
    if lines.is_empty() || lines.end as usize - 1 > last {
        return Err(cx.pos);
    }
    Ok(region(
        RegionKind::Linewise,
        text::line_start(cx.text, lines.start as usize),
        text::line_start(cx.text, lines.end as usize - 1),
    ))
}
