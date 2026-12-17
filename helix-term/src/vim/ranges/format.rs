//! The language server formats each target as a range of its own. It is
//! asked only on an explicitly submitted prompt, never for a preview.
use super::{RecipeInput, SERVER_PATIENCE};
use helix_core::{Selection, Transaction};
use helix_lsp::{
    lsp,
    util::{generate_transaction_from_edits, lsp_range_to_range, range_to_lsp_range},
};
use helix_view::Editor;

/// The edits the language server answers for `targets`, as one change of
/// the document; `None` where it has nothing to change.
///
/// All targets are asked before any answer is used, and one answer that
/// fails, comes too late or edits text outside its target fails them all:
/// nothing is changed then.
pub(super) fn run(
    editor: &Editor,
    input: RecipeInput,
    targets: &Selection,
) -> Result<Option<Transaction>, String> {
    if matches!(input, RecipeInput::Replay) {
        return Err("Range format is not replayed: it asks the language server".into());
    }
    super::writable(editor)?;
    let doc = helix_view::doc!(editor);
    let unavailable = || "No language server of this buffer formats ranges";
    let server = crate::commands::range_formatter(doc).ok_or_else(unavailable)?;
    let encoding = server.offset_encoding();
    let text = doc.text();
    let options = lsp::FormattingOptions {
        tab_size: doc.tab_width() as u32,
        insert_spaces: matches!(doc.indent_style, helix_core::indent::IndentStyle::Spaces(_)),
        ..Default::default()
    };
    let requests = targets
        .iter()
        .map(|target| {
            let range = range_to_lsp_range(text, *target, encoding);
            server.text_document_range_formatting(doc.identifier(), range, options.clone(), None)
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(unavailable)?;
    let answers = helix_lsp::block_on(tokio::time::timeout(
        SERVER_PATIENCE,
        futures_util::future::join_all(requests),
    ))
    .map_err(|_| "Range format expired: the language server did not answer")?;
    let mut edits = Vec::new();
    for (i, (target, answer)) in targets.iter().zip(answers).enumerate() {
        let answer =
            answer.map_err(|error| format!("Target {}: formatting failed: {error}", i + 1))?;
        for edit in answer.unwrap_or_default() {
            lsp_range_to_range(text, edit.range, encoding)
                .filter(|range| target.from() <= range.from() && range.to() <= target.to())
                .ok_or_else(|| {
                    format!(
                        "Target {}: the language server edits text outside it",
                        i + 1
                    )
                })?;
            edits.push(edit);
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    Ok(Some(generate_transaction_from_edits(text, edits, encoding)))
}
