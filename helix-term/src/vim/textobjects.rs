//! The Text objects that are bound here, and the ones that enclose: blocks,
//! quoted strings and tag blocks.
//!
//! The blocks `i( a( ib ab i[ a[ i{ a{ iB aB i< a<` with their
//! closing-bracket forms, `it at`, and the quotes `i" a" i' a' i` a``, after
//! an Operator and in Visual mode. `iw aw iW aW`, `is as` and `ip ap` are
//! bound here but live in [`super::objects`].
//!
//! Written from observations of the Oracle only: every rule here was fitted
//! to what `nvim --clean` selects, as pinned by the Goldens of
//! `conformance/cases/textobjects/` and `conformance/cases/visual/`, and
//! to what its help says of these objects. No source of the Oracle was
//! consulted for this module.
//!
//! A position here is a character index of the buffer. A region is given
//! by its first position and the position after its last, which may be the
//! start of a line: the region then ends with the line before.

use helix_core::RopeSlice;
use helix_view::document::Mode;

use super::objects::{paragraph, sentence, word};
use super::visual_objects::{Grown, Stops};
use super::{
    motions, text, Bindings, MotionCx, MotionKind, Region, RegionKind, Target, TextObject,
};

/// The region of a Text object, or the position the cursor is left on.
type Object = Result<Region, usize>;

type Run = fn(&MotionCx) -> Object;

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    let mut bind = |keys: &str, doc, run: Run| bindings.text_object(keys, TextObject { doc, run });
    bind("iw", "Inner word", |cx| word(cx, false, false));
    bind("aw", "Around word", |cx| word(cx, true, false));
    bind("iW", "Inner WORD", |cx| word(cx, false, true));
    bind("aW", "Around WORD", |cx| word(cx, true, true));
    bind("is", "Inner sentence", |cx| sentence(cx, false));
    bind("as", "Around sentence", |cx| sentence(cx, true));
    bind("ip", "Inner paragraph", |cx| paragraph(cx, false));
    bind("ap", "Around paragraph", |cx| paragraph(cx, true));
    for bracket in ["(", ")", "b"] {
        bind(&format!("i{bracket}"), "Inner parentheses", |cx| {
            block(cx, false, '(', ')')
        });
        bind(&format!("a{bracket}"), "Around parentheses", |cx| {
            block(cx, true, '(', ')')
        });
    }
    for bracket in ["[", "]"] {
        bind(&format!("i{bracket}"), "Inner brackets", |cx| {
            block(cx, false, '[', ']')
        });
        bind(&format!("a{bracket}"), "Around brackets", |cx| {
            block(cx, true, '[', ']')
        });
    }
    for bracket in ["{", "}", "B"] {
        bind(&format!("i{bracket}"), "Inner braces", |cx| {
            block(cx, false, '{', '}')
        });
        bind(&format!("a{bracket}"), "Around braces", |cx| {
            block(cx, true, '{', '}')
        });
    }
    for bracket in ["<lt>", ">"] {
        bind(&format!("i{bracket}"), "Inner angle brackets", |cx| {
            block(cx, false, '<', '>')
        });
        bind(&format!("a{bracket}"), "Around angle brackets", |cx| {
            block(cx, true, '<', '>')
        });
    }
    bind("it", "Inner tag", |cx| tag(cx, false));
    bind("at", "Around tag", |cx| tag(cx, true));
    bind("i\"", "Inner double quotes", |cx| quote(cx, false, '"'));
    bind("a\"", "Around double quotes", |cx| quote(cx, true, '"'));
    bind("i'", "Inner single quotes", |cx| quote(cx, false, '\''));
    bind("a'", "Around single quotes", |cx| quote(cx, true, '\''));
    bind("i`", "Inner backticks", |cx| quote(cx, false, '`'));
    bind("a`", "Around backticks", |cx| quote(cx, true, '`'));
}

/// The object with the last key `kind` (`include` for its `a` form) in
/// Visual mode, on the region `anchor`–`head`. `None` if the object or the
/// mode is not one this module selects in.
pub(super) fn select(
    cx: &MotionCx,
    anchor: usize,
    head: usize,
    include: bool,
    kind: Option<char>,
) -> Option<Grown> {
    if cx.editor.options.selection == "exclusive" {
        return None;
    }
    let region = (anchor.min(head), anchor.max(head));
    let selected = match kind? {
        '(' | ')' | 'b' => blocks(cx, region, include, ('(', ')')),
        '[' | ']' => blocks(cx, region, include, ('[', ']')),
        '{' | '}' | 'B' => blocks(cx, region, include, ('{', '}')),
        '<' | '>' => blocks(cx, region, include, ('<', '>')),
        't' => tag_blocks(cx, region, include),
        quote @ ('"' | '\'' | '`') => {
            let quotes = Quotes {
                text: cx.text,
                end: text::line_end(cx.text, text::line_of(cx.text, head)),
                quote,
            };
            if anchor != head {
                quotes.grown(cx, anchor, head, include)
            } else {
                quotes.string_at(head).map(|string| {
                    let (start, end) = quoted(cx, string, include);
                    // the region of an empty string is turned around
                    (start, Stops(cx.text).prev(end).unwrap_or(end))
                })
            }
        }
        _ => return None,
    };
    // a block of columns stays one for a quoted string
    let mode = match kind {
        Some('"' | '\'' | '`') if cx.editor.mode == Mode::VisualBlock => Mode::VisualBlock,
        _ => Mode::Visual,
    };
    Some(match selected {
        Some((anchor, head)) => Grown {
            anchor,
            head,
            mode,
            failed: false,
        },
        None => Grown {
            anchor,
            head,
            mode: cx.editor.mode,
            failed: true,
        },
    })
}

/// The region from `start` up to but without `end`, as an Operator takes
/// it.
fn region(cx: &MotionCx, (start, end): (usize, usize)) -> Region {
    let target = Target {
        pos: end,
        kind: MotionKind::Exclusive,
        want_column: None,
        takes_line_break: false,
        failed: false,
    };
    Region::of_motion(cx.buffer_text(), start, &target)
}

/// A pair of brackets: the positions of the opening and of the closing one.
type Block = (usize, usize);

/// Whether an odd number of backslashes is before `pos` in its line.
fn escaped(text: RopeSlice, pos: usize) -> bool {
    let start = text::line_start(text, text::line_of(text, pos));
    (start..pos)
        .rev()
        .take_while(|&before| text.char(before) == '\\')
        .count()
        % 2
        == 1
}

/// The `count`th block of `pair` around `pos`. With `on_bracket` an
/// opening bracket at `pos` is the one of the innermost block: the cursor
/// steps over it, whether or not a backslash is before it. If no block is
/// around the cursor, the `count`th opening bracket after it starts the
/// block.
fn block_around(
    cx: &MotionCx,
    pos: usize,
    count: usize,
    pair: (char, char),
    on_bracket: bool,
) -> Option<Block> {
    let text = cx.text;
    let stops = Stops(text);
    let mut from = pos;
    // In the indent of a line the cursor looks for braces from its first
    // character on.
    if on_bracket && pair.0 == '{' && stops.is_blank(from) && text::in_indent(text, from) {
        from = text::first_nonblank(text, stops.line(from));
    }
    if on_bracket && stops.char(from) == Some(pair.0) {
        from += 1;
    }
    let mut open = None;
    for level in 0..count {
        match prev_open(text, open.unwrap_or(from), pair) {
            Some(found) => open = Some(found),
            None if level == 0 => break,
            None => return None,
        }
    }
    let open = match open {
        Some(open) => open,
        None => {
            for _ in 0..count {
                from = next_open(text, from, pair)?;
            }
            from
        }
    };
    let close = motions::closing(cx, open, pair)?;
    Some((open, close))
}

/// The opening bracket before `from` that no closing bracket on the way
/// belongs to. Quotes are not looked at, a bracket after a backslash is
/// none.
fn prev_open(text: RopeSlice, from: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0usize;
    for pos in (0..from.min(text.len_chars())).rev() {
        let c = text.char(pos);
        if (c != pair.0 && c != pair.1) || escaped(text, pos) {
            continue;
        }
        if c == pair.1 {
            depth += 1;
        } else if depth == 0 {
            return Some(pos);
        } else {
            depth -= 1;
        }
    }
    None
}

/// The opening bracket after `from` that no closing bracket on the way
/// belongs to.
fn next_open(text: RopeSlice, from: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0usize;
    for pos in from + 1..text.len_chars() {
        let c = text.char(pos);
        if (c != pair.0 && c != pair.1) || escaped(text, pos) {
            continue;
        }
        if c == pair.1 {
            depth += 1;
        } else if depth == 0 {
            return Some(pos);
        } else {
            depth -= 1;
        }
    }
    None
}

/// What the object takes of a block: all of it, or what is between its
/// brackets. An opening bracket that ends its line gives up the line
/// break, and a closing bracket with only blanks before it in its line
/// gives up these.
fn taken(text: RopeSlice, (open, close): Block, include: bool) -> (usize, usize) {
    if include {
        return (open, close + 1);
    }
    let stops = Stops(text);
    let mut start = open + 1;
    if stops.after_line(start) {
        start = stops.next(start).unwrap_or(start);
    }
    let mut end = close;
    if text::in_indent(text, close) {
        end = stops.line_start(close);
        // and the lines of blanks before it
        while end > start {
            let line = stops.line(end) - 1;
            let line_start = text::line_start(text, line);
            let line_end = text::line_end(text, line);
            if line_start == line_end || !(line_start..line_end).all(|pos| stops.is_blank(pos)) {
                break;
            }
            end = line_start;
        }
    }
    (start, end.max(start))
}

fn block(cx: &MotionCx, include: bool, open: char, close: char) -> Object {
    cx.record_jump(cx.pos);
    let block = block_around(cx, cx.pos, cx.count, (open, close), true).ok_or(cx.pos)?;
    // a block takes its last character whole, a quoted string does not
    Ok(Region {
        exclusive: false,
        ..region(cx, taken(cx.text, block, include))
    })
}

/// A block object in Visual mode: the stops its region starts and ends
/// on. On a region of one character that is what an Operator would take.
/// A longer region is the cursor at its start, and an inner block of more
/// than one character that is all inside the region gives way to the block
/// around it.
fn blocks(
    cx: &MotionCx,
    (first, last): (usize, usize),
    include: bool,
    pair: (char, char),
) -> Option<(usize, usize)> {
    let text = cx.text;
    let stops = Stops(text);
    cx.record_jump(first);
    let anew = first == last;
    let mut block = block_around(cx, first, cx.count, pair, anew)?;
    for again in [false, true] {
        let (start, end) = taken(text, block, include);
        let end_stop = stops.prev(end).unwrap_or(end);
        if start == end {
            // Nothing is between the brackets. If only lines of blanks
            // are, the region is turned around: it ends before it starts.
            let turned = anew && start != block.1 && first != start && first != block.0;
            return turned.then_some((start, end_stop));
        }
        let single = stops.prev_on_text(end) == Some(start);
        if include || anew || again || single || start < first || end_stop > last {
            return Some((start, end_stop));
        }
        // the cursor steps back and looks for a block around it once more
        let open = prev_open(text, stops.prev_on_text(first)?, pair)?;
        block = (open, motions::closing(cx, open, pair)?);
    }
    None
}

/// One line as the quote objects read it.
struct Quotes<'a> {
    text: RopeSlice<'a>,
    /// The position after the last character of the line.
    end: usize,
    quote: char,
}

impl Quotes<'_> {
    /// The first quote from `from` on, read forwards: the character after
    /// a backslash is passed over (the `quoteescape` of the Oracle).
    fn unescaped(&self, mut from: usize) -> Option<usize> {
        while from < self.end {
            match self.text.char(from) {
                '\\' => from += 1,
                c if c == self.quote => return Some(from),
                _ => {}
            }
            from += 1;
        }
        None
    }

    /// The first quote character from `from` on, whatever is before it.
    fn any(&self, from: usize) -> Option<usize> {
        (from..self.end).find(|&pos| self.text.char(pos) == self.quote)
    }

    /// The quoted string of the cursor at `pos`: its two quotes. On a quote
    /// character the strings of the line are counted off from its start,
    /// and one may start with a quote after a backslash. Elsewhere the
    /// string is between the quote before the cursor and the one after it;
    /// with no quote before the cursor it is the first of the line.
    fn string_at(&self, pos: usize) -> Option<(usize, usize)> {
        let text = self.text;
        let start = text::line_start(text, text::line_of(text, pos));
        if pos < self.end && text.char(pos) == self.quote {
            let mut from = start;
            loop {
                let open = self.any(from)?;
                let close = self.unescaped(open + 1)?;
                if pos <= close {
                    return (open <= pos).then_some((open, close));
                }
                from = close + 1;
            }
        }
        let before = (start..pos.min(self.end))
            .rev()
            .find(|&at| text.char(at) == self.quote && !escaped(text, at));
        match before {
            Some(open) => {
                let mut from = open + 1;
                loop {
                    let close = self.unescaped(from)?;
                    if close > pos {
                        return Some((open, close));
                    }
                    from = close + 1;
                }
            }
            None => {
                let open = self.any(start)?;
                Some((open, self.unescaped(open + 1)?))
            }
        }
    }
}

impl Quotes<'_> {
    fn is_quote(&self, pos: usize) -> bool {
        pos < self.end && self.text.char(pos) == self.quote
    }

    /// The quote before `pos`; with `unescaped` one that no backslash is
    /// before. At the start of the line the search cannot step back, and a
    /// quote there is found again.
    fn before(&self, pos: usize, unescaped: bool) -> Option<usize> {
        let start = text::line_start(self.text, text::line_of(self.text, self.end));
        if pos == start {
            return self.is_quote(pos).then_some(pos);
        }
        (start..pos)
            .rev()
            .find(|&at| self.is_quote(at) && !(unescaped && escaped(self.text, at)))
    }

    /// A quote object on a Visual region of more than one character, from
    /// `anchor` to the cursor at `head`: where the two ends are then. The
    /// region grows at the cursor's end.
    ///
    /// With the cursor on a quote the string beyond it is taken: its two
    /// quotes are the next two, and if there is only one, the cursor's
    /// quote and that one. Elsewhere the next quote beyond the cursor says
    /// which string: the one it belongs to when the strings of the line are
    /// counted off from its start.
    ///
    /// A region that is just what is between two quotes takes the quotes
    /// of the string as well, also for `i`. The other end of the region
    /// stays, unless the region held no quote and did not start right at
    /// one: then the string is selected anew.
    fn grown(
        &self,
        cx: &MotionCx,
        anchor: usize,
        head: usize,
        include: bool,
    ) -> Option<(usize, usize)> {
        let text = self.text;
        let stops = Stops(text);
        // only within one line
        if stops.line(anchor) != stops.line(head) {
            return None;
        }
        let start = stops.line_start(head);
        let forwards = head > anchor;
        let (first, last) = (anchor.min(head), anchor.max(head));
        let between = first > start && self.is_quote(first - 1) && self.is_quote(last + 1);
        let holds = (first..=last).any(|pos| self.is_quote(pos));
        let (open, close) = if self.is_quote(head) {
            if forwards {
                let open = self.any(head + 1)?;
                match self.unescaped(open + 1) {
                    Some(close) => (open, close),
                    None => (head, open),
                }
            } else {
                let close = self.before(head, false)?;
                match self.before(close, true) {
                    Some(open) => (open, close),
                    None => (close, head),
                }
            }
        } else {
            let beyond = if forwards {
                self.any(head + 1)?
            } else {
                self.before(head, false)?
            };
            let mut from = start;
            loop {
                let open = self.any(from).filter(|&open| open <= beyond)?;
                let close = self.unescaped(open + 1)?;
                if beyond <= close {
                    break (open, close);
                }
                from = close + 1;
            }
        };
        // the first position taken, and the one after the last
        let (from, to) = if !include && between {
            (open, close + 1)
        } else {
            quoted(cx, (open, close), include)
        };
        let last_taken = to.saturating_sub(1).max(start);
        Some(if forwards {
            let anew =
                !holds && (between || !(self.is_quote(anchor) || self.is_quote_before(anchor)));
            (if anew { from } else { anchor }, last_taken)
        } else {
            let anew = between || (!holds && !self.is_quote(anchor + 1));
            (if anew { last_taken } else { anchor }, from)
        })
    }

    fn is_quote_before(&self, pos: usize) -> bool {
        let start = text::line_start(self.text, text::line_of(self.text, self.end));
        pos > start && self.is_quote(pos - 1)
    }
}

/// What the object takes of the string between two quotes. `a` takes the
/// quotes and the blanks after them, or the ones before them if there are
/// none after; `i` takes what is between the quotes, and with a count of
/// two or more the quotes as well.
fn quoted(cx: &MotionCx, (open, close): (usize, usize), include: bool) -> (usize, usize) {
    let stops = Stops(cx.text);
    if !include {
        return if cx.count >= 2 {
            (open, close + 1)
        } else {
            (open + 1, close)
        };
    }
    let (mut start, mut end) = (open, close + 1);
    if stops.is_blank(end) {
        while stops.is_blank(end) {
            end += 1;
        }
    } else {
        let line_start = stops.line_start(start);
        while start > line_start && stops.is_blank(start - 1) {
            start -= 1;
        }
    }
    (start, end)
}

fn quote(cx: &MotionCx, include: bool, quote: char) -> Object {
    let quotes = Quotes {
        text: cx.text,
        end: text::line_end(cx.text, text::line_of(cx.text, cx.pos)),
        quote,
    };
    let string = quotes.string_at(cx.pos).ok_or(cx.pos)?;
    Ok(region(cx, quoted(cx, string, include)))
}

/// A tag of a tag block: `<name …>` or `</name>`.
struct Tag {
    /// The position of its `<`.
    start: usize,
    /// The position after its `>`.
    end: usize,
    closing: bool,
    /// Its name in lower case: tags pair up whatever their case.
    name: String,
}

/// The tags of the buffer, in order. An opening tag is a `<` with a name
/// right after it, up to the next `>`, also in a later line; one that ends
/// in `/>` is none. A closing tag is `</name>` with nothing else in it.
fn tags(text: RopeSlice) -> Vec<Tag> {
    let len = text.len_chars();
    let mut found = Vec::new();
    let mut at = 0;
    while at < len {
        if text.char(at) != '<' || at + 1 >= len {
            at += 1;
            continue;
        }
        let closing = text.char(at + 1) == '/';
        let name_start = at + 1 + usize::from(closing);
        let mut name_end = name_start;
        while name_end < len && !matches!(text.char(name_end), '>' | '<' | ' ' | '\t' | '\n' | '\r')
        {
            name_end += 1;
        }
        let name = || text.slice(name_start..name_end).to_string().to_lowercase();
        if closing {
            if name_end < len && text.char(name_end) == '>' {
                found.push(Tag {
                    start: at,
                    end: name_end + 1,
                    closing,
                    name: name(),
                });
            }
        } else if name_end > name_start && text.char(name_start) != '/' {
            if let Some(close) =
                tag_end(text, name_end).filter(|&close| text.char(close - 1) != '/')
            {
                found.push(Tag {
                    start: at,
                    end: close + 1,
                    closing,
                    name: name(),
                });
            }
        }
        at += 1;
    }
    found
}

/// The `>` that ends the opening tag whose name ends at `from`. One inside
/// a quoted string of a line is none.
fn tag_end(text: RopeSlice, from: usize) -> Option<usize> {
    let len = text.len_chars();
    let mut at = from;
    while at < len {
        match text.char(at) {
            '>' => return Some(at),
            quote @ ('"' | '\'') => {
                let line_end = text::line_end(text, text::line_of(text, at));
                if let Some(close) = (at + 1..line_end).find(|&pos| text.char(pos) == quote) {
                    at = close;
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// A tag block: its opening tag and its closing tag, each from its first
/// position to after its last.
type TagBlock = ((usize, usize), (usize, usize));

/// The `count`th tag block around the cursor at `pos`: the positions of
/// its opening tag and of its closing tag, each from its first to after
/// its last. The opening tag is looked for backwards, a closing tag on the
/// way taking the opening tag before it, whatever their names; its closing
/// tag is the next one of its name that no tag of that name in between
/// takes. An opening tag with no closing tag after the cursor is passed
/// over.
///
/// With a `region` of more than one character, which starts at `pos` and
/// ends at the stop given, the opening tag starts before the region, and
/// the closing tag starts at its last stop or after it: a block that does
/// not reach that far is passed over for the one around it.
fn tag_block(text: RopeSlice, pos: usize, count: usize, region: Option<usize>) -> Option<TagBlock> {
    let tags = tags(text);
    let mut from = pos + usize::from(region.is_none());
    if region.is_none() {
        // The cursor may be inside a tag: a closing tag is not passed, an
        // opening tag is the first one found.
        let line_start = text::line_start(text, text::line_of(text, pos));
        let mut at = pos.min(text.len_chars().saturating_sub(1));
        let bracket = loop {
            match text.get_char(at) {
                Some('<') => break Some(at),
                Some('>') if at != pos => break None,
                _ if at <= line_start => break None,
                _ => at -= 1,
            }
        };
        if let Some(bracket) = bracket {
            if text.get_char(bracket + 1) == Some('/') {
                from = bracket;
            } else if let Some(end) = (pos..text.len_chars()).find(|&at| text.char(at) == '>') {
                from = end + 1;
            }
        }
        if let Some(tag) = tags
            .iter()
            .find(|tag| tag.closing && tag.start <= pos && pos < tag.end)
        {
            from = from.min(tag.start);
        }
    }
    let mut levels = count;
    loop {
        let mut open = None;
        for _ in 0..levels {
            let mut depth = 0usize;
            open = None;
            for (index, tag) in tags.iter().enumerate().rev() {
                if tag.start >= from {
                    continue;
                }
                if tag.closing {
                    depth += 1;
                } else if depth == 0 {
                    open = Some(index);
                    break;
                } else {
                    depth -= 1;
                }
            }
            from = tags[open?].start;
        }
        levels = 1;
        let open = open?;
        let mut depth = 0usize;
        for tag in &tags[open + 1..] {
            if tag.name != tags[open].name {
                continue;
            }
            if !tag.closing {
                depth += 1;
            } else if depth == 0 {
                let after = match region {
                    Some(last) => tag.start >= last,
                    None => tag.end > pos,
                };
                if after {
                    let open = &tags[open];
                    return Some(((open.start, open.end), (tag.start, tag.end)));
                }
                break;
            } else {
                depth -= 1;
            }
        }
    }
}

/// Where the tag objects look from: the cursor, or from the indent of a
/// line the first character of that line.
fn tag_cursor(text: RopeSlice, pos: usize) -> usize {
    if Stops(text).is_blank(pos) && text::in_indent(text, pos) {
        text::first_nonblank(text, text::line_of(text, pos))
    } else {
        pos
    }
}

fn tag(cx: &MotionCx, include: bool) -> Object {
    cx.record_jump(cx.pos);
    let pos = tag_cursor(cx.text, cx.pos);
    let (open, close) = tag_block(cx.text, pos, cx.count, None).ok_or(cx.pos)?;
    let (start, end) = if include {
        (open.0, close.1)
    } else {
        (open.1, close.0)
    };
    // every character between, line breaks too
    Ok(Region {
        kind: RegionKind::Charwise,
        start,
        end,
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    })
}

/// A tag object in Visual mode: the stops its region starts and ends on.
/// A region of more than one character is the cursor at its start, and its
/// block has to reach to its end. If the region is just what is between
/// the tags of the block, `it` takes the tags as well.
fn tag_blocks(
    cx: &MotionCx,
    (first, last): (usize, usize),
    include: bool,
) -> Option<(usize, usize)> {
    let text = cx.text;
    cx.record_jump(first);
    let anew = first == last;
    let pos = if anew { tag_cursor(text, first) } else { first };
    let (open, close) = tag_block(text, pos, cx.count, (!anew).then_some(last))?;
    let inner = (open.1, close.0.saturating_sub(1).max(open.1));
    // the block of a region that is just what is between its tags is
    // taken with them
    if include || inner == (first, last) {
        Some((open.0, close.1 - 1))
    } else {
        Some(inner)
    }
}
