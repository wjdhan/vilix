//! Definition lookup, match selection and the return stack of each window.
use super::{Bindings, Command, Cx};
use crate::{
    commands::lsp,
    compositor,
    guidance::{Label, TagColumns},
    job::{Callback, Jobs},
    ui::PromptEvent,
};
use helix_core::{
    chars::char_is_word, command_line::Args, syntax::config::LanguageServerFeature as Feature,
    unicode::width::UnicodeWidthStr, Selection,
};
use helix_view::{
    editor::Action,
    view::{Jump, LanguageLocation, TagEntry},
    Editor,
};

const NO_TAGS: &str = "E433: No tags file";
const EMPTY: &str = "E73: Tag stack empty";

/// Whether the matches of a name are listed to choose from.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum List {
    /// `CTRL-]`, `:tag`: the match the count names.
    Never,
    /// `g CTRL-]`, `:tjump`: one match is jumped to.
    Several,
    /// `g]`, `:tselect`: one match is listed too.
    Always,
}

pub(super) fn register(b: &mut Bindings) {
    b.describe_normal(&[
        ("[t", "Previous tag match"),
        ("]t", "Next tag match"),
        ("[T", "First or numbered tag match"),
        ("]T", "Last or numbered tag match"),
        ("<C-w>]", "Jump to tag in split"),
        ("<C-w><C-]>", "Jump to tag in split"),
        ("<C-w>g]", "Choose tag in split"),
        ("<C-w>g<C-]>", "Jump to tag or choose in split"),
        ("g]", "List matching tags"),
        ("g<C-]>", "Jump to tag or choose match"),
    ]);
    b.visual(
        "<C-]>",
        Command::new(|cx| {
            let selected = super::lsp::selected_range(cx);
            let count = cx.count;
            lookup(
                cx.helix.editor,
                cx.helix.jobs,
                Source::Selected(selected),
                List::Never,
                false,
                count,
            );
        }),
    );
    for (suffix, cmd) in [
        (
            "<C-]>",
            Command::new(|cx| lookup_key(cx, List::Never, false)),
        ),
        ("g]", Command::new(|cx| lookup_key(cx, List::Always, false))),
        (
            "g<C-]>",
            Command::new(|cx| lookup_key(cx, List::Several, false)),
        ),
    ] {
        b.normal(suffix, cmd);
    }
    for (suffix, cmd) in [
        ("g]", Command::new(|cx| lookup_key(cx, List::Always, true))),
        (
            "g<C-]>",
            Command::new(|cx| lookup_key(cx, List::Several, true)),
        ),
        ("]", Command::new(|cx| lookup_key(cx, List::Never, true))),
        (
            "<C-]>",
            Command::new(|cx| lookup_key(cx, List::Never, true)),
        ),
    ] {
        b.normal(&format!("<C-w>{suffix}"), cmd);
        b.normal_with_count("<C-w>", suffix, cmd);
    }
    b.normal(
        "<C-t>",
        Command::new(|cx| {
            let count = cx.count1();
            pop(cx.helix.editor, count)
        }),
    );
    for (key, cmd) in [
        ("[t", Command::new(|cx| step(cx, false, false))),
        ("]t", Command::new(|cx| step(cx, true, false))),
        ("[T", Command::new(|cx| step(cx, true, true))),
        ("]T", Command::new(|cx| step(cx, false, true))),
    ] {
        b.normal(key, cmd)
    }
}
fn lookup_key(cx: &mut Cx, list: List, split: bool) {
    // the tags of the help window are those of the reference
    if !split && super::help::is_current(cx.helix.editor) {
        return super::help::follow(cx.helix.editor);
    }
    let count = if split {
        super::windows::count(cx)
    } else {
        cx.count
    };
    lookup(
        cx.helix.editor,
        cx.helix.jobs,
        Source::Cursor,
        list,
        split,
        count,
    );
}
fn require_server(editor: &mut Editor) -> bool {
    // the help window has the tags of the reference
    if super::help::is_current(editor) {
        return true;
    }
    let attached = helix_view::doc!(editor).language_servers().next().is_some();
    if !attached {
        editor.set_error(NO_TAGS);
    }
    attached
}

pub(super) enum Source<'a> {
    Cursor,
    Named(&'a str),
    Selected(helix_core::Range),
}

impl Source<'_> {
    /// Resolve the requested name and its position, if present in this buffer.
    pub(super) fn resolve(
        self,
        text: helix_core::RopeSlice,
        cursor: usize,
    ) -> (String, Option<usize>) {
        let eol = super::text::line_end(text, text.char_to_line(cursor));
        let mut keyword = cursor;
        while keyword < eol && !char_is_word(text.char(keyword)) {
            keyword += 1;
        }
        let mut start = keyword;
        let mut end = keyword;
        while keyword < eol && start > 0 && char_is_word(text.char(start - 1)) {
            start -= 1
        }
        while end < text.len_chars() && char_is_word(text.char(end)) {
            end += 1
        }
        let word = text.slice(start..end).to_string();
        let name = match self {
            Source::Cursor => word.clone(),
            Source::Named(name) => name.to_owned(),
            Source::Selected(range) => range.fragment(text).into_owned(),
        };
        let pos = if let Source::Selected(range) = self {
            Some(range.from())
        } else if name == word {
            Some(keyword)
        } else {
            let buf = text.to_string();
            buf.match_indices(&name)
                .find(|(i, _)| {
                    !buf[..*i].chars().next_back().is_some_and(char_is_word)
                        && !buf[*i + name.len()..]
                            .chars()
                            .next()
                            .is_some_and(char_is_word)
                })
                .map(|(i, _)| buf[..i].chars().count())
        };
        (name, pos)
    }
}

fn definitions(
    doc: &helix_view::Document,
    name: &str,
    pos: Option<usize>,
) -> futures_util::future::BoxFuture<'static, Vec<LanguageLocation>> {
    if let Some(pos) = pos {
        Box::pin(lsp::locations_at(
            doc,
            pos,
            Feature::GotoDefinition,
            |ls, pos, id| ls.goto_definition(id, pos, None),
        ))
    } else {
        let query = name.to_owned();
        let requests: Vec<_> = doc
            .language_servers_with_feature(Feature::WorkspaceSymbols)
            .filter_map(|ls| Some((ls.workspace_symbols(name.to_owned())?, ls.offset_encoding())))
            .collect();
        Box::pin(async move {
            let mut locations = Vec::new();
            for (req, enc) in requests {
                if let Ok(Some(resp)) = req.await {
                    locations.extend(
                        lsp::flatten_workspace_symbols(resp)
                            .into_iter()
                            .filter(|s| s.name == query)
                            .filter_map(|s| lsp::lsp_location_to_location(s.location, enc)),
                    )
                }
            }
            locations
        })
    }
}

pub(super) fn push_tag(
    editor: &mut Editor,
    entry: &TagEntry,
    location: &LanguageLocation,
    action: Action,
    split: bool,
    count: Option<usize>,
) {
    let mut entry = entry.clone();
    entry.selected = entry.matches.iter().position(|l| l == location).unwrap();
    let action = if split && matches!(action, Action::Replace) {
        Action::HorizontalSplit
    } else {
        action
    };
    if split && matches!(action, Action::HorizontalSplit) {
        if let Err(error) =
            super::windows::prepare_split(editor, helix_view::tree::Layout::Horizontal, count)
        {
            editor.set_error(error);
            return;
        }
    }
    let parent = matches!(action, Action::HorizontalSplit | Action::VerticalSplit)
        .then(|| helix_view::view!(editor).tags.clone());
    if !lsp::jump_to_location(editor, location, action) {
        if split {
            editor.tree.size_next_split(None);
        }
        return;
    }
    let stack = &mut helix_view::view_mut!(editor).tags;
    if let Some(parent) = parent {
        *stack = parent;
    }
    stack.entries.truncate(stack.depth);
    stack.entries.push(entry);
    stack.depth = stack.entries.len();
    super::fold::open_for(editor, "tag");
}

fn lookup(
    editor: &mut Editor,
    jobs: &mut Jobs,
    source: Source,
    list: List,
    split: bool,
    count: Option<usize>,
) {
    if !require_server(editor) {
        return;
    }
    let cursor = super::cursor(editor);
    let (view, doc) = helix_view::current!(editor);
    let (name, pos) = source.resolve(doc.text().slice(..), cursor);
    if name.is_empty() {
        editor.set_error("E349: No identifier under cursor");
        return;
    }
    // the tag stack keeps the position through whatever changes later
    doc.commit_changes(view);
    let origin = Jump::new(doc, Selection::point(cursor));
    let view_id = view.id;
    let job = definitions(doc, &name, pos);
    jobs.callback(async move {
        let matches = job.await;
        Ok(Callback::EditorCompositor(Box::new(move |editor, comp| {
            if editor.tree.focus != view_id || helix_view::view!(editor).doc != origin.doc_id {
                return;
            }
            if matches.is_empty() {
                editor.set_error(format!("E426: Tag not found: {name}"));
                return;
            }
            let entry = TagEntry {
                name,
                origin,
                selected: 0,
                matches: matches.clone().into(),
            };
            if list.lists(matches.len()) {
                lsp::pick_location(comp, matches, move |cx, loc, action| {
                    push_tag(cx.editor, &entry, loc, action, split, count)
                })
            } else {
                // the count of a window command is the height of the window;
                // a count beyond the matches is the last of them
                let nth = if split { 1 } else { count.unwrap_or(1) };
                let loc = &matches[nth.clamp(1, matches.len()) - 1];
                push_tag(editor, &entry, loc, Action::Replace, split, count)
            }
        })))
    });
}

/// `:tselect` and `:tjump` with no name: the matches of the tag the window
/// is at (the oldest one when it is below them all), to choose from again.
/// The entry of the stack stays where it is and keeps where it came from;
/// only its match changes.
fn again(editor: &mut Editor, jobs: &mut Jobs, list: List) {
    if !require_server(editor) {
        return;
    }
    let stack = &helix_view::view!(editor).tags;
    let index = stack.depth.saturating_sub(1);
    let Some(entry) = stack.entries.get(index) else {
        editor.set_error(EMPTY);
        return;
    };
    if entry.matches.is_empty() {
        // a tag of the reference: there is one of a name
        let (name, depth) = (entry.name.clone(), stack.depth);
        helix_view::view_mut!(editor).tags.depth = index;
        super::help::again(editor, &name);
        let stack = &mut helix_view::view_mut!(editor).tags;
        stack.depth = stack.depth.max(depth);
        return;
    }
    let matches = entry.matches.to_vec();
    if list.lists(matches.len()) {
        jobs.callback(async move {
            Ok(Callback::EditorCompositor(Box::new(
                move |_editor, comp| {
                    lsp::pick_location(comp, matches, move |cx, loc, action| {
                        reselect(cx.editor, index, loc, action)
                    })
                },
            )))
        });
    } else {
        reselect(editor, index, &matches[0], Action::Replace)
    }
}

/// Jump to `location`, a match of the entry `index` of the stack, and make
/// it the match of that entry.
fn reselect(editor: &mut Editor, index: usize, location: &LanguageLocation, action: Action) {
    let stack = helix_view::view!(editor).tags.clone();
    if !lsp::jump_to_location(editor, location, action) {
        return;
    }
    // a window the jump made has the stack of the one it came from
    let tags = &mut helix_view::view_mut!(editor).tags;
    *tags = stack;
    if let Some(entry) = tags.entries.get_mut(index) {
        if let Some(selected) = entry.matches.iter().position(|l| l == location) {
            entry.selected = selected;
        }
    }
    tags.depth = tags.depth.max(index + 1);
    super::fold::open_for(editor, "tag");
}

impl List {
    /// Whether `matches` matches are listed.
    fn lists(self, matches: usize) -> bool {
        match self {
            List::Never => false,
            List::Several => matches > 1,
            List::Always => true,
        }
    }
}

fn pop(editor: &mut Editor, count: usize) {
    if !require_server(editor) {
        return;
    }
    let stack = &mut helix_view::view_mut!(editor).tags;
    if stack.depth == 0 {
        let msg = if stack.entries.is_empty() {
            EMPTY
        } else {
            "E555: At bottom of tag stack"
        };
        editor.set_error(msg);
        return;
    }
    let overshot = count > stack.depth;
    stack.depth = stack.depth.saturating_sub(count);
    let origin = stack.entries[stack.depth].origin.clone();
    if editor.document(origin.doc_id).is_none() {
        editor.set_error("Tag origin buffer was deleted");
        return;
    }
    // going back is a jump, as going there was
    super::jumps::set_pcmark(editor);
    editor.switch(origin.doc_id, Action::Replace);
    let (view, doc) = helix_view::current!(editor);
    doc.set_selection(view.id, origin.selection(doc));
    super::fold::open_for(editor, "tag");
    if overshot {
        editor.set_error("E555: At bottom of tag stack");
    }
}

/// `:tag` with no name: to the entry above the current one, where the last
/// `CTRL-T` or `:pop` came from.
fn newer(editor: &mut Editor) {
    if !require_server(editor) {
        return;
    }
    let stack = &helix_view::view!(editor).tags;
    let Some(entry) = stack.entries.get(stack.depth) else {
        editor.set_error("E556: At top of tag stack");
        return;
    };
    if entry.matches.is_empty() {
        // a tag of the reference
        let name = entry.name.clone();
        return super::help::again(editor, &name);
    }
    let location = entry.matches[entry.selected].clone();
    if lsp::jump_to_location(editor, &location, Action::Replace) {
        helix_view::view_mut!(editor).tags.depth += 1;
        super::fold::open_for(editor, "tag");
    }
}
fn step(cx: &mut Cx, forward: bool, from_edge: bool) {
    let count = cx.count1();
    let counted = cx.count.is_some();
    let editor = &mut cx.helix.editor;
    if !require_server(editor) {
        return;
    }
    let stack = &mut helix_view::view_mut!(editor).tags;
    let Some(entry) = stack
        .depth
        .checked_sub(1)
        .and_then(|i| stack.entries.get_mut(i))
    else {
        editor.set_error(EMPTY);
        return;
    };
    let n = entry.matches.len();
    if n == 0 {
        // a tag of the reference
        editor.set_error("E427: There is only one matching tag");
        return;
    }
    let index = match (forward, from_edge) {
        (true, true) => Some(count - 1),
        (false, true) => Some(if counted { count - 1 } else { n - 1 }),
        (true, false) => entry.selected.checked_add(count),
        (false, false) => entry.selected.checked_sub(count),
    };
    let before = !forward && !from_edge && index.is_none();
    let out = index.is_none_or(|i| i >= n);
    let i = if before {
        0
    } else {
        index.unwrap_or(usize::MAX).min(n - 1)
    };
    entry.selected = i;
    let location = entry.matches[i].clone();
    lsp::jump_to_location(editor, &location, Action::Replace);
    if out {
        editor.set_error(if before {
            "E425: Cannot go before first matching tag"
        } else if n == 1 {
            "E427: There is only one matching tag"
        } else {
            "E428: Cannot go beyond last matching tag"
        });
    }
}

pub(crate) fn ex_lookup(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    list: List,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        match args.first() {
            Some(name) if super::help::is_current(cx.editor) => {
                super::help::follow_name(cx.editor, name)
            }
            Some(name) => lookup(cx.editor, cx.jobs, Source::Named(name), list, false, None),
            None if list == List::Never => newer(cx.editor),
            None => again(cx.editor, cx.jobs, list),
        }
    }
    Ok(())
}
pub(crate) fn ex_pop(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        pop(
            cx.editor,
            args.first()
                .map(str::parse)
                .transpose()?
                .unwrap_or(1)
                .max(1),
        )
    }
    Ok(())
}
pub(crate) fn ex_tags(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        if !require_server(cx.editor) {
            return Ok(());
        }
        let stack = &helix_view::view!(cx.editor).tags;
        let language = cx.editor.config().info_language;
        let TagColumns {
            title,
            target_width,
            tag_width,
        } = TagColumns::new(
            language,
            stack.entries.iter().map(|entry| entry.name.as_str()),
        );
        let rows: Vec<_> = stack
            .entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let origin = cx
                    .editor
                    .document(entry.origin.doc_id)
                    .map(|doc| {
                        let cursor = entry
                            .origin
                            .selection(doc)
                            .primary()
                            .cursor(doc.text().slice(..));
                        format!(
                            "{} {}",
                            doc.text().char_to_line(cursor) + 1,
                            doc.display_name()
                        )
                    })
                    .unwrap_or_else(|| Label::new("[deleted]", "[삭제됨]").get(language).into());
                let pad = tag_width.saturating_sub(entry.name.width());
                (
                    format!(
                        "{} {:>2} {:>target_width$} {}{:pad$} {}",
                        if i == stack.depth { ">" } else { " " },
                        i + 1,
                        entry.selected + 1,
                        entry.name,
                        "",
                        origin
                    ),
                    "",
                )
            })
            .collect();
        let mut info = helix_view::info::Info::new(title, &rows);
        info.width = info
            .width
            .min(cx.editor.tree.area().width.saturating_sub(4));
        cx.editor.show_output(info);
    }
    Ok(())
}
