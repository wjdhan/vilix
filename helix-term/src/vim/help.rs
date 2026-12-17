//! Family `help` (ticket 38): `:help`, `:helpclose`, `<F1>` and `<Help>`.
//!
//! The reference is vilix's own: four pages that `cargo xtask helpgen`
//! writes from the Conformance matrix, the option list and the Ex command
//! table. They are built into the binary and shown as one buffer that takes
//! no change. A tag is written `*tag*` at the end of a line and a link to it
//! `|tag|`, as in a vim help file.

use super::{Bindings, Command, Cx};
use crate::{compositor, ui::PromptEvent};
use helix_core::{command_line::Args, Selection};
use helix_view::{
    view::{Jump, TagEntry},
    Editor,
};

/// The pages of the reference in the order of the help buffer: the name of
/// each file under `runtime/doc/` and its text.
pub const PAGES: [(&str, &str); 4] = [
    ("help.txt", include_str!("../../../runtime/doc/help.txt")),
    ("index.txt", include_str!("../../../runtime/doc/index.txt")),
    (
        "options.txt",
        include_str!("../../../runtime/doc/options.txt"),
    ),
    (
        "commands.txt",
        include_str!("../../../runtime/doc/commands.txt"),
    ),
];

/// The height of a new help window, in lines: the Oracle's `helpheight`.
const HEIGHT: u16 = 20;

/// The text of the help buffer.
pub fn reference() -> String {
    PAGES.iter().map(|(_, text)| *text).collect()
}

/// A tag of the reference: its name, its line from 0 and the byte column of
/// its `*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub line: usize,
    pub column: usize,
}

/// The tags of `text`, in its order: every `*tag*` among the last words of
/// a line.
pub fn tags(text: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    for (line, content) in text.lines().enumerate() {
        let mut end = content.trim_end().len();
        let mut found = Vec::new();
        loop {
            let before = &content[..end];
            let start = before.rfind(char::is_whitespace).map_or(0, |at| at + 1);
            let word = &before[start..];
            let Some(name) = word
                .strip_prefix('*')
                .and_then(|word| word.strip_suffix('*'))
                .filter(|name| !name.is_empty())
            else {
                break;
            };
            found.push(Tag {
                name: name.to_string(),
                line,
                column: start,
            });
            end = before[..start].trim_end().len();
            if end == 0 {
                break;
            }
        }
        tags.extend(found.into_iter().rev());
    }
    tags
}

/// Where `:help {topic}` goes in `text`: to the tag `topic`, else to the
/// option or the Ex command of that name, else, for an Operator with a
/// Motion (`dw`), to the Operator.
pub fn find(text: &str, topic: &str) -> Option<Tag> {
    let tags = tags(text);
    let tag = |name: &str| tags.iter().find(|tag| tag.name == name);
    let named = [topic.to_string(), format!("'{topic}'"), format!(":{topic}")]
        .iter()
        .find_map(|name| tag(name));
    if named.is_some() {
        return named.cloned();
    }
    let lines: Vec<&str> = text.lines().collect();
    topic
        .char_indices()
        .skip(1)
        .find_map(|(at, _)| {
            let (operator, motion) = topic.split_at(at);
            let operator = tag(operator)?;
            // the keys of the entry, in its line or below the line of its tags
            let keys = format!("{}{{motion}}", operator.name);
            let is_operator = (operator.line..=operator.line + 1)
                .any(|line| lines.get(line).is_some_and(|line| line.starts_with(&keys)));
            (is_operator && tag(motion).is_some()).then_some(operator)
        })
        .cloned()
}

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    for key in ["<F1>", "<Help>"] {
        bindings.normal(key, Command::new(key_help));
        bindings.insert(
            key,
            Command::new(|cx| {
                super::insert::leave_without_repeat(cx);
                key_help(cx)
            }),
        );
    }
}

fn key_help(cx: &mut Cx) {
    if let Err(message) = open(cx.helix.editor, None) {
        cx.helix.editor.set_error(message);
    }
}

/// Shows the reference in the help window, which opens if there is none,
/// with the cursor on the tag of `topic` or at the top.
pub fn open(editor: &mut Editor, topic: Option<&str>) -> Result<(), String> {
    let text = reference();
    let tag = match topic {
        None => None,
        Some(topic) => {
            Some(find(&text, topic).ok_or_else(|| format!("E149: Sorry, no help for {topic}"))?)
        }
    };
    editor.open_help_window(&text, HEIGHT)?;
    go_to(editor, tag.as_ref());
    Ok(())
}

/// Puts the cursor of the current window, which shows the reference, on
/// `tag`, or at the top.
fn go_to(editor: &mut Editor, tag: Option<&Tag>) {
    let scrolloff = editor.options.scrolloff();
    let (view, doc) = helix_view::current!(editor);
    let text = doc.text().clone();
    let slice = text.slice(..);
    let pos = tag.map_or(0, |tag| {
        let line = tag.line.min(slice.len_lines().saturating_sub(1));
        slice.byte_to_char(slice.line_to_byte(line) + tag.column)
    });
    let end = helix_core::graphemes::next_grapheme_boundary(slice, pos);
    doc.set_selection(view.id, Selection::single(pos, end));
    // the line of a tag is the first one of the window, as in the Oracle
    let mut offset = doc.view_offset(view.id);
    offset.anchor = slice.line_to_char(slice.char_to_line(pos));
    offset.vertical_offset = 0;
    doc.set_view_offset(view.id, offset);
    view.ensure_cursor_in_view(doc, scrolloff);
}

/// Whether the current window is the help window.
pub(super) fn is_current(editor: &mut Editor) -> bool {
    let focus = editor.tree.focus;
    editor
        .help_window()
        .is_some_and(|window| window.view == focus)
}

/// `CTRL-]` in the help window: to the tag the cursor is on. The place it
/// leaves goes on the tag stack of the window.
pub(super) fn follow(editor: &mut Editor) {
    let cursor = super::cursor(editor);
    let doc = helix_view::doc!(editor);
    let text = doc.text().slice(..);
    let blank = |pos: usize| text.get_char(pos).is_none_or(char::is_whitespace);
    let (mut start, mut end) = (cursor, cursor);
    while start > 0 && !blank(start - 1) {
        start -= 1;
    }
    while !blank(end) {
        end += 1;
    }
    let word = text.slice(start..end).to_string();
    let name = word
        .strip_prefix('|')
        .and_then(|word| word.strip_suffix('|'))
        .or_else(|| {
            word.strip_prefix('*')
                .and_then(|word| word.strip_suffix('*'))
        })
        .filter(|name| !name.is_empty())
        .unwrap_or(&word);
    if name.is_empty() {
        editor.set_error("E349: No identifier under cursor");
        return;
    }
    let name = name.to_string();
    follow_name(editor, &name)
}

/// `:tag {name}` in the help window: to the tag `name` of the reference.
pub(super) fn follow_name(editor: &mut Editor, name: &str) {
    let cursor = super::cursor(editor);
    let (view, doc) = helix_view::current!(editor);
    let Some(tag) = find(&doc.text().to_string(), name) else {
        editor.set_error(format!("E426: Tag not found: {name}"));
        return;
    };
    doc.commit_changes(view);
    let entry = TagEntry {
        name: tag.name.clone(),
        origin: Jump::new(doc, Selection::point(cursor)),
        matches: Vec::new().into(),
        selected: 0,
    };
    super::jumps::set_pcmark(editor);
    let stack = &mut helix_view::view_mut!(editor).tags;
    stack.entries.truncate(stack.depth);
    stack.entries.push(entry);
    stack.depth = stack.entries.len();
    go_to(editor, Some(&tag));
}

/// `:tag` with no name in the help window: to the tag `name` again, which
/// the last `CTRL-T` came back from.
pub(super) fn again(editor: &mut Editor, name: &str) {
    let text = helix_view::doc!(editor).text().to_string();
    if let Some(tag) = find(&text, name) {
        super::jumps::set_pcmark(editor);
        helix_view::view_mut!(editor).tags.depth += 1;
        go_to(editor, Some(&tag));
    }
}

/// `:h[elp] [{topic}]`.
pub(crate) fn ex_help(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        let topic = args
            .first()
            .map(str::trim)
            .filter(|topic| !topic.is_empty());
        if let Err(message) = open(cx.editor, topic) {
            cx.editor.set_error(message);
        }
    }
    Ok(())
}

/// `:helpc[lose]`: closes the help window, if there is one.
pub(crate) fn ex_helpclose(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        if let Some(window) = cx.editor.help_window() {
            cx.editor.close(window.view);
        }
    }
    Ok(())
}
