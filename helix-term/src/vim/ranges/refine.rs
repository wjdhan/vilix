//! Pure refinements of one ordered, directed target set.
use helix_core::{
    graphemes::{next_grapheme_boundary, prev_grapheme_boundary},
    line_ending::get_line_ending,
    movement::Direction,
    regex::Regex,
    Position, Range, RopeSlice, Selection,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pattern {
    Match,
    Split,
    Keep,
    Remove,
}

/// Each input may yield zero or more children. Prefer the first child of
/// the original primary; Selection handles order, overlaps and duplicate sites.
fn children(
    scopes: &Selection,
    mut visit: impl FnMut(Range, &mut Vec<Range>),
) -> Result<Selection, String> {
    let mut out = Vec::new();
    let mut primary = 0;
    for (index, &range) in scopes.iter().enumerate() {
        let start = out.len();
        visit(range, &mut out);
        if index == scopes.primary_index() && out.len() > start {
            primary = start;
        }
    }
    if out.is_empty() {
        return Err("No matches".into());
    }
    Ok(Selection::new(out.into(), primary))
}

pub(super) fn named(
    name: &str,
    doc: &helix_view::Document,
    targets: &Selection,
) -> Result<Selection, String> {
    let text = doc.text().slice(..);
    let tab_width = doc.tab_width();
    let primary = targets.primary_index();
    let len = targets.len();
    Ok(match name {
        "siblings" | "children" => {
            let syntax = doc.syntax().ok_or("No syntax tree in this buffer")?;
            let mut cursor = syntax.walk();
            children(targets, |r, out| {
                let (from, to) = r.into_byte_range(text);
                cursor.reset_to_byte_range(from as u32, to as u32);
                if name == "siblings" && !cursor.goto_parent_with(|node| node.child_count() > 1) {
                    return;
                }
                out.extend(
                    cursor
                        .children()
                        .filter(|n| n.is_named() && !n.is_missing())
                        .map(|n| {
                            Range::new(
                                text.byte_to_char(n.start_byte() as usize),
                                text.byte_to_char(n.end_byte() as usize),
                            )
                            .grapheme_aligned(text)
                            .with_direction(r.direction())
                        }),
                );
            })?
        }
        "lines" => children(targets, |r, out| {
            let mut pos = r.from();
            for line in r.slice(text).lines() {
                if line.len_chars() != 0 || r.is_empty() {
                    let end = pos + line.len_chars();
                    let ending = get_line_ending(&line).map_or(0, |e| e.len_chars());
                    out.push(Range::new(pos, end - ending).with_direction(r.direction()));
                    pos = end;
                }
            }
        })?,
        "trim" => children(targets, |r, out| {
            let mut content = r
                .slice(text)
                .chars()
                .enumerate()
                .filter(|(_, c)| !c.is_whitespace())
                .map(|(i, _)| r.from() + i);
            if let Some(start) = content.next() {
                let end = content.last().unwrap_or(start) + 1;
                out.push(
                    Range::new(start, end)
                        .grapheme_aligned(text)
                        .with_direction(r.direction()),
                );
            }
        })?,
        "extend" | "shrink" => targets.clone().transform(|r| {
            let (first, last) = r.line_range(text);
            let mut start = text.line_to_char(first);
            let mut end = text.line_to_char((last + 1).min(text.len_lines()));
            if name == "shrink" {
                if first == last {
                    return r;
                }
                if r.from() != start {
                    start = text.line_to_char(first + 1);
                }
                if r.to() != end {
                    end = text.line_to_char(last);
                }
            }
            Range::new(start, end).with_direction(r.direction())
        }),
        "merge" | "consecutive" => {
            let mut groups = vec![targets.ranges()[0]];
            let mut index = 0;
            for (i, &r) in targets.iter().enumerate().skip(1) {
                let last = groups.last_mut().unwrap();
                if name == "merge" || last.to() == r.from() {
                    *last = last.merge(r);
                } else {
                    groups.push(r);
                }
                if i == primary {
                    index = groups.len() - 1;
                }
            }
            Selection::new(groups.into(), index)
        }
        "collapse" => targets.clone().cursors(text),
        "flip" => targets.clone().transform(|r| r.flip()),
        "forward" => targets
            .clone()
            .transform(|r| r.with_direction(Direction::Forward)),
        "above" | "below" => {
            let mut ranges = targets.ranges().to_vec();
            let mut index = primary;
            for (i, &r) in targets.iter().enumerate() {
                if let Some(copy) = copy_on_line(text, r, tab_width, name == "below") {
                    if i == primary {
                        index = ranges.len();
                    }
                    ranges.push(copy);
                }
            }
            Selection::new(ranges.into(), index)
        }
        "only" => Selection::from(targets.primary()),
        "drop" if len == 1 => return Err("No targets would remain".into()),
        "drop" => targets.clone().remove(primary),
        "prev" | "next" | "first" | "last" => {
            let mut rotated = targets.clone();
            rotated.set_primary_index(match name {
                "prev" => (primary + len - 1) % len,
                "next" => (primary + 1) % len,
                "first" => 0,
                _ => len - 1,
            });
            rotated
        }
        _ => return Err("Unknown refinement".into()),
    })
}

/// Translate both inclusive endpoint columns by the selection's height. Skip
/// rows too short to have those columns, including a landing inside a tab.
fn copy_on_line(text: RopeSlice, r: Range, width: usize, below: bool) -> Option<Range> {
    use super::super::text::{cells, line_end};
    let coords = |pos| {
        let row = text.char_to_line(pos);
        let col = cells(text, row, width)
            .take_while(|&(at, _, _)| at < pos)
            .map(|(_, _, w)| w)
            .sum();
        Position { row, col }
    };
    let mut start = coords(r.from());
    let mut end = coords(if r.is_empty() {
        r.to()
    } else {
        prev_grapheme_boundary(text, r.to())
    });
    let height = end.row - start.row + 1;
    let shift = |row: usize| {
        if below {
            row.checked_add(height)
                .filter(|&row| row < text.len_lines())
        } else {
            row.checked_sub(height)
        }
    };
    let resolve = |p: Position| {
        let mut end_col = 0;
        for (pos, col, cell_width) in cells(text, p.row, width) {
            if col == p.col {
                return Some(pos);
            }
            end_col = col + cell_width;
            if end_col > p.col {
                return None;
            }
        }
        let end = line_end(text, p.row);
        (end_col == p.col && (r.is_empty() || end < text.len_chars())).then_some(end)
    };
    loop {
        start.row = shift(start.row)?;
        end.row = shift(end.row)?;
        if let (Some(a), Some(b)) = (resolve(start), resolve(end)) {
            return Some(if r.is_empty() {
                Range::point(a)
            } else {
                Range::new(a, next_grapheme_boundary(text, b)).with_direction(r.direction())
            });
        }
    }
}

impl Pattern {
    pub(super) fn refine(
        self,
        text: RopeSlice,
        scopes: &Selection,
        pattern: &str,
    ) -> Result<Selection, String> {
        let regex = Regex::new(pattern).map_err(|e| format!("Invalid regex: {e}"))?;
        children(scopes, |scope, out| {
            let fragment = scope.fragment(text);
            if matches!(self, Self::Keep | Self::Remove) {
                if regex.is_match(&fragment) == (self == Self::Keep) {
                    out.push(scope);
                }
                return;
            }
            if self == Self::Split && scope.is_empty() {
                out.push(scope);
                return;
            }
            let slice = scope.slice(text);
            let at = |byte| scope.from() + slice.byte_to_char(byte);
            let mut start = scope.from();
            for hit in regex.find_iter(&fragment) {
                let span = Range::new(at(hit.start()), at(hit.end())).grapheme_aligned(text);
                if self == Self::Match {
                    out.push(span.with_direction(scope.direction()));
                } else {
                    if span.from() >= start {
                        out.push(Range::new(start, span.from()).with_direction(scope.direction()));
                    }
                    // Distinct matches may touch the same grapheme. Exclude
                    // their union, even if the second delimiter extends it.
                    start = start.max(span.to());
                }
            }
            if self == Self::Split && start < scope.to() {
                out.push(Range::new(start, scope.to()).with_direction(scope.direction()));
            }
        })
    }
}
