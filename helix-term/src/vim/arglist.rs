//! The argument list, of family `files` (ticket 26).
//!
//! The argument list is the files named on the command line, or those
//! `:args {files}` names, and the place in it of the file edited last
//! through it. `:next`, `:previous` and `:Next`, `:first` and `:rewind`,
//! and `:last` edit the file of another place; Neovim's default mappings
//! `]a`, `[a`, `[A` and `]A` are those commands. The other commands of
//! vim's argument list are Excluded.
//!
//! The command lines are read in [`super::buffers`], which also says how
//! a window leaves the buffer it shows; here a `!` gives the changes up.

use std::path::PathBuf;

use helix_view::{editor::Action, Editor};

use super::{
    buffers::{self, Bang, Line, Outcome, Refused},
    files, Bindings, Command,
};
use crate::compositor;

const ONLY_ONE: &str = "E163: There is only one file to edit";
const BEFORE_FIRST: &str = "E164: Cannot go before first file";
const BEYOND_LAST: &str = "E165: Cannot go beyond last file";

/// Registers the bindings of this module: Neovim's default mappings.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("[a", "Previous argument"),
        ("]a", "Next argument"),
        ("[A", "First or numbered argument"),
        ("]A", "Last or numbered argument"),
    ]);
    bindings.normal("]a", Command::new(|cx| buffers::counted(cx, "next")));
    bindings.normal("[a", Command::new(|cx| buffers::counted(cx, "previous")));
    bindings.normal(
        "[A",
        Command::new(|cx| buffers::numbered(cx, "argument", "rewind")),
    );
    bindings.normal(
        "]A",
        Command::new(|cx| buffers::numbered(cx, "argument", "last")),
    );
}

/// The files `:args {files}` names: words, in which a `\` keeps a blank.
/// `%` is the file of the buffer and `#` the alternate file. A word with
/// `*`, `?`, `[...]` or `**` in it stands for the files of such names, in
/// the order of their names; if there is none, or a `\` stands before the
/// character, the word is a name as it is.
fn names(editor: &Editor, arguments: &str) -> Result<Vec<PathBuf>, Refused> {
    // each word, and whether a `\` took the meaning from a character of it
    let mut words: Vec<(String, bool)> = Vec::new();
    let mut word = String::new();
    let mut literal = false;
    let mut chars = arguments.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek().is_some_and(|next| next.is_whitespace()) => {
                word.extend(chars.next());
            }
            '\\' if chars.peek().is_some_and(|next| "*?[".contains(*next)) => {
                word.extend(chars.next());
                literal = true;
            }
            c if c.is_whitespace() => {
                if !word.is_empty() {
                    words.push((std::mem::take(&mut word), std::mem::take(&mut literal)));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push((word, literal));
    }
    let mut files = Vec::new();
    for (word, literal) in &words {
        let found = (!literal)
            .then(|| super::quickfix::wild_files(word))
            .flatten()
            .unwrap_or_default();
        if found.is_empty() {
            files.push(files::file_name(editor, word).map_err(Refused::from)?);
        } else {
            files.extend(found);
        }
    }
    Ok(files)
}

/// Runs a command of the argument list.
pub(super) fn execute(cx: &mut compositor::Context, line: &Line) -> Outcome {
    let len = cx.editor.ex.args.len();
    let at = cx.editor.ex.arg_index;
    let no_range = || match line.range {
        "" => Ok(()),
        _ => Err(Refused::from("E481: No range allowed")),
    };
    let target = match line.name {
        "args" => {
            no_range()?;
            if line.arguments.is_empty() {
                show(cx.editor);
                return Ok(());
            }
            return define(cx, line);
        }
        // `:next {files}` is `:args {files}`
        "next" if !line.arguments.is_empty() && !is_count(line.arguments) => {
            no_range()?;
            return define(cx, line);
        }
        "next" => {
            let count = buffers::count_of(line)?.unwrap_or(1).max(1);
            if len <= 1 {
                return Err(ONLY_ONE.into());
            }
            if at + count >= len {
                return Err(BEYOND_LAST.into());
            }
            at + count
        }
        "Next" | "previous" => {
            let count = buffers::count_of(line)?.unwrap_or(1).max(1);
            if len <= 1 {
                return Err(ONLY_ONE.into());
            }
            if count > at {
                return Err(BEFORE_FIRST.into());
            }
            at - count
        }
        "first" | "rewind" | "last" => {
            no_range()?;
            buffers::no_arguments(line.arguments)?;
            if len == 0 {
                return Err(ONLY_ONE.into());
            }
            if line.name == "last" {
                len - 1
            } else {
                0
            }
        }
        // `{count}[A` and `{count}]A`: the file of that place
        "argument" => {
            buffers::no_arguments(line.arguments)?;
            let place = buffers::count_of(line)?.unwrap_or(at + 1);
            if len == 0 {
                return Err(ONLY_ONE.into());
            }
            if place > len {
                return Err(BEYOND_LAST.into());
            }
            place.saturating_sub(1)
        }
        _ => return Ok(()),
    };
    edit(cx, target, line.bang)
}

fn is_count(arguments: &str) -> bool {
    arguments.bytes().all(|b| b.is_ascii_digit())
}

/// `:args {files}`: the files are the argument list, and the first one is
/// edited.
fn define(cx: &mut compositor::Context, line: &Line) -> Outcome {
    let files = names(cx.editor, line.arguments)?;
    if files.is_empty() {
        return Ok(());
    }
    // the list is the new one only if the buffer can be left
    let left = leave(cx, &files[0], line.bang)?;
    cx.editor.ex.args = files;
    cx.editor.ex.arg_index = 0;
    open(cx, 0, left)
}

/// The window is about to show the file `path`: the buffer it shows is
/// left, unless it is the buffer of that file.
fn leave(
    cx: &mut compositor::Context,
    path: &std::path::Path,
    bang: bool,
) -> Result<Option<helix_view::DocumentId>, Refused> {
    if helix_view::doc!(cx.editor).path() == Some(path) {
        return Ok(None);
    }
    buffers::abandon(cx, bang, Bang::Discards)
}

/// Edits the file at the place `target` of the argument list.
fn edit(cx: &mut compositor::Context, target: usize, bang: bool) -> Outcome {
    let Some(path) = cx.editor.ex.args.get(target).cloned() else {
        return Ok(());
    };
    let left = leave(cx, &path, bang)?;
    open(cx, target, left)
}

fn open(
    cx: &mut compositor::Context,
    target: usize,
    left: Option<helix_view::DocumentId>,
) -> Outcome {
    let Some(path) = cx.editor.ex.args.get(target).cloned() else {
        return Ok(());
    };
    let before = helix_view::view!(cx.editor).doc;
    let id = cx
        .editor
        .open(&path, Action::Replace)
        .map_err(|error| error.to_string())?;
    cx.editor.ex.arg_index = target;
    files::forget(cx.editor, left);
    if id != before {
        buffers::entered(cx.editor, Some(buffers::Context::Cursor));
    }
    Ok(())
}

/// `:args`: the argument list, the current file in brackets.
fn show(editor: &mut Editor) {
    let at = editor.ex.arg_index;
    let names: Vec<String> = editor
        .ex
        .args
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let name = files::shown(path);
            if index == at {
                format!("[{name}]")
            } else {
                name
            }
        })
        .collect();
    editor.set_status(names.join(" "));
}
