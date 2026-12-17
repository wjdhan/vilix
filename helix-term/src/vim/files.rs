//! Family `files` (ticket 26): file commands. The buffer list is in
//! [`super::buffers`] and the argument list in [`super::arglist`].
//!
//! Here are the commands that write, leave and open files (`:write`,
//! `:quit`, `:edit` and what is made of them), `:cd` and `:pwd`, and the
//! keys `ZZ` and `ZQ`. What they do, in which order they check, and what
//! they say is the Oracle's.
//!
//! A buffer is written to its own file through the save queue of the
//! editor, and the command waits for it: the next command of the line
//! sees the buffer as it is after the write. A copy (`:w {other file}`,
//! `:{range}w {file}`, `:w >>`) is written here, and leaves the buffer
//! as it is.

use std::path::{Path, PathBuf};

use helix_core::command_line::Args;
use helix_view::{doc, editor::Action, view, DocumentId, Editor};

use super::{Bindings, Command, Cx};
use crate::{
    commands::typed::{self, WriteAllOptions, WriteOptions},
    compositor,
    ui::PromptEvent,
};

const E37: &str = "E37: No write since last change (add ! to override)";
const E32: &str = "E32: No file name";
const E45: &str = "E45: 'readonly' option is set (add ! to override)";
const E13: &str = "E13: File exists (add ! to override)";
const E140: &str = "E140: Use ! to write partial buffer";
const E471: &str = "E471: Argument required";

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("ZZ", "Save if changed and quit"),
        ("ZQ", "Quit without saving"),
    ]);
    bindings.normal("ZZ", Command::new(|cx| ex_key(cx, "xit")));
    bindings.normal("ZQ", Command::new(|cx| ex_key(cx, "quit!")));
}

/// `ZZ` is `:x` and `ZQ` is `:q!`. A count is not theirs.
fn ex_key(cx: &mut Cx, line: &'static str) {
    cx.count = None;
    cx.helix
        .callback
        .push(Box::new(move |_, cx: &mut compositor::Context| {
            typed::execute_ex_line(cx, line);
        }));
}

/// The commands of the command table that are here: their arguments are
/// file names as they were typed.
pub(crate) fn reads_literal(name: &str) -> bool {
    matches!(
        name.strip_suffix('!').unwrap_or(name),
        "write" | "update" | "saveas" | "write-quit" | "exit" | "edit" | "change-current-directory"
    )
}

type Outcome = Result<(), String>;

/// Runs a command of this family: what it refuses is the error message.
fn run(
    cx: &mut compositor::Context,
    event: PromptEvent,
    command: impl FnOnce(&mut compositor::Context) -> Outcome,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        if let Err(message) = command(cx) {
            cx.editor.set_error(message);
        }
    }
    Ok(())
}

/// Defines the two functions of a command for the command table: without
/// and with a `!`.
macro_rules! commands {
    ($($plain:ident, $bang:ident => $run:expr;)*) => {$(
        pub fn $plain(
            cx: &mut compositor::Context,
            args: Args,
            event: PromptEvent,
        ) -> anyhow::Result<()> {
            let run: fn(&mut compositor::Context, &str, bool) -> Outcome = $run;
            run_command(cx, args, event, false, run)
        }
        pub fn $bang(
            cx: &mut compositor::Context,
            args: Args,
            event: PromptEvent,
        ) -> anyhow::Result<()> {
            let run: fn(&mut compositor::Context, &str, bool) -> Outcome = $run;
            run_command(cx, args, event, true, run)
        }
    )*};
}

fn run_command(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    bang: bool,
    command: fn(&mut compositor::Context, &str, bool) -> Outcome,
) -> anyhow::Result<()> {
    let arguments = args.first().unwrap_or_default().trim().to_string();
    run(cx, event, |cx| command(cx, &arguments, bang))
}

commands! {
    write, write_bang => write_buffer;
    update, update_bang => |cx, arguments, bang| {
        if doc!(cx.editor).is_modified() {
            write_buffer(cx, arguments, bang)?;
        }
        Ok(())
    };
    saveas, saveas_bang => save_as;
    quit, quit_bang => |cx, arguments, bang| {
        no_argument(arguments)?;
        quit_window(cx, bang)
    };
    wq, wq_bang => |cx, arguments, bang| {
        write_buffer(cx, arguments, bang)?;
        quit_window(cx, false)
    };
    exit, exit_bang => |cx, arguments, bang| {
        if doc!(cx.editor).is_modified() {
            write_buffer(cx, arguments, bang)?;
        }
        quit_window(cx, false)
    };
    wall, wall_bang => write_all;
    qall, qall_bang => |cx, arguments, bang| {
        no_argument(arguments)?;
        quit_all(cx, bang)
    };
    wqall, wqall_bang => |cx, arguments, bang| {
        write_all(cx, arguments, bang)?;
        quit_all(cx, false)
    };
    edit, edit_bang => edit_file;
    enew, enew_bang => |cx, arguments, bang| {
        no_argument(arguments)?;
        let left = leave_buffer(cx.editor, bang)?;
        cx.editor.new_file(Action::Replace);
        forget(cx.editor, left);
        Ok(())
    };
    cd, cd_bang => |cx, arguments, _| change_directory(cx, arguments);
}

/// `:pwd`: says the current directory.
pub fn pwd(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    let arguments = args.first().unwrap_or_default().trim().to_string();
    run(cx, event, |cx| {
        no_argument(&arguments)?;
        let directory = helix_stdx::env::current_working_dir();
        cx.editor.set_status(directory.display().to_string());
        Ok(())
    })
}

fn no_argument(arguments: &str) -> Outcome {
    if arguments.is_empty() {
        Ok(())
    } else {
        Err(format!("E488: Trailing characters: {arguments}"))
    }
}

// ----- file names -----------------------------------------------------------

/// The file an argument names, with `%` and `#` in it read as
/// [`expand_names`] reads them.
pub(super) fn file_name(editor: &Editor, typed: &str) -> Result<PathBuf, String> {
    let name = unescaped_spaces(&expand_names(editor, typed)?);
    let path = helix_stdx::path::expand_tilde(PathBuf::from(name)).into_owned();
    Ok(helix_stdx::path::canonicalize(path))
}

/// A file name as it is typed has a backslash before each space of the
/// name, which is how completion writes one: the name without them. In a
/// shell command the backslash stays, for the shell.
pub(super) fn unescaped_spaces(typed: &str) -> String {
    typed.replace("\\ ", " ")
}

/// An argument as it was typed becomes the one a command reads
/// (`:help cmdline-special`): `%` is the name of the file of the buffer,
/// `#` that of the alternate file and `#{N}` that of buffer N, each changed
/// by the modifiers that follow it ([`modify`]); after a backslash `%` and
/// `#` are themselves.
pub(super) fn expand_names(editor: &Editor, typed: &str) -> Result<String, String> {
    const NO_NAME: &str = "E499: Empty file name for '%' or '#', only works with \":p:h\"";
    const NO_ALTERNATE: &str = "E194: No alternate file name to substitute for '#'";
    let name_of = |id: Option<DocumentId>, missing: &str| {
        let doc = id
            .and_then(|id| editor.document(id))
            .ok_or_else(|| missing.to_string())?;
        doc.relative_path()
            .map(|path| path.to_string_lossy().into_owned())
            .ok_or_else(|| NO_NAME.to_string())
    };
    let current = view!(editor).doc;
    let mut expanded = String::new();
    let mut rest = typed;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let name = match c {
            '\\' if rest.starts_with(['%', '#']) => {
                expanded.push_str(&rest[..1]);
                rest = &rest[1..];
                continue;
            }
            '%' => name_of(Some(current), NO_NAME)?,
            '#' => {
                let digits =
                    rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let number = rest[..digits].trim_start_matches('0');
                rest = &rest[digits..];
                let id = match number {
                    "" => alternate(editor),
                    number => editor
                        .documents()
                        .map(|doc| doc.id())
                        .find(|id| id.to_string() == number),
                };
                // the alternate file need not be a buffer
                match view!(editor).alternate_file.as_ref() {
                    Some(path) if number.is_empty() => helix_stdx::path::get_relative_path(path)
                        .to_string_lossy()
                        .into_owned(),
                    _ => name_of(id, NO_ALTERNATE)?,
                }
            }
            c => {
                expanded.push(c);
                continue;
            }
        };
        let (name, after) = modify(name, rest);
        if name.is_empty() {
            return Err(format!("E500: Evaluates to an empty string: {typed}"));
        }
        expanded.push_str(&name);
        rest = after;
    }
    Ok(expanded)
}

/// Changes the file name `name` by the modifiers `rest` begins with
/// (`:help filename-modifiers`) and returns it with what follows them:
/// `:p` the full path, `:~` the path from the home directory and `:.` the
/// one from the current directory where the file is below them, `:h` the
/// name without its last part, `:t` the last part, `:r` the name without
/// its extension and `:e` the extension; `<` is `:r`. They are read in
/// this order, as vim reads them, and what is none of them there stays as
/// it was typed.
fn modify(mut name: String, mut rest: &str) -> (String, &str) {
    fn take(rest: &mut &str, modifier: &str) -> bool {
        match rest.strip_prefix(modifier) {
            Some(after) => {
                *rest = after;
                true
            }
            None => false,
        }
    }
    let full = |name: &str| {
        let path = helix_stdx::path::expand_tilde(PathBuf::from(name)).into_owned();
        helix_stdx::path::canonicalize(path)
    };
    if take(&mut rest, "<") {
        return (without_extension(&name).to_string(), rest);
    }
    if take(&mut rest, ":p") {
        name = full(&name).to_string_lossy().into_owned();
    }
    loop {
        if take(&mut rest, ":~") {
            let home = helix_stdx::path::home_dir().ok();
            if let Some(below) =
                home.and_then(|home| full(&name).strip_prefix(home).ok().map(Path::to_path_buf))
            {
                name = Path::new("~").join(below).to_string_lossy().into_owned();
            }
        } else if take(&mut rest, ":.") {
            // a name from the current directory stays as it is written
            let directory = helix_stdx::env::current_working_dir();
            let whole = name.starts_with(['/', '~']);
            if let (true, Ok(below)) = (whole, full(&name).strip_prefix(directory)) {
                name = below.to_string_lossy().into_owned();
            }
        } else {
            break;
        }
    }
    while take(&mut rest, ":h") {
        name = match name.trim_end_matches('/').rfind('/') {
            _ if name.chars().all(|c| c == '/') => name,
            Some(0) => "/".to_string(),
            Some(at) => name[..at].to_string(),
            None => ".".to_string(),
        };
    }
    if take(&mut rest, ":t") {
        name = name[name.rfind('/').map_or(0, |at| at + 1)..].to_string();
    }
    // `:e` again takes one extension more of the name it began with
    let mut extended: Option<(String, usize)> = None;
    loop {
        if take(&mut rest, ":r") {
            name = without_extension(&name).to_string();
            extended = None;
        } else if take(&mut rest, ":e") {
            let (from, count) = extended.take().unwrap_or_else(|| (name.clone(), 0));
            let mut stem = from.as_str();
            for _ in 0..=count {
                let shorter = without_extension(stem);
                if shorter.len() == stem.len() {
                    break;
                }
                stem = shorter;
            }
            name = from[(stem.len() + 1).min(from.len())..].to_string();
            extended = Some((from, count + 1));
        } else {
            break;
        }
    }
    (name, rest)
}

/// A file name without its extension: what follows the last dot of its
/// last part, unless that part begins with the dot.
fn without_extension(name: &str) -> &str {
    let tail = name.rfind('/').map_or(0, |at| at + 1);
    match name[tail..].rfind('.') {
        Some(dot) if dot > 0 => &name[..tail + dot],
        _ => name,
    }
}

/// The buffer the current window showed before the one it shows.
pub(super) fn alternate(editor: &Editor) -> Option<DocumentId> {
    let view = view!(editor);
    match &view.alternate_file {
        // a file that need not be a buffer
        Some(path) => editor.document_id_by_path(path),
        None => view.docs_access_history.last().copied(),
    }
}

/// The buffer of the alternate file, which is read if it is a file no
/// buffer holds (`:write {file}` made it the alternate file).
pub(super) fn alternate_buffer(editor: &mut Editor) -> Option<DocumentId> {
    let Some(path) = view!(editor).alternate_file.clone() else {
        return alternate(editor).filter(|id| editor.document(*id).is_some());
    };
    match editor.document_id_by_path(&path) {
        Some(id) => Some(id),
        None => editor.open(&path, Action::Load).ok(),
    }
}

/// The file `path`, which is not that of the current buffer, is the
/// alternate file of the current window: a command wrote to it, read it or
/// took the name from the buffer.
pub(crate) fn set_alternate(editor: &mut Editor, path: &Path) {
    if doc!(editor).path() == Some(path) {
        return;
    }
    helix_view::view_mut!(editor).alternate_file = Some(path.to_path_buf());
}

/// The window a command opened for another file has the file of the window
/// it was opened from, `from`, as its alternate file.
pub(super) fn alternate_from(editor: &mut Editor, from: DocumentId) {
    if !editor.tree.contains(editor.tree.focus) {
        return;
    }
    let view = helix_view::view_mut!(editor);
    if view.doc != from && view.docs_access_history.is_empty() {
        view.docs_access_history.push(from);
    }
}

/// The name a message gives a file: its path from the current directory.
pub(super) fn shown(path: &Path) -> String {
    helix_stdx::path::get_relative_path(path)
        .to_string_lossy()
        .into_owned()
}

// ----- writing --------------------------------------------------------------

/// The lines of the range the command was given, from 0, unless they are
/// the whole buffer.
fn partial(editor: &Editor) -> Option<(usize, usize)> {
    let range = editor.ex.range?;
    let last = super::text::last_line(doc!(editor).text().slice(..)) + 1;
    let (first, end) = (range.start.max(1), range.end.max(1));
    (first > 1 || end < last).then_some((first - 1, end - 1))
}

/// What a write does besides writing: the flags `--no-format` and
/// `--no-code-actions`, inherited from Helix, switch it off, and `++p`
/// has it make the directories of the file that are not there.
#[derive(Clone, Copy)]
struct Extras {
    auto_format: bool,
    code_actions: bool,
    parents: bool,
}

impl Extras {
    const NONE: Extras = Extras {
        auto_format: true,
        code_actions: true,
        parents: false,
    };

    /// Makes the directories `target` is to be in, if `++p` asked for them.
    fn make_parents(&self, target: &Path) -> Outcome {
        match target.parent() {
            Some(parent) if self.parents && !parent.as_os_str().is_empty() => {
                std::fs::create_dir_all(parent).map_err(|error| {
                    format!("E739: Cannot create directory {}: {error}", shown(parent))
                })
            }
            _ => Ok(()),
        }
    }
}

/// Reads the flags the arguments of a write begin with. Returns them and
/// the rest of the arguments.
fn extras(mut arguments: &str) -> (Extras, &str) {
    let mut extras = Extras::NONE;
    loop {
        let (word, rest) = arguments
            .split_once(char::is_whitespace)
            .unwrap_or((arguments, ""));
        match word {
            "--no-format" => extras.auto_format = false,
            "--no-code-actions" => extras.code_actions = false,
            "++p" => extras.parents = true,
            _ => return (extras, arguments),
        }
        arguments = rest.trim_start();
    }
}

/// `:[range]w[rite][!] [>>] [file]`.
fn write_buffer(cx: &mut compositor::Context, arguments: &str, bang: bool) -> Outcome {
    // `:w !{cmd}`: after a `!` right behind the name it is a file all the same
    if let Some(command) = arguments.strip_prefix('!').filter(|_| !bang) {
        return super::ex::shell::write_to(cx, command);
    }
    let (extras, arguments) = extras(arguments);
    let (append, name) = match arguments.strip_prefix(">>") {
        Some(rest) => (true, rest.trim()),
        None => (false, arguments),
    };
    let lines = partial(cx.editor);
    let (doc_id, own, readonly) = {
        let doc = doc!(cx.editor);
        (doc.id(), doc.path().map(Path::to_path_buf), doc.readonly)
    };
    let target = if name.is_empty() {
        own.clone().ok_or(E32)?
    } else {
        file_name(cx.editor, name)?
    };
    if target.is_dir() {
        return Err(format!("E17: \"{}\" is a directory", shown(&target)));
    }
    let is_own = own.as_deref() == Some(target.as_path());
    if append {
        if !target.exists() && !bang {
            return Err("E212: Can't open file for writing: no such file or directory".into());
        }
        extras.make_parents(&target)?;
        return write_copy(cx.editor, &target, lines, true);
    }
    // a part of the buffer, or the buffer to a file that is not its own
    // and does not become it: a copy
    if lines.is_some() || (!is_own && own.is_some()) {
        if is_own && !bang {
            return Err(E140.into());
        }
        if !is_own && target.exists() && !bang {
            return Err(E13.into());
        }
        extras.make_parents(&target)?;
        return write_copy(cx.editor, &target, lines, false);
    }
    if is_own && readonly && !bang {
        return Err(E45.into());
    }
    if !is_own && target.exists() && !bang {
        return Err(E13.into());
    }
    extras.make_parents(&target)?;
    save(cx, doc_id, (!is_own).then_some(target), bang, extras)
}

/// `:sav[eas][!] {file}`: the buffer is written to the file, which is its
/// file from then on.
fn save_as(cx: &mut compositor::Context, arguments: &str, bang: bool) -> Outcome {
    let (extras, arguments) = extras(arguments);
    if arguments.is_empty() {
        return Err(E471.into());
    }
    let target = file_name(cx.editor, arguments)?;
    let doc = doc!(cx.editor);
    let was = doc.path().map(Path::to_path_buf);
    let is_own = was.as_deref() == Some(target.as_path());
    if !is_own && target.exists() && !bang {
        return Err(E13.into());
    }
    extras.make_parents(&target)?;
    save(cx, doc.id(), (!is_own).then_some(target), bang, extras)?;
    // the file the buffer had is the alternate file
    if let Some(was) = was.filter(|_| !is_own) {
        set_alternate(cx.editor, &was);
    }
    Ok(())
}

/// What a message says of written text: its lines and bytes.
fn size(text: &helix_core::Rope) -> String {
    let lines =
        text.len_lines() - usize::from(text.len_bytes() == 0 || ends_with_line_ending(text));
    format!("{lines}L, {}B", text.len_bytes())
}

fn ends_with_line_ending(text: &helix_core::Rope) -> bool {
    helix_core::line_ending::get_line_ending(&text.slice(..)).is_some()
}

/// A file that cannot be written is made writable for `!`.
fn make_writable(path: &Path) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };
    let mut permissions = metadata.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if permissions.mode() & 0o200 != 0 {
            return;
        }
        permissions.set_mode(permissions.mode() | 0o200);
    }
    #[cfg(not(unix))]
    {
        if !permissions.readonly() {
            return;
        }
        permissions.set_readonly(false);
    }
    let _ = std::fs::set_permissions(path, permissions);
}

/// A write that ran in the save queue failed: what it said.
fn failed(editor: &Editor) -> Outcome {
    match editor.get_status() {
        Some((message, _)) if editor.is_err() => Err(message.to_string()),
        _ => Ok(()),
    }
}

/// Writes the current buffer to its file, or to `path`, which becomes its
/// file, and waits until it is written.
fn save(
    cx: &mut compositor::Context,
    doc_id: DocumentId,
    path: Option<PathBuf>,
    bang: bool,
    extras: Extras,
) -> Outcome {
    let target = match &path {
        Some(path) => path.clone(),
        None => doc!(cx.editor).path().ok_or(E32)?.to_path_buf(),
    };
    let new = !target.exists();
    if bang {
        make_writable(&target);
    }
    let options = WriteOptions {
        force: bang,
        auto_format: extras.auto_format,
        code_actions: extras.code_actions,
    };
    let name = path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    typed::write_impl(cx, name.as_deref(), options).map_err(|error| error.to_string())?;
    cx.block_try_flush_writes()
        .map_err(|error| error.to_string())?;
    failed(cx.editor)?;
    if path.is_some() {
        cx.editor.set_doc_path(doc_id, &target);
    }
    let Some(doc) = cx.editor.document_mut(doc_id) else {
        return Ok(());
    };
    if bang {
        doc.readonly = false;
    }
    let message = format!(
        "\"{}\"{} {} written",
        shown(&target),
        if new { " [New]" } else { "" },
        size(&doc.text_to_write())
    );
    cx.editor.set_status(message);
    Ok(())
}

/// Writes the buffer `doc_id` to its file, as `autowrite` and the answer
/// `y` to the question of `confirm` do, and waits until it is written.
pub(super) fn save_whole(cx: &mut compositor::Context, doc_id: DocumentId, bang: bool) -> Outcome {
    if view!(cx.editor).doc == doc_id {
        return save(cx, doc_id, None, bang, Extras::NONE);
    }
    let doc = cx.editor.document(doc_id).ok_or(E32)?;
    let path = doc.path().ok_or(E32)?.to_path_buf();
    if doc.readonly && !bang {
        return Err(E45.into());
    }
    if bang {
        make_writable(&path);
    }
    cx.editor
        .save::<PathBuf>(doc_id, None, bang)
        .map_err(|error| error.to_string())?;
    cx.block_try_flush_writes()
        .map_err(|error| error.to_string())?;
    failed(cx.editor)
}

/// Writes the lines `lines` of the current buffer, or all of it, to the
/// file `target`, or after what the file holds. The buffer stays as it is.
fn write_copy(
    editor: &mut Editor,
    target: &Path,
    lines: Option<(usize, usize)>,
    append: bool,
) -> Outcome {
    let doc = doc!(editor);
    let ending = doc.write_ending().as_str();
    let mut text = match lines {
        None => doc.text_to_write(),
        Some((first, last)) => {
            let whole = doc.text();
            let start = whole.line_to_char(first.min(whole.len_lines()));
            let end = whole.line_to_char((last + 1).min(whole.len_lines()));
            helix_view::document::with_line_ending(
                whole.slice(start..end),
                doc.line_ending,
                doc.write_ending(),
            )
        }
    };
    if text.len_bytes() > 0 && !ends_with_line_ending(&text) && doc.insert_final_newline() {
        text.insert(text.len_chars(), ending);
    }
    let encoding = (doc.encoding(), doc.has_bom() && !append);
    let mut bytes = Vec::new();
    tokio::task::block_in_place(|| {
        helix_lsp::block_on(helix_view::document::to_writer(&mut bytes, encoding, &text))
    })
    .map_err(|error| error.to_string())?;
    let new = !target.exists();
    let written = if append {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(target)
            .and_then(|mut file| file.write_all(&bytes))
    } else {
        std::fs::write(target, &bytes)
    };
    written.map_err(|error| format!("E212: Can't open file for writing: {error}"))?;
    // the file written to is the alternate file
    set_alternate(editor, target);
    editor.set_status(format!(
        "\"{}\"{} {} {}",
        shown(target),
        if new { " [New]" } else { "" },
        size(&text),
        if append { "appended" } else { "written" }
    ));
    Ok(())
}

/// `:wa[ll][!]`: every changed buffer is written to its file. One with no
/// file, or one that is `readonly`, is not, and is what the command says.
fn write_all(cx: &mut compositor::Context, arguments: &str, bang: bool) -> Outcome {
    let (extras, arguments) = extras(arguments);
    no_argument(arguments)?;
    if extras.parents {
        return Err("E474: Invalid argument: ++p".into());
    }
    let refused = cx
        .editor
        .documents()
        .filter(|doc| doc.is_modified())
        .find_map(|doc| {
            if doc.path().is_none() {
                Some(format!("E141: No file name for buffer {}", doc.id()))
            } else if doc.readonly && !bang {
                Some(format!(
                    "E45: 'readonly' option is set for \"{}\" (add ! to override)",
                    doc.display_name()
                ))
            } else {
                None
            }
        });
    let written: Vec<_> = cx
        .editor
        .documents()
        .filter(|doc| doc.is_modified() && doc.path().is_some() && (bang || !doc.readonly))
        .map(|doc| doc.id())
        .collect();
    if bang {
        for id in &written {
            if let Some(path) = cx.editor.document(*id).and_then(|doc| doc.path()) {
                make_writable(path);
            }
        }
    }
    let options = WriteAllOptions {
        force: bang,
        write_scratch: false,
        skip_readonly: !bang,
        auto_format: extras.auto_format,
        code_actions: extras.code_actions,
    };
    typed::write_all_impl(cx, options).map_err(|error| error.to_string())?;
    cx.block_try_flush_writes()
        .map_err(|error| error.to_string())?;
    failed(cx.editor)?;
    let mut messages = Vec::new();
    for id in written {
        let Some(doc) = cx.editor.document_mut(id) else {
            continue;
        };
        if bang {
            doc.readonly = false;
        }
        if let Some(path) = doc.path() {
            messages.push(format!(
                "\"{}\" {} written",
                shown(path),
                size(&doc.text_to_write())
            ));
        }
    }
    if !messages.is_empty() {
        cx.editor.set_status(messages.join(", "));
    }
    refused.map_or(Ok(()), Err)
}

// ----- quitting -------------------------------------------------------------

/// A changed buffer other than `current`: the window shows it, and the
/// message names it.
fn other_changed(editor: &mut Editor, current: DocumentId, show: bool) -> Outcome {
    let Some(other) = editor
        .documents()
        .find(|doc| doc.id() != current && doc.is_modified())
        .map(|doc| doc.id())
    else {
        return Ok(());
    };
    let name = doc!(editor, &other).display_name().into_owned();
    if show {
        editor.switch(other, Action::Replace);
    }
    Err(format!(
        "E162: No write since last change for buffer \"{name}\""
    ))
}

/// `:q[uit][!]`: the current window closes. The last one closes, and the
/// editor quits, only if no buffer has changes; `!` gives up those of the
/// current buffer only, if no other window shows it.
fn quit_window(cx: &mut compositor::Context, bang: bool) -> Outcome {
    let view = cx.editor.tree.focus;
    let doc_id = view!(cx.editor).doc;
    let mut left = None;
    if cx.editor.tree.all_views().count() > 1 {
        if bang {
            // the changes of a buffer no other window shows are given up,
            // whatever `hidden` says
            let elsewhere = cx
                .editor
                .tree
                .all_views()
                .any(|(other, _)| other.id != view && other.doc == doc_id);
            if !elsewhere && doc!(cx.editor).is_modified() {
                left = give_up_changes(cx.editor)?;
            }
        } else if super::windows::would_lose_changes(cx.editor, view) {
            return Err(E37.into());
        }
    } else {
        let modified = doc!(cx.editor).is_modified();
        if modified && !bang {
            return Err(E37.into());
        }
        other_changed(cx.editor, doc_id, !modified)?;
    }
    cx.block_try_flush_writes()
        .map_err(|error| error.to_string())?;
    cx.editor.close(view);
    if left.is_some() && cx.editor.tree.views().next().is_some() {
        forget(cx.editor, left);
    }
    Ok(())
}

/// `:qa[ll][!]`: the editor quits, unless a buffer has changes.
fn quit_all(cx: &mut compositor::Context, bang: bool) -> Outcome {
    if !bang {
        let doc = doc!(cx.editor);
        if doc.is_modified() {
            return Err(E37.into());
        }
        let id = doc.id();
        other_changed(cx.editor, id, true)?;
    }
    typed::quit_all_impl(cx, true).map_err(|error| error.to_string())
}

// ----- editing --------------------------------------------------------------

/// The current window is about to show another buffer. With `hidden` off
/// the changes of a buffer no other window shows are in the way: `E37`,
/// or with `!` they are given up. Returns the buffer if it is to be
/// forgotten once the window shows another.
fn leave_buffer(editor: &mut Editor, bang: bool) -> Result<Option<DocumentId>, String> {
    if !super::windows::would_lose_changes(editor, editor.tree.focus) {
        Ok(None)
    } else if bang {
        give_up_changes(editor)
    } else {
        Err(E37.into())
    }
}

/// Gives up the changes of the current buffer: it is read from its file
/// again. Returns the buffer if it has no file to go back to: it is to be
/// forgotten once the window is gone or shows another.
pub(super) fn give_up_changes(editor: &mut Editor) -> Result<Option<DocumentId>, String> {
    let doc = doc!(editor);
    let id = doc.id();
    if doc.path().is_some_and(Path::exists) {
        reload(editor)?;
        Ok(None)
    } else {
        Ok(Some(id))
    }
}

/// Forgets the buffer [`leave_buffer`] returned.
pub(super) fn forget(editor: &mut Editor, left: Option<DocumentId>) {
    if let Some(id) = left.filter(|id| *id != view!(editor).doc) {
        let _ = editor.close_document(id, true);
    }
}

/// Reads the current buffer from its file again.
pub(super) fn reload(editor: &mut Editor) -> Outcome {
    let scrolloff = editor.options.scrolloff();
    let trust_full = typed::doc_trust_full(editor);
    let (view, doc) = helix_view::current!(editor);
    doc.reload(view, &editor.diff_providers, trust_full)
        .map_err(|error| error.to_string())?;
    view.ensure_cursor_in_view(doc, scrolloff);
    if let Some(path) = doc.path().map(Path::to_path_buf) {
        editor
            .language_servers
            .file_event_handler
            .file_changed(path);
    }
    Ok(())
}

/// `:e[dit][!] [file]`: the window shows the file. Without one, or with
/// that of the buffer, the buffer is read from its file again, which its
/// changes are in the way of.
fn edit_file(cx: &mut compositor::Context, arguments: &str, bang: bool) -> Outcome {
    let (own, modified) = {
        let doc = doc!(cx.editor);
        (doc.path().map(Path::to_path_buf), doc.is_modified())
    };
    let target = if arguments.is_empty() {
        None
    } else {
        Some(file_name(cx.editor, arguments)?)
    };
    let Some(target) = target.filter(|target| Some(target) != own.as_ref()) else {
        if modified && !bang {
            return Err(E37.into());
        }
        let own = own.ok_or(E32)?;
        return if own.exists() {
            reload(cx.editor)
        } else {
            Ok(())
        };
    };
    let left = leave_buffer(cx.editor, bang)?;
    if target.is_dir() {
        // a directory is shown by the file picker
        let open = typed::TYPABLE_COMMAND_MAP["open"];
        let name = target.to_string_lossy();
        return typed::execute_command(cx, open, &name, PromptEvent::Validate)
            .map_err(|error| error.to_string());
    }
    let known = cx.editor.document_by_path(&target).is_some();
    let typed = unescaped_spaces(&expand_names(cx.editor, arguments)?);
    let id = cx
        .editor
        .open(&target, Action::Replace)
        .map_err(|error| error.to_string())?;
    if !known {
        name_as_typed(cx.editor, id, &typed);
    }
    forget(cx.editor, left);
    Ok(())
}

/// The buffer `id`, which a command made for the file it names `typed`, is
/// called as the command called it, if that is a name from the current
/// directory.
pub(super) fn name_as_typed(editor: &mut Editor, id: DocumentId, typed: &str) {
    if typed.starts_with(['/', '~']) {
        return;
    }
    if let Some(doc) = editor.document_mut(id) {
        doc.set_typed_name(PathBuf::from(typed));
    }
}

// ----- the current directory ------------------------------------------------

/// `:cd [directory]`: the home directory without one, and with `-` the
/// directory before the last `:cd`.
fn change_directory(cx: &mut compositor::Context, arguments: &str) -> Outcome {
    let directory = match arguments {
        "" => helix_stdx::path::home_dir().map_err(|error| error.to_string())?,
        "-" => cx
            .editor
            .get_last_cwd()
            .map(Path::to_path_buf)
            .ok_or("E186: No previous directory")?,
        name => helix_stdx::path::expand_tilde(PathBuf::from(name)).into_owned(),
    };
    if !directory.is_dir() {
        return Err(format!(
            "E344: Can't find directory \"{arguments}\" in cdpath"
        ));
    }
    cx.editor
        .set_cwd(&directory)
        .map_err(|error| format!("E472: Command failed: {error}"))?;
    Ok(())
}
