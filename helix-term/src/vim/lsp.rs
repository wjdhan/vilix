//! Neovim's language-server maps; textual `gd` and `gD` remain motions.
use super::{Bindings, Command, Cx};
use crate::{
    commands::MappableCommand,
    ui::{Popup, Text},
};

pub(super) fn register(b: &mut Bindings) {
    b.describe_visual(&[
        ("gr", "Selection code actions"),
        ("gra", "Code action for selection"),
    ]);
    b.describe_normal(&[
        ("grn", "Rename symbol"),
        ("gra", "Code actions"),
        ("grt", "Go to type definition"),
        ("[d", "Previous diagnostic"),
        ("]d", "Next diagnostic"),
        ("[D", "First diagnostic"),
        ("]D", "Last diagnostic"),
        ("<C-w>d", "Show diagnostic at cursor"),
        ("<C-w><C-d>", "Show diagnostic at cursor"),
    ]);
    b.normal(
        "K",
        Command::new(|cx| cx.inherited(&MappableCommand::hover)),
    );
    b.visual(
        "K",
        Command::new(|cx| {
            let selection = selected_range(cx);
            cx.set_cursor(selection.from());
            cx.inherited(&MappableCommand::hover);
        }),
    );
    b.visual(
        "gra",
        Command::new(|cx| {
            let selection = selected_range(cx);
            crate::commands::lsp::code_action_for_range(cx.helix, selection);
        }),
    );
    b.normal(
        "grn",
        Command::new(|cx| cx.inherited(&MappableCommand::rename_symbol)),
    );
    b.normal(
        "gra",
        Command::new(|cx| cx.inherited(&MappableCommand::code_action)),
    );
    b.normal(
        "grt",
        Command::new(|cx| cx.inherited(&MappableCommand::goto_type_definition)),
    );
    b.insert(
        "<C-s>",
        Command::new(|cx| cx.inherited(&MappableCommand::signature_help)),
    );
    b.normal("]d", Command::new(|cx| diagnostic(cx, true, false)));
    b.normal("[d", Command::new(|cx| diagnostic(cx, false, false)));
    b.normal("]D", Command::new(|cx| diagnostic(cx, true, true)));
    b.normal("[D", Command::new(|cx| diagnostic(cx, false, true)));
    for key in ["<C-w>d", "<C-w><C-d>"] {
        b.normal(key, Command::new(diagnostic_float));
    }
}

/// Finish Visual mode, preserving the exact range for the server request.
/// Linewise selections include whole lines; charwise respects 'selection'.
pub(super) fn selected_range(cx: &mut Cx) -> helix_core::Range {
    let region = super::visual::finish(cx);
    cx.with_text(|text| match region.kind {
        super::RegionKind::Charwise => helix_core::Range::new(region.start, region.end),
        super::RegionKind::Linewise => {
            let (first, last) = region.lines(text);
            helix_core::Range::new(text.line_to_char(first), text.line_to_char(last + 1))
        }
    })
}

/// What the Oracle says when a diagnostic key finds nowhere to go.
const NO_MORE_DIAGNOSTICS: &str = "No more valid diagnostics to move to";

/// `]d` and `[d` step `count` diagnostics on and wrap around the buffer.
/// `]D` and `[D` (`to_edge`) go to the last and the first one, never wrap
/// and take no count: with none beyond the cursor they stay.
fn diagnostic(cx: &mut Cx, forward: bool, to_edge: bool) {
    let cursor = cx.cursor();
    let mut starts: Vec<_> = helix_view::doc!(cx.helix.editor)
        .diagnostics()
        .iter()
        .map(|d| d.range.start)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let len = starts.len();
    // the diagnostics that start before the cursor, and at or before it
    let before = starts.partition_point(|&s| s < cursor);
    let upto = starts.partition_point(|&s| s <= cursor);
    let index = match (to_edge, forward) {
        _ if len == 0 => None,
        (true, true) => (upto < len).then(|| len - 1),
        (true, false) => (before > 0).then_some(0),
        (false, true) => Some((upto + (cx.count1() - 1) % len) % len),
        (false, false) => Some((before + len - 1 - (cx.count1() - 1) % len) % len),
    };
    match index {
        Some(index) => cx.set_cursor(starts[index]),
        None => cx.helix.editor.set_status(NO_MORE_DIAGNOSTICS),
    }
}

/// The diagnostics of the cursor line, in a float.
fn diagnostic_float(cx: &mut Cx) {
    let pos = cx.cursor();
    let doc = helix_view::doc!(cx.helix.editor);
    let text = doc.text().slice(..);
    let line = text.char_to_line(pos);
    let last = text.len_chars();
    let mut found: Vec<_> = doc
        .diagnostics()
        .iter()
        .filter(|d| {
            let first = text.char_to_line(d.range.start.min(last));
            // the end is exclusive: a range that ends at the start of a
            // line does not reach into it
            let end = d.range.end.max(d.range.start).min(last);
            let until = text.char_to_line(end.saturating_sub(1).max(d.range.start.min(last)));
            (first..=until).contains(&line)
        })
        .map(|d| (d.range.start, d.message.as_str()))
        .collect();
    if found.is_empty() {
        return;
    }
    found.sort_by_key(|(start, _)| *start);
    let mut lines = vec!["Diagnostics:".to_string()];
    lines.extend(
        found
            .iter()
            .enumerate()
            .map(|(i, (_, message))| format!("{}. {message}", i + 1)),
    );
    const ID: &str = "vim-diagnostic";
    let popup = Popup::new(ID, Text::new(lines.join("\n"))).auto_close(true);
    cx.helix.replace_or_push_layer(ID, popup);
}
