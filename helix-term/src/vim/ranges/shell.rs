//! External operations are evaluated only on an explicitly submitted prompt.
use super::{
    transform::{Place, Plan},
    RecipeInput,
};
use helix_core::Selection;
use helix_view::Editor;

pub(super) enum Outcome {
    Edit(Plan),
    Sent,
    Keep(Selection),
}

enum Operation {
    Edit(Place),
    Send,
    Keep,
}

pub(super) fn run(
    editor: &Editor,
    input: RecipeInput,
    targets: &Selection,
    prompt: &str,
) -> Result<Outcome, String> {
    if matches!(input, RecipeInput::Replay) {
        return Err("Shell disabled during range replay".into());
    }
    let (op, cmd) = prompt
        .split_once(' ')
        .filter(|(_, cmd)| !cmd.trim().is_empty())
        .ok_or("Choose a shell operation and command")?;
    let operation = match op {
        "pipe" => Operation::Edit(Place::Replace),
        "before" => Operation::Edit(Place::Before),
        "after" => Operation::Edit(Place::After),
        "send" => Operation::Send,
        "keep" => Operation::Keep,
        _ => return Err("Choose pipe, send, before, after or keep".into()),
    };
    let doc = helix_view::doc!(editor);
    if matches!(operation, Operation::Edit(_)) {
        super::writable(editor)?;
    }
    let config = editor.config();
    let mut payloads = Vec::new();
    let mut kept = Vec::new();
    let mut primary = None;
    for (i, &range) in targets.iter().enumerate() {
        let fragment = range.slice(doc.text().slice(..));
        let failure = |reason: String| {
            format!(
                "Target {}: {reason}; external effects cannot be undone",
                i + 1
            )
        };
        let output = tokio::task::block_in_place(|| {
            helix_lsp::block_on(crate::commands::shell_output(
                &config.shell,
                cmd,
                Some(fragment.into()),
            ))
        })
        .map_err(|e| failure(e.to_string()))?;
        if !output.status.success() {
            if matches!(operation, Operation::Keep) && output.status.code().is_some() {
                continue;
            }
            return Err(failure(output.status.to_string()));
        }
        match operation {
            Operation::Keep => {
                if i >= targets.primary_index() {
                    primary.get_or_insert(kept.len());
                }
                kept.push(range);
            }
            Operation::Edit(_) => {
                let stdout =
                    std::str::from_utf8(&output.stdout).map_err(|e| failure(e.to_string()))?;
                payloads.push(crate::commands::shell_edit_text(
                    stdout,
                    fragment,
                    doc.line_ending.as_str(),
                ));
            }
            Operation::Send => (),
        }
    }
    match operation {
        Operation::Edit(place) => Ok(Outcome::Edit(Plan::transfer(
            place,
            payloads,
            targets.primary_index(),
        ))),
        Operation::Send => Ok(Outcome::Sent),
        Operation::Keep if kept.is_empty() => {
            Err("No matching targets; external effects cannot be undone".into())
        }
        Operation::Keep => {
            let primary = primary.unwrap_or(kept.len() - 1);
            Ok(Outcome::Keep(Selection::new(kept.into(), primary)))
        }
    }
}
