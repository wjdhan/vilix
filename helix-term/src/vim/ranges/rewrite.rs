//! Edits of the lines the targets are in, with the comment tokens of the
//! language: joins and comments. Planning touches no editor state; Apply
//! makes exactly the change that was previewed.
use super::super::language::comment_config_at;
use helix_core::{
    comment, line_ending::line_end_char_index, syntax::config::BlockCommentToken, Assoc, Change,
    Range, Rope, RopeSlice, Selection, Tendril, Transaction,
};
use helix_stdx::rope::RopeSliceExt;
use helix_view::Editor;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Op {
    /// The lines of each target become one; with `select` the spaces that
    /// join them are the targets afterwards.
    Join {
        select: bool,
    },
    Comment(Flavor),
}

/// Which comment tokens toggle a comment.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Flavor {
    /// Those of a line where the language has them and the targets are not
    /// in block comments already, else those of a block.
    Automatic,
    Line,
    Block,
}

impl Op {
    /// The operation `input` names: `None` if its first word is of no
    /// operation here, and why not if the rest is not understood.
    pub(super) fn parse(input: &str) -> Option<Result<Self, &'static str>> {
        let (op, arg) = input.split_once(' ').unwrap_or((input, ""));
        Some(match (op, arg) {
            ("join", "") => Ok(Self::Join { select: false }),
            ("join", "select") => Ok(Self::Join { select: true }),
            ("join", _) => Err("Use join [select]"),
            ("comment", "") => Ok(Self::Comment(Flavor::Automatic)),
            ("comment", "line") => Ok(Self::Comment(Flavor::Line)),
            ("comment", "block") => Ok(Self::Comment(Flavor::Block)),
            ("comment", _) => Err("Use comment [line|block]"),
            _ => return None,
        })
    }

    /// What this operation makes of `targets` in the current buffer.
    pub(super) fn plan(self, editor: &Editor, targets: &Selection) -> Result<Rewrite, String> {
        let text = helix_view::doc!(editor).text();
        let primary = targets.primary();
        let (tx, next) = match self {
            Self::Join { select } => {
                let (changes, spaces) = joins(editor, text.slice(..), targets);
                if changes.is_empty() {
                    return Err("No line to join".into());
                }
                let next = (select && !spaces.is_empty()).then(|| {
                    // the first space after the start of the primary target
                    let index = spaces
                        .iter()
                        .position(|&(before, _)| before >= primary.from())
                        .unwrap_or(0);
                    let ranges = spaces.iter().map(|&(_, at)| Range::new(at, at + 1));
                    Selection::new(ranges.collect(), index)
                });
                (Transaction::change(text, changes.into_iter()), next)
            }
            Self::Comment(flavor) => {
                let tx = comments(editor, text, targets, flavor);
                if tx.changes().is_empty() {
                    return Err("No text to comment".into());
                }
                (tx, None)
            }
        };
        let mut after = text.clone();
        if !tx.apply(&mut after) {
            return Err("Targets do not fit this buffer".into());
        }
        let changes = tx.changes();
        let after = after.slice(..);
        if next
            .as_ref()
            .is_some_and(|spaces| spaces.iter().any(|&r| r.grapheme_aligned(after) != r))
        {
            return Err("Joined space is part of a grapheme; use join instead".into());
        }
        // the line each target starts in, as it will be
        let mut sample = targets
            .iter()
            .take(4)
            .map(|target| {
                let line =
                    after.line(after.char_to_line(changes.map_pos(target.from(), Assoc::After)));
                let mut label: String = line
                    .chars()
                    .take_while(|c| !matches!(c, '\n' | '\r'))
                    .take(30)
                    .flat_map(char::escape_debug)
                    .collect();
                if line.len_chars() > 31 {
                    label.push('…');
                }
                label
            })
            .collect::<Vec<_>>()
            .join(" | ");
        if targets.len() > 4 {
            sample.push_str(" | …");
        }
        let preview = match &next {
            Some(spaces) => format!(
                "Output, then {} spaces are the targets: {sample}",
                spaces.len()
            ),
            None => format!("Output: {sample}"),
        };
        // the start of the primary target, of those the session goes on
        // with if it does
        let cursor = match &next {
            Some(spaces) => spaces.primary().from(),
            None => changes.map_pos(primary.from(), Assoc::Before),
        };
        Ok(Rewrite {
            tx,
            cursor,
            next,
            goes_on: matches!(self, Self::Join { select: true }),
            preview,
        })
    }
}

/// One planned change of the buffer.
pub(super) struct Rewrite {
    pub(super) tx: Transaction,
    /// Where the cursor is after it.
    pub(super) cursor: usize,
    /// The targets the session goes on with, if it does.
    pub(super) next: Option<Selection>,
    /// Whether the operation asked for targets to go on with.
    pub(super) goes_on: bool,
    preview: String,
}

impl Rewrite {
    pub(super) fn preview(&self) -> &str {
        &self.preview
    }
}

/// The place after the blanks at `pos`.
fn past_blanks(text: RopeSlice, pos: usize) -> usize {
    let blanks = text.chars_at(pos).take_while(|c| matches!(c, ' ' | '\t'));
    pos + blanks.count()
}

/// The changes that join the lines of each target, a target in one line
/// with the next line, and the spaces they put in: where the line ended
/// before, and where the space is afterwards.
///
/// The indent of a joined line goes, and so does its comment token where the
/// line before has the same one. A line with no text is joined with no space.
fn joins(
    editor: &Editor,
    text: RopeSlice,
    targets: &Selection,
) -> (Vec<Change>, Vec<(usize, usize)>) {
    let mut changes: Vec<Change> = Vec::new();
    // Joining onto the empty line after a final newline would delete that newline.
    let last_line = text.char_to_line(text.len_chars().saturating_sub(1));
    for target in targets {
        let (start, mut end) = target.line_range(text);
        if start == end {
            end += 1;
        }
        let first = past_blanks(text, text.line_to_char(start));
        // the longest first, so that `///` is not taken for `//`
        let mut tokens: Vec<String> = comment_config_at(editor, first, |config| {
            config
                .and_then(|config| config.comment_tokens.clone())
                .unwrap_or_default()
        });
        tokens.sort_unstable_by_key(|token| std::cmp::Reverse(token.len()));
        let token_at = |pos: usize| {
            let rest = text.slice(pos..);
            tokens.iter().find(|token| rest.starts_with(token.as_str()))
        };
        let mut current = token_at(first);
        for line in start..end.min(last_line) {
            let from = line_end_char_index(&text, line);
            let mut to = past_blanks(text, text.line_to_char(line + 1));
            if let Some(token) = token_at(to) {
                if Some(token) == current {
                    to += token.chars().count();
                    to = past_blanks(text, to);
                } else {
                    // another kind of comment begins: its token stays
                    current = Some(token);
                }
            }
            let space = (to != line_end_char_index(&text, line + 1)).then(|| Tendril::from(" "));
            changes.push((from, to, space));
        }
    }
    changes.sort_unstable_by_key(|change| change.0);
    // two targets in one line join it once
    changes.dedup_by_key(|change| change.0);
    let mut removed = 0;
    let mut spaces = Vec::new();
    for (from, to, space) in &changes {
        if space.is_some() {
            spaces.push((*from, from - removed));
            removed += to - from - 1;
        } else {
            removed += to - from;
        }
    }
    (changes, spaces)
}

/// The change that toggles comments on `targets`, with the tokens of the
/// language at the primary target, as the pinned editor chooses them.
fn comments(editor: &Editor, doc: &Rope, targets: &Selection, flavor: Flavor) -> Transaction {
    let text = doc.slice(..);
    let cursor = targets.primary().cursor(text);
    let line = text.char_to_line(cursor);
    let (line_token, block_tokens) = comment_config_at(editor, cursor, |config| {
        let Some(config) = config else {
            return (None, None);
        };
        // the token the line has already, else the first of the language
        let line_token = config.comment_tokens.as_ref().and_then(|tokens| {
            comment::get_comment_token(text, tokens, line)
                .or_else(|| tokens.first().map(String::as_str))
                .map(str::to_owned)
        });
        (line_token, config.block_comment_tokens.clone())
    });
    let line_token = line_token.as_deref();
    let default_block = [BlockCommentToken::default()];
    let block = block_tokens.as_deref().unwrap_or(&default_block);
    let lines = || comment::split_lines_of_selection(text, targets);
    let toggle_block = |targets: &Selection, commented, found| {
        comment::create_block_comment_transaction(doc, targets, commented, found).0
    };
    match flavor {
        Flavor::Line if line_token.is_none() && block_tokens.is_some() => {
            comment::toggle_block_comments(doc, &lines(), block)
        }
        Flavor::Line => comment::toggle_line_comments(doc, targets, line_token),
        Flavor::Block if line_token.is_some() && block_tokens.is_none() => {
            comment::toggle_line_comments(doc, targets, line_token)
        }
        Flavor::Block => comment::toggle_block_comments(doc, targets, block),
        Flavor::Automatic if line_token.is_some() && block_tokens.is_none() => {
            comment::toggle_line_comments(doc, targets, line_token)
        }
        Flavor::Automatic => {
            // each line in a block comment: those go
            let lines = lines();
            let (by_line, found_lines) = comment::find_block_comments(block, text, &lines);
            if by_line {
                return toggle_block(&lines, true, found_lines);
            }
            // each target in a block comment: those go
            let (whole, found) = comment::find_block_comments(block, text, targets);
            if whole {
                return toggle_block(targets, true, found);
            }
            if line_token.is_none() && block_tokens.is_some() {
                return toggle_block(&lines, false, found_lines);
            }
            comment::toggle_line_comments(doc, targets, line_token)
        }
    }
}
