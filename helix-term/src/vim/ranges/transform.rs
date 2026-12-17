//! Plan one edit per ordered target. Neither planning nor describing the plan
//! touches editor state; Apply consumes exactly the edits that were previewed.
use super::Prompt;
use helix_core::{Rope, RopeSlice, Selection, Tendril, Transaction};
use helix_stdx::rope::RopeSliceExt;

#[derive(Clone, Copy)]
pub(super) enum Place {
    Replace,
    Before,
    After,
    Pad,
    LineBefore,
    LineAfter,
}

impl Place {
    fn span(self, text: RopeSlice, range: helix_core::Range) -> (usize, usize) {
        let site = match self {
            Self::Replace => return (range.from(), range.to()),
            Self::Before | Self::Pad => range.from(),
            Self::After => range.to(),
            Self::LineBefore => text.line_to_char(text.char_to_line(range.from())),
            Self::LineAfter => {
                text.line_to_char((range.line_range(text).1 + 1).min(text.len_lines()))
            }
        };
        (site, site)
    }
}

pub(super) struct Plan {
    place: Place,
    payloads: Vec<Tendril>,
    primary: usize,
}

impl Plan {
    pub(super) fn build(
        prompt: Prompt,
        input: &str,
        text: RopeSlice,
        targets: &Selection,
        tab: usize,
    ) -> Result<Self, &'static str> {
        let mut primary = targets.primary_index();
        let mut place = Place::Replace;
        let literal = || vec![Tendril::from(input); targets.len()];
        let payloads = match prompt {
            Prompt::Replace => literal(),
            Prompt::Before | Prompt::After => {
                place = if prompt == Prompt::Before {
                    Place::Before
                } else {
                    Place::After
                };
                literal()
            }
            Prompt::Operation => {
                let (op, arg) = input.split_once(' ').unwrap_or((input, ""));
                match op {
                    "align" if arg.is_empty() => {
                        place = Place::Pad;
                        padding(text, targets, tab)?
                    }
                    "fill" if arg.chars().count() == 1 => targets
                        .slices(text)
                        .map(|s| arg.repeat(s.graphemes().count()).into())
                        .collect(),
                    // a pair around each target, as `ys` puts one around a
                    // motion: a bracket names its pair from either side
                    "surround" if arg.chars().count() == 1 => {
                        let (open, close) =
                            helix_core::match_brackets::get_pair(arg.chars().next().unwrap());
                        targets
                            .slices(text)
                            .map(|s| format!("{open}{s}{close}").into())
                            .collect()
                    }
                    "upper" | "lower" | "toggle" if arg.is_empty() => targets
                        .slices(text)
                        .map(|s| match op {
                            "upper" => s.to_string().to_uppercase().into(),
                            "lower" => s.to_string().to_lowercase().into(),
                            _ => {
                                let mut out = Tendril::new();
                                for c in s.chars() {
                                    if c.is_lowercase() {
                                        out.extend(c.to_uppercase());
                                    } else if c.is_uppercase() {
                                        out.extend(c.to_lowercase());
                                    } else {
                                        out.push(c);
                                    }
                                }
                                out
                            }
                        })
                        .collect(),
                    "left" | "right" | "reverse" | "sort" => {
                        reorder(op, arg, text, targets, &mut primary)?
                    }
                    _ => return Err("Choose a named operation"),
                }
            }
            _ => unreachable!(),
        };
        Ok(Self {
            place,
            payloads,
            primary,
        })
    }

    pub(super) fn transfer(place: Place, payloads: Vec<Tendril>, primary: usize) -> Self {
        Self {
            place,
            payloads,
            primary,
        }
    }

    pub(super) fn preview(&self) -> String {
        let mut sample = self
            .payloads
            .iter()
            .take(4)
            .map(|v| {
                if matches!(self.place, Place::Pad) {
                    return format!("+{} spaces", v.len());
                }
                if v.is_empty() {
                    return "∅".to_owned();
                }
                let mut label: String = v.chars().take(20).flat_map(char::escape_debug).collect();
                if v.chars().nth(20).is_some() {
                    label.push('…');
                }
                label
            })
            .collect::<Vec<_>>()
            .join(" | ");
        if self.payloads.len() > 4 {
            sample.push_str(" | …");
        }
        format!("Output (primary {}): {sample}", self.primary + 1)
    }

    pub(super) fn transaction(self, text: &Rope, targets: &Selection) -> (Transaction, usize) {
        let primary = targets.ranges()[self.primary];
        let mut cursor = match self.place {
            Place::LineBefore | Place::LineAfter => self.place.span(text.slice(..), primary).0,
            _ => primary.from(),
        };
        let edits = targets
            .iter()
            .zip(self.payloads)
            .enumerate()
            .filter_map(|(i, (r, value))| {
                let (start, end) = self.place.span(text.slice(..), *r);
                if i < self.primary {
                    cursor = cursor - (end - start) + value.chars().count();
                }
                if i == self.primary && matches!(self.place, Place::Pad) {
                    cursor += value.len();
                }
                // Even-count reverse and already-sorted targets shouldn't hide
                // the previous edit under an empty-looking undo step.
                (text.slice(start..end) != value.as_str())
                    .then(|| (start, end, (!value.is_empty()).then_some(value)))
            });
        let tx = Transaction::change(text, edits);
        (tx, cursor)
    }
}

fn reorder(
    op: &str,
    arg: &str,
    text: RopeSlice,
    targets: &Selection,
    primary: &mut usize,
) -> Result<Vec<Tendril>, &'static str> {
    let mut fragments: Vec<Tendril> = targets.slices(text).map(|s| s.chunks().collect()).collect();
    let n = fragments.len();
    if op == "sort" {
        if n < 2 {
            return Err("Sort needs multiple targets");
        }
        match arg {
            "" => fragments.sort(),
            "desc" => fragments.sort_by(|a, b| b.cmp(a)),
            "fold" => fragments.sort_by_cached_key(|s| s.to_lowercase()),
            "fold-desc" => fragments.sort_by_cached_key(|s| std::cmp::Reverse(s.to_lowercase())),
            _ => return Err("Use sort [desc|fold|fold-desc]"),
        }
    } else {
        let count = if arg.is_empty() {
            1
        } else {
            arg.parse::<usize>()
                .ok()
                .filter(|c| *c > 0)
                .ok_or("Expected positive count")?
                .min(n)
        };
        match op {
            "right" => {
                fragments.rotate_right(count);
                *primary = (*primary + count) % n;
            }
            "left" => {
                fragments.rotate_left(count);
                *primary = (*primary + n - count) % n;
            }
            _ if count % 2 == 1 => {
                fragments.reverse();
                *primary = n - 1 - *primary;
            }
            _ => (),
        }
    }

    Ok(fragments)
}

// Across rows, align each nth head, not every target to a single column.
fn padding(text: RopeSlice, targets: &Selection, tab: usize) -> Result<Vec<Tendril>, &'static str> {
    use super::super::text::cell_width;
    let mut columns: Vec<Vec<_>> = Vec::new();
    let (mut row, mut ordinal, mut previous_head) = (None, 0, 0);
    for (i, r) in targets.iter().enumerate() {
        let line = text.char_to_line(r.head);
        if text.char_to_line(r.anchor) != line {
            return Err("Align needs single-line targets");
        }
        if row != Some(line) {
            row = Some(line);
            ordinal = 0;
            previous_head = text.line_to_char(line);
        }
        if columns.len() == ordinal {
            columns.push(Vec::new());
        }
        columns[ordinal].push((i, previous_head, r));
        previous_head = r.head;
        ordinal += 1;
    }

    let mut pads = vec![Tendril::new(); targets.len()];
    let mut preceding_column = 0;
    for column in columns {
        let mut heads = Vec::with_capacity(column.len());
        let mut goal = 0;
        let mut tab_residue = None;
        for (i, previous_head, r) in column {
            let mut col = preceding_column;
            for g in text.slice(previous_head..r.from()).graphemes() {
                col += cell_width(g, col, tab);
            }
            let mut crosses_tab = false;
            for g in text.slice(r.from()..r.head).graphemes() {
                crosses_tab |= g == "\t";
                col += cell_width(g, col, tab);
            }
            // A tab inside the target fixes the head modulo the tab stop.
            // Pad by whole stops so the target still ends at the chosen head.
            if crosses_tab
                && tab_residue
                    .replace(col % tab)
                    .is_some_and(|old| old != col % tab)
            {
                return Err("Selected tabs prevent aligning these heads; try f flip");
            }
            goal = goal.max(col);
            heads.push((i, col));
        }
        if let Some(residue) = tab_residue {
            goal += (residue + tab - goal % tab) % tab;
        }
        for (i, head) in heads {
            pads[i] = " ".repeat(goal - head).into();
        }
        preceding_column = goal;
    }
    Ok(pads)
}
