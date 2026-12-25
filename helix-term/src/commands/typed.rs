use std::fmt::Write;
use std::ops::{self, Deref};

use crate::guidance::{commands as guidance, Label};
use crate::job::Job;

use super::*;

use helix_core::command_line::{Args, Flag, Signature, Token, TokenKind};
use helix_core::fuzzy::fuzzy_match;
use helix_core::indent::MAX_INDENT;
use helix_core::line_ending;
use helix_stdx::path::home_dir;
use helix_view::document::DEFAULT_LANGUAGE_NAME;
use helix_view::editor::{CloseError, ConfigEvent, InfoLanguage};
use helix_view::expansion;
use serde_json::Value;
use ui::completers::{self, Completer};

#[derive(Clone)]
pub struct TypableCommand {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub doc: &'static str,
    // params, flags, helper, completer
    pub fun: fn(&mut compositor::Context, Args, PromptEvent) -> anyhow::Result<()>,
    /// What completion methods, if any, does this command have?
    pub completer: CommandCompleter,
    pub signature: Signature,
}

#[derive(Clone)]
pub struct CommandCompleter {
    // Arguments with specific completion methods based on their position.
    positional_args: &'static [Completer],

    // All remaining arguments will use this completion method, if set.
    var_args: Completer,
}

impl CommandCompleter {
    const fn none() -> Self {
        Self {
            positional_args: &[],
            var_args: completers::none,
        }
    }

    const fn positional(completers: &'static [Completer]) -> Self {
        Self {
            positional_args: completers,
            var_args: completers::none,
        }
    }

    const fn all(completer: Completer) -> Self {
        Self {
            positional_args: &[],
            var_args: completer,
        }
    }

    fn for_argument_number(&self, n: usize) -> &Completer {
        match self.positional_args.get(n) {
            Some(completer) => completer,
            _ => &self.var_args,
        }
    }
}

fn open(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    open_impl(cx, args, Action::Replace)
}

fn open_impl(cx: &mut compositor::Context, args: Args, action: Action) -> anyhow::Result<()> {
    for arg in args {
        let (path, pos) = crate::args::parse_file(&arg);
        let path = helix_stdx::path::expand_tilde(path);
        // If the path is a directory, open a file picker on that directory and update the status
        // message
        if let Ok(true) = std::fs::canonicalize(&path).map(|p| p.is_dir()) {
            let callback = async move {
                let call: job::Callback = job::Callback::EditorCompositor(Box::new(
                    move |editor: &mut Editor, compositor: &mut Compositor| {
                        let picker =
                            ui::file_picker(editor, path.into_owned()).with_default_action(action);
                        compositor.push(Box::new(overlaid(picker)));
                    },
                ));
                Ok(call)
            };
            cx.jobs.callback(callback);
        } else {
            // Otherwise, just open the file
            // a buffer there is already keeps the cursor it was left with,
            // unless the argument names a place
            let known = cx
                .editor
                .document_by_path(helix_stdx::path::canonicalize(&path))
                .is_some();
            let _ = cx.editor.open(&path, action)?;
            if !known || pos != helix_core::Position::default() {
                let (view, doc) = current!(cx.editor);
                let pos = Selection::point(pos_at_coords(doc.text().slice(..), pos, true));
                doc.set_selection(view.id, pos);
                // does not affect opening a buffer without pos
                align_view(doc, view, Align::Center);
            }
        }
    }
    Ok(())
}

fn buffer_close_by_ids_impl(
    cx: &mut compositor::Context,
    doc_ids: &[DocumentId],
    force: bool,
) -> anyhow::Result<()> {
    cx.block_try_flush_writes()?;

    let (modified_ids, modified_names): (Vec<_>, Vec<_>) = doc_ids
        .iter()
        .filter_map(|&doc_id| {
            if let Err(CloseError::BufferModified(name)) = cx.editor.close_document(doc_id, force) {
                Some((doc_id, name))
            } else {
                None
            }
        })
        .unzip();

    if let Some(first) = modified_ids.first() {
        let current = doc!(cx.editor);
        // If the current document is unmodified, and there are modified
        // documents, switch focus to the first modified doc.
        if !modified_ids.contains(&current.id()) {
            cx.editor.switch(*first, Action::Replace);
        }
        bail!(
            "{} unsaved buffer{} remaining: {:?}",
            modified_names.len(),
            if modified_names.len() == 1 { "" } else { "s" },
            modified_names,
        );
    }

    Ok(())
}

fn buffer_gather_paths_impl(editor: &mut Editor, args: Args) -> Vec<DocumentId> {
    // No arguments implies current document
    if args.is_empty() {
        let doc_id = view!(editor).doc;
        return vec![doc_id];
    }

    let mut nonexistent_buffers = vec![];
    let mut document_ids = vec![];
    for arg in args {
        let doc_id = editor.documents().find_map(|doc| {
            let arg_path = Some(Path::new(arg.as_ref()));
            if doc.path() == arg_path || doc.relative_path() == arg_path {
                Some(doc.id())
            } else {
                None
            }
        });

        match doc_id {
            Some(doc_id) => document_ids.push(doc_id),
            None => nonexistent_buffers.push(format!("'{}'", arg)),
        }
    }

    if !nonexistent_buffers.is_empty() {
        editor.set_error(format!(
            "cannot close non-existent buffers: {}",
            nonexistent_buffers.join(", ")
        ));
    }

    document_ids
}

fn buffer_close(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let document_ids = buffer_gather_paths_impl(cx.editor, args);
    buffer_close_by_ids_impl(cx, &document_ids, false)
}

fn force_buffer_close(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let document_ids = buffer_gather_paths_impl(cx.editor, args);
    buffer_close_by_ids_impl(cx, &document_ids, true)
}

fn buffer_gather_others_impl(editor: &mut Editor, skip_visible: bool) -> Vec<DocumentId> {
    if skip_visible {
        let visible_document_ids = editor
            .tree
            .views()
            .map(|view| &view.0.doc)
            .collect::<HashSet<_>>();
        editor
            .documents()
            .map(|doc| doc.id())
            .filter(|doc_id| !visible_document_ids.contains(doc_id))
            .collect()
    } else {
        let current_document = &doc!(editor).id();
        editor
            .documents()
            .map(|doc| doc.id())
            .filter(|doc_id| doc_id != current_document)
            .collect()
    }
}

fn buffer_close_others(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let document_ids = buffer_gather_others_impl(cx.editor, args.has_flag("skip-visible"));
    buffer_close_by_ids_impl(cx, &document_ids, false)
}

fn force_buffer_close_others(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let document_ids = buffer_gather_others_impl(cx.editor, args.has_flag("skip-visible"));
    buffer_close_by_ids_impl(cx, &document_ids, true)
}

fn buffer_gather_all_impl(editor: &mut Editor) -> Vec<DocumentId> {
    editor.documents().map(|doc| doc.id()).collect()
}

fn buffer_close_all(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let document_ids = buffer_gather_all_impl(cx.editor);
    buffer_close_by_ids_impl(cx, &document_ids, false)
}

fn force_buffer_close_all(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let document_ids = buffer_gather_all_impl(cx.editor);
    buffer_close_by_ids_impl(cx, &document_ids, true)
}

fn buffer_next(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    goto_buffer(cx.editor, Direction::Forward, 1);
    Ok(())
}

fn buffer_previous(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    goto_buffer(cx.editor, Direction::Backward, 1);
    Ok(())
}

pub(crate) fn write_impl(
    cx: &mut compositor::Context,
    path: Option<&str>,
    options: WriteOptions,
) -> anyhow::Result<()> {
    let config = cx.editor.config();
    let (view, doc) = current!(cx.editor);
    let doc_id = doc.id();
    let view_id = view.id;

    if doc.trim_trailing_whitespace() {
        trim_trailing_whitespace(doc, view_id);
    }
    if config.trim_final_newlines {
        trim_final_newlines(doc, view_id);
    }
    if doc.insert_final_newline() {
        insert_final_newline(doc, view_id);
    }

    // Save an undo checkpoint for any outstanding changes.
    doc.append_changes_to_history(view);

    let auto_format = config.auto_format && options.auto_format;
    let force = options.force;
    let path: Option<PathBuf> = path.map(Into::into);

    // Does the document configure any code actions to run on save?
    let run_code_actions = options.code_actions
        && doc!(cx.editor, &doc_id)
            .language_config()
            .and_then(|c| c.code_actions_on_save.as_deref())
            .is_some_and(|kinds| !kinds.is_empty());

    // The tail of the on-save chain: re-build the auto-format job against the
    // latest document (so it formats after any code-action edits), or save
    // directly when there's no formatter. Deferred via `Followup`, and always
    // saves, so code-actions-on-save works even with auto-format off. Only
    // built when there is pre-save work. A plain `:w` saves synchronously below.
    let tail = (auto_format || run_code_actions).then(|| {
        let path = path.clone();
        let callback = Callback::Followup(Box::new(move |editor| {
            let doc = editor.documents.get(&doc_id)?;
            let fmt_job = auto_format
                .then(|| doc.auto_format(editor))
                .flatten()
                .map(|fmt| {
                    let call = make_format_callback(
                        doc_id,
                        doc.version(),
                        view_id,
                        fmt,
                        Some((path.clone(), force)),
                    );
                    Job::with_callback(call).wait_before_exiting()
                });
            if fmt_job.is_none() {
                if let Err(err) = editor.save(doc_id, path, force) {
                    editor.set_error(format!("Error saving: {}", err));
                }
            }
            fmt_job
        }));
        Job::with_callback(async { Ok(callback) }).wait_before_exiting()
    });

    let job = if run_code_actions {
        code_actions_on_save(cx, doc_id, tail)
    } else {
        tail
    };

    if let Some(job) = job {
        cx.jobs.add(job);
    } else {
        cx.editor.save(doc_id, path, force)?;
    }

    Ok(())
}

/// Trim all whitespace preceding line-endings in a document.
fn trim_trailing_whitespace(doc: &mut Document, view_id: ViewId) {
    let text = doc.text();
    let mut pos = 0;
    let transaction = Transaction::delete(
        text,
        text.lines().filter_map(|line| {
            let line_end_len_chars = line_ending::get_line_ending(&line)
                .map(|le| le.len_chars())
                .unwrap_or_default();
            // Char after the last non-whitespace character or the beginning of the line if the
            // line is all whitespace:
            let first_trailing_whitespace =
                pos + line.last_non_whitespace_char().map_or(0, |idx| idx + 1);
            pos += line.len_chars();
            // Char before the line ending character(s), or the final char in the text if there
            // is no line-ending on this line:
            let line_end = pos - line_end_len_chars;
            if first_trailing_whitespace != line_end {
                Some((first_trailing_whitespace, line_end))
            } else {
                None
            }
        }),
    );
    doc.apply(&transaction, view_id);
}

/// Trim any extra line-endings after the final line-ending.
fn trim_final_newlines(doc: &mut Document, view_id: ViewId) {
    let rope = doc.text();
    let mut text = rope.slice(..);
    let mut total_char_len = 0;
    let mut final_char_len = 0;
    while let Some(line_ending) = line_ending::get_line_ending(&text) {
        total_char_len += line_ending.len_chars();
        final_char_len = line_ending.len_chars();
        text = text.slice(..text.len_chars() - line_ending.len_chars());
    }
    let chars_to_delete = total_char_len - final_char_len;
    if chars_to_delete != 0 {
        let transaction = Transaction::delete(
            rope,
            [(rope.len_chars() - chars_to_delete, rope.len_chars())].into_iter(),
        );
        doc.apply(&transaction, view_id);
    }
}

/// Ensure that the document is terminated with a line ending.
fn insert_final_newline(doc: &mut Document, view_id: ViewId) {
    let text = doc.text();
    if text.len_chars() > 0 && line_ending::get_line_ending(&text.slice(..)).is_none() {
        let eof = Selection::point(text.len_chars());
        let insert = Transaction::insert(text, &eof, doc.line_ending.as_str().into());
        doc.apply(&insert, view_id);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WriteOptions {
    pub force: bool,
    pub auto_format: bool,
    pub code_actions: bool,
}

fn write_buffer_close(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    write_impl(
        cx,
        args.first(),
        WriteOptions {
            force: false,
            auto_format: !args.has_flag(WRITE_NO_FORMAT_FLAG.name),
            code_actions: !args.has_flag(WRITE_NO_CODE_ACTIONS_FLAG.name),
        },
    )?;

    buffer_close_by_ids_impl(cx, &[view!(cx.editor).doc], false)
}

fn force_write_buffer_close(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    write_impl(
        cx,
        args.first(),
        WriteOptions {
            force: true,
            auto_format: !args.has_flag(WRITE_NO_FORMAT_FLAG.name),
            code_actions: !args.has_flag(WRITE_NO_CODE_ACTIONS_FLAG.name),
        },
    )?;

    buffer_close_by_ids_impl(cx, &[view!(cx.editor).doc], false)
}

fn format(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (view, doc) = current_ref!(cx.editor);
    let format = doc.format(cx.editor).context(
        "A formatter isn't available, and no language server provides formatting capabilities",
    )?;
    let callback = make_format_callback(doc.id(), doc.version(), view.id, format, None);
    cx.jobs.callback(callback);

    Ok(())
}

fn set_indent_style(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    use IndentStyle::*;

    // If no argument, report current indent style.
    if args.is_empty() {
        let style = doc!(cx.editor).indent_style;
        cx.editor.set_status(match style {
            Tabs => "tabs".to_owned(),
            Spaces(1) => "1 space".to_owned(),
            Spaces(n) => format!("{} spaces", n),
        });
        return Ok(());
    }

    // Attempt to parse argument as an indent style.
    let style = match args.first() {
        Some(arg) if "tabs".starts_with(&arg.to_lowercase()) => Some(Tabs),
        Some("0") => Some(Tabs),
        Some(arg) => arg
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=MAX_INDENT).contains(n))
            .map(Spaces),
        _ => None,
    };

    let style = style.context("invalid indent style")?;
    let doc = doc_mut!(cx.editor);
    doc.indent_style = style;

    Ok(())
}

/// Sets or reports the current document's line ending setting.
fn set_line_ending(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    use LineEnding::*;

    // If no argument, report current line ending setting.
    if args.is_empty() {
        let line_ending = doc!(cx.editor).line_ending;
        cx.editor.set_status(match line_ending {
            Crlf => "crlf",
            LF => "line feed",
            #[cfg(feature = "unicode-lines")]
            FF => "form feed",
            #[cfg(feature = "unicode-lines")]
            CR => "carriage return",
            #[cfg(feature = "unicode-lines")]
            Nel => "next line",

            // These should never be a document's default line ending.
            #[cfg(feature = "unicode-lines")]
            VT | LS | PS => "error",
        });

        return Ok(());
    }

    let arg = args
        .first()
        .context("argument missing")?
        .to_ascii_lowercase();

    // Attempt to parse argument as a line ending.
    let line_ending = match arg {
        arg if arg.starts_with("crlf") => Crlf,
        arg if arg.starts_with("lf") => LF,
        #[cfg(feature = "unicode-lines")]
        arg if arg.starts_with("cr") => CR,
        #[cfg(feature = "unicode-lines")]
        arg if arg.starts_with("ff") => FF,
        #[cfg(feature = "unicode-lines")]
        arg if arg.starts_with("nel") => Nel,
        _ => bail!("invalid line ending"),
    };
    let (view, doc) = current!(cx.editor);
    doc.line_ending = line_ending;

    let mut pos = 0;
    let transaction = Transaction::change(
        doc.text(),
        doc.text().lines().filter_map(|line| {
            pos += line.len_chars();
            match helix_core::line_ending::get_line_ending(&line) {
                Some(ending) if ending != line_ending => {
                    let start = pos - ending.len_chars();
                    let end = pos;
                    Some((start, end, Some(line_ending.as_str().into())))
                }
                _ => None,
            }
        }),
    );
    doc.apply(&transaction, view.id);
    doc.append_changes_to_history(view);

    Ok(())
}
/// Results in an error if there are modified buffers remaining and sets editor
/// error, otherwise returns `Ok(())`. If the current document is unmodified,
/// and there are modified documents, switches focus to one of them.
pub(super) fn buffers_remaining_impl(editor: &mut Editor) -> anyhow::Result<()> {
    let modified_ids: Vec<_> = editor
        .documents()
        .filter(|doc| doc.is_modified())
        .map(|doc| doc.id())
        .collect();

    if let Some(first) = modified_ids.first() {
        let current = doc!(editor);
        // If the current document is unmodified, and there are modified
        // documents, switch focus to the first modified doc.
        if !modified_ids.contains(&current.id()) {
            editor.switch(*first, Action::Replace);
        }

        let modified_names: Vec<_> = modified_ids
            .iter()
            .map(|doc_id| doc!(editor, doc_id).display_name())
            .collect();

        bail!(
            "{} unsaved buffer{} remaining: {:?}",
            modified_names.len(),
            if modified_names.len() == 1 { "" } else { "s" },
            modified_names,
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct WriteAllOptions {
    pub force: bool,
    pub write_scratch: bool,
    /// Buffers that are `readonly` are left out.
    pub skip_readonly: bool,
    pub auto_format: bool,
    pub code_actions: bool,
}

pub fn write_all_impl(
    cx: &mut compositor::Context,
    options: WriteAllOptions,
) -> anyhow::Result<()> {
    let mut errors: Vec<&'static str> = Vec::new();
    let config = cx.editor.config();
    let saves: Vec<_> = cx
        .editor
        .documents
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .filter_map(|id| {
            let doc = doc!(cx.editor, &id);
            if !doc.is_modified() || (options.skip_readonly && doc.readonly) {
                return None;
            }
            if doc.path().is_none() {
                if options.write_scratch {
                    errors.push("cannot write a buffer without a filename");
                }
                return None;
            }

            // Look for a view to apply the formatting change to.
            let target_view = cx.editor.get_synced_view_id(doc.id());
            Some((id, target_view))
        })
        .collect();

    for (doc_id, target_view) in saves {
        let doc = doc_mut!(cx.editor, &doc_id);
        let view = view_mut!(cx.editor, target_view);

        if doc.trim_trailing_whitespace() {
            trim_trailing_whitespace(doc, target_view);
        }
        if config.trim_final_newlines {
            trim_final_newlines(doc, target_view);
        }
        if doc.insert_final_newline() {
            insert_final_newline(doc, target_view);
        }

        // Save an undo checkpoint for any outstanding changes.
        doc.append_changes_to_history(view);

        let auto_format = config.auto_format && options.auto_format;
        let force = options.force;

        let run_code_actions = options.code_actions
            && doc!(cx.editor, &doc_id)
                .language_config()
                .and_then(|c| c.code_actions_on_save.as_deref())
                .is_some_and(|kinds| !kinds.is_empty());

        // See `write_impl`: deferred format-or-save tail that always saves, only
        // built when there is pre-save work; otherwise a synchronous save below.
        let tail = (auto_format || run_code_actions).then(|| {
            let callback: job::Callback = Callback::Followup(Box::new(move |editor| {
                let doc = editor.documents.get(&doc_id)?;
                let fmt_job = auto_format
                    .then(|| doc.auto_format(editor))
                    .flatten()
                    .map(|fmt| {
                        let call = make_format_callback(
                            doc_id,
                            doc.version(),
                            target_view,
                            fmt,
                            Some((None, force)),
                        );
                        Job::with_callback(call).wait_before_exiting()
                    });
                if fmt_job.is_none() {
                    if let Err(err) = editor.save::<PathBuf>(doc_id, None, force) {
                        editor.set_error(format!("Error saving: {}", err));
                    }
                }
                fmt_job
            }));
            Job::with_callback(async { Ok(callback) }).wait_before_exiting()
        });

        let job = if run_code_actions {
            code_actions_on_save(cx, doc_id, tail)
        } else {
            tail
        };

        if let Some(job) = job {
            cx.jobs.add(job);
        } else {
            cx.editor.save::<PathBuf>(doc_id, None, force)?;
        }
    }

    if !errors.is_empty() && !options.force {
        bail!("{:?}", errors);
    }

    Ok(())
}

pub(crate) fn quit_all_impl(cx: &mut compositor::Context, force: bool) -> anyhow::Result<()> {
    cx.block_try_flush_writes()?;
    if !force {
        buffers_remaining_impl(cx.editor)?;
    }

    // close all views, the current one last: it is where the run ends
    let focus = cx.editor.tree.focus;
    let mut views: Vec<_> = cx
        .editor
        .tree
        .all_views()
        .map(|(view, _)| view.id)
        .collect();
    views.sort_by_key(|view| *view == focus);
    for view_id in views {
        cx.editor.close(view_id);
    }

    Ok(())
}

fn cquit(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let exit_code = args
        .first()
        .and_then(|code| code.parse::<i32>().ok())
        .unwrap_or(1);

    // Set the code after quitting, otherwise a failed :cq can make :q! fail with the wrong exit code
    quit_all_impl(cx, false)?;
    cx.editor.exit_code = exit_code;
    Ok(())
}

fn force_cquit(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let exit_code = args
        .first()
        .and_then(|code| code.parse::<i32>().ok())
        .unwrap_or(1);
    cx.editor.exit_code = exit_code;

    quit_all_impl(cx, true)
}

fn theme(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    let true_color = cx.editor.config.load().true_color || crate::true_color();
    match event {
        PromptEvent::Abort => {
            cx.editor.unset_theme_preview()?;
        }
        PromptEvent::Update => {
            if args.is_empty() {
                // Ensures that a preview theme gets cleaned up if the user backspaces until the prompt is empty.
                cx.editor.unset_theme_preview()?;
            } else if let Some(theme_name) = args.first() {
                if let Ok(theme) = cx.editor.theme_loader.load(theme_name) {
                    if !(true_color || theme.is_16_color()) {
                        bail!("Unsupported theme: theme requires true color support");
                    }
                    cx.editor.set_theme_preview(theme)?;
                };
            };
        }
        PromptEvent::Validate => {
            if let Some(theme_name) = args.first() {
                let theme = cx
                    .editor
                    .theme_loader
                    .load(theme_name)
                    .map_err(|err| anyhow::anyhow!("Could not load theme: {}", err))?;
                if !(true_color || theme.is_16_color()) {
                    bail!("Unsupported theme: theme requires true color support");
                }
                cx.editor.set_theme(theme)?;
            } else {
                let name = cx.editor.theme.name().to_string();

                cx.editor.set_status(name);
            }
        }
    };

    Ok(())
}

fn yank_joined(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let doc = doc!(cx.editor);
    let default_sep = Cow::Borrowed(doc.line_ending.as_str());
    let separator = args.first().unwrap_or(&default_sep);
    let register = cx.editor.selected_register.unwrap_or('"');
    yank_joined_impl(cx.editor, separator, register);
    Ok(())
}

fn yank_joined_to_clipboard(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let doc = doc!(cx.editor);
    let default_sep = Cow::Borrowed(doc.line_ending.as_str());
    let separator = args.first().unwrap_or(&default_sep);
    yank_joined_impl(cx.editor, separator, '+');
    Ok(())
}

fn yank_main_selection_to_primary_clipboard(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    yank_main_selection_to_register(cx.editor, '*');
    Ok(())
}

fn yank_joined_to_primary_clipboard(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let doc = doc!(cx.editor);
    let default_sep = Cow::Borrowed(doc.line_ending.as_str());
    let separator = args.first().unwrap_or(&default_sep);
    yank_joined_impl(cx.editor, separator, '*');
    Ok(())
}

fn paste_primary_clipboard_after(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    paste(cx.editor, '*', Paste::After, 1);
    Ok(())
}

fn paste_primary_clipboard_before(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    paste(cx.editor, '*', Paste::Before, 1);
    Ok(())
}

fn replace_selections_with_primary_clipboard(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    replace_selections_with_register(cx.editor, '*', 1);
    Ok(())
}

fn show_clipboard_provider(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor
        .set_status(cx.editor.registers.clipboard_provider_name());
    Ok(())
}

/// Helper function to parse the first argument as a directory
#[inline]
fn parse_first_arg_as_dir(args: &Args, last_cwd: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    match args.first().map(AsRef::as_ref) {
        Some("-") => last_cwd.ok_or_else(|| anyhow!("No previous working directory")),
        Some(path) => Ok(helix_stdx::path::expand_tilde(Path::new(path)).into_owned()),
        None => Ok(home_dir()?),
    }
}

/// Helper function to apply a directory change for an already-parsed Path ref
#[inline]
fn apply_directory_change(cx: &mut compositor::Context, dir: &Path) -> anyhow::Result<()> {
    cx.editor.set_cwd(dir).map_err(|err| {
        anyhow!(
            "Could not change working directory to '{}': {err}",
            dir.display()
        )
    })?;

    cx.editor.set_status(format!(
        "Current working directory is now {}",
        helix_stdx::env::current_working_dir().display()
    ));

    Ok(())
}

fn show_directory_stack(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let serialized_stack = cx
        .editor
        .dir_stack
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(" ");

    if !serialized_stack.is_empty() {
        cx.editor.set_status(serialized_stack);
    } else {
        cx.editor.set_error("Stack is empty");
    }

    Ok(())
}

fn push_directory(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    // avoid an unbounded directory stack and reallocs for perf
    if cx.editor.dir_stack.len() == cx.editor.dir_stack.capacity() {
        cx.editor.dir_stack.pop_back();
    }

    cx.editor
        .dir_stack
        .push_front(helix_stdx::env::current_working_dir());

    let dir = parse_first_arg_as_dir(&args, cx.editor.get_last_cwd().map(|p| p.to_path_buf()))?;
    apply_directory_change(cx, &dir)
}

fn pop_directory(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    if let Some(dir) = cx.editor.dir_stack.pop_front() {
        apply_directory_change(cx, &dir)?;
    } else {
        cx.editor.set_error("Stack is empty");
    }

    Ok(())
}

/// Sets the [`Document`]'s encoding..
fn set_encoding(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let doc = doc_mut!(cx.editor);
    if let Some(label) = args.first() {
        doc.set_encoding(label)
    } else {
        let encoding = doc.encoding().name().to_owned();
        cx.editor.set_status(encoding);
        Ok(())
    }
}

/// Shows info about the character under the primary cursor.
fn get_character_info(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (view, doc) = current_ref!(cx.editor);
    let text = doc.text().slice(..);

    let grapheme_start = doc.selection(view.id).primary().cursor(text);
    let grapheme_end = graphemes::next_grapheme_boundary(text, grapheme_start);

    if grapheme_start == grapheme_end {
        return Ok(());
    }

    let grapheme = text.slice(grapheme_start..grapheme_end).to_string();
    let encoding = doc.encoding();

    let printable = grapheme.chars().fold(String::new(), |mut s, c| {
        match c {
            '\0' => s.push_str("\\0"),
            '\t' => s.push_str("\\t"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            _ => s.push(c),
        }

        s
    });

    // Convert to Unicode codepoints if in UTF-8
    let unicode = if encoding == encoding::UTF_8 {
        let mut unicode = " (".to_owned();

        for (i, char) in grapheme.chars().enumerate() {
            if i != 0 {
                unicode.push(' ');
            }

            unicode.push_str("U+");

            let codepoint: u32 = if char.is_ascii() {
                char.into()
            } else {
                // Not ascii means it will be multi-byte, so strip out the extra
                // bits that encode the length & mark continuation bytes

                let s = String::from(char);
                let bytes = s.as_bytes();

                // First byte starts with 2-4 ones then a zero, so strip those off
                let first = bytes[0];
                let codepoint = first & (0xFF >> (first.leading_ones() + 1));
                let mut codepoint = u32::from(codepoint);

                // Following bytes start with 10
                for byte in bytes.iter().skip(1) {
                    codepoint <<= 6;
                    codepoint += u32::from(*byte) & 0x3F;
                }

                codepoint
            };

            write!(unicode, "{codepoint:0>4x}").unwrap();
        }

        unicode.push(')');
        unicode
    } else {
        String::new()
    };

    // Give the decimal value for ascii characters
    let dec = if encoding.is_ascii_compatible() && grapheme.len() == 1 {
        format!(" Dec {}", grapheme.as_bytes()[0])
    } else {
        String::new()
    };

    let hex = {
        let mut encoder = encoding.new_encoder();
        let max_encoded_len = encoder
            .max_buffer_length_from_utf8_without_replacement(grapheme.len())
            .unwrap();
        let mut bytes = Vec::with_capacity(max_encoded_len);
        let mut current_byte = 0;
        let mut hex = String::new();

        for (i, char) in grapheme.chars().enumerate() {
            if i != 0 {
                hex.push_str(" +");
            }

            let (result, _input_bytes_read) = encoder.encode_from_utf8_to_vec_without_replacement(
                &char.to_string(),
                &mut bytes,
                true,
            );

            if let encoding::EncoderResult::Unmappable(char) = result {
                bail!("{char:?} cannot be mapped to {}", encoding.name());
            }

            for byte in &bytes[current_byte..] {
                write!(hex, " {byte:0>2x}").unwrap();
            }

            current_byte = bytes.len();
        }

        hex
    };

    cx.editor
        .set_status(format!("\"{printable}\"{unicode}{dec} Hex{hex}"));

    Ok(())
}

/// Reload the [`Document`] from its source file.
fn reload(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let scrolloff = cx.editor.options.scrolloff();
    let trust_full = doc_trust_full(cx.editor);
    let (view, doc) = current!(cx.editor);
    doc.reload(view, &cx.editor.diff_providers, trust_full)
        .map(|_| {
            view.ensure_cursor_in_view(doc, scrolloff);
        })?;
    if let Some(path) = doc.path().map(ToOwned::to_owned) {
        cx.editor
            .language_servers
            .file_event_handler
            .file_changed(path);
    }
    Ok(())
}

fn reload_all(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let scrolloff = cx.editor.options.scrolloff();
    let view_id = view!(cx.editor).id;

    let docs_view_ids: Vec<(DocumentId, Vec<ViewId>)> = cx
        .editor
        .documents_mut()
        .map(|doc| {
            let mut view_ids: Vec<_> = doc.selections().keys().cloned().collect();

            if view_ids.is_empty() {
                doc.ensure_view_init(view_id);
                view_ids.push(view_id);
            };

            (doc.id(), view_ids)
        })
        .collect();

    for (doc_id, view_ids) in docs_view_ids {
        let doc = doc_mut!(cx.editor, &doc_id);

        // Every doc is guaranteed to have at least 1 view at this point.
        let view = view_mut!(cx.editor, view_ids[0]);

        // Per-document trust: each doc's workspace may differ.
        let trust_full = cx
            .editor
            .workspace_trust
            .query(
                doc.workspace_root(),
                helix_loader::workspace_trust::TrustQuery::Git,
            )
            .is_trusted();
        if let Err(error) = doc.reload(view, &cx.editor.diff_providers, trust_full) {
            cx.editor.set_error(format!("{}", error));
            continue;
        }

        if let Some(path) = doc.path().map(ToOwned::to_owned) {
            cx.editor
                .language_servers
                .file_event_handler
                .file_changed(path);
        }

        for view_id in view_ids {
            let view = view_mut!(cx.editor, view_id);
            if view.doc.eq(&doc_id) {
                view.ensure_cursor_in_view(doc, scrolloff);
            }
        }
    }

    Ok(())
}

/// Update the [`Document`] if it has been modified.
fn lsp_workspace_command(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let doc = doc!(cx.editor);
    let ls_id_commands = doc
        .language_servers_with_feature(LanguageServerFeature::WorkspaceCommand)
        .flat_map(|ls| {
            ls.capabilities()
                .execute_command_provider
                .iter()
                .flat_map(|options| options.commands.iter())
                .map(|command| (ls.id(), command))
        });

    if args.is_empty() {
        let commands = ls_id_commands
            .map(|(ls_id, command)| {
                (
                    ls_id,
                    helix_lsp::lsp::Command {
                        title: command.clone(),
                        command: command.clone(),
                        arguments: None,
                    },
                )
            })
            .collect::<Vec<_>>();
        let callback = async move {
            let call: job::Callback = Callback::EditorCompositor(Box::new(
                move |_editor: &mut Editor, compositor: &mut Compositor| {
                    let columns = [ui::PickerColumn::new(
                        "title",
                        |(_ls_id, command): &(_, helix_lsp::lsp::Command), _| {
                            command.title.as_str().into()
                        },
                    )];
                    let picker = ui::Picker::new(
                        columns,
                        0,
                        commands,
                        (),
                        move |cx, (ls_id, command), _action| {
                            cx.editor.execute_lsp_command(command.clone(), *ls_id);
                        },
                    );
                    compositor.push(Box::new(overlaid(picker)))
                },
            ));
            Ok(call)
        };
        cx.jobs.callback(callback);
    } else {
        let command = args[0].to_string();
        let matches: Vec<_> = ls_id_commands
            .filter(|(_ls_id, c)| *c == &command)
            .collect();

        match matches.as_slice() {
            [(ls_id, _command)] => {
                let arguments = args
                    .get(1)
                    .map(|rest| {
                        serde_json::Deserializer::from_str(rest)
                            .into_iter()
                            .collect::<Result<Vec<Value>, _>>()
                            .map_err(|err| anyhow!("failed to parse arguments: {err}"))
                    })
                    .transpose()?
                    .filter(|args| !args.is_empty());

                cx.editor.execute_lsp_command(
                    helix_lsp::lsp::Command {
                        title: command.clone(),
                        arguments,
                        command,
                    },
                    *ls_id,
                );
            }
            [] => {
                cx.editor.set_status(format!(
                    "`{command}` is not supported for any language server"
                ));
            }
            _ => {
                cx.editor.set_status(format!(
                    "`{command}` supported by multiple language servers"
                ));
            }
        }
    }
    Ok(())
}

fn lsp_restart(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let editor_config = cx.editor.config.load();
    let doc = doc!(cx.editor);
    let config = doc
        .language_config()
        .context("LSP not defined for the current document")?;

    let language_servers: Vec<_> = config
        .language_servers
        .iter()
        .map(|ls| ls.name.as_str())
        .collect();
    let language_servers = if args.is_empty() {
        language_servers
    } else {
        let (valid, invalid): (Vec<_>, Vec<_>) = args
            .iter()
            .map(|arg| arg.as_ref())
            .partition(|name| language_servers.contains(name));
        if !invalid.is_empty() {
            let s = if invalid.len() == 1 { "" } else { "s" };
            bail!("Unknown language server{s}: {}", invalid.join(", "));
        }
        valid
    };

    let mut errors = Vec::new();
    for server in language_servers.iter() {
        match cx
            .editor
            .language_servers
            .restart_server(
                server,
                config,
                doc.path(),
                &editor_config.workspace_lsp_roots,
                editor_config.lsp.snippets,
            )
            .transpose()
        {
            // Ignore the executable-not-found error unless the server was explicitly requested
            // in the arguments.
            Err(helix_lsp::Error::ExecutableNotFound(_))
                if !args.iter().any(|arg| arg == server) => {}
            Err(err) => errors.push(err.to_string()),
            _ => (),
        }
    }

    // This collect is needed because refresh_language_server would need to re-borrow editor.
    let document_ids_to_refresh: Vec<DocumentId> = cx
        .editor
        .documents()
        .filter_map(|doc| match doc.language_config() {
            Some(config)
                if config.language_servers.iter().any(|ls| {
                    language_servers
                        .iter()
                        .any(|restarted_ls| restarted_ls == &ls.name)
                }) =>
            {
                Some(doc.id())
            }
            _ => None,
        })
        .collect();

    for document_id in document_ids_to_refresh {
        cx.editor.refresh_language_servers(document_id);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow::anyhow!(
            "Error restarting language servers: {}",
            errors.join(", ")
        ))
    }
}

fn lsp_stop(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let doc = doc!(cx.editor);

    let language_servers: Vec<_> = doc
        .language_servers()
        .map(|ls| ls.name().to_string())
        .collect();
    let language_servers = if args.is_empty() {
        language_servers
    } else {
        let (valid, invalid): (Vec<_>, Vec<_>) = args
            .iter()
            .map(|arg| arg.to_string())
            .partition(|name| language_servers.contains(name));
        if !invalid.is_empty() {
            let s = if invalid.len() == 1 { "" } else { "s" };
            bail!("Unknown language server{s}: {}", invalid.join(", "));
        }
        valid
    };

    for ls_name in &language_servers {
        cx.editor.language_servers.stop(ls_name);

        for doc in cx.editor.documents_mut() {
            if let Some(client) = doc.remove_language_server_by_name(ls_name) {
                doc.clear_diagnostics_for_language_server(client.id());
                doc.reset_all_inlay_hints();
                doc.inlay_hints_oudated = true;
            }
        }
    }

    Ok(())
}

fn tree_sitter_scopes(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (view, doc) = current!(cx.editor);
    let text = doc.text().slice(..);

    let pos = doc.selection(view.id).primary().cursor(text);
    let scopes = indent::get_scopes(doc.syntax(), text, pos);

    let contents = format!("```json\n{:?}\n````", scopes);

    let callback = async move {
        let call: job::Callback = Callback::EditorCompositor(Box::new(
            move |editor: &mut Editor, compositor: &mut Compositor| {
                let contents = ui::Markdown::new(contents, editor.syn_loader.clone());
                let popup = Popup::new("hover", contents).auto_close(true);
                compositor.replace_or_push("hover", popup);
            },
        ));
        Ok(call)
    };

    cx.jobs.callback(callback);

    Ok(())
}

fn tree_sitter_highlight_name(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (view, doc) = current_ref!(cx.editor);
    let Some(syntax) = doc.syntax() else {
        return Ok(());
    };
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let byte = text.char_to_byte(cursor) as u32;
    // Query the same range as the one used in syntax highlighting.
    let range = {
        // Calculate viewport byte ranges:
        let row = text.char_to_line(doc.view_offset(view.id).anchor.min(text.len_chars()));
        // Saturating subs to make it inclusive zero indexing.
        let last_line = text.len_lines().saturating_sub(1);
        let height = view.inner_area(doc).height;
        let last_visible_line = (row + height as usize).saturating_sub(1).min(last_line);
        let start = text.line_to_byte(row.min(last_line)) as u32;
        let end = text.line_to_byte(last_visible_line + 1) as u32;

        start..end
    };

    let loader = cx.editor.syn_loader.load();
    let mut highlighter = syntax.highlighter(text, &loader, range);
    let mut highlights = Vec::new();

    while highlighter.next_event_offset() <= byte {
        let (event, new_highlights) = highlighter.advance();
        if event == helix_core::syntax::HighlightEvent::Refresh {
            highlights.clear();
        }
        highlights.extend(new_highlights);
    }

    let content = highlights
        .into_iter()
        .fold(String::new(), |mut acc, highlight| {
            if !acc.is_empty() {
                acc.push_str(", ");
            }
            acc.push_str(cx.editor.theme.scope(highlight));
            acc
        });

    let callback = async move {
        let call: job::Callback = Callback::EditorCompositor(Box::new(
            move |editor: &mut Editor, compositor: &mut Compositor| {
                let content = ui::Markdown::new(content, editor.syn_loader.clone());
                let popup = Popup::new("hover", content).auto_close(true);
                compositor.replace_or_push("hover", popup);
            },
        ));
        Ok(call)
    };

    cx.jobs.callback(callback);

    Ok(())
}

fn tree_sitter_layers(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (view, doc) = current_ref!(cx.editor);
    let Some(syntax) = doc.syntax() else {
        bail!("Syntax information is not available");
    };

    let loader: &helix_core::syntax::Loader = &cx.editor.syn_loader.load();
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let byte = text.char_to_byte(cursor) as u32;
    let languages =
        syntax
            .layers_for_byte_range(byte, byte)
            .fold(String::new(), |mut acc, layer| {
                if !acc.is_empty() {
                    acc.push_str(", ");
                }
                acc.push_str(
                    &loader
                        .language(syntax.layer(layer).language)
                        .config()
                        .language_id,
                );
                acc
            });

    let callback = async move {
        let call: job::Callback = Callback::EditorCompositor(Box::new(
            move |editor: &mut Editor, compositor: &mut Compositor| {
                let content = ui::Markdown::new(languages, editor.syn_loader.clone());
                let popup = Popup::new("hover", content).auto_close(true);
                compositor.replace_or_push("hover", popup);
            },
        ));
        Ok(call)
    };

    cx.jobs.callback(callback);

    Ok(())
}

fn vsplit(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    if args.is_empty() {
        split(cx.editor, Action::VerticalSplit);
    } else {
        open_impl(cx, args, Action::VerticalSplit)?;
    }

    Ok(())
}

fn hsplit(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    if args.is_empty() {
        split(cx.editor, Action::HorizontalSplit);
    } else {
        open_impl(cx, args, Action::HorizontalSplit)?;
    }

    Ok(())
}

fn vsplit_new(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor.new_file(Action::VerticalSplit);

    Ok(())
}

fn hsplit_new(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor.new_file(Action::HorizontalSplit);

    Ok(())
}

fn debug_eval(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let Some(debugger) = cx.editor.debug_adapters.get_active_client() else {
        bail!(super::dap::NOT_RUNNING);
    };
    let (frame, thread_id) = match (debugger.active_frame, debugger.thread_id) {
        (Some(frame), Some(thread_id)) => (frame, thread_id),
        _ => {
            bail!("Cannot find current stack frame to access variables")
        }
    };

    // TODO: support no frame_id

    let Some(frame_id) = debugger
        .stack_frames
        .get(&thread_id)
        .and_then(|frames| frames.get(frame))
        .map(|frame| frame.id)
    else {
        bail!("No stack frame {frame} for thread {thread_id}");
    };
    let response = helix_lsp::block_on(debugger.eval(args.join(" "), Some(frame_id)))?;
    cx.editor.set_status(response.result);
    Ok(())
}

fn debug_start(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let mut args: Vec<_> = args.into_iter().collect();
    let name = match args.len() {
        0 => None,
        _ => Some(args.remove(0)),
    };
    dap_start_impl(cx, name.as_deref(), None, Some(args))
}

fn debug_remote(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let mut args: Vec<_> = args.into_iter().collect();
    let address = match args.len() {
        0 => None,
        _ => Some(args.remove(0).parse()?),
    };
    let name = match args.len() {
        0 => None,
        _ => Some(args.remove(0)),
    };
    dap_start_impl(cx, name.as_deref(), address, Some(args))
}

fn abort_goto_line_number_preview(cx: &mut compositor::Context) {
    if let Some(last_selection) = cx.editor.last_selection.take() {
        let scrolloff = cx.editor.options.scrolloff();

        let (view, doc) = current!(cx.editor);
        doc.set_selection(view.id, last_selection);
        view.ensure_cursor_in_view(doc, scrolloff);
    }
}

fn update_goto_line_number_preview(cx: &mut compositor::Context, args: Args) -> anyhow::Result<()> {
    // What is typed after `:goto` may be the rest of another name
    // (`:goto-next-change`): then nothing is previewed, and no selection is
    // kept to go back to at the next `:goto`.
    let line = match args[0].parse::<usize>() {
        Ok(line) => line,
        Err(err) => {
            abort_goto_line_number_preview(cx);
            return Err(err.into());
        }
    };
    cx.editor.last_selection.get_or_insert_with(|| {
        let (view, doc) = current!(cx.editor);
        doc.selection(view.id).clone()
    });

    let scrolloff = cx.editor.options.scrolloff();
    goto_line_without_jumplist(cx.editor, NonZeroUsize::new(line));

    let (view, doc) = current!(cx.editor);
    view.ensure_cursor_in_view(doc, scrolloff);

    Ok(())
}

pub(super) fn goto_line_number(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    match event {
        PromptEvent::Abort => abort_goto_line_number_preview(cx),
        PromptEvent::Validate => {
            // If we are invoked directly via a keybinding, Validate is
            // sent without any prior Update events. Ensure the cursor
            // is moved to the appropriate location.
            update_goto_line_number_preview(cx, args)?;

            // A bare Ex line address moves the cursor without recording a jump.
            cx.editor.last_selection = None;
        }

        // When a user hits backspace and there are no numbers left,
        // we can bring them back to their original selection. If they
        // begin typing numbers again, we'll start a new preview session.
        PromptEvent::Update if args.is_empty() => abort_goto_line_number_preview(cx),
        PromptEvent::Update => update_goto_line_number_preview(cx, args)?,
    }

    Ok(())
}

// Fetch the current value of a config option and output as status.
fn get_option(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let key = &args[0].to_lowercase();
    let key_error = || anyhow::anyhow!("Unknown key `{}`", key);

    let config = serde_json::json!(cx.editor.config().deref());
    let pointer = format!("/{}", key.replace('.', "/"));
    let value = config.pointer(&pointer).ok_or_else(key_error)?;

    cx.editor.set_status(value.to_string());
    Ok(())
}

/// `:set`, `:setlocal` and `:setglobal`: the vim options.
fn set_vim_options_in(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    scope: helix_view::editor::SetScope,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let line = args.first().unwrap_or_default();
    match crate::vim::options::set(cx.editor, line, scope) {
        Ok(Some(shown)) => cx.editor.set_status(shown),
        Ok(None) => {}
        // vim's message as it is, without the name of the command before it
        Err(error) => cx.editor.set_error(error.to_string()),
    }
    Ok(())
}

/// `:setfiletype`: sets the `filetype` option of the buffer, as
/// `:setlocal filetype=` does. vilix runs no autocommands, so the file type
/// is never "already set" by one; `FALLBACK` before the name changes nothing.
fn set_filetype(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let line = args.first().unwrap_or_default().trim();
    let name = match line.strip_prefix("FALLBACK") {
        Some(rest) if rest.starts_with([' ', '\t']) => rest.trim_start(),
        _ => line,
    };
    if name.is_empty() {
        cx.editor.set_error("E471: Argument required");
        return Ok(());
    }
    let scope = helix_view::editor::SetScope::Local;
    if let Err(error) = crate::vim::options::set(cx.editor, &format!("filetype={name}"), scope) {
        cx.editor.set_error(error.to_string());
    }
    Ok(())
}

/// `:registers` and `:display`: lists the registers, all that hold something
/// or those named, each with its type.
fn show_registers(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let names = args.first().unwrap_or_default();
    let listing = crate::vim::registers::listing(cx.editor, names);
    let lines: Vec<(&str, &str)> = listing.lines().skip(1).map(|line| (line, "")).collect();
    let title =
        Label::new("Type Name Content", " 종류 이름 내용").get(cx.editor.config().info_language);
    let mut info = helix_view::info::Info::new(title, &lines);
    // a register can hold very long lines
    info.width = info
        .width
        .min(cx.editor.tree.area().width.saturating_sub(4));
    cx.editor.show_output(info);
    Ok(())
}

fn set_vim_options(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    set_vim_options_in(cx, args, event, helix_view::editor::SetScope::Both)
}

fn setlocal_vim_options(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    set_vim_options_in(cx, args, event, helix_view::editor::SetScope::Local)
}

fn setglobal_vim_options(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    set_vim_options_in(cx, args, event, helix_view::editor::SetScope::Global)
}

/// Change config at runtime. Access nested values by dot syntax, for
/// example to enable auto-pairs, use `:set-option auto-pairs true`.
fn set_option(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (key, arg) = (&args[0].to_lowercase(), args[1].trim());

    let key_error = || anyhow::anyhow!("Unknown key `{}`", key);
    let field_error = |_| anyhow::anyhow!("Could not parse field `{}`", arg);

    let mut config = serde_json::json!(&cx.editor.config().deref());
    let pointer = format!("/{}", key.replace('.', "/"));
    let value = config.pointer_mut(&pointer).ok_or_else(key_error)?;

    *value = if value.is_string() {
        // JSON strings require quotes, so we can't .parse() directly
        Value::String(arg.to_string())
    } else {
        // A word that is no value by itself is a string: `all` for a
        // setting that is a table by default (`whitespace.render`). What
        // the setting takes is checked below.
        arg.parse()
            .unwrap_or_else(|_| Value::String(arg.to_string()))
    };
    let mut config: helix_view::editor::Config =
        serde_json::from_value(config).map_err(field_error)?;
    // the vim options are no part of what is written out and read back
    config.options = cx.editor.config().options.clone();
    config.mappings = cx.editor.config().mappings.clone();

    cx.editor
        .config_events
        .0
        .send(ConfigEvent::Update(Box::new(config)))?;
    Ok(())
}

/// Toggle boolean config option at runtime. Access nested values by dot
/// syntax, for example to toggle smart case search, use `:toggle search.smart-
/// case`.
fn toggle_option(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let key = &args[0].to_lowercase();

    let key_error = || anyhow::anyhow!("Unknown key `{}`", key);

    let mut config = serde_json::json!(&cx.editor.config().deref());
    let pointer = format!("/{}", key.replace('.', "/"));
    let value = config.pointer_mut(&pointer).ok_or_else(key_error)?;

    *value = match value {
        Value::Bool(ref value) => {
            ensure!(
                args.len() == 1,
                "Bad arguments. For boolean configurations use: `:toggle {key}`"
            );
            Value::Bool(!value)
        }
        Value::String(ref value) => {
            ensure!(
                args.len() == 2,
                "Bad arguments. For string configurations use: `:toggle {key} val1 val2 ...`",
            );
            // For string values, parse the input according to normal command line rules.
            let values: Vec<_> = command_line::Tokenizer::new(&args[1], true)
                .map(|res| res.map(|token| token.content))
                .collect::<Result<_, _>>()
                .map_err(|err| anyhow!("failed to parse values: {err}"))?;
            ensure!(!values.is_empty(), "No values given for `{key}`");

            Value::String(
                values
                    .iter()
                    .skip_while(|e| *e != value)
                    .nth(1)
                    .map(AsRef::as_ref)
                    .unwrap_or_else(|| &values[0])
                    .to_string(),
            )
        }
        Value::Null => bail!("Configuration {key} cannot be toggled"),
        Value::Number(_) | Value::Array(_) | Value::Object(_) => {
            ensure!(
                args.len() == 2,
                "Bad arguments. For {kind} configurations use: `:toggle {key} val1 val2 ...`",
                kind = match value {
                    Value::Number(_) => "number",
                    Value::Array(_) => "array",
                    Value::Object(_) => "object",
                    _ => unreachable!(),
                }
            );
            // For numbers, arrays and objects, parse each argument with
            // `serde_json::StreamDeserializer`.
            let values: Vec<Value> = serde_json::Deserializer::from_str(&args[1])
                .into_iter()
                .collect::<Result<_, _>>()
                .map_err(|err| anyhow!("failed to parse value: {err}"))?;
            ensure!(!values.is_empty(), "No values given for `{key}`");

            if let Some(wrongly_typed_value) = values
                .iter()
                .find(|v| std::mem::discriminant(*v) != std::mem::discriminant(&*value))
            {
                bail!("value '{wrongly_typed_value}' has a different type than '{value}'");
            }

            values
                .iter()
                .skip_while(|e| *e != value)
                .nth(1)
                .unwrap_or(&values[0])
                .clone()
        }
    };

    let status = format!("'{key}' is now set to {value}");
    let mut config: helix_view::editor::Config = serde_json::from_value(config)
        .map_err(|err| anyhow::anyhow!("Failed to parse config: {err}"))?;
    config.options = cx.editor.config().options.clone();
    config.mappings = cx.editor.config().mappings.clone();

    cx.editor
        .config_events
        .0
        .send(ConfigEvent::Update(Box::new(config)))?;
    cx.editor.set_status(status);
    Ok(())
}

/// Change the language of the current buffer at runtime.
fn language(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    if args.is_empty() {
        let doc = doc!(cx.editor);
        let language = &doc.language_name().unwrap_or(DEFAULT_LANGUAGE_NAME);
        cx.editor.set_status(language.to_string());
        return Ok(());
    }

    set_language(cx.editor, &args[0])
}

/// Sets the language of the current buffer, as `:set-language` and
/// `:set filetype=` do. No name, or the name of plain text, is no language.
pub(crate) fn set_language(editor: &mut Editor, name: &str) -> anyhow::Result<()> {
    let doc = doc_mut!(editor);

    let loader = editor.syn_loader.load();
    if name.is_empty() || name == DEFAULT_LANGUAGE_NAME {
        doc.set_language(None, &loader)
    } else {
        doc.set_language_by_language_id(name, &loader)?;
    }
    doc.detect_indent_style();

    let id = doc.id();
    editor.refresh_language_servers(id);
    let doc = doc_mut!(editor);
    let diagnostics = Editor::doc_diagnostics(&editor.language_servers, &editor.diagnostics, doc);
    doc.replace_diagnostics(diagnostics, &[], None);
    Ok(())
}

fn reflow(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let scrolloff = cx.editor.options.scrolloff();
    // the lines of the range the command was given, or else of the cursor
    let given = cx
        .editor
        .ex
        .range
        .map(|_| crate::vim::ex::line::lines(cx.editor));
    let (view, doc) = current!(cx.editor);

    // Find the text_width by checking the following sources in order:
    //   - The passed argument in `args`
    //   - The option `textwidth`, which the language may give as `text-width` in languages.toml
    //   - 79, as vim's `gq` does while `textwidth` is 0
    let text_width: usize = args
        .first()
        .map(|num| num.parse::<usize>())
        .transpose()?
        .unwrap_or_else(|| match doc.text_width() {
            0 => 79,
            width => width,
        });

    let rope = doc.text();
    let comment_tokens: Vec<&str> = doc
        .language_config()
        .and_then(|config| config.comment_tokens.as_deref())
        .map(|tokens| tokens.iter().map(String::as_str).collect())
        .unwrap_or_default();
    let options = helix_core::wrap::ReflowOptions {
        text_width,
        tab_width: doc.tab_width(),
        line_ending: doc.line_ending.as_str(),
        comment_tokens: &comment_tokens,
    };

    let lines: Vec<_> = match given {
        Some(lines) => vec![lines],
        None => doc.selection(view.id).line_ranges(rope.slice(..)).collect(),
    };
    let changes: Vec<_> = lines
        .into_iter()
        .flat_map(|(start, end)| helix_core::wrap::reflow(rope.slice(..), start, end, &options))
        .collect();
    let transaction = Transaction::change(rope, changes.into_iter());

    doc.apply(&transaction, view.id);
    doc.append_changes_to_history(view);
    view.ensure_cursor_in_view(doc, scrolloff);

    Ok(())
}

fn tree_sitter_subtree(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let (view, doc) = current!(cx.editor);

    if let Some(syntax) = doc.syntax() {
        let primary_selection = doc.selection(view.id).primary();
        let text = doc.text();
        let from = text.char_to_byte(primary_selection.from()) as u32;
        let to = text.char_to_byte(primary_selection.to()) as u32;
        if let Some(selected_node) = syntax.descendant_for_byte_range(from, to) {
            let mut contents = String::from("```tsq\n");
            helix_core::syntax::pretty_print_tree(&mut contents, selected_node)?;
            contents.push_str("\n```");

            let callback = async move {
                let call: job::Callback = Callback::EditorCompositor(Box::new(
                    move |editor: &mut Editor, compositor: &mut Compositor| {
                        let contents = ui::Markdown::new(contents, editor.syn_loader.clone());
                        let popup = Popup::new("hover", contents).auto_close(true);
                        compositor.replace_or_push("hover", popup);
                    },
                ));
                Ok(call)
            };

            cx.jobs.callback(callback);
        }
    }

    Ok(())
}

fn open_config(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor
        .open(&helix_loader::config_file(), Action::Replace)?;
    Ok(())
}

fn open_workspace_config(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor
        .open(&helix_loader::workspace_config_file(), Action::Replace)?;
    Ok(())
}

fn open_log(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor.open(&helix_loader::log_file(), Action::Replace)?;
    Ok(())
}

fn refresh_config(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    cx.editor.config_events.0.send(ConfigEvent::Refresh)?;
    Ok(())
}

fn append_output(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    shell(cx, &args.join(" "), &ShellBehavior::Append);
    Ok(())
}

fn insert_output(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    shell(cx, &args.join(" "), &ShellBehavior::Insert);
    Ok(())
}

fn pipe_to(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    pipe_impl(cx, args, event, &ShellBehavior::Ignore)
}

fn pipe(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    pipe_impl(cx, args, event, &ShellBehavior::Replace)
}

fn pipe_impl(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    behavior: &ShellBehavior,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    shell(cx, &args.join(" "), behavior);
    Ok(())
}

fn run_shell_command(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let shell = cx.editor.config().shell.clone();
    let args = args.join(" ");

    let callback = async move {
        let output = shell_impl_async(&shell, &args, None).await?;
        let call: job::Callback = Callback::EditorCompositor(Box::new(
            move |editor: &mut Editor, compositor: &mut Compositor| {
                if !output.trim().is_empty() {
                    let contents = ui::Markdown::new(
                        format!("```sh\n{}\n```", output.trim_end()),
                        editor.syn_loader.clone(),
                    );
                    let popup = Popup::new("shell", contents).position(Some(
                        helix_core::Position::new(editor.cursor().0.unwrap_or_default().row, 2),
                    ));
                    compositor.replace_or_push("shell", popup);
                }
                editor.set_status("Command run");
            },
        ));
        Ok(call)
    };
    cx.jobs.callback(callback);

    Ok(())
}

fn reset_diff_change(
    cx: &mut compositor::Context,
    _args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let editor = &mut cx.editor;
    let scrolloff = editor.options.scrolloff();
    // the lines of the range the command was given, or else of the cursor
    let given = editor.ex.range.map(|_| crate::vim::ex::line::lines(editor));

    let (view, doc) = current!(editor);
    let Some(handle) = doc.diff_handle() else {
        bail!("Diff is not available in the current buffer")
    };

    let diff = handle.load();
    let doc_text = doc.text().slice(..);
    let diff_base = diff.diff_base();
    let mut changes = 0;
    let lines: Vec<_> = match given {
        Some(lines) => vec![lines],
        None => doc.selection(view.id).line_ranges(doc_text).collect(),
    };

    let transaction = Transaction::change(
        doc.text(),
        diff.hunks_intersecting_line_ranges(lines.into_iter())
            .map(|hunk| {
                changes += 1;
                let start = diff_base.line_to_char(hunk.before.start as usize);
                let end = diff_base.line_to_char(hunk.before.end as usize);
                let text: Tendril = diff_base.slice(start..end).chunks().collect();
                (
                    doc_text.line_to_char(hunk.after.start as usize),
                    doc_text.line_to_char(hunk.after.end as usize),
                    (!text.is_empty()).then_some(text),
                )
            }),
    );
    if changes == 0 {
        bail!("There are no changes under any selection");
    }

    drop(diff); // make borrow check happy
    doc.apply(&transaction, view.id);
    doc.append_changes_to_history(view);
    view.ensure_cursor_in_view(doc, scrolloff);
    cx.editor.set_status(format!(
        "Reset {changes} change{}",
        if changes == 1 { "" } else { "s" }
    ));
    Ok(())
}

fn clear_register(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    if args.is_empty() {
        cx.editor.registers.clear();
        cx.editor.search.borrow_mut().last = None;
        cx.editor.set_status("All registers cleared");
        return Ok(());
    }

    ensure!(
        args[0].chars().count() == 1,
        format!("Invalid register {}", &args[0])
    );
    let register = args[0].chars().next().unwrap_or_default();
    // `/` reads the last search pattern, which the search keeps
    let forgot_pattern = register == '/' && cx.editor.search.borrow_mut().last.take().is_some();
    if cx.editor.registers.remove(register) || forgot_pattern {
        cx.editor
            .set_status(format!("Register {} cleared", register));
    } else {
        cx.editor
            .set_error(format!("Register {} not found", register));
    }
    Ok(())
}

fn set_register(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    ensure!(
        args[0].chars().count() == 1,
        format!("Invalid register {}", &args[0])
    );

    let register = args[0].chars().next().unwrap_or_default();
    if register == '/' {
        set_search_pattern(cx.editor, args[1].into());
        return Ok(());
    }
    cx.editor.registers.write(register, vec![args[1].into()])
}

/// Makes `pattern` the last search pattern, which the register `/` reads
/// and `n` searches for, as `:let @/ = …` does: no search is made and the
/// search history stays as it is.
fn set_search_pattern(editor: &mut Editor, pattern: String) {
    let magic = editor.options.magic;
    let mut search = editor.search.borrow_mut();
    search.last = Some(helix_core::search::LastPattern {
        pattern,
        magic,
        // it was not typed as a search: `smartcase` does not apply
        no_smartcase: true,
    });
    search.highlight = true;
}

fn copy_register(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    // the names are read as they are typed: `"` is one of them
    let named = |arg: &str| match arg.chars().collect::<Vec<_>>()[..] {
        [name] if helix_view::register::is_name(name) => Ok(name),
        _ => Err(anyhow!("Invalid register {arg}")),
    };
    let (from, to) = match args[0].split_whitespace().collect::<Vec<_>>()[..] {
        [from, to] => (named(from)?, named(to)?),
        _ => bail!("Name two registers: the one to copy from and the one to copy to"),
    };
    let Some(content) = cx.editor.registers.content(Some(from), cx.editor) else {
        bail!("Register {from} is empty");
    };
    if to == '/' {
        set_search_pattern(cx.editor, content.text);
    } else {
        cx.editor.registers.assign(to, content)?;
    }
    cx.editor
        .set_status(format!("Copied register {from} to {to}"));
    Ok(())
}

fn redraw(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let callback = Box::pin(async move {
        let call: job::Callback =
            job::Callback::EditorCompositor(Box::new(|_editor, compositor| {
                compositor.need_full_redraw();
            }));

        Ok(call)
    });

    cx.jobs.callback(callback);

    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct MoveBufferOptions {
    pub force: bool,
}

fn move_buffer(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let new_path: PathBuf = args.first().unwrap().into();
    move_buffer_impl(cx, new_path, MoveBufferOptions { force: false })
}

fn force_move_buffer(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let new_path: PathBuf = args.first().unwrap().into();
    move_buffer_impl(cx, new_path, MoveBufferOptions { force: true })
}

fn move_buffer_impl(
    cx: &mut compositor::Context,
    new_path: PathBuf,
    options: MoveBufferOptions,
) -> anyhow::Result<()> {
    let doc = doc!(cx.editor);
    let old_path = doc
        .path()
        .map(ToOwned::to_owned)
        .context("Scratch buffer cannot be moved. Use :write instead")?;

    // A bare file name has an empty parent, and `~` has to be expanded before it is checked.
    let new_path = helix_stdx::path::canonicalize(new_path);
    // if new_path is a directory, append the original file name
    // to move the file into that directory.
    let new_path = old_path
        .file_name()
        .filter(|_| new_path.is_dir())
        .map(|old_file_name| new_path.join(old_file_name))
        .unwrap_or(new_path);

    if old_path.exists() {
        if let Some(parent) = new_path.parent() {
            if !parent.exists() {
                if options.force {
                    std::fs::DirBuilder::new().recursive(true).create(parent)?;
                } else {
                    bail!(
                        "can't move file, parent directory does not exist (use :mv! to create it)"
                    )
                }
            }
        }
    }

    // A case-only rename on a case-insensitive filesystem names the same file, so compare
    // file identity rather than paths.
    if !options.force
        && new_path.symlink_metadata().is_ok()
        && !same_file::is_same_file(&old_path, &new_path).unwrap_or(false)
    {
        bail!("can't move file, destination exists (use :mv! to overwrite it)");
    }

    if let Err(err) = cx.editor.move_path(&old_path, new_path.as_ref()) {
        bail!("Could not move file: {err}");
    }
    Ok(())
}

fn yank_diagnostic(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let reg = match args.first() {
        Some(s) => {
            ensure!(s.chars().count() == 1, format!("Invalid register {s}"));
            s.chars().next().unwrap()
        }
        None => '+',
    };

    let (view, doc) = current_ref!(cx.editor);
    let primary = doc.selection(view.id).primary();

    // Look only for diagnostics that intersect with the primary selection
    let diag: Vec<_> = doc
        .diagnostics()
        .iter()
        .filter(|d| primary.overlaps(&helix_core::Range::new(d.range.start, d.range.end)))
        .map(|d| d.message.clone())
        .collect();
    let n = diag.len();
    if n == 0 {
        bail!("No diagnostics under primary selection");
    }

    cx.editor.registers.write(reg, diag)?;
    cx.editor.set_status(format!(
        "Yanked {n} diagnostic{} to register {reg}",
        if n == 1 { "" } else { "s" }
    ));
    Ok(())
}

fn echo(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let output = args.into_iter().fold(String::new(), |mut acc, arg| {
        if !acc.is_empty() {
            acc.push(' ');
        }
        acc.push_str(&arg);
        acc
    });
    cx.editor.set_status(output);

    Ok(())
}

fn noop(_cx: &mut compositor::Context, _args: Args, _event: PromptEvent) -> anyhow::Result<()> {
    Ok(())
}

/// This command accepts a single boolean --skip-visible flag and no positionals.
const BUFFER_CLOSE_OTHERS_SIGNATURE: Signature = Signature {
    positionals: (0, Some(0)),
    flags: &[Flag {
        name: "skip-visible",
        alias: Some('s'),
        doc: "don't close buffers that are visible",
        ..Flag::DEFAULT
    }],
    ..Signature::DEFAULT
};

// TODO: SHELL_SIGNATURE should specify var args for arguments, so that just completers::filename can be used,
// but Signature does not yet allow for var args.

/// This command handles all of its input as-is with no quoting or flags.
pub const SHELL_SIGNATURE: Signature = Signature {
    positionals: (1, Some(2)),
    raw_after: Some(1),
    ..Signature::DEFAULT
};

pub const SHELL_COMPLETER: CommandCompleter = CommandCompleter::positional(&[
    // Command name
    completers::program,
    // Shell argument(s)
    completers::repeating_filenames,
]);

const WRITE_NO_FORMAT_FLAG: Flag = Flag {
    name: "no-format",
    doc: "skip auto-formatting",
    ..Flag::DEFAULT
};

const WRITE_NO_CODE_ACTIONS_FLAG: Flag = Flag {
    name: "no-code-actions",
    doc: "skip code actions on save",
    ..Flag::DEFAULT
};

/// An Ex command of vim that reads its arguments itself: they reach it as
/// they were typed.
const fn vim_ex_command(
    name: &'static str,
    aliases: &'static [&'static str],
    doc: &'static str,
    fun: fn(&mut compositor::Context, Args, PromptEvent) -> anyhow::Result<()>,
) -> TypableCommand {
    TypableCommand {
        name,
        aliases,
        doc,
        fun,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            raw_after: Some(0),
            ..Signature::DEFAULT
        },
    }
}

macro_rules! tab_command {
    ($name:literal, $aliases:expr, $doc:literal) => {
        vim_ex_command($name, $aliases, $doc, |cx, args, event| {
            crate::vim::tabs::listed(cx, $name, args.first().unwrap_or_default(), event)
        })
    };
}

/// A command of the buffer list or the argument list, which
/// `vim::buffers` reads from the line as it was typed.
macro_rules! buffer_command {
    ($name:literal, $aliases:expr, $doc:literal) => {
        vim_ex_command($name, $aliases, $doc, |cx, args, event| {
            crate::vim::buffers::listed(cx, $name, args.first().unwrap_or_default(), event)
        })
    };
}

/// A command of the quickfix list, which `vim::quickfix` reads from the
/// line as it was typed.
macro_rules! quickfix_command {
    ($name:literal, $aliases:expr, $doc:literal) => {
        vim_ex_command($name, $aliases, $doc, |cx, args, event| {
            crate::vim::quickfix::listed(cx, $name, args.first().unwrap_or_default(), event)
        })
    };
}

/// An Ex command the vim engine runs: an Inherited feature that needs what
/// a key gets. The Leader menu maps `<Leader>` keys to these commands; see
/// `vim::leader`.
macro_rules! leader_command {
    ($name:literal, $doc:literal) => {
        TypableCommand {
            name: $name,
            aliases: &[],
            doc: $doc,
            fun: |cx, _args, event| {
                if event == PromptEvent::Validate {
                    crate::vim::leader::request(cx.editor, $name);
                }
                Ok(())
            },
            completer: CommandCompleter::none(),
            signature: Signature {
                positionals: (0, Some(0)),
                ..Signature::DEFAULT
            },
        }
    };
}

pub const TYPABLE_COMMAND_LIST: &[TypableCommand] = &[
    leader_command!("file-picker", "Open the file picker in the workspace."),
    leader_command!("file-picker-cwd", "Open the file picker in the current working directory."),
    leader_command!("file-explorer", "Explore files in the workspace. The file explorer opens at the workspace root."),
    leader_command!("file-explorer-buffer-directory", "Explore files beside the buffer. The file explorer opens in the directory of the current buffer."),
    leader_command!("file-picker-buffer-directory", "Open the file picker in the directory of the current buffer."),
    leader_command!("file-explorer-cwd", "Open the file explorer in the current working directory."),
    leader_command!("buffer-picker", "Open the buffer picker."),
    leader_command!("jumplist-picker", "Open the picker of the jumplist."),
    leader_command!("symbol-picker", "Pick a symbol of the buffer. The picker lists symbols from the language server or else the syntax tree."),
    leader_command!("workspace-symbol-picker", "Pick a symbol of the workspace. The picker lists symbols from the language server or else the syntax tree."),
    leader_command!("syntax-symbol-picker", "Open the picker of the symbols of the buffer that the syntax tree has, whether or not a language server lists symbols."),
    leader_command!("syntax-workspace-symbol-picker", "Open the picker of the symbols of the workspace that the syntax trees of its files have, whether or not a language server lists symbols."),
    leader_command!("diagnostics-picker", "Pick a diagnostic of the buffer. The picker lists only diagnostics for the current buffer."),
    leader_command!("workspace-diagnostics-picker", "Pick a workspace diagnostic. The picker lists diagnostics across the workspace with their file paths."),
    leader_command!("changed-file-picker", "Open the picker of the files changed since the last commit."),
    leader_command!("global-search", "Search the files of the workspace for a pattern and open the picker of the matches."),
    leader_command!("command-palette", "Open the picker of the Ex commands."),
    leader_command!("last-picker", "Open the picker that was open last."),
    leader_command!("goto-definition", "Go to the definition of the symbol under the cursor. Several definitions are listed in a picker."),
    leader_command!("goto-declaration", "Go to the declaration of the symbol under the cursor. Several declarations are listed in a picker."),
    leader_command!("goto-type-definition", "Go to the definition of the type of the symbol under the cursor. Several are listed in a picker."),
    leader_command!("goto-implementation", "Go to the implementation of the symbol under the cursor. Several implementations are listed in a picker."),
    leader_command!("goto-reference", "Go to the reference to the symbol under the cursor. Several references are listed in a picker."),
    leader_command!("debug-launch", "Launch the debug target."),
    leader_command!("debug-restart", "Restart the debugging session."),
    leader_command!("debug-toggle-breakpoint", "Toggle the breakpoint on the current line."),
    leader_command!("debug-continue", "Continue the program being debugged."),
    leader_command!("debug-pause", "Pause the program being debugged."),
    leader_command!("debug-step-in", "Step into the function called on the current line."),
    leader_command!("debug-step-out", "Step out of the current function."),
    leader_command!("debug-step-over", "Step to the next line."),
    leader_command!("debug-variables", "List the variables of the current stack frame."),
    leader_command!("debug-terminate", "End the debugging session."),
    leader_command!("debug-edit-condition", "Edit the condition of the breakpoint on the current line."),
    leader_command!("debug-edit-log", "Edit the log message of the breakpoint on the current line."),
    leader_command!("debug-switch-thread", "Switch to another thread of the program being debugged."),
    leader_command!("debug-switch-frame", "Switch to another stack frame."),
    leader_command!("debug-enable-exceptions", "Enable the exception breakpoints."),
    leader_command!("debug-disable-exceptions", "Disable the exception breakpoints."),
    leader_command!("syntax-expand", "Select the syntax node around the cursor or the Visual area, in Visual mode."),
    leader_command!("syntax-shrink", "Select the syntax node selected before `:syntax-expand`, or else the first child node, in Visual mode."),
    leader_command!("syntax-next-sibling", "Select the next sibling of the syntax node, in Visual mode."),
    leader_command!("syntax-previous-sibling", "Select the previous sibling of the syntax node, in Visual mode."),
    leader_command!("syntax-parent-end", "Go to the end of the syntax node around the cursor."),
    leader_command!("syntax-parent-start", "Go to the start of the syntax node around the cursor."),
    leader_command!("match-brackets", "Go to the matching bracket of the syntax tree. A bracket in a string or a comment matches none; from inside a pair the cursor goes to the bracket that closes it. `%` matches by the text."),
    leader_command!("goto-next-function", "Go to the start of the next function. A count goes that many functions on. In Visual mode the area takes the function in: it reaches to its last character, or, going back, gives up the function it took last."),
    leader_command!("goto-previous-function", "Go to the start of the previous function. A count goes that many functions back."),
    leader_command!("goto-next-class", "Go to the start of the next class or type definition. A count goes that many on."),
    leader_command!("goto-previous-class", "Go to the start of the previous class or type definition. A count goes that many back."),
    leader_command!("goto-next-argument", "Go to the start of the next argument or parameter. A count goes that many on."),
    leader_command!("goto-previous-argument", "Go to the start of the previous argument or parameter. A count goes that many back."),
    leader_command!("goto-next-comment", "Go to the start of the next comment. A count goes that many comments on."),
    leader_command!("goto-previous-comment", "Go to the start of the previous comment. A count goes that many comments back."),
    leader_command!("goto-next-test", "Go to the start of the next test. A count goes that many tests on."),
    leader_command!("goto-previous-test", "Go to the start of the previous test. A count goes that many tests back."),
    leader_command!("goto-next-entry", "Go to the start of the next entry of a data structure. An entry is a member of an object or an element of an array. A count goes that many entries on."),
    leader_command!("goto-previous-entry", "Go to the start of the previous entry of a data structure. A count goes that many entries back."),
    leader_command!("goto-next-xml-element", "Go to the start of the next (X)HTML element. A count goes that many elements on."),
    leader_command!("goto-previous-xml-element", "Go to the start of the previous (X)HTML element. A count goes that many elements back."),
    leader_command!("goto-next-change", "Go to the first line of the next change against the last commit. A count goes that many changes on. In Visual mode the area reaches to the last line of the change."),
    leader_command!("goto-previous-change", "Go to the first line of the previous change against the last commit. A count goes that many changes back."),
    leader_command!("goto-first-change", "Go to the first line of the first change against the last commit."),
    leader_command!("goto-last-change", "Go to the first line of the last change against the last commit."),
    leader_command!("goto-last-modified-file", "Go to the buffer that was changed last. That is the one changed before the window showed another."),
    leader_command!("goto-next-sub-word-start", "Go to the start of the next sub-word. That is a part of a word that begins with a capital after a small letter (`fooBar`) or after an underscore. A count goes that many sub-words on. In Visual mode the area reaches there."),
    leader_command!("goto-previous-sub-word-start", "Go to the start of the sub-word the cursor is in, or of the one before it. A count goes that many sub-words back."),
    leader_command!("goto-next-sub-word-end", "Go to the last character of this sub-word, or of the next one. A count goes that many sub-words on."),
    leader_command!("goto-previous-sub-word-end", "Go to the last character of the sub-word before the cursor. A count goes that many sub-words back."),
    leader_command!("find-next-char", "Wait for a character and go to the next one, on whichever line it is. `<CR>` is the end of a line. A count goes to that many of them on. `f` stays in its line."),
    leader_command!("find-previous-char", "Wait for a character and go back to it, on whichever line it is. A count goes that many of them back. `F` stays in its line."),
    leader_command!("till-next-char", "Wait for a character and go to just before the next one, on any line. `t` stays in its line."),
    leader_command!("till-previous-char", "Wait for a character and go back to just after it, on any line. `T` stays in its line."),
    leader_command!("repeat-find-char", "Do the last find of a character across lines again. That is `:find-next-char` and its like. `;` repeats `f`, `F`, `t` and `T` only."),
    leader_command!("repeat-find-char-reverse", "Do the last find of a character across lines again in the other direction."),
    leader_command!("repeat-last-motion", "Do the last motion of the Leader menu again. That is one to a sub-word, to a character across lines, to a function, class, argument, comment, test, entry, element or change, to the matching bracket, or in the syntax tree. A count goes that many on."),
    leader_command!("search-word-bounded", "Make the last search pattern match whole words only, by `\\<` and `\\>` around it. `n` and `N` go on with it."),
    leader_command!("increment", "Count on the date or the time the cursor is in. A date goes on by days and a time by minutes, as many as the count. Where there is none it is `CTRL-A`. In Visual mode what is selected is counted on: a date, a time or a number."),
    leader_command!("decrement", "Count back the date or the time the cursor is in, by the count. Where there is none it is `CTRL-X`. In Visual mode what is selected is counted back."),
    leader_command!("ranges", "Inspect and edit ranges in the document or Visual area. Use m to match, s to split, k/d to keep/remove, f to refine (save there keeps the targets for `:saved-ranges`). Edit with r (replace/delete), i/a (insert before/after) or o (named operation; surround puts a pair around each target; format asks the language server to format each target; join makes one line of the lines of each target, and join select goes on with the spaces it put in as the targets; comment, comment line and comment block toggle comments with the tokens of the language). Use t to transfer: main REG, join REG [separator], store [+ or *], or before/after/replace REG, fragments, indices (the number of each target) or targets (their own text again). Use x for per-target shell: pipe/send/before/after/keep COMMAND. Enter confirms; Escape cancels."),
    leader_command!("reference-ranges", "Inspect and edit the references to the symbol under the cursor. Those in this document become the ranges of `:ranges`. The language server is asked for its document highlights, or else for its references. Places in other files are left to `:goto-reference` and `grr`."),
    leader_command!("saved-ranges", "Inspect and edit a target set that a range session saved. Its targets become the ranges of `:ranges`: their order, their directions and the primary one are those saved. In a session `f`, `save` and Enter saves its targets; `saved` there takes them instead of the present ones. The newest set of this document is taken, or with a count before the key, or a number after `saved`, that many back. Text that changed since has no saved targets and neither has another document: both are refused. Jumps (`CTRL-O`, `CTRL-I`) move the cursor only and know nothing of these."),
    leader_command!("jump-label", "Jump to a word by its label. Every word in the window gets a label of two characters, and typing one goes to its word."),
    leader_command!("surround-add", "Surround the Visual area with a pair. The character typed next names the pair, as after `ys`."),
    leader_command!("window-next", "Go to the next window, as `CTRL-W w`."),
    leader_command!("window-left", "Go to the window on the left, as `CTRL-W h`."),
    leader_command!("window-down", "Go to the window below, as `CTRL-W j`."),
    leader_command!("window-up", "Go to the window above, as `CTRL-W k`."),
    leader_command!("window-right", "Go to the window on the right, as `CTRL-W l`."),
    leader_command!("window-move-left", "Move the window to the far left, as `CTRL-W H`."),
    leader_command!("window-move-down", "Move the window to the very bottom, as `CTRL-W J`."),
    leader_command!("window-move-up", "Move the window to the very top, as `CTRL-W K`."),
    leader_command!("window-move-right", "Move the window to the far right, as `CTRL-W L`."),
    leader_command!("window-swap-left", "Exchange the window with the one on its left. Each takes the place and the size of the other."),
    leader_command!("window-swap-down", "Exchange the window with the one below it. Each takes the place and the size of the other."),
    leader_command!("window-swap-up", "Exchange the window with the one above it. Each takes the place and the size of the other."),
    leader_command!("window-swap-right", "Exchange the window with the one on its right. Each takes the place and the size of the other."),
    leader_command!("window-transpose", "Turn the windows beside this one. Windows side by side are put one above the other, and the reverse."),
    leader_command!("align-view-middle", "Scroll the window sideways until the cursor is in its middle column. With `wrap` on nothing is scrolled."),
    vim_ex_command("tag", &["ta"], "Jump to a language-server definition.", |cx,a,e|crate::vim::tags::ex_lookup(cx,a,e,crate::vim::tags::List::Never)),
    vim_ex_command("tselect", &["ts"], "Select a language-server definition.", |cx,a,e|crate::vim::tags::ex_lookup(cx,a,e,crate::vim::tags::List::Always)),
    vim_ex_command("tjump", &["tj"], "Jump to a definition or choose among matches.", |cx,a,e|crate::vim::tags::ex_lookup(cx,a,e,crate::vim::tags::List::Several)),
    vim_ex_command("tags", &[], "List the current window's tag stack.", crate::vim::tags::ex_tags),
    vim_ex_command("pop", &["po"], "Return to an earlier tag origin.", crate::vim::tags::ex_pop),
    vim_ex_command("diagnostics", &[], "Put the diagnostics of the workspace in the quickfix list `Diagnostics`, and open the quickfix window if there are any: `:diagnostics [severity ...]`. With severities (`error`, `warning`, `info`, `hint`) only the diagnostics of those are put there. The list is made anew in its place among the quickfix lists. `]q` and `[q` go through the entries.", crate::vim::lsp_lists::ex_diagnostics),
    tab_command!("tab", &[], "Run a command, opening any new window in a new tab page."),
    tab_command!("tabs", &[], "List the tab pages and their windows."),
    tab_command!("tabnew", &[], "Open a new tab page with an empty buffer or a file."),
    tab_command!("tabedit", &["tabe"], "Edit a file in a new tab page."),
    tab_command!("tabclose", &["tabc"], "Close a tab page."),
    tab_command!("tabonly", &["tabo"], "Close the other tab pages."),
    tab_command!("tabnext", &["tabn"], "Go to the next or numbered tab page."),
    tab_command!("tabNext", &["tabN"], "Go back one or more tab pages."),
    tab_command!("tabprevious", &["tabp"], "Go back one or more tab pages."),
    tab_command!("tabfirst", &["tabfir"], "Go to the first tab page."),
    tab_command!("tabrewind", &["tabr"], "Go to the first tab page."),
    tab_command!("tablast", &["tabl"], "Go to the last tab page."),
    tab_command!("tabmove", &["tabm"], "Move the current tab page."),
    tab_command!("tabdo", &["tabd"], "Run a command in the current window of each addressed tab page."),
    vim_ex_command(">", &[], "Shift the lines of the range one `shiftwidth` to the right. `:>>` shifts twice, and so on; `:> {count}` shifts {count} lines from the last line of the range.", crate::vim::ex::shift::right),
    vim_ex_command("<", &[], "Shift the lines of the range one `shiftwidth` to the left. `:<<` shifts twice, and so on; `:< {count}` shifts {count} lines from the last line of the range.", crate::vim::ex::shift::left),
    vim_ex_command("delete", &[], "Delete the lines of the range into a register: `:[range]d [x] [count]`. With {count}, delete {count} lines from the last line of the range.", crate::vim::ex::lines::delete),
    vim_ex_command("yank", &[], "Yank the lines of the range into a register: `:[range]y [x] [count]`. With {count}, yank {count} lines from the last line of the range.", crate::vim::ex::lines::yank),
    vim_ex_command("put", &[], "Put the text of a register as lines below the line: `:[line]pu [x]`. `:0put` puts above the first line.", crate::vim::ex::lines::put),
    vim_ex_command("put!", &[], "Put the text of a register as lines above the line.", crate::vim::ex::lines::put_bang),
    vim_ex_command("m", &[], "Move the lines of the range below the line of the address: `:[range]m {address}`. `:m 0` moves them above the first line.", crate::vim::ex::lines::move_lines),
    vim_ex_command("t", &[], "Copy the lines of the range below the line of the address (`:copy`): `:[range]t {address}`. `:t 0` copies them above the first line.", crate::vim::ex::lines::copy),
    vim_ex_command("join", &[], "Join the lines of the range as `J` does: `:[range]j [count]`. One line is joined with the next; with {count}, {count} lines from the last line of the range are joined.", crate::vim::ex::lines::join),
    vim_ex_command("join!", &[], "Join the lines of the range as `gJ` does: no blanks are put in or taken away.", crate::vim::ex::lines::join_bang),
    vim_ex_command("sort", &[], "Sort the lines of the range, or of the buffer: `:[range]sort [b][f][i][n][o][r][u][x] [/{pattern}/]`. `n`, `x`, `o`, `b` and `f` sort by the first decimal, hexadecimal, octal, binary or floating point number of a line, `i` ignores case, `u` keeps one of equal lines. With a pattern the lines are sorted by what follows its match, with `r` by the match.", crate::vim::ex::sort::sort),
    vim_ex_command("sort!", &[], "Sort the lines of the range, or of the buffer, in reverse order.", crate::vim::ex::sort::sort_bang),
    vim_ex_command("normal", &[], "Read {keys} as if they were typed in Normal mode: `:[range]norm[al] {keys}`. With a range they are typed once at the start of each of its lines. A command the keys do not finish is given up.", |cx, a, e| crate::vim::macros::ex_normal(cx, a, e, true)),
    vim_ex_command("normal!", &[], "As `:normal`, without mappings.", |cx, a, e| crate::vim::macros::ex_normal(cx, a, e, false)),
    vim_ex_command("!", &[], "Run a shell command: `:!{cmd}`; with a range, filter the lines of the range through it: `:{range}!{filter}`. A `!` in the command is the shell command run last, and `%` the name of the file.", crate::vim::ex::shell::bang),
    vim_ex_command("read", &["r"], "Put the lines of a file below the line: `:[line]read {file}`; `:[line]read !{cmd}` puts there what a shell command writes. `:0read` puts them above the first line.", crate::vim::ex::shell::read),
    vim_ex_command("retab", &[], "Recalculate tab spacing and set `tabstop` to the new value: `:[range]retab [new_tabstop]`. With `expandtab` they become spaces.", crate::vim::ex::retab::retab),
    vim_ex_command("retab!", &[], "As `:retab`, for the runs of spaces as well.", crate::vim::ex::retab::retab_bang),
    vim_ex_command("fold", &[], "Make a closed fold of the lines of the range: `:{range}fold`.", crate::vim::fold::fold),
    vim_ex_command("foldopen", &[], "Open one level of the folds at the lines of the range: `:{range}foldopen`.", |cx, a, e| crate::vim::fold::set(cx, a, e, true, false)),
    vim_ex_command("foldopen!", &[], "As `:foldopen`, for every fold at the lines of the range.", |cx, a, e| crate::vim::fold::set(cx, a, e, true, true)),
    vim_ex_command("foldclose", &[], "Close one level of the folds at the lines of the range: `:{range}foldclose`.", |cx, a, e| crate::vim::fold::set(cx, a, e, false, false)),
    vim_ex_command("foldclose!", &[], "As `:foldclose`, for every fold at the lines of the range.", |cx, a, e| crate::vim::fold::set(cx, a, e, false, true)),
    vim_ex_command("folddoopen", &[], "Run an Ex command at every line of the range (the buffer, if none is given) that is not in a closed fold: `:[range]folddoopen {cmd}`.", |cx, a, e| crate::vim::fold::each(cx, a, e, false)),
    vim_ex_command("folddoclosed", &[], "Run an Ex command at every line of the range (the buffer, if none is given) that is in a closed fold: `:[range]folddoclosed {cmd}`.", |cx, a, e| crate::vim::fold::each(cx, a, e, true)),
    vim_ex_command("global", &[], "Run an Ex command on each matching line in the range or buffer: `:[range]g/{pattern}/[cmd]`, with any delimiter. The lines are marked first; the command then runs at each of them that is still there, and all it changes is one undo step. Without a command the lines are shown. `:normal` types keys at each line.", crate::vim::ex::global::global),
    vim_ex_command("global!", &[], "As `:global`, at the lines in which no match begins.", crate::vim::ex::global::vglobal),
    vim_ex_command("vglobal", &[], "As `:global!`: `:[range]v/{pattern}/[cmd]`.", crate::vim::ex::global::vglobal),
    vim_ex_command("substitute", &[], "Replace a pattern match on each line of the range: `:[range]s/{pattern}/{string}/[flags] [count]`, with any delimiter. The flags are `g` (every match of a line), `i` and `I` (ignore case or do not), `n` (count the matches), `e` (no match is no error), `&` (the flags of the last substitute), `r`, `p`, `#`, `l` and `c`. In {string}, `&` and `\\0` are the match, `\\1` to `\\9` its groups, `\\u \\U \\l \\L \\e \\E` change case, `\\r` breaks the line, and `~` is the last substitute string. Without arguments, `:s [flags] [count]` repeats the last substitute.", crate::vim::ex::substitute::substitute),
    vim_ex_command("&", &[], "Repeat the last substitute with its pattern and string, without its flags: `:[range]&[flags] [count]`.", crate::vim::ex::substitute::repeat),
    vim_ex_command("&&", &[], "Repeat the last substitute with its flags. The key `&` does this.", crate::vim::ex::substitute::repeat_with_flags),
    vim_ex_command("~", &[], "Repeat the last substitute with its string and the last search pattern.", crate::vim::ex::substitute::repeat_search),
    vim_ex_command("=", &[], "Say the number of the last line of the range, or of the buffer.", crate::vim::ex::lines::line_number),
    vim_ex_command("nohlsearch", &["noh"], "Hide search highlights until the next search.", crate::vim::search::nohlsearch),
    vim_ex_command("exit", &["x", "xit"], "Write the buffer if it has changes, then close the window (`ZZ`): `:[range]x [file]`. The last window quits the editor.", crate::vim::files::exit),
    vim_ex_command("exit!", &["x!", "xit!"], "As `:exit`, writing a `readonly` buffer too.", crate::vim::files::exit_bang),
    vim_ex_command("help", &["h"], "Open the help index or jump to a topic with `:help {topic}`. Examples: `:help dw`, `:help i_CTRL-R`, `:help 'scrolloff'`, `:help :s`.", crate::vim::help::ex_help),
    vim_ex_command("helpclose", &["helpc"], "Close the help window, if there is one.", crate::vim::help::ex_helpclose),
    vim_ex_command("quit", &["q"], "Close the current window. Closing the last window quits the editor unless a buffer has unsaved changes (`E37` for this buffer, `E162` for another).", crate::vim::files::quit),
    vim_ex_command("quit!", &["q!"], "Close the current window and discard changes to its buffer (`ZQ`). The editor does not quit while another buffer has changes.", crate::vim::files::quit_bang),
    TypableCommand {
        name: "open",
        aliases: &["o"],
        doc: "Open a file from disk into the current view.",
        fun: open,
        completer: CommandCompleter::all(completers::filename),
        signature: Signature {
            positionals: (1, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "buffer-close",
        aliases: &["bc", "bclose"],
        doc: "Close the current buffer.",
        fun: buffer_close,
        completer: CommandCompleter::all(completers::buffer),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "buffer-close!",
        aliases: &["bc!", "bclose!"],
        doc: "Close the current buffer forcefully, ignoring unsaved changes.",
        fun: force_buffer_close,
        completer: CommandCompleter::all(completers::buffer),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "buffer-close-others",
        aliases: &["bco", "bcloseother"],
        doc: "Close all buffers but the currently focused one.",
        fun: buffer_close_others,
        completer: CommandCompleter::none(),
        signature: BUFFER_CLOSE_OTHERS_SIGNATURE,
    },
    TypableCommand {
        name: "buffer-close-others!",
        aliases: &["bco!", "bcloseother!"],
        doc: "Force close all buffers but the currently focused one.",
        fun: force_buffer_close_others,
        completer: CommandCompleter::none(),
        signature: BUFFER_CLOSE_OTHERS_SIGNATURE,
    },
    TypableCommand {
        name: "buffer-close-all",
        aliases: &["bca", "bcloseall"],
        doc: "Close all buffers without quitting.",
        fun: buffer_close_all,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "buffer-close-all!",
        aliases: &["bca!", "bcloseall!"],
        doc: "Force close all buffers ignoring unsaved changes without quitting.",
        fun: force_buffer_close_all,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "buffer-next",
        aliases: &[],
        doc: "Goto next buffer.",
        fun: buffer_next,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "buffer-previous",
        aliases: &[],
        doc: "Goto previous buffer.",
        fun: buffer_previous,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    buffer_command!("buffer", &["b"], "Switch buffers in the current window: `:b {N}` or `:{N}b` by its number, `:b {name}` by its name or a part of it that only one name has, `:b #` the alternate file. With the option `hidden` off the changes of the current buffer are `E37`, unless `autowrite` writes them or `!` hides the buffer."),
    buffer_command!("sbuffer", &["sb"], "Open a buffer in a split window: `:sb {N}`, `:sb {name}`. After `:vertical` the windows are side by side."),
    buffer_command!("bnext", &["bn"], "Go to the next buffer: `:{N}bn` and `:bn {N}` go N buffers on, around the end of the list. The key `]b` does this."),
    buffer_command!("sbnext", &["sbn"], "Open the next buffer in a split window."),
    buffer_command!("bNext", &["bN"], "Go to the previous buffer."),
    buffer_command!("sbNext", &["sbN"], "Open the previous buffer in a split window."),
    buffer_command!("bprevious", &["bp"], "Go to the previous buffer: `:{N}bp` and `:bp {N}` go N buffers back, around the start of the list. The key `[b` does this."),
    buffer_command!("sbprevious", &["sbp"], "Open the previous buffer in a split window."),
    buffer_command!("bfirst", &["bf"], "Go to the first buffer."),
    buffer_command!("sbfirst", &["sbf"], "Open the first buffer in a split window."),
    buffer_command!("brewind", &["br"], "Go to the first buffer. The key `[B` does this."),
    buffer_command!("sbrewind", &["sbr"], "Open the first buffer in a split window."),
    buffer_command!("blast", &["bl"], "Go to the last buffer. The key `]B` does this."),
    buffer_command!("sblast", &["sbl"], "Open the last buffer in a split window."),
    buffer_command!("bdelete", &["bd"], "Delete buffers from the buffer list: the current one, `:bd {N} ...` or `:{N},{M}bd` by number, `:bd {name}` by name. The windows that show a deleted buffer close. Changes are `E89`, and `:bd!` gives them up. A deleted buffer is forgotten, as after `:bwipeout`."),
    buffer_command!("bwipeout", &["bw"], "Delete buffers and forget them."),
    buffer_command!("buffers", &[], "List the buffers: number, `%` for the current buffer and `#` for the alternate one, `a` if a window shows the buffer and `h` if none does, `=` for `readonly`, `+` for changes, the name and the line of the cursor."),
    buffer_command!("files", &[], "List the buffers, as `:buffers`."),
    buffer_command!("ls", &[], "List the buffers, as `:buffers`."),
    buffer_command!("args", &["ar"], "Print the argument list with the current file in brackets; `:args {files}` makes the files the argument list and edits the first one."),
    buffer_command!("next", &["n"], "Edit the next file of the argument list: `:{N}next` goes N files on, `:next {files}` is `:args {files}`. With the option `hidden` off the changes of the current buffer are `E37`, and `:next!` gives them up. The key `]a` does this."),
    buffer_command!("Next", &["N"], "Edit the previous file of the argument list."),
    buffer_command!("previous", &["prev"], "Edit the previous file of the argument list: `:{N}prev` and `:prev {N}` go N files back. The key `[a` does this."),
    buffer_command!("first", &["fir"], "Edit the first file of the argument list."),
    buffer_command!("rewind", &["rew"], "Edit the first file of the argument list. The key `[A` does this."),
    buffer_command!("last", &["la"], "Edit the last file of the argument list. The key `]A` does this."),
    quickfix_command!("vimgrep", &["vim"], "Search files for a pattern and put the matches in the quickfix list: `:vim[grep][!] /{pattern}/[g][j] {file} ...`. One entry is made for each line with a match, and with the flag `g` one for each match. The first match is gone to unless the flag `j` is given. A file is a name, `%` for the file of the buffer, `#` for the alternate file, or a pattern with `*`, `?`, `[...]` and `**`. A file that is in a buffer is searched as the buffer has it. No match is `E480`."),
    quickfix_command!("vimgrepadd", &["vimgrepa"], "As `:vimgrep`, adding the matches to the current quickfix list."),
    quickfix_command!("grep", &["gr"], "Search files with the searcher built into vilix and make the quickfix list of the matches: `:gr[ep][!] [-i] [-w] [-F] {pattern} [{file or directory} ...]`. The pattern is a regular expression as the global search takes one; `-i` ignores case, `-w` matches whole words, `-F` takes the pattern as plain text. A directory is searched with all below it that the global search would search, and without a file the current directory is. The first match is gone to unless a `!` is given."),
    quickfix_command!("grepadd", &["grepa"], "As `:grep`, adding the matches to the current quickfix list."),
    quickfix_command!("copen", &["cope"], "Open the quickfix window at the bottom with `:copen [height]`. Entries appear as `file|line col| text`. It is 10 lines high unless a height is given. `<CR>` in it goes to the entry under the cursor; its text cannot be changed."),
    quickfix_command!("cclose", &["ccl"], "Close the quickfix window."),
    quickfix_command!("cwindow", &["cw"], "Open the quickfix window when the quickfix list has entries and close it when it has none: `:cwindow [height]`."),
    quickfix_command!("cc", &[], "Jump to quickfix entry N or revisit the current entry: `:cc[!] [N]`. An empty list is `E42`."),
    quickfix_command!("cnext", &["cn"], "Go to the next entry of the quickfix list: `:[count]cnext[!]`. After the last entry it is `E553`. The key `]q` does this."),
    quickfix_command!("cprevious", &["cp"], "Go to the previous entry of the quickfix list: `:[count]cprevious[!]`. Before the first entry it is `E553`. The key `[q` does this."),
    quickfix_command!("cNext", &["cN"], "Go to the previous entry of the quickfix list, as `:cprevious`."),
    quickfix_command!("cfirst", &["cfir"], "Go to the first entry of the quickfix list, or to entry N: `:cfirst[!] [N]`."),
    quickfix_command!("crewind", &["cr"], "Go to the first entry of the quickfix list, or to entry N, as `:cfirst`. The key `[Q` does this."),
    quickfix_command!("clast", &["cla"], "Go to the last entry of the quickfix list, or to entry N: `:clast[!] [N]`. The key `]Q` does this."),
    quickfix_command!("cnfile", &["cnf"], "Go to the first entry of the quickfix list that is in the next file: `:[count]cnfile[!]`. In the last file it is `E553`. The key `] CTRL-Q` does this."),
    quickfix_command!("cpfile", &["cpf"], "Go to the last entry of the quickfix list that is in the previous file: `:[count]cpfile[!]`. In the first file it is `E553`. The key `[ CTRL-Q` does this."),
    quickfix_command!("cNfile", &["cNf"], "Go to the last entry of the quickfix list that is in the previous file, as `:cpfile`."),
    quickfix_command!("colder", &["col"], "Go to an older quickfix list: `:colder [count]`. The ten lists made last are kept. At the oldest list it is `E380`."),
    quickfix_command!("cnewer", &["cnew"], "Go to a newer quickfix list: `:cnewer [count]`. At the newest list it is `E381`."),
    quickfix_command!("chistory", &["chi"], "List the quickfix lists that are kept, with `>` before the current one."),
    quickfix_command!("cdo", &[], "Run an Ex command at each quickfix entry: `:[range]cdo[!] {cmd}`. Visit each entry with `:cc` before running the command. A range takes the entries of those numbers only. An entry that cannot be gone to ends it."),
    quickfix_command!("cfdo", &["cfd"], "Run an Ex command at the first entry of each file in the quickfix list: `:[range]cfdo[!] {cmd}`. A range takes the files of those numbers only."),
    quickfix_command!("lvimgrep", &["lv"], "Search files for a pattern and put the matches in the current window's location list. A window that is split off another gets a copy of its location lists."),
    quickfix_command!("lvimgrepadd", &["lvimgrepa"], "As `:lvimgrep`, adding the matches to the current location list, as `:vimgrepadd` does with the quickfix list."),
    quickfix_command!("lgrep", &["lgr"], "Search files with the searcher built into vilix and make a location list of the matches for the current window, as `:grep` does with the quickfix list."),
    quickfix_command!("lgrepadd", &["lgrepa"], "As `:lgrep`, adding the matches to the current location list, as `:grepadd` does with the quickfix list."),
    quickfix_command!("lopen", &["lop"], "Open the window that shows the location list of the current window, below it, as `:copen` does with the quickfix list."),
    quickfix_command!("lclose", &["lcl"], "Close the window that shows the location list of the current window, as `:cclose` does with the quickfix list."),
    quickfix_command!("lwindow", &["lw"], "Open the window of the location list of the current window when the list has entries and close it when it has none, as `:cwindow` does with the quickfix list."),
    quickfix_command!("ll", &[], "Go to an entry of the location list of the current window, as `:cc` does with the quickfix list."),
    quickfix_command!("lnext", &["lne"], "Go to the next entry of the location list of the current window. The key `]l` does this, as `:cnext` does with the quickfix list."),
    quickfix_command!("lprevious", &["lp"], "Go to the previous entry of the location list of the current window. The key `[l` does this, as `:cprevious` does with the quickfix list."),
    quickfix_command!("lNext", &["lN"], "Go to the previous entry of the location list of the current window, as `:cNext` does with the quickfix list."),
    quickfix_command!("lfirst", &["lfir"], "Go to the first entry of the location list of the current window, as `:cfirst` does with the quickfix list."),
    quickfix_command!("lrewind", &["lr"], "Go to the first entry of the location list of the current window. The key `[L` does this, as `:crewind` does with the quickfix list."),
    quickfix_command!("llast", &["lla"], "Go to the last entry of the location list of the current window. The key `]L` does this, as `:clast` does with the quickfix list."),
    quickfix_command!("lnfile", &["lnf"], "Go to the first entry of the location list that is in the next file. The key `] CTRL-L` does this, as `:cnfile` does with the quickfix list."),
    quickfix_command!("lpfile", &["lpf"], "Go to the last entry of the location list that is in the previous file. The key `[ CTRL-L` does this, as `:cpfile` does with the quickfix list."),
    quickfix_command!("lNfile", &["lNf"], "Go to the last entry of the location list that is in the previous file, as `:cNfile` does with the quickfix list."),
    quickfix_command!("lolder", &["lol"], "Go to the location list of the current window that was made before the current one, as `:colder` does with the quickfix list."),
    quickfix_command!("lnewer", &["lnew"], "Go to the location list of the current window that was made after the current one, as `:cnewer` does with the quickfix list."),
    quickfix_command!("lhistory", &["lhi"], "List the location lists of the current window that are kept, as `:chistory` does with the quickfix list."),
    quickfix_command!("ldo", &["ld"], "Run an Ex command at every entry of the location list of the current window, as `:cdo` does with the quickfix list."),
    quickfix_command!("lfdo", &[], "Run an Ex command in every file of the location list of the current window, as `:cfdo` does with the quickfix list."),
    vim_ex_command("write", &["w"], "Write the buffer to disk: `:[range]w [file]`. A range writes only those lines. A different filename writes a copy unless the buffer is unnamed. Use `:w >> [file]` to append or `:w ++p {file}` to create missing directories. Errors: `E13` (file exists), `E45` (read-only), `E140` (partial write to the current file).", crate::vim::files::write),
    vim_ex_command("saveas", &["sav"], "Save the buffer under a new name and use it for future writes: `:saveas {file}`. `:saveas ++p {file}` first makes the directories of the file that are not there.", crate::vim::files::saveas),
    vim_ex_command("saveas!", &["sav!"], "As `:saveas`, over a file that exists.", crate::vim::files::saveas_bang),
    vim_ex_command("edit", &["e"], "Edit a file in the current window: `:e {file}`, `:e #` for the alternate file, `:e #{N}` for buffer N. Without a file the buffer is read from its file again. Changes that would be lost are `E37`.", crate::vim::files::edit),
    vim_ex_command("edit!", &["e!"], "As `:edit`, giving up the changes of the current buffer.", crate::vim::files::edit_bang),
    vim_ex_command("write!", &["w!"], "As `:write`, over a file that exists, for a `readonly` buffer, and for a part of the buffer to its own file.", crate::vim::files::write_bang),
    TypableCommand {
        name: "write-buffer-close",
        aliases: &["wbc"],
        doc: "Write changes to disk and closes the buffer. Accepts an optional path (:write-buffer-close some/path.txt)",
        fun: write_buffer_close,
        completer: CommandCompleter::positional(&[completers::filename]),
        signature: Signature {
            positionals: (0, Some(1)),
            flags: &[WRITE_NO_FORMAT_FLAG,WRITE_NO_CODE_ACTIONS_FLAG],
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "write-buffer-close!",
        aliases: &["wbc!"],
        doc: "Force write changes to disk creating necessary subdirectories and closes the buffer. Accepts an optional path (:write-buffer-close! some/path.txt)",
        fun: force_write_buffer_close,
        completer: CommandCompleter::positional(&[completers::filename]),
        signature: Signature {
            positionals: (0, Some(1)),
            flags: &[WRITE_NO_FORMAT_FLAG,WRITE_NO_CODE_ACTIONS_FLAG],
            ..Signature::DEFAULT
        },
    },
    vim_ex_command("enew", &["ene"], "Edit a new, empty buffer in the current window.", crate::vim::files::enew),
    vim_ex_command("enew!", &["ene!"], "As `:enew`, giving up the changes of the current buffer.", crate::vim::files::enew_bang),
    vim_ex_command("split", &["sp"], "Split the current window in two, one above the other. With a file name, edit that file in the new window. `:{N}split` makes the new window N lines high.", crate::vim::windows::ex::split),
    vim_ex_command("new", &[], "Split the current window and edit a new, empty buffer in the new window. `:{N}new` makes the new window N lines high.", crate::vim::windows::ex::new),
    vim_ex_command("vnew", &["vne"], "Like `:new`, but split the window into two side by side. `:{N}vnew` makes the new window N columns wide.", crate::vim::windows::ex::vnew),
    vim_ex_command("only", &["on"], "Close all windows but the current one. With the option `hidden` off, a window that holds the only view of a changed buffer stays. `:{N}only` keeps window N.", crate::vim::windows::ex::only),
    vim_ex_command("only!", &["on!"], "Close all windows but the current one, hiding changed buffers.", crate::vim::windows::ex::only_bang),
    vim_ex_command("close", &["clo"], "Close the current window, unless it is the last one. With the option `hidden` off, a window that holds the only view of a changed buffer stays. `:{N}close` closes window N.", crate::vim::windows::ex::close),
    vim_ex_command("close!", &["clo!"], "Close the current window, unless it is the last one, hiding a changed buffer.", crate::vim::windows::ex::close_bang),
    vim_ex_command("hide", &["hid"], "Close the current window, unless it is the last one, and keep its buffer hidden. `:{N}hide` closes window N.", crate::vim::windows::ex::hide),
    vim_ex_command("resize", &["res"], "Set the height of the current window: `:resize N` to N lines, `:resize +N` and `:resize -N` by N lines, `:resize` to the largest height possible. After `:vertical` it sets the width.", crate::vim::windows::ex::resize),
    vim_ex_command("vertical", &["vert"], "Run a window command for windows side by side: `:vertical split`, `:vertical new`, `:vertical resize N`.", crate::vim::windows::ex::vertical),
    TypableCommand {
        name: "format",
        aliases: &["fmt"],
        doc: "Format the file using an external formatter or language server.",
        fun: format,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "indent-style",
        aliases: &[],
        doc: "Set the indentation style for editing. ('t' for tabs or 1-16 for number of spaces.)",
        fun: set_indent_style,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "line-ending",
        aliases: &[],
        #[cfg(not(feature = "unicode-lines"))]
        doc: "Set the document's default line ending. Options: crlf, lf.",
        #[cfg(feature = "unicode-lines")]
        doc: "Set the document's default line ending. Options: crlf, lf, cr, ff, nel.",
        fun: set_line_ending,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    vim_ex_command("undo", &["u", "un", "und"], "Undo one change, or go to the text state after change {N} (`:undo 0`: the text before the first change).", crate::vim::undo::ex::undo),
    vim_ex_command("undo!", &["u!", "un!", "und!"], "As `:undo`, and forget the changes undone.", crate::vim::undo::ex::undo_bang),
    vim_ex_command("redo", &["red"], "Redo one change that was undone.", crate::vim::undo::ex::redo),
    vim_ex_command("earlier", &["ea", "ear", "earl", "earli", "earlie"], "Go to an earlier text state: {N} states, {N}s, {N}m, {N}h or {N}d back in time, or {N}f file writes back.", crate::vim::undo::ex::earlier),
    vim_ex_command("later", &["lat", "late"], "Go to a later text state: {N} states, {N}s, {N}m, {N}h or {N}d on in time, or {N}f file writes on.", crate::vim::undo::ex::later),
    vim_ex_command("write-quit", &["wq"], "Write the buffer and close the window: `:[range]wq [file]`.", crate::vim::files::wq),
    vim_ex_command("write-quit!", &["wq!"], "As `:wq`, writing a `readonly` buffer too.", crate::vim::files::wq_bang),
    vim_ex_command("write-all", &["wa", "wall"], "Write every buffer that has changes. A buffer with no file is `E141`.", crate::vim::files::wall),
    vim_ex_command("write-all!", &["wa!", "wall!"], "As `:wall`, writing `readonly` buffers too.", crate::vim::files::wall_bang),
    vim_ex_command("write-quit-all", &["wqa", "xa"], "Write every buffer that has changes and quit.", crate::vim::files::wqall),
    vim_ex_command("write-quit-all!", &["wqa!", "xa!"], "As `:wqall`, writing `readonly` buffers too.", crate::vim::files::wqall_bang),
    vim_ex_command("quit-all", &["qa"], "Quit unless a buffer has unsaved changes.", crate::vim::files::qall),
    vim_ex_command("quit-all!", &["qa!"], "Quit and discard all unsaved changes.", crate::vim::files::qall_bang),
    TypableCommand {
        name: "cquit",
        aliases: &["cq"],
        doc: "Quit with exit code (default 1). Accepts an optional integer exit code (:cq 2).",
        fun: cquit,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "cquit!",
        aliases: &["cq!"],
        doc: "Force quit with exit code (default 1) ignoring unsaved changes. Accepts an optional integer exit code (:cq! 2).",
        fun: force_cquit,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "theme",
        aliases: &[],
        doc: "Change the editor theme (show current theme if no name specified).",
        fun: theme,
        completer: CommandCompleter::positional(&[completers::theme]),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "yank-join",
        aliases: &[],
        doc: "Yank joined selections. A separator can be provided as first argument. Default value is newline.",
        fun: yank_joined,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    leader_command!("clipboard-yank", "Yank the Visual area, or else the current line, into the system clipboard: the register `+`."),
    TypableCommand {
        name: "clipboard-yank-join",
        aliases: &[],
        doc: "Yank joined selections into system clipboard. A separator can be provided as first argument. Default value is newline.", // FIXME: current UI can't display long doc.
        fun: yank_joined_to_clipboard,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "primary-clipboard-yank",
        aliases: &[],
        doc: "Yank main selection into system primary clipboard.",
        fun: yank_main_selection_to_primary_clipboard,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "primary-clipboard-yank-join",
        aliases: &[],
        doc: "Yank joined selections into system primary clipboard. A separator can be provided as first argument. Default value is newline.", // FIXME: current UI can't display long doc.
        fun: yank_joined_to_primary_clipboard,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    leader_command!("clipboard-paste-after", "Put the system clipboard after the cursor, as `\"+p`."),
    leader_command!("clipboard-paste-before", "Put the system clipboard before the cursor, as `\"+P`."),
    leader_command!("clipboard-paste-replace", "Replace the Visual area with the system clipboard."),
    TypableCommand {
        name: "primary-clipboard-paste-after",
        aliases: &[],
        doc: "Paste primary clipboard after selections.",
        fun: paste_primary_clipboard_after,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "primary-clipboard-paste-before",
        aliases: &[],
        doc: "Paste primary clipboard before selections.",
        fun: paste_primary_clipboard_before,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "primary-clipboard-paste-replace",
        aliases: &[],
        doc: "Replace selections with content of system primary clipboard.",
        fun: replace_selections_with_primary_clipboard,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "show-clipboard-provider",
        aliases: &[],
        doc: "Show clipboard provider name in status bar.",
        fun: show_clipboard_provider,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    vim_ex_command("change-current-directory", &["cd"], "Change the current directory: `:cd {directory}`, `:cd` for the home directory, `:cd -` for the directory before.", crate::vim::files::cd),
    vim_ex_command("change-current-directory!", &["cd!"], "As `:cd`.", crate::vim::files::cd_bang),
    TypableCommand {
        name: "show-directory-stack",
        aliases: &[],
        doc: "Show the directory stack as a <space> delimited string.",
        fun: show_directory_stack,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "push-directory",
        aliases: &["pushd"],
        doc: "Save and then change the current directory.",
        fun: push_directory,
        completer: CommandCompleter::positional(&[completers::directory]),
        signature: Signature {
            positionals: (1, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "pop-directory",
        aliases: &["popd"],
        doc: "Remove the top entry from the directory stack, and cd to the new top directory..",
        fun: pop_directory,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    vim_ex_command("show-directory", &["pwd"], "Print the current directory.", crate::vim::files::pwd),
    TypableCommand {
        name: "encoding",
        aliases: &[],
        doc: "Set encoding. Based on `https://encoding.spec.whatwg.org`.",
        fun: set_encoding,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "character-info",
        aliases: &["char"],
        doc: "Get info about the character under the primary cursor.",
        fun: get_character_info,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "reload",
        aliases: &["rl"],
        doc: "Discard changes and reload from the source file.",
        fun: reload,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "reload-all",
        aliases: &["rla"],
        doc: "Discard changes and reload all documents from the source files.",
        fun: reload_all,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    vim_ex_command("update", &["up"], "Write the buffer if it has changes.", crate::vim::files::update),
    vim_ex_command("update!", &["up!"], "As `:update`, as `:write!` writes.", crate::vim::files::update_bang),
    TypableCommand {
        name: "lsp-workspace-command",
        aliases: &[],
        doc: "Open workspace command picker",
        fun: lsp_workspace_command,
        completer: CommandCompleter::positional(&[completers::lsp_workspace_command]),
        signature: Signature {
            positionals: (0, None),
            raw_after: Some(1),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "lsp-restart",
        aliases: &[],
        doc: "Restarts the given language servers, or all language servers that are used by the current file if no arguments are supplied",
        fun: lsp_restart,
        completer: CommandCompleter::all(completers::configured_language_servers),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "lsp-stop",
        aliases: &[],
        doc: "Stops the given language servers, or all language servers that are used by the current file if no arguments are supplied",
        fun: lsp_stop,
        completer: CommandCompleter::all(completers::active_language_servers),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "tree-sitter-scopes",
        aliases: &[],
        doc: "Display tree sitter scopes, primarily for theming and development.",
        fun: tree_sitter_scopes,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "tree-sitter-highlight-name",
        aliases: &[],
        doc: "Display name of tree-sitter highlight scope under the cursor.",
        fun: tree_sitter_highlight_name,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "tree-sitter-layers",
        aliases: &[],
        doc: "Display language names of tree-sitter injection layers under the cursor.",
        fun: tree_sitter_layers,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "debug-start",
        aliases: &["dbg"],
        doc: "Start a debug session from a given template with given parameters.",
        fun: debug_start,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "debug-remote",
        aliases: &["dbg-tcp"],
        doc: "Connect to a debug adapter by TCP address and start a debugging session from a given template with given parameters.",
        fun: debug_remote,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "debug-eval",
        aliases: &[],
        doc: "Evaluate expression in current debug context.",
        fun: debug_eval,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (1, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "vsplit",
        aliases: &["vs"],
        doc: "Open the file in a vertical split.",
        fun: vsplit,
        completer: CommandCompleter::all(completers::filename),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "vsplit-new",
        aliases: &[],
        doc: "Open a scratch buffer in a vertical split.",
        fun: vsplit_new,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "hsplit",
        aliases: &["hs"],
        doc: "Open the file in a horizontal split.",
        fun: hsplit,
        completer: CommandCompleter::all(completers::filename),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "hsplit-new",
        aliases: &["hnew"],
        doc: "Open a scratch buffer in a horizontal split.",
        fun: hsplit_new,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "goto",
        aliases: &["g"],
        doc: "Goto line number.",
        fun: goto_line_number,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (1, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "set-language",
        aliases: &["lang"],
        doc: "Set the language of current buffer (show current language if no value specified).",
        fun: language,
        completer: CommandCompleter::positional(&[completers::language]),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "set",
        aliases: &["se"],
        doc: "Set or query editor options: `:set number`, `:set nonumber`, `:set number!`, `:set tabstop?`, `:set tabstop&`, `:set tabstop=4 shiftwidth=4`, `:set formatoptions+=r`. With no argument, show the options that differ from their default.",
        fun: set_vim_options,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            raw_after: Some(0),
            ..Signature::DEFAULT
        },
    },
    vim_ex_command("setfiletype", &["setf"], "Set the buffer language (`filetype`): `:setfiletype rust`.", set_filetype),
    vim_ex_command("map", &[], "Map the key sequence {lhs} to {rhs} in Normal, Visual and Operator-pending mode: `:map {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::map),
    vim_ex_command("nmap", &["nm"], "Map the key sequence {lhs} to {rhs} in Normal mode: `:nmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::nmap),
    vim_ex_command("vmap", &["vm"], "Map the key sequence {lhs} to {rhs} in Visual mode: `:vmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::vmap),
    vim_ex_command("xmap", &["xm"], "Map the key sequence {lhs} to {rhs} in Visual mode: `:xmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::xmap),
    vim_ex_command("omap", &["om"], "Map the key sequence {lhs} to {rhs} in Operator-pending mode: `:omap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::omap),
    vim_ex_command("imap", &["im"], "Map the key sequence {lhs} to {rhs} in Insert mode: `:imap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::imap),
    vim_ex_command("cmap", &["cm"], "Map the key sequence {lhs} to {rhs} in Command-line mode: `:cmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings.", crate::vim::mapping::ex::cmap),
    vim_ex_command("map!", &[], "Like `:map`, for Insert and Command-line mode.", crate::vim::mapping::ex::map_bang),
    vim_ex_command("noremap", &["no"], "Like `:map`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::noremap),
    vim_ex_command("nnoremap", &["nn"], "Like `:nmap`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::nnoremap),
    vim_ex_command("vnoremap", &["vn"], "Like `:vmap`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::vnoremap),
    vim_ex_command("xnoremap", &["xn"], "Like `:xmap`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::xnoremap),
    vim_ex_command("onoremap", &["ono"], "Like `:omap`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::onoremap),
    vim_ex_command("inoremap", &["ino"], "Like `:imap`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::inoremap),
    vim_ex_command("cnoremap", &["cno"], "Like `:cmap`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::cnoremap),
    vim_ex_command("noremap!", &["no!"], "Like `:map!`, but the keys of {rhs} are not mapped again.", crate::vim::mapping::ex::noremap_bang),
    vim_ex_command("unmap", &["unm"], "Remove the mapping of {lhs} in Normal, Visual and Operator-pending mode.", crate::vim::mapping::ex::unmap),
    vim_ex_command("nunmap", &["nun"], "Remove the mapping of {lhs} in Normal mode.", crate::vim::mapping::ex::nunmap),
    vim_ex_command("vunmap", &["vu"], "Remove the mapping of {lhs} in Visual mode.", crate::vim::mapping::ex::vunmap),
    vim_ex_command("xunmap", &["xu"], "Remove the mapping of {lhs} in Visual mode.", crate::vim::mapping::ex::xunmap),
    vim_ex_command("ounmap", &["ou"], "Remove the mapping of {lhs} in Operator-pending mode.", crate::vim::mapping::ex::ounmap),
    vim_ex_command("iunmap", &["iu"], "Remove the mapping of {lhs} in Insert mode.", crate::vim::mapping::ex::iunmap),
    vim_ex_command("cunmap", &["cu"], "Remove the mapping of {lhs} in Command-line mode.", crate::vim::mapping::ex::cunmap),
    vim_ex_command("unmap!", &["unm!"], "Remove the mapping of {lhs} in Insert and Command-line mode.", crate::vim::mapping::ex::unmap_bang),
    vim_ex_command("mapclear", &["mapc"], "Remove all mappings of Normal, Visual and Operator-pending mode.", crate::vim::mapping::ex::mapclear),
    vim_ex_command("nmapclear", &["nmapc"], "Remove all mappings of Normal mode.", crate::vim::mapping::ex::nmapclear),
    vim_ex_command("vmapclear", &["vmapc"], "Remove all mappings of Visual mode.", crate::vim::mapping::ex::vmapclear),
    vim_ex_command("xmapclear", &["xmapc"], "Remove all mappings of Visual mode.", crate::vim::mapping::ex::xmapclear),
    vim_ex_command("omapclear", &["omapc"], "Remove all mappings of Operator-pending mode.", crate::vim::mapping::ex::omapclear),
    vim_ex_command("imapclear", &["imapc"], "Remove all mappings of Insert mode.", crate::vim::mapping::ex::imapclear),
    vim_ex_command("cmapclear", &["cmapc"], "Remove all mappings of Command-line mode.", crate::vim::mapping::ex::cmapclear),
    vim_ex_command("mapclear!", &["mapc!"], "Remove all mappings of Insert and Command-line mode.", crate::vim::mapping::ex::mapclear_bang),
    vim_ex_command("abbreviate", &["ab", "abbr", "abbrev"], "Add an abbreviation for Insert and Command-line mode: `:abbreviate {lhs} {rhs}`. It expands when a character that is no keyword character is typed after {lhs}. With {lhs} only, or no argument, list the abbreviations.", crate::vim::mapping::ex::abbreviate),
    vim_ex_command("iabbrev", &["ia", "iab", "iabbr"], "Add an abbreviation for Insert mode: `:iabbrev {lhs} {rhs}`. It expands when a character that is no keyword character is typed after {lhs}. With {lhs} only, or no argument, list the abbreviations.", crate::vim::mapping::ex::iabbrev),
    vim_ex_command("cabbrev", &["ca", "cab", "cabbr"], "Add an abbreviation for Command-line mode: `:cabbrev {lhs} {rhs}`. It expands when a character that is no keyword character is typed after {lhs}. With {lhs} only, or no argument, list the abbreviations.", crate::vim::mapping::ex::cabbrev),
    vim_ex_command("noreabbrev", &["norea", "noreab"], "Like `:abbreviate`, but the keys of {rhs} are not mapped.", crate::vim::mapping::ex::noreabbrev),
    vim_ex_command("inoreabbrev", &["inorea", "inoreab"], "Like `:iabbrev`, but the keys of {rhs} are not mapped.", crate::vim::mapping::ex::inoreabbrev),
    vim_ex_command("cnoreabbrev", &["cnorea", "cnoreab"], "Like `:cabbrev`, but the keys of {rhs} are not mapped.", crate::vim::mapping::ex::cnoreabbrev),
    vim_ex_command("unabbreviate", &["una", "unab"], "Remove the abbreviation {lhs} of Insert and Command-line mode.", crate::vim::mapping::ex::unabbreviate),
    vim_ex_command("iunabbrev", &["iuna", "iunab"], "Remove the abbreviation {lhs} of Insert mode.", crate::vim::mapping::ex::iunabbrev),
    vim_ex_command("cunabbrev", &["cuna", "cunab"], "Remove the abbreviation {lhs} of Command-line mode.", crate::vim::mapping::ex::cunabbrev),
    vim_ex_command("abclear", &["abc"], "Remove all abbreviations of Insert and Command-line mode.", crate::vim::mapping::ex::abclear),
    vim_ex_command("iabclear", &["iabc"], "Remove all abbreviations of Insert mode.", crate::vim::mapping::ex::iabclear),
    vim_ex_command("cabclear", &["cabc"], "Remove all abbreviations of Command-line mode.", crate::vim::mapping::ex::cabclear),
    vim_ex_command("history", &["his", "hist", "histo", "histor"], "List the lines that were entered on the command line: `:history [{name}] [{first}][, [{last}]]`.", crate::vim::cmdline::ex::history),
    vim_ex_command("digraphs", &["dig", "digr", "digra", "digrap", "digraph"], "List the digraphs, or define some: `:digraphs {char1}{char2} {number} ...`.", crate::vim::digraphs::ex::digraphs),
    vim_ex_command("digraphs!", &["dig!", "digr!", "digra!", "digrap!", "digraph!"], "List the digraphs under headers that name each kind of character.", crate::vim::digraphs::ex::digraphs_bang),
    vim_ex_command("mark", &["k", "ma"], "Set a mark at the cursor.", crate::vim::marks::ex::mark),
    vim_ex_command("marks", &[], "List the marks that are set: all of them, or those named (`:marks aB`).", crate::vim::marks::ex::marks),
    vim_ex_command("delmarks", &["delm"], "Delete the marks named: single marks and ranges (`:delmarks a b-d X`).", crate::vim::marks::ex::delmarks),
    vim_ex_command("delmarks!", &["delm!"], "Delete all marks of the current buffer except `A`-`Z` and `0`-`9`.", crate::vim::marks::ex::delmarks_bang),
    vim_ex_command("jumps", &["ju"], "List the jumplist of the current window.", crate::vim::marks::ex::jumps),
    vim_ex_command("clearjumps", &["cle"], "Clear the jumplist of the current window.", crate::vim::marks::ex::clearjumps),
    vim_ex_command("changes", &[], "List the changelist of the current buffer.", crate::vim::marks::ex::changes),
    TypableCommand {
        name: "registers",
        aliases: &["reg", "display", "di"],
        doc: "List the registers with their type and text: all that hold something, or those named (`:registers a b`).",
        fun: show_registers,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            raw_after: Some(0),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "setlocal",
        aliases: &["setl"],
        doc: "Like `:set`, but set only the value of the current buffer or window.",
        fun: setlocal_vim_options,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            raw_after: Some(0),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "setglobal",
        aliases: &["setg"],
        doc: "Like `:set`, but set only the global value, which new buffers and windows start from.",
        fun: setglobal_vim_options,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            raw_after: Some(0),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "set-option",
        aliases: &[],
        doc: "Set a config option at runtime. Use `:set` for options such as `number`.\nFor example to enable auto-pairs, use `:set-option auto-pairs true`.",
        fun: set_option,
        // TODO: Add support for completion of the options value(s), when appropriate.
        completer: CommandCompleter::positional(&[completers::setting]),
        signature: Signature {
            positionals: (2, Some(2)),
            raw_after: Some(1),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "toggle-option",
        aliases: &["toggle"],
        doc: "Toggle a config option at runtime. Use `:set {option}!` for options such as `number`.\nFor example to toggle auto-pairs, use `:toggle auto-pairs`.",
        fun: toggle_option,
        completer: CommandCompleter::positional(&[completers::setting]),
        signature: Signature {
            positionals: (1, None),
            raw_after: Some(1),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "get-option",
        aliases: &["get"],
        doc: "Get the current value of a config option. Use `:set {option}?` for options such as `number`.",
        fun: get_option,
        completer: CommandCompleter::positional(&[completers::setting]),
        signature: Signature {
            positionals: (1, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "reflow",
        aliases: &[],
        doc: "Hard-wrap the lines of the range, or the current line, to a given width.",
        fun: reflow,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "tree-sitter-subtree",
        aliases: &["ts-subtree"],
        doc: "Display the smallest tree-sitter subtree that spans the primary selection, primarily for debugging queries.",
        fun: tree_sitter_subtree,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "config-reload",
        aliases: &[],
        doc: "Refresh user config.",
        fun: refresh_config,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "tutor",
        aliases: &[],
        doc: "Open a fresh, unnamed copy of the English Tutor in a new tab page. Edit it and leave with `:q!` without changing the installed lesson. From a shell, run `vx --tutor` for English or `vx --tutor-ko` for Korean.",
        fun: crate::vim::tutor::ex_tutor,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "config-open",
        aliases: &[],
        doc: "Open the user config.toml file.",
        fun: open_config,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "config-open-workspace",
        aliases: &[],
        doc: "Open the workspace config.toml file.",
        fun: open_workspace_config,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "log-open",
        aliases: &[],
        doc: "Open the vilix log file.",
        fun: open_log,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "insert-output",
        aliases: &[],
        doc: "Run shell command, inserting output before each selection.",
        fun: insert_output,
        completer: SHELL_COMPLETER,
        signature: SHELL_SIGNATURE,
    },
    TypableCommand {
        name: "append-output",
        aliases: &[],
        doc: "Run shell command, appending output after each selection.",
        fun: append_output,
        completer: SHELL_COMPLETER,
        signature: SHELL_SIGNATURE,
    },
    TypableCommand {
        name: "pipe",
        aliases: &["|"],
        doc: "Pipe each selection to the shell command.",
        fun: pipe,
        completer: SHELL_COMPLETER,
        signature: SHELL_SIGNATURE,
    },
    TypableCommand {
        name: "pipe-to",
        aliases: &[],
        doc: "Pipe each selection to the shell command, ignoring output.",
        fun: pipe_to,
        completer: SHELL_COMPLETER,
        signature: SHELL_SIGNATURE,
    },
    TypableCommand {
        name: "run-shell-command",
        aliases: &["sh"],
        doc: "Run a shell command",
        fun: run_shell_command,
        completer: SHELL_COMPLETER,
        signature: SHELL_SIGNATURE,
    },
    TypableCommand {
        name: "reset-diff-change",
        aliases: &["diffget", "diffg"],
        doc: "Reset the diff change at the cursor position: the lines of the last commit are put back. With a range, every change that has a line in the range: `:%reset-diff-change` resets them all.",
        fun: reset_diff_change,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "clear-register",
        aliases: &[],
        doc: "Clear given register. If no argument is provided, clear all registers.",
        fun: clear_register,
        completer: CommandCompleter::all(completers::register),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "set-register",
        aliases: &[],
        doc: "Set contents of the given register.",
        fun: set_register,
        completer: CommandCompleter::positional(&[completers::register, completers::none]),
        signature: Signature {
            positionals: (2, Some(2)),
            raw_after: Some(1),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "copy-register",
        aliases: &[],
        doc: "Copy the text and the type of the first register into the second. An uppercase second name appends.",
        fun: copy_register,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (1, Some(1)),
            raw_after: Some(0),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "redraw",
        aliases: &[],
        doc: "Clear and re-render the whole UI",
        fun: redraw,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, Some(0)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "move",
        aliases: &["mv"],
        doc: "Move the current buffer and its corresponding file to a different path",
        fun: move_buffer,
        completer: CommandCompleter::positional(&[completers::filename]),
        signature: Signature {
            positionals: (1, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "move!",
        aliases: &["mv!"],
        doc: "Move the current buffer and its corresponding file to a different path creating necessary subdirectories",
        fun: force_move_buffer,
        completer: CommandCompleter::positional(&[completers::filename]),
        signature: Signature {
            positionals: (1, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "yank-diagnostic",
        aliases: &[],
        doc: "Yank diagnostic(s) under primary cursor to register, or clipboard by default",
        fun: yank_diagnostic,
        completer: CommandCompleter::all(completers::register),
        signature: Signature {
            positionals: (0, Some(1)),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "echo",
        aliases: &[],
        doc: "Prints the given arguments to the statusline.",
        fun: echo,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (1, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "noop",
        aliases: &[],
        doc: "Does nothing.",
        fun: noop,
        completer: CommandCompleter::none(),
        signature: Signature {
            positionals: (0, None),
            ..Signature::DEFAULT
        },
    },
    TypableCommand {
        name: "workspace-trust",
        aliases: &[],
        doc: "Allow language servers and local config for the current workspace.",
        fun: trust_workspace,
        completer: CommandCompleter::none(),
        signature: Signature { positionals: (0, None), ..Signature::DEFAULT },
    },
    TypableCommand {
        name: "workspace-untrust",
        aliases: &[],
        doc: "Revoke the current workspace's trust grant or exclusion.",
        fun: untrust_workspace,
        completer: CommandCompleter::none(),
        signature: Signature { positionals: (0, None), ..Signature::DEFAULT },
    },
    TypableCommand {
        name: "workspace-exclude",
        aliases: &[],
        doc: "Mark the current workspace as never-prompt. Never prompts for trust again.",
        fun: exclude_workspace,
        completer: CommandCompleter::none(),
        signature: Signature { positionals: (0, None), ..Signature::DEFAULT },
    }
];

pub static TYPABLE_COMMAND_MAP: LazyLock<HashMap<&'static str, &'static TypableCommand>> =
    LazyLock::new(|| {
        TYPABLE_COMMAND_LIST
            .iter()
            .flat_map(|cmd| {
                std::iter::once((cmd.name, cmd))
                    .chain(cmd.aliases.iter().map(move |&alias| (alias, cmd)))
            })
            .collect()
    });

/// Runs what is on the command line: the Ex line that was entered, or, while
/// it is typed, the preview of its command.
pub(crate) fn execute_command_line(
    cx: &mut compositor::Context,
    input: &str,
    event: PromptEvent,
) -> anyhow::Result<()> {
    use crate::vim::ex::line;
    if event == PromptEvent::Validate {
        line::execute(cx, input, true)
    } else {
        line::preview(cx, input, event)
    }
}

/// Runs an Ex command line as if it was typed and entered. This is how the
/// `<Cmd>…<CR>` of a mapping runs.
pub fn execute_ex_line(cx: &mut compositor::Context, line: &str) {
    if let Err(err) = crate::vim::ex::line::execute(cx, line, false) {
        cx.editor.set_error(err.to_string());
    }
}

pub(crate) fn execute_command(
    cx: &mut compositor::Context,
    cmd: &TypableCommand,
    args: &str,
    event: PromptEvent,
) -> anyhow::Result<()> {
    let args = if event == PromptEvent::Validate {
        Args::parse(args, cmd.signature, true, |token| {
            // a shell command and a pattern are no arguments of Helix
            if crate::vim::mapping::ex::reads_literal_keys(cmd.name)
                || matches!(
                    cmd.name,
                    "!" | "read"
                        | "sort"
                        | "sort!"
                        | "substitute"
                        | "help"
                        | "&"
                        | "&&"
                        | "~"
                        | "normal"
                        | "normal!"
                        | "global"
                        | "global!"
                        | "vglobal"
                        // two register names, of which `%` is one
                        | "copy-register"
                )
                || crate::vim::files::reads_literal(cmd.name)
            {
                Ok(token.content)
            } else {
                expansion::expand(cx.editor, token).map_err(|err| err.into())
            }
        })
        .map_err(|err| anyhow!("'{}': {err}", cmd.name))?
    } else {
        Args::parse(args, cmd.signature, false, |token| Ok(token.content))
            .expect("arg parsing cannot fail when validation is turned off")
    };

    (cmd.fun)(cx, args, event).map_err(|err| anyhow!("'{}': {err}", cmd.name))
}

pub(super) fn command_mode(cx: &mut Context) {
    command_mode_with(cx, String::new());
}

/// Runs `line` as an Ex line that was typed and entered on the command
/// line: it goes into the history and the Register `:`.
pub(crate) fn enter_ex_line(cx: &mut compositor::Context, line: &str) {
    cx.editor
        .cmdline_history
        .of_mut(helix_view::cmdline::Kind::Command)
        .add(line);
    if let Err(err) = cx.editor.registers.push(':', line.to_string()) {
        cx.editor.set_error(err.to_string());
    }
    cx.editor.ex.entered = true;
    if let Err(err) = execute_command_line(cx, line, PromptEvent::Validate) {
        cx.editor.set_error(err.to_string());
    }
}

/// Opens the command line with `line` on it, as if it was typed there, and
/// the cursor at the byte `cursor` of it.
pub(crate) fn command_mode_at(cx: &mut Context, line: String, cursor: usize) {
    command_line(cx, line, Some(cursor));
}

/// Opens the command line with `line` on it.
pub(crate) fn command_mode_with(cx: &mut Context, line: String) {
    command_line(cx, line, None);
}

fn command_line(cx: &mut Context, line: String, cursor: Option<usize>) {
    // Keep the register selected before `:` (as in `"a:yank-join`) for the typed command.
    let register = cx.register;
    let mut prompt = Prompt::new(
        ":".into(),
        Some(':'),
        complete_command_line,
        move |cx: &mut compositor::Context, input: &str, event: PromptEvent| {
            cx.editor.selected_register = register;
            let res = execute_command_line(cx, input, event);
            cx.editor.selected_register = None;
            if let Err(err) = res {
                cx.editor.set_error(err.to_string());
            }
        },
    );
    prompt.doc_fn = Box::new(command_line_doc);
    if !line.is_empty() {
        prompt = prompt.with_line(line, cx.editor);
    }

    if let Some(cursor) = cursor {
        prompt = prompt.typed_with_cursor(cursor);
    }

    // Calculate initial completion
    prompt.recalculate_completion(cx.editor);
    cx.push_layer(Box::new(prompt));
}

#[test]
fn every_registered_command_has_korean_help_with_the_same_literal_examples() {
    for command in TYPABLE_COMMAND_LIST {
        let korean = guidance::help(InfoLanguage::Ko, command);
        assert_ne!(korean, command.doc, ":{}", command.name);
        // Leave space in a 30-cell column for a single key and two blanks.
        let summary = guidance::summary(InfoLanguage::Ko, command);
        assert!(
            (1..=27).contains(&helix_core::unicode::width::UnicodeWidthStr::width(summary)),
            ":{}: {summary}",
            command.name
        );
        for flag in command.signature.flags {
            let translated = guidance::flag_help(InfoLanguage::Ko, flag);
            assert_ne!(translated, flag.doc, "--{}", flag.name);
        }
        for literal in command.doc.split('`').skip(1).step_by(2) {
            assert!(
                korean.contains(&format!("`{literal}`")),
                ":{}: missing {literal} in {korean}",
                command.name
            );
        }
    }
}

#[test]
fn command_hints_explain_the_command_without_editor_comparisons() {
    for command in TYPABLE_COMMAND_LIST {
        let doc = command.doc.to_ascii_lowercase();
        for phrase in [
            "as vim",
            "as in vim",
            "like vim",
            "vim's ",
            "as neovim",
            "like neovim",
        ] {
            assert!(
                !doc.contains(phrase),
                ":{}, redundant comparison: {}",
                command.name,
                command.doc
            );
        }
    }
}

fn command_line_doc(input: &str, language: InfoLanguage) -> Option<Cow<'_, str>> {
    let command = crate::vim::ex::line::command_of(input)?;
    let help = guidance::help(language, command);

    if command.aliases.is_empty() && command.signature.flags.is_empty() {
        return Some(Cow::Borrowed(help));
    }

    let mut doc = help.to_string();

    if !command.aliases.is_empty() {
        let aliases = Label::new("Aliases", "별칭").get(language);
        write!(doc, "\n{aliases}: {}", command.aliases.join(", ")).unwrap();
    }

    if !command.signature.flags.is_empty() {
        const ARG_PLACEHOLDER: &str = " <arg>";

        fn flag_len(flag: &Flag) -> usize {
            let name_len = flag.name.len();
            let alias_len = if let Some(alias) = flag.alias {
                "/-".len() + alias.len_utf8()
            } else {
                0
            };
            let arg_len = if flag.completions.is_some() {
                ARG_PLACEHOLDER.len()
            } else {
                0
            };
            name_len + alias_len + arg_len
        }

        doc.push_str(Label::new("\nFlags:", "\n플래그:").get(language));

        let max_flag_len = command.signature.flags.iter().map(flag_len).max().unwrap();

        for flag in command.signature.flags {
            let mut buf = [0u8; 4];
            let this_flag_len = flag_len(flag);
            write!(
                doc,
                "\n  --{flag_text}{spacer:spacing$}  {doc}",
                doc = guidance::flag_help(language, flag),
                // `fmt::Arguments` does not respect width controls so we must place the spacers
                // explicitly:
                spacer = "",
                spacing = max_flag_len - this_flag_len,
                flag_text = format_args!(
                    "{}{}{}{}",
                    flag.name,
                    // Ideally this would be written as a `format_args!` too but the borrow
                    // checker is not yet smart enough.
                    if flag.alias.is_some() { "/-" } else { "" },
                    if let Some(alias) = flag.alias {
                        alias.encode_utf8(&mut buf)
                    } else {
                        ""
                    },
                    if flag.completions.is_some() {
                        ARG_PLACEHOLDER
                    } else {
                        ""
                    }
                ),
            )
            .unwrap();
        }
    }

    Some(Cow::Owned(doc))
}

fn complete_command_line(editor: &Editor, input: &str) -> Vec<ui::prompt::Completion> {
    let (command, rest, complete_command) = command_line::split(input);

    if complete_command {
        fuzzy_match(
            input,
            TYPABLE_COMMAND_LIST.iter().map(|command| command.name),
            false,
        )
        .into_iter()
        .map(|(name, _)| (0.., name.into()))
        .collect()
    } else {
        TYPABLE_COMMAND_MAP
            .get(command)
            .map_or_else(Vec::new, |cmd| {
                let args_offset = command.len() + 1;
                complete_command_args(editor, cmd.signature, &cmd.completer, rest, args_offset)
            })
    }
}

pub fn complete_command_args(
    editor: &Editor,
    signature: Signature,
    completer: &CommandCompleter,
    input: &str,
    offset: usize,
) -> Vec<ui::prompt::Completion> {
    use command_line::{CompletionState, ExpansionKind, Tokenizer};

    // TODO: completion should depend on the location of the cursor instead of the end of the
    // string. This refactor is left for the future but the below completion code should respect
    // the cursor position if it becomes a parameter.
    let cursor = input.len();
    let prefix = &input[..cursor];
    let mut tokenizer = Tokenizer::new(prefix, false);
    let mut args = Args::new(signature, false);
    let mut final_token = None;
    let mut is_last_token = true;

    while let Some(token) = args
        .read_token(&mut tokenizer)
        .expect("arg parsing cannot fail when validation is turned off")
    {
        final_token = Some(token.clone());
        args.push(token.content)
            .expect("arg parsing cannot fail when validation is turned off");
        if tokenizer.pos() >= cursor {
            is_last_token = false;
        }
    }

    // Use a fake final token when the input is not terminated with a token. This simulates an
    // empty argument, causing completion on an empty value whenever you type space/tab. For
    // example if you say `":open README.md "` (with that trailing space) you should see the
    // files in the current dir - completing `""` rather than completions for `"README.md"` or
    // `"README.md "`.
    let token = if is_last_token {
        let token = Token::empty_at(prefix.len());
        args.push(token.content.clone()).unwrap();
        token
    } else {
        final_token.unwrap()
    };

    // Don't complete on closed tokens, for example after writing a closing double quote.
    if token.is_terminated {
        return Vec::new();
    }

    match token.kind {
        TokenKind::Unquoted | TokenKind::Quoted(_) => {
            match args.completion_state() {
                CompletionState::Positional => {
                    // If the completion state is positional there must be at least one positional
                    // in `args`.
                    let n = args
                        .len()
                        .checked_sub(1)
                        .expect("completion state to be positional");
                    let completer = completer.for_argument_number(n);

                    completer(editor, &token.content)
                        .into_iter()
                        .map(|(range, span)| quote_completion(&token, range, span, offset))
                        .collect()
                }
                CompletionState::Flag(_) => fuzzy_match(
                    token.content.trim_start_matches('-'),
                    signature.flags.iter().map(|flag| flag.name),
                    false,
                )
                .into_iter()
                .map(|(name, _)| ((offset + token.content_start).., format!("--{name}").into()))
                .collect(),
                CompletionState::FlagArgument(flag) => fuzzy_match(
                    &token.content,
                    flag.completions
                        .expect("flags in FlagArgument always have completions"),
                    false,
                )
                .into_iter()
                .map(|(value, _)| ((offset + token.content_start).., (*value).into()))
                .collect(),
            }
        }
        TokenKind::Expand | TokenKind::Expansion(ExpansionKind::Shell) => {
            // See the comment about the checked sub expect above.
            let arg_completer = matches!(args.completion_state(), CompletionState::Positional)
                .then(|| {
                    let n = args
                        .len()
                        .checked_sub(1)
                        .expect("completion state to be positional");
                    completer.for_argument_number(n)
                });
            complete_expand(editor, &token, arg_completer, offset + token.content_start)
        }
        TokenKind::Expansion(ExpansionKind::Variable) => {
            complete_variable_expansion(&token.content, offset + token.content_start)
        }
        TokenKind::Expansion(ExpansionKind::Unicode) => Vec::new(),
        TokenKind::Expansion(ExpansionKind::Register) => {
            complete_register_expansion(editor, &token.content, offset + token.content_start)
        }
        TokenKind::ExpansionKind => {
            complete_expansion_kind(&token.content, offset + token.content_start)
        }
    }
}

/// Replace the content and optionally update the range of a positional's completion to account
/// for quoting.
///
/// This is used to handle completions of file or directory names for example. When completing a
/// file with a space, tab or percent character in the name, the space should be escaped by
/// quoting the entire token. If the token being completed is already quoted, any quotes within
/// the completion text should be escaped by doubling them.
fn quote_completion<'a>(
    token: &Token,
    range: ops::RangeFrom<usize>,
    mut span: Span<'a>,
    offset: usize,
) -> (ops::RangeFrom<usize>, Span<'a>) {
    fn replace<'a>(text: Cow<'a, str>, from: char, to: &str) -> Cow<'a, str> {
        if text.contains(from) {
            Cow::Owned(text.replace(from, to))
        } else {
            text
        }
    }

    match token.kind {
        TokenKind::Unquoted if span.content.contains([' ', '\t', '%']) => {
            span.content = Cow::Owned(format!(
                "'{}{}'",
                // Escape any inner single quotes by doubling them.
                replace(token.content[..range.start].into(), '\'', "''"),
                replace(span.content, '\'', "''")
            ));
            // Ignore `range.start` here since we're replacing the entire token. We used
            // `range.start` above to emulate the replacement that using `range.start` would have
            // done.
            ((offset + token.content_start).., span)
        }
        TokenKind::Quoted(quote) => {
            span.content = replace(span.content, quote.char(), quote.escape());
            ((range.start + offset + token.content_start).., span)
        }
        TokenKind::Expand => {
            // NOTE: `token.content_start` is already accounted for in `offset` for `Expand`
            // tokens.
            span.content = replace(span.content, '"', "\"\"");
            ((range.start + offset).., span)
        }
        _ => ((range.start + offset + token.content_start).., span),
    }
}

fn complete_expand(
    editor: &Editor,
    token: &Token,
    completer: Option<&Completer>,
    offset: usize,
) -> Vec<ui::prompt::Completion> {
    use command_line::{ExpansionKind, Tokenizer};

    let mut start = 0;

    // If the expand token contains expansions, complete those.
    while let Some(idx) = token.content[start..].find('%') {
        let idx = start + idx;
        if token.content.as_bytes().get(idx + '%'.len_utf8()).copied() == Some(b'%') {
            // Two percents together are skipped.
            start = idx + ('%'.len_utf8() * 2);
        } else {
            let mut tokenizer = Tokenizer::new(&token.content[idx..], false);
            let token = tokenizer
                .parse_percent_token()
                .map(|token| token.expect("arg parser cannot fail when validation is disabled"));
            start = idx + tokenizer.pos();

            // Like closing quote characters in `complete_command_args` above, don't provide
            // completions if the token is already terminated. This also skips expansions
            // which have already been fully written, for example
            // `"%{cursor_line}:%{cursor_col` should complete `cursor_column` instead of
            // `cursor_line`.
            let Some(token) = token.filter(|t| !t.is_terminated) else {
                continue;
            };

            let local_offset = offset + idx + token.content_start;
            match token.kind {
                TokenKind::Expansion(ExpansionKind::Variable) => {
                    return complete_variable_expansion(&token.content, local_offset);
                }
                TokenKind::Expansion(ExpansionKind::Shell) => {
                    return complete_expand(editor, &token, None, local_offset);
                }
                TokenKind::ExpansionKind => {
                    return complete_expansion_kind(&token.content, local_offset);
                }
                _ => continue,
            }
        }
    }

    match completer {
        // If no expansions were found and an argument is being completed,
        Some(completer) if start == 0 => completer(editor, &token.content)
            .into_iter()
            .map(|(range, span)| quote_completion(token, range, span, offset))
            .collect(),
        _ => Vec::new(),
    }
}

fn complete_variable_expansion(content: &str, offset: usize) -> Vec<ui::prompt::Completion> {
    use expansion::Variable;

    fuzzy_match(
        content,
        Variable::VARIANTS.iter().map(Variable::as_str),
        false,
    )
    .into_iter()
    .map(|(name, _)| (offset.., (*name).into()))
    .collect()
}

fn complete_register_expansion(
    editor: &Editor,
    content: &str,
    offset: usize,
) -> Vec<ui::prompt::Completion> {
    let register_names: Vec<String> = editor
        .registers
        .iter_preview()
        .map(|(ch, _)| ch.to_string())
        .collect();
    fuzzy_match(content, register_names, false)
        .into_iter()
        .map(|(name, _)| (offset.., name.to_string().into()))
        .collect()
}

fn complete_expansion_kind(content: &str, offset: usize) -> Vec<ui::prompt::Completion> {
    use command_line::ExpansionKind;

    fuzzy_match(
        content,
        // Skip `ExpansionKind::Variable` since its kind string is empty.
        ExpansionKind::VARIANTS
            .iter()
            .skip(1)
            .map(ExpansionKind::as_str),
        false,
    )
    .into_iter()
    .map(|(name, _)| (offset.., (*name).into()))
    .collect()
}

fn current_workspace(cx: &compositor::Context) -> std::path::PathBuf {
    let (_, doc) = current_ref!(cx.editor);
    doc.workspace_root().to_path_buf()
}

/// Whether the currently focused document's workspace is trusted for git operations (gix
/// `Trust::Full`).
pub(crate) fn doc_trust_full(editor: &helix_view::Editor) -> bool {
    let (_, doc) = current_ref!(editor);
    editor
        .workspace_trust
        .query(
            doc.workspace_root(),
            helix_loader::workspace_trust::TrustQuery::Git,
        )
        .is_trusted()
}

fn trust_workspace(
    cx: &mut compositor::Context,
    args: Args<'_>,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let workspace = current_workspace(cx);
    cx.editor.workspace_trust.trust(&workspace);

    cx.editor.config_events.0.send(ConfigEvent::Refresh)?;
    // Restart any LSPs that didn't start because trust was missing.
    lsp_restart(cx, args, event)
}

fn untrust_workspace(
    cx: &mut compositor::Context,
    _args: Args<'_>,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let workspace = current_workspace(cx);
    cx.editor.workspace_trust.untrust(&workspace);
    // Drop any workspace overrides that were merged into the live editor config while trust was
    // granted. Running LSPs are not stopped here (use `:lsp-stop` for that); this only handles
    // in-memory config.
    cx.editor.config_events.0.send(ConfigEvent::Refresh)?;
    Ok(())
}

fn exclude_workspace(
    cx: &mut compositor::Context,
    _args: Args<'_>,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }

    let workspace = current_workspace(cx);
    cx.editor.workspace_trust.exclude(&workspace);
    cx.editor.config_events.0.send(ConfigEvent::Refresh)?;
    Ok(())
}
