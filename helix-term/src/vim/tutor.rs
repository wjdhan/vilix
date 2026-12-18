//! The lesson (parity ticket 18): `:tutor`, `vx --tutor` and `vx --tutor-ko`.
//!
//! The lesson is `tutor` or `tutor-ko` in the runtime. What is shown
//! is a buffer with the text of that file and no name, made anew each
//! time: it is edited and undone as any buffer, and no write reaches the
//! installed file.

use crate::{args::Tutor, compositor, ui::PromptEvent};
use helix_core::{command_line::Args, Rope};
use helix_view::{editor::Action, Document, Editor};

/// The text of the installed lesson.
fn lesson(tutor: Tutor) -> Result<String, String> {
    let path = helix_loader::runtime_file(match tutor {
        Tutor::English => "tutor",
        Tutor::Korean => "tutor-ko",
    });
    std::fs::read_to_string(&path)
        .map_err(|err| format!("E484: Can't open file {}: {err}", path.display()))
}

/// Shows a new copy of the lesson in a window that `action` makes.
pub fn open(editor: &mut Editor, action: Action, tutor: Tutor) -> Result<(), String> {
    let text = lesson(tutor)?;
    let doc = Document::from(
        Rope::from(text),
        None,
        editor.config.clone(),
        editor.syn_loader.clone(),
    );
    editor.new_file_from_document(action, doc);
    Ok(())
}

/// `:tutor`: a new copy of the lesson in a tab page of its own, so that
/// the windows and buffers it was typed among stay as they are.
pub(crate) fn ex_tutor(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let editor = &mut *cx.editor;
    if editor.in_cmdwin() {
        editor.set_error(helix_view::cmdline::E11);
        return Ok(());
    }
    let after = editor.tree.tab_index() + 1;
    let previous = editor.tree.redirect_split_to_tab(Some(after));
    let opened = open(editor, Action::HorizontalSplit, Tutor::English);
    editor.tree.redirect_split_to_tab(previous);
    if let Err(message) = opened {
        editor.set_error(message);
    }
    Ok(())
}
