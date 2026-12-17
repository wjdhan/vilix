//! Family `files` (ticket 26): the file whose name is under the cursor.
//!
//! Here are `gf` and `gF` (`[f` and `]f` are `gf`), `CTRL-W f` and
//! `CTRL-W F`, which edit the file in a new window, and `CTRL-W gf` and
//! `CTRL-W gF`, which edit it in a new tab page. What they do, and what
//! they say, is the Oracle's.
//!
//! The name is vim's `<cfile>` ([`super::misc::file_name_range_at`]). It
//! is looked for as the Oracle's `path` option says, which vilix has only
//! the default of: in the directory of the file of the buffer, then in
//! the current directory. A count takes that one of the files found. A
//! name that starts with `./` or `../` is looked for in the first place
//! only, and one with all its directories nowhere else.
//!
//! Confirmation retries the typed jump, preserving the original target.

use std::path::{Path, PathBuf};

use helix_view::{
    doc,
    editor::Action,
    ex::{FileJump, FilePlace as Place},
    tree::Layout,
    Editor,
};

use super::{
    buffers::{self, Bang, Outcome, Refused},
    files, jumps, misc, text, windows, Bindings, Command, Cx,
};
use crate::{commands::typed, compositor, ui::PromptEvent};

const NO_NAME: &str = "E446: No file name under cursor";
// no `!` can be added to a key
const E37: &str = "E37: No write since last change";

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_visual(&[
        ("gf", "Open selected file"),
        ("gF", "Open selected file at line"),
    ]);
    bindings.describe_normal(&[
        ("[f", "Open file under cursor"),
        ("]f", "Open file under cursor"),
        ("<C-w>f", "Open file in split"),
        ("<C-w><C-f>", "Open file in split"),
        ("<C-w>F", "Open file at line in split"),
        ("<C-w>gf", "Open file in new tab"),
        ("<C-w>gF", "Open file at line in new tab"),
        ("gf", "Open file under cursor"),
        ("gF", "Open file at line number"),
    ]);
    for keys in ["gf", "[f", "]f"] {
        bindings.normal(keys, Command::new(|cx| key(cx, Place::Here, false)));
    }
    bindings.normal("gF", Command::new(|cx| key(cx, Place::Here, true)));
    bindings.visual("gf", Command::new(|cx| key(cx, Place::Here, false)));
    bindings.visual("gF", Command::new(|cx| key(cx, Place::Here, true)));
    type WindowBinding = (fn(&mut Cx), &'static [&'static str]);
    let in_windows: [WindowBinding; 4] = [
        (|cx| key(cx, Place::Split, false), &["f", "<C-f>"]),
        (|cx| key(cx, Place::Split, true), &["F"]),
        (|cx| key(cx, Place::Tab, false), &["gf"]),
        (|cx| key(cx, Place::Tab, true), &["gF"]),
    ];
    for (run, keys) in in_windows {
        for keys in keys {
            bindings.normal(&format!("<C-w>{keys}"), Command::new(run));
            bindings.normal_with_count("<C-w>", keys, Command::new(run));
        }
    }
}

fn key(cx: &mut Cx, place: Place, use_line: bool) {
    let count = windows::count(cx).unwrap_or(1);
    cx.count = None;
    let target = if cx.helix.editor.mode.is_visual() {
        let region = super::visual::finish(cx);
        cx.with_text(|t| {
            let (first, last) = region.lines_of_text(t);
            if first != last {
                return None;
            }
            let end = text::line_end(t, last);
            let (start, stop) = match region.kind {
                super::RegionKind::Linewise => (text::line_start(t, first), end),
                super::RegionKind::Charwise => (region.start, region.end.min(end)),
            };
            let name = t.slice(start..stop).to_string();
            (!name.is_empty()).then(|| (name, line_number(&t.slice(stop..end).to_string())))
        })
    } else {
        under_cursor(cx.helix.editor)
    };
    let Some((name, number)) = target else {
        cx.helix.editor.set_error(NO_NAME);
        return;
    };
    let jump = FileJump {
        place,
        name,
        count,
        line: number.filter(|_| use_line),
    };
    cx.helix
        .callback
        .push(Box::new(move |_, cx| buffers::run_file(cx, jump)));
}

/// Open the original target, including after confirmation.
pub(super) fn execute(cx: &mut compositor::Context, jump: &FileJump) -> Outcome {
    let number = jump.line;
    let path = find(cx.editor, &jump.name, jump.count)?;
    if path.is_dir() {
        // a directory is shown by the file picker
        let open = typed::TYPABLE_COMMAND_MAP["open"];
        let name = path.to_string_lossy();
        return typed::execute_command(cx, open, &name, PromptEvent::Validate)
            .map_err(|error| error.to_string().into());
    }

    let open = |editor: &mut Editor, action: Action| {
        editor
            .open(&path, action)
            .map_err(|error| Refused::from(error.to_string()))
    };
    match jump.place {
        Place::Here => {
            let left = match buffers::abandon(cx, false, Bang::Hides) {
                Err(Refused::Message(message)) if message.starts_with("E37:") => {
                    return Err(E37.into())
                }
                other => other?,
            };
            if doc!(cx.editor).path() == Some(path.as_path()) {
                // the window shows the file already: the line is a jump
                if number.is_some() {
                    jumps::set_pcmark(cx.editor);
                }
            } else {
                open(cx.editor, Action::Replace)?;
                files::forget(cx.editor, left);
                buffers::entered(cx.editor, Some(buffers::Context::Start));
            }
        }
        Place::Split => {
            windows::prepare_split(cx.editor, Layout::Horizontal, None)?;
            open(cx.editor, Action::HorizontalSplit)?;
            buffers::entered(cx.editor, None);
        }
        Place::Tab => {
            let after = cx.editor.tree.tab_index() + 1;
            let before = cx.editor.tree.redirect_split_to_tab(Some(after));
            let opened = open(cx.editor, Action::HorizontalSplit);
            cx.editor.tree.redirect_split_to_tab(before);
            opened?;
            buffers::entered(cx.editor, None);
        }
    }
    if let Some(number) = number {
        let pos = {
            let text = doc!(cx.editor).text().slice(..);
            let line = number.saturating_sub(1).min(text::last_line(text));
            text::line_start(text, line)
        };
        super::set_cursor(cx.editor, pos);
    }
    Ok(())
}

/// The file name under the cursor or after it in its line, as it is
/// written, and the line number that follows it.
fn under_cursor(editor: &Editor) -> Option<(String, Option<usize>)> {
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let (line, column) = text::coords(text, cursor);
    let content: String = text
        .slice(text::line_start(text, line)..text::line_end(text, line))
        .into();
    let name = misc::file_name_range_at(&content, column)?;
    let number = line_number(&content[name.end..]);
    Some((content[name].to_string(), number))
}

/// The line number in what follows a file name: after blanks, after one
/// character that separates it from the name and blanks, or after
/// ` line `.
fn line_number(after: &str) -> Option<usize> {
    let blanks =
        |text: &'_ str| -> usize { text.len() - text.trim_start_matches([' ', '\t']).len() };
    let mut rest = match after.strip_prefix(" line ") {
        Some(rest) => rest,
        None => &after[blanks(after)..],
    };
    if !rest.starts_with(|c: char| c.is_ascii_digit()) {
        let mut chars = rest.chars();
        chars.next()?;
        rest = chars.as_str();
        rest = &rest[blanks(rest)..];
    }
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits == 0 {
        return None;
    }
    Some(rest[..digits].parse().unwrap_or(usize::MAX))
}

/// The file `name` stands for: an escaped space is a space, of
/// `type://machine/path` only the path is used, and `$NAME` and `~` at
/// the start are what they stand for.
fn expand(name: &str) -> PathBuf {
    let mut name = name.replace("\\ ", " ");
    if let Some(at) = name.find("://") {
        let rest = &name[at + 3..];
        name = rest[rest.find('/').unwrap_or(rest.len())..].to_string();
    }
    let mut expanded = String::new();
    let mut rest = name.as_str();
    while let Some(at) = rest.find('$') {
        let after = &rest[at + 1..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        expanded.push_str(&rest[..at]);
        match std::env::var(&after[..end]) {
            Ok(value) if end > 0 => expanded.push_str(&value),
            _ => expanded.push_str(&rest[at..at + 1 + end]),
        }
        rest = &after[end..];
    }
    expanded.push_str(rest);
    helix_stdx::path::expand_tilde(PathBuf::from(expanded)).into_owned()
}

/// The `count`th file that `name` is the name of.
fn find(editor: &Editor, name: &str, count: usize) -> Result<PathBuf, String> {
    let typed = expand(name);
    let current = helix_stdx::env::current_working_dir();
    let of_buffer = doc!(editor)
        .path()
        .and_then(|path| path.parent())
        .map(Path::to_path_buf);
    let directories = if typed.is_absolute() {
        vec![PathBuf::new()]
    } else if typed.starts_with(".") || typed.starts_with("..") {
        vec![of_buffer.unwrap_or(current)]
    } else {
        of_buffer.into_iter().chain([current]).collect()
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for directory in directories {
        let path = helix_stdx::path::canonicalize(directory.join(&typed));
        if path.exists() && !found.contains(&path) {
            found.push(path);
        }
    }
    if found.is_empty() {
        Err(format!("E447: Can't find file \"{name}\" in path"))
    } else if found.len() < count {
        Err(format!("E347: No more file \"{name}\" found in path"))
    } else {
        Ok(found.swap_remove(count - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_number_follows_the_name_after_one_separator() {
        for (after, number) in [
            (":3", Some(3)),
            (":3: y", Some(3)),
            (":3:2", Some(3)),
            (":3,4", Some(3)),
            (" @ 4 y", Some(4)),
            (" (2) y", Some(2)),
            ("(3)", Some(3)),
            (" 5 y", Some(5)),
            ("\t3", Some(3)),
            (" line 2 y", Some(2)),
            (":  3", Some(3)),
            (" -3", Some(3)),
            (" x3", Some(3)),
            (" x 3", Some(3)),
            (" l 3", Some(3)),
            (", 3", Some(3)),
            (":0", Some(0)),
            (":99999999999999999999999", Some(usize::MAX)),
            ("", None),
            (" y", None),
            ("::3", None),
            (".:3", None),
            (":x3", None),
            (":+3", None),
            (" lines 3", None),
            (" line3", None),
            ("  line  3", None),
            (": line 3", None),
            (", line 3", None),
        ] {
            assert_eq!(line_number(after), number, "{after:?}");
        }
    }

    #[test]
    fn a_name_is_expanded_to_the_file_it_stands_for() {
        std::env::set_var("VILIX_GOTO_FILE_TEST", "/there");
        for (name, path) in [
            ("a.txt", "a.txt"),
            ("my\\ file.txt", "my file.txt"),
            ("file:///tmp/t.txt", "/tmp/t.txt"),
            ("type://machine/path/t", "/path/t"),
            ("$VILIX_GOTO_FILE_TEST/t.txt", "/there/t.txt"),
            ("x/$VILIX_GOTO_FILE_TEST", "x//there"),
            ("$VILIX_GOTO_FILE_NONE/t.txt", "$VILIX_GOTO_FILE_NONE/t.txt"),
            ("a$", "a$"),
            ("$/a", "$/a"),
        ] {
            assert_eq!(expand(name), PathBuf::from(path), "{name}");
        }
    }
}
