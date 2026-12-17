//! Family `language` (ticket 32): comments and indentation from Helix's language data.
//!
//! What the Oracle takes from Vimscript runtime files comes from the
//! language of the buffer instead (ADR 0005): `gc` toggles comments with
//! its comment tokens, and the indent of a line comes from its tree-sitter
//! indent query. A buffer with no language has neither.

use helix_core::{
    indent::{self, IndentStyle},
    syntax::config::LanguageConfiguration,
    RopeSlice, Tendril, Transaction,
};
use helix_view::{
    options::{Opt, Value},
    Editor,
};

use super::{text, Bindings, Cx, MotionCx, Operator, Refused, Region, RegionKind, TextObject};

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_visual(&[("gc", "Toggle comments in selection")]);
    bindings.describe_normal(&[("gc", "Toggle comments over motion")]);
    bindings.operator(
        "gc",
        Some("Toggle comments on lines"),
        Operator {
            refused: Some(Refused::AtStartOrInLine),
            ..Operator::change(toggle_comments)
        },
    );
    bindings.text_object(
        "gc",
        TextObject {
            doc: "Comment block",
            run: comment_block,
        },
    );
}

// ----- comment markers ----------------------------------------------------------

/// What makes a line a comment: `left` before its text and `right` after
/// it, which is empty for the token of a line comment.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Markers {
    left: String,
    right: String,
}

impl Markers {
    /// The text of `line` between the markers, if it is a comment of this
    /// kind.
    fn strip<'a>(&self, line: &'a str) -> Option<&'a str> {
        let body = line.trim_matches(is_blank);
        let body = body.strip_prefix(self.left.as_str())?;
        if self.right.is_empty() {
            Some(body)
        } else {
            body.strip_suffix(self.right.as_str())
        }
    }
}

/// The comment markers of a language: the first is the one that comments a
/// line, any of them makes a line a comment.
fn markers_of(config: &LanguageConfiguration) -> Vec<Markers> {
    let lines = config.comment_tokens.iter().flatten().map(|token| Markers {
        left: token.clone(),
        right: String::new(),
    });
    let blocks = config
        .block_comment_tokens
        .iter()
        .flatten()
        .map(|block| Markers {
            left: block.start.clone(),
            right: block.end.clone(),
        });
    lines
        .chain(blocks)
        .filter(|markers| !markers.left.is_empty())
        .collect()
}

/// The comment markers at `pos`: those of the language [`comment_config_at`]
/// finds there.
fn markers_at(editor: &Editor, pos: usize) -> Vec<Markers> {
    comment_config_at(editor, pos, |config| {
        config.map(markers_of).unwrap_or_default()
    })
}

/// Gives `read` the language whose comment tokens count at `pos`: the
/// innermost language there that has tokens for line comments, else the
/// innermost one with tokens for block comments, else the language of the
/// buffer. Text inside a comment is often a language of its own that has
/// no comments.
pub(super) fn comment_config_at<T>(
    editor: &Editor,
    pos: usize,
    read: impl FnOnce(Option<&LanguageConfiguration>) -> T,
) -> T {
    let (_, doc) = helix_view::current_ref!(editor);
    let loader = editor.syn_loader.load();
    let mut line_layer = None;
    let mut block_layer = None;
    if let Some(syntax) = doc.syntax() {
        let text = doc.text().slice(..);
        let byte = text.char_to_byte(pos.min(text.len_chars())) as u32;
        for layer in syntax.layers_for_byte_range(byte, byte) {
            let language = syntax.layer(layer).language;
            let config = loader.language(language).config();
            if config.comment_tokens.is_some() {
                line_layer = Some(language);
            }
            if config.block_comment_tokens.is_some() {
                block_layer = Some(language);
            }
        }
    }
    match line_layer.or(block_layer) {
        Some(language) => read(Some(loader.language(language).config())),
        None => read(doc.language_config()),
    }
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

/// The markers `line` is commented with: of those that fit, the ones with
/// the longest left marker, so that `///` wins over `//`.
fn comment_of<'a>(markers: &'a [Markers], line: &str) -> Option<&'a Markers> {
    markers
        .iter()
        .filter(|markers| markers.strip(line).is_some())
        // the first of equally long ones
        .rev()
        .max_by_key(|markers| markers.left.len())
}

/// What toggling comments makes of `lines`, by Neovim's rule: if every line
/// that is not blank is a comment the markers go, otherwise every line
/// becomes a comment, with the markers in the column of the least indent.
/// `None` if there is nothing to do: all the lines are blank.
fn toggled(markers: &[Markers], lines: &[String]) -> Option<Vec<String>> {
    let primary = markers.first()?;
    let blank = |line: &String| line.chars().all(is_blank);
    if lines.iter().all(blank) {
        return None;
    }
    let commented = lines
        .iter()
        .filter(|line| !blank(line))
        .all(|line| comment_of(markers, line).is_some());
    let indent_of = |line: &str| line.len() - line.trim_start_matches(is_blank).len();

    if commented {
        return Some(
            lines
                .iter()
                .map(|line| {
                    let Some(markers) = comment_of(markers, line) else {
                        return line.clone();
                    };
                    // with the blanks commenting put there if they are
                    // there, without them otherwise
                    let exact = Markers {
                        left: format!("{} ", markers.left),
                        right: match markers.right.as_str() {
                            "" => String::new(),
                            right => format!(" {right}"),
                        },
                    };
                    let body = exact
                        .strip(line)
                        .or_else(|| markers.strip(line))
                        .unwrap_or_default();
                    if body.chars().all(is_blank) {
                        String::new()
                    } else {
                        format!("{}{body}", &line[..indent_of(line)])
                    }
                })
                .collect(),
        );
    }

    // the indent of the line that has the least
    let indent = lines
        .iter()
        .filter(|line| !blank(line))
        .map(|line| &line[..indent_of(line)])
        .reduce(|least, indent| {
            if indent.len() < least.len() {
                indent
            } else {
                least
            }
        })
        .unwrap_or_default();
    Some(
        lines
            .iter()
            .map(|line| {
                if blank(line) {
                    return format!("{indent}{}{}", primary.left, primary.right);
                }
                let body = &line[indent.len()..];
                if primary.right.is_empty() {
                    format!("{indent}{} {body}", primary.left)
                } else {
                    format!("{indent}{} {body} {}", primary.left, primary.right)
                }
            })
            .collect(),
    )
}

fn line_text(text: RopeSlice, line: usize) -> String {
    text.slice(text::line_start(text, line)..text::line_end(text, line))
        .to_string()
}

/// `gc`: comments the lines of the region, or uncomments them if every one
/// that is not blank is a comment.
fn toggle_comments(cx: &mut Cx, region: &Region) {
    let cursor = cx.cursor();
    let markers = markers_at(cx.helix.editor, cursor);
    if markers.is_empty() {
        cx.helix
            .editor
            .set_error("The language of the buffer has no comment tokens");
        return;
    }
    let doubled = cx.state.doubled;
    let origin = cx.with_text(|text| text::coords(text, cursor));
    let (first, last, start, end, lines) = cx.with_text(|text| {
        let (first, last) = region.lines(text);
        let end = match region.kind {
            RegionKind::Charwise if region.end > region.start => text::prev_char(text, region.end),
            _ => region.end,
        };
        let lines: Vec<String> = (first..=last).map(|line| line_text(text, line)).collect();
        (
            first,
            last,
            text::coords(text, region.start),
            text::coords(text, end),
            lines,
        )
    });
    let Some(new) = toggled(&markers, &lines) else {
        return;
    };

    let transaction = {
        let (_, doc) = helix_view::current_ref!(cx.helix.editor);
        let text = doc.text().slice(..);
        let changes = (first..=last)
            .zip(&new)
            .zip(&lines)
            .filter(|((_, new), old)| new != old)
            .map(|((line, new), _)| {
                (
                    text::line_start(text, line),
                    text::line_end(text, line),
                    Some(Tendril::from(new.as_str())),
                )
            });
        Transaction::change(doc.text(), changes)
    };
    cx.begin_change(cursor);
    cx.apply(&transaction);
    {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, (first, 0), doc.text_width());
        doc.change_marks = [Some(start), Some(end)];
    }

    // The cursor stays where the region starts, which for lines selected
    // in Visual mode is the cursor if it is in the first of them. `gcc` is
    // `gc_`: without a count it goes to the first character of the line
    // that is no blank, unless it is before that.
    let visual = region.kind == RegionKind::Linewise && region.exact;
    let from = if visual && origin.0 == first {
        origin
    } else {
        start
    };
    let pos = cx.with_text(|text| {
        let pos = text::at_coords(text, from).min(text::line_last_char(text, from.0));
        if doubled && first == last {
            pos.min(text::first_nonblank(text, first))
        } else {
            pos
        }
    });
    cx.set_cursor(pos);
}

/// The Text object `gc`: the lines around the cursor that are comments,
/// none of them blank. Where the cursor line is no comment it is nothing,
/// with which an Operator has nothing to do.
///
/// Where there are no comment tokens, no line differs from a comment, as
/// in the Oracle with an empty `commentstring`: it is every line of the
/// buffer, the blank ones too, selected as linewise Visual mode selects.
fn comment_block(cx: &MotionCx) -> Result<Region, usize> {
    let nothing = Region {
        kind: RegionKind::Charwise,
        start: cx.pos,
        end: cx.pos,
        end_adjusted: false,
        inclusive: false,
        exclusive: false,
        exact: false,
        visual: false,
        repeated: None,
    };
    let markers = markers_at(cx.editor, cx.pos);
    if markers.is_empty() {
        return Ok(Region {
            kind: RegionKind::Linewise,
            start: 0,
            end: text::line_start(cx.text, text::last_line(cx.text)),
            exact: true,
            visual: true,
            ..nothing
        });
    }
    let is_comment = |line: usize| comment_of(&markers, &line_text(cx.text, line)).is_some();
    let line = text::line_of(cx.text, cx.pos);
    if !is_comment(line) {
        return Ok(nothing);
    }
    let (mut first, mut last) = (line, line);
    while first > 0 && is_comment(first - 1) {
        first -= 1;
    }
    while last < text::last_line(cx.text) && is_comment(last + 1) {
        last += 1;
    }
    Ok(Region {
        kind: RegionKind::Linewise,
        start: text::line_start(cx.text, first),
        end: text::line_start(cx.text, last),
        ..nothing
    })
}

// ----- comment leaders ----------------------------------------------------------

/// The Oracle's default value of `comments`, as flags and string of each
/// part: `s1:/*,mb:*,ex:*/,://,b:#,:%,:XCOMM,n:>,fb:-,fb:•`.
const COMMENTS: &[(&str, &str)] = &[
    ("s1", "/*"),
    ("mb", "*"),
    ("ex", "*/"),
    ("", "//"),
    ("b", "#"),
    ("", "%"),
    ("", "XCOMM"),
    ("n", ">"),
    ("fb", "-"),
    ("fb", "•"),
];

/// The comment leaders of the current buffer, as the parts of a `comments`
/// value: flags and string. With no language it is the Oracle's default
/// value. With one, each token of a line comment is a leader, the longest
/// first, and block comments of the C kind are a three-piece comment.
pub(super) fn comments(editor: &Editor) -> Vec<(&'static str, String)> {
    let (_, doc) = helix_view::current_ref!(editor);
    let Some(config) = doc.language_config() else {
        return COMMENTS
            .iter()
            .map(|(flags, string)| (*flags, string.to_string()))
            .collect();
    };
    let mut parts = Vec::new();
    let c_block = config
        .block_comment_tokens
        .iter()
        .flatten()
        .any(|block| block.start == "/*" && block.end == "*/");
    if c_block {
        parts.extend(
            COMMENTS[..3]
                .iter()
                .map(|(flags, string)| (*flags, string.to_string())),
        );
    }
    let mut tokens: Vec<&String> = config
        .comment_tokens
        .iter()
        .flatten()
        .filter(|token| !token.is_empty())
        .collect();
    tokens.sort_by_key(|token| std::cmp::Reverse(token.len()));
    parts.extend(tokens.into_iter().map(|token| ("", token.clone())));
    parts
}

/// Whether a comment leader at the start of `line` may start a comment: in
/// a buffer with a language the syntax tree may say that it does not, as
/// for a `#` in a string, and `#!` in the first line is no comment.
pub(super) fn leader_starts_comment(editor: &Editor, line: usize) -> bool {
    let (_, doc) = helix_view::current_ref!(editor);
    let Some(syntax) = doc.syntax() else {
        return true;
    };
    let text = doc.text().slice(..);
    if line == 0 && text.line(0).chars().take(2).eq("#!".chars()) {
        return false;
    }
    let loader = editor.syn_loader.load();
    let byte = text.char_to_byte(text::first_nonblank(text, line)) as u32;
    syntax.is_comment_at(text, &loader, byte) != Some(false)
}

// ----- indentation --------------------------------------------------------------

/// The width of a level of indent and of a tab in the current buffer.
fn widths(editor: &Editor) -> (IndentStyle, usize) {
    let number = |opt| match editor.option(opt) {
        Value::Number(number) => number.max(0) as usize,
        _ => 0,
    };
    let tab = number(Opt::Tabstop).max(1);
    let shift = match number(Opt::Shiftwidth) {
        0 => tab,
        width => width,
    };
    (IndentStyle::Spaces(shift.clamp(1, 16) as u8), tab)
}

/// The width in screen columns of blanks.
fn width_of(blanks: &str, tab: usize) -> usize {
    blanks.chars().fold(0, |column, c| {
        column + if c == '\t' { tab - column % tab } else { 1 }
    })
}

/// The indent in screen columns that the language of the buffer gives a
/// line that is opened where the character `pos` of `line` is: what is
/// after `pos` in the line goes to the new one. `None` if the buffer has no
/// language with an indent query: then `autoindent` says what the indent is.
pub(super) fn new_line_indent(editor: &Editor, line: usize, pos: usize) -> Option<usize> {
    use helix_core::syntax::config::IndentationHeuristic;
    let (_, doc) = helix_view::current_ref!(editor);
    let syntax = doc.syntax()?;
    let loader = editor.syn_loader.load();
    loader.indent_query(syntax.root_language())?;
    let heuristic = editor.config().indent_heuristic.clone();
    if heuristic == IndentationHeuristic::Simple {
        return None;
    }
    let (style, tab) = widths(editor);
    let blanks = indent::indent_for_newline(
        &loader,
        Some(syntax),
        &heuristic,
        &style,
        tab,
        doc.text().slice(..),
        line,
        pos,
        line,
    );
    Some(width_of(&blanks, tab))
}

/// The indent of a line opened above `line`, as [`new_line_indent`] gives
/// it: it is opened after the end of the line before.
pub(super) fn new_line_indent_above(editor: &Editor, line: usize) -> Option<usize> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    match line.checked_sub(1) {
        Some(before) => new_line_indent(editor, before, text::line_end(text, before)),
        None => new_line_indent(editor, 0, 0),
    }
}

/// The indent in screen columns that the language of the buffer gives each
/// of the lines `first..=last` as they are, for `=`. A line the indent
/// query says nothing about has `None` and keeps its indent. `None` for all
/// of them if the buffer has no language with an indent query.
pub(super) fn line_indents(
    editor: &Editor,
    first: usize,
    last: usize,
) -> Option<Vec<Option<usize>>> {
    let (_, doc) = helix_view::current_ref!(editor);
    let syntax = doc.syntax()?;
    let loader = editor.syn_loader.load();
    let query = loader.indent_query(syntax.root_language())?;
    let (style, tab) = widths(editor);
    let text = doc.text().slice(..);
    Some(
        (first..=last)
            .map(|line| {
                let pos = text::first_nonblank(text, line);
                if pos >= text::line_end(text, line) {
                    return None;
                }
                let indent = indent::treesitter_indent_for_pos(
                    query,
                    syntax,
                    &loader,
                    tab,
                    style.indent_width(tab),
                    text,
                    line,
                    pos,
                    false,
                )?;
                Some(width_of(&indent.to_string(&style, tab), tab))
            })
            .collect(),
    )
}
