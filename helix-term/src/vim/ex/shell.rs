//! The Ex commands that run a shell command: `:!{cmd}`, the filter
//! `:{range}!{filter}`, and `:[line]r[ead] !{cmd}`; and `:[line]r[ead]
//! {file}`, which puts lines into the buffer as `:r !{cmd}` does.

use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

use helix_core::command_line::Args;
use helix_view::{
    marks::{After, ChangedAfter, CursorAfter, ExBlock, UndoLines},
    Editor,
};

use super::{line, lines};
use crate::{
    compositor,
    guidance::Label,
    ui::PromptEvent,
    vim::{self, files, modifiable},
};

/// What a shell command wrote, and the status it ended with if that is
/// not 0.
struct Output {
    text: String,
    failed: Option<i32>,
}

/// Runs `command` with the shell of the configuration and waits for it.
/// `input` is what it reads; with none it reads nothing. What it writes
/// to its standard error is among what it writes to its standard output.
fn run(editor: &Editor, command: &str, input: Option<String>) -> Result<Output, String> {
    let shell = editor.config().shell.clone();
    let Some((program, arguments)) = shell.split_first() else {
        return Err("No shell set".into());
    };
    let failed = |error: std::io::Error| format!("E485: Can't run the shell: {error}");
    // as with the `shellredir` of vim, which is `>%s 2>&1`: one pipe takes
    // both, so what is written is read in the order it was written in
    let (mut reader, writer) = std::io::pipe().map_err(failed)?;
    let mut shell = Command::new(program);
    shell
        .args(arguments)
        .arg(command)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(writer.try_clone().map_err(failed)?)
        .stderr(writer);
    let mut child = shell.spawn().map_err(failed)?;
    // the ends of the pipe the editor holds are closed, or it never ends
    drop(shell);
    // a filter that reads nothing must not block the editor that writes
    let writer = child.stdin.take().zip(input).map(|(mut stdin, input)| {
        std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        })
    });
    let mut written = Vec::new();
    let read = reader.read_to_end(&mut written);
    let status = child.wait().map_err(failed)?;
    read.map_err(failed)?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let text = String::from_utf8_lossy(&written).into_owned();
    Ok(Output {
        text,
        failed: (!status.success()).then(|| status.code().unwrap_or(-1)),
    })
}

/// The lines of `text`, as those of a file: the last one needs no line
/// ending, and lines that all end with a carriage return lose it.
fn lines_of(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text
        .strip_suffix('\n')
        .unwrap_or(text)
        .split('\n')
        .collect();
    if lines.iter().all(|line| line.ends_with('\r')) {
        for line in &mut lines {
            *line = &line[..line.len() - 1];
        }
    }
    lines.into_iter().map(str::to_string).collect()
}

/// A shell command as it was typed becomes the one to run: `!` is the
/// command run before it, and `%` and `#` are the names of the file of the
/// buffer and of the alternate file ([`files::expand_names`]); after a
/// backslash they are themselves. It is the command run last from then on.
fn expand(editor: &mut Editor, typed: &str) -> Result<String, String> {
    let mut command = String::new();
    // what was typed since the last `!`: the names in it are not read yet
    let mut typed_part = String::new();
    let mut chars = typed.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'!') => typed_part.extend(chars.next()),
            // left to the names, which take the backslash away
            '\\' if matches!(chars.peek(), Some('%' | '#')) => {
                typed_part.push(c);
                typed_part.extend(chars.next());
            }
            '!' => {
                command.push_str(&files::expand_names(editor, &typed_part)?);
                typed_part.clear();
                match &editor.ex.last_shell {
                    Some(last) => command.push_str(last),
                    None => return Err("E34: No previous command".into()),
                }
            }
            c => typed_part.push(c),
        }
    }
    command.push_str(&files::expand_names(editor, &typed_part)?);
    if !command.trim().is_empty() {
        editor.ex.last_shell = Some(command.clone());
    }
    Ok(command)
}

/// Says what a shell command that failed ended with.
fn report(editor: &mut Editor, output: &Output) {
    if let Some(status) = output.failed {
        editor.set_status(format!("shell returned {status}"));
    }
}

/// `:!{cmd}` and `:{range}!{filter}`. A `!` right after the name is the
/// command run last, and what follows it is added to that.
pub fn bang(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let typed = args.first().unwrap_or_default();
    let typed = match typed.strip_prefix('!') {
        Some(rest) => format!("!{}", rest.trim_start_matches([' ', '\t'])),
        None => typed.to_string(),
    };
    let command = match expand(cx.editor, &typed) {
        Ok(command) => command,
        Err(message) => {
            cx.editor.set_error(message);
            return Ok(());
        }
    };
    if command.trim().is_empty() {
        return Ok(());
    }
    if cx.editor.ex.range.is_some() {
        filter(cx, &command);
        return Ok(());
    }
    match run(cx.editor, &command, None) {
        Err(message) => cx.editor.set_error(message),
        Ok(output) => show(cx.editor, &output),
    }
    Ok(())
}

/// Shows what a shell command wrote, and what it ended with if it failed:
/// one line in the status line, more in the box of command output.
fn show(editor: &mut Editor, output: &Output) {
    let mut rows: Vec<_> = output
        .text
        .trim_end()
        .lines()
        .map(|line| (line, ""))
        .collect();
    match rows[..] {
        [] => report(editor, output),
        [(line, _)] if output.failed.is_none() => editor.set_status(line.to_string()),
        _ => {
            let language = editor.config().info_language;
            let title = Label::new("Shell command", "셸 명령").get(language);
            let failure;
            if let Some(status) = output.failed {
                let label = Label::new("shell returned", "셸 종료 코드:").get(language);
                failure = format!("{label} {status}");
                rows.push((&failure, ""));
            }
            let mut info = helix_view::info::Info::new(title, &rows);
            info.width = info.width.min(editor.tree.area().width.saturating_sub(4));
            editor.show_output(info);
        }
    }
}

/// `:[range]w[rite] !{cmd}`: the command reads the lines of the range, or
/// of the buffer, and what it writes is shown. The buffer stays as it is.
pub fn write_to(cx: &mut compositor::Context, typed: &str) -> Result<(), String> {
    let command = expand(cx.editor, typed.trim_start_matches([' ', '\t']))?;
    if command.trim().is_empty() {
        return Ok(());
    }
    let (first, last) = match cx.editor.ex.range {
        Some(_) => line::lines(cx.editor),
        None => (0, lines::line_count(cx.editor) - 1),
    };
    let ending = helix_view::doc!(cx.editor).line_ending.as_str();
    let mut input = lines::text_of(cx.editor, first, last).join(ending);
    input.push_str(ending);
    let output = run(cx.editor, &command, Some(input))?;
    show(cx.editor, &output);
    Ok(())
}

/// Filters the lines of the range through `command`: what it writes takes
/// their place.
fn filter(cx: &mut compositor::Context, command: &str) {
    let (first, last) = line::lines(cx.editor);
    if modifiable::is_off(cx.editor) {
        // the range was marked already
        helix_view::doc_mut!(cx.editor).change_marks = [Some((first, 0)), Some((last, 0))];
        return cx.editor.set_error(lines::E21);
    }
    let old = lines::text_of(cx.editor, first, last);
    let ending = helix_view::doc!(cx.editor).line_ending.as_str();
    let mut input = old.join(ending);
    input.push_str(ending);
    let output = match run(cx.editor, command, Some(input)) {
        Ok(output) => output,
        Err(message) => return cx.editor.set_error(message),
    };
    let new = lines_of(&output.text);
    let count = lines::line_count(cx.editor);
    let to_end = last + 1 == count;
    let new_count = (count + new.len() - old.len()).max(1);
    // Vim reads what the filter wrote below the range and deletes the lines
    // of the range: that is what an undo and a redo exchange
    let below = ((last + 1).min(count - 1), 0);
    let (undo, redo) = if new.is_empty() {
        let top = if to_end {
            first.saturating_sub(1)
        } else {
            first
        };
        let left = (first.min(new_count - 1), 0);
        (
            After {
                cursor: CursorAfter::At((first, 0)),
                changed: ChangedAfter::At((first, 0)),
                marks: Some([(top, 0), below]),
            },
            After {
                cursor: CursorAfter::At((first, 0)),
                changed: ChangedAfter::At((first, 0)),
                marks: Some([left, left]),
            },
        )
    } else {
        (
            After {
                cursor: CursorAfter::At((first, 0)),
                changed: ChangedAfter::At((last + 1, 0)),
                marks: Some([(first, 0), below]),
            },
            After {
                cursor: CursorAfter::At((first, 0)),
                changed: ChangedAfter::At((first, 0)),
                marks: Some([(first, 0), (first + new.len() - 1, 0)]),
            },
        )
    };
    lines::change(cx, None, None, |cx| {
        cx.begin_change(cx.cursor());
        // one empty line is all a buffer can lose
        let same = new == old || (new.is_empty() && count == 1 && old[0].is_empty());
        if same {
            // the lines are saved for an undo all the same
            lines::step_of_nothing(cx, first);
        } else {
            lines::replace_lines(cx, first, last, &new, new.len().min(old.len()));
        }
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.changed(view.id, (first, 0), doc.text_width());
        let end = match new.len() {
            0 => first.checked_sub(1),
            lines => Some(first + lines - 1),
        };
        doc.change_marks = [Some((first, 0)), end.map(|line| (line, 0))];
        Some(UndoLines::Ex {
            undo,
            redo,
            block: if new.is_empty() {
                ExBlock::None
            } else {
                ExBlock::Filtered(first, old.len(), new.len())
            },
        })
    });
    let pos = lines::first_nonblank(cx.editor, first);
    vim::set_cursor(cx.editor, pos);
    lines::forget_column(cx.editor);
    if output.failed.is_some() {
        report(cx.editor, &output);
    } else if old.len() > 2 {
        cx.editor
            .set_status(format!("{} lines filtered", old.len()));
    }
}

/// `:[line]r[ead] {file}` and `:[line]r[ead] !{cmd}`: the lines of the
/// file, or what the command writes, go below the line; `:0r` puts them
/// above the first line.
pub fn read(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let arguments = args.first().unwrap_or_default().trim();
    let below = match cx.editor.ex.range {
        Some(range) => range.end,
        None => line::lines(cx.editor).1 + 1,
    };
    let ranged = cx
        .editor
        .ex
        .range
        .is_some_and(|range| range.start != range.end);
    let fail = |cx: &mut compositor::Context, message: String| {
        cx.editor.set_error(message);
        Ok(())
    };
    if let Some(typed) = arguments.strip_prefix('!') {
        let command = match expand(cx.editor, typed) {
            Ok(command) if command.trim().is_empty() => {
                return fail(cx, "E471: Argument required".into())
            }
            Ok(command) => command,
            Err(message) => return fail(cx, message),
        };
        if modifiable::is_off(cx.editor) {
            return fail(cx, lines::E21.into());
        }
        let output = match run(cx.editor, &command, None) {
            Ok(output) => output,
            Err(message) => return fail(cx, message),
        };
        put(cx, below, &lines_of(&output.text), true, ranged);
        report(cx.editor, &output);
        return Ok(());
    }
    let path = if arguments.is_empty() {
        match helix_view::doc!(cx.editor).path() {
            Some(path) => path.to_path_buf(),
            None => return fail(cx, "E32: No file name".into()),
        }
    } else {
        let name = files::unescaped_spaces(arguments);
        helix_stdx::path::expand_tilde(std::path::PathBuf::from(name)).into_owned()
    };
    if modifiable::is_off(cx.editor) {
        return fail(cx, lines::E21.into());
    }
    let shown = if arguments.is_empty() {
        path.to_string_lossy().into_owned()
    } else {
        arguments.to_string()
    };
    let encoding = helix_view::doc!(cx.editor).encoding();
    let contents = std::fs::File::open(&path)
        .ok()
        .filter(|_| path.is_file())
        .and_then(|file| {
            let mut reader = std::io::BufReader::new(file);
            helix_view::document::read_to_string(&mut reader, Some(encoding)).ok()
        });
    let Some((contents, ..)) = contents else {
        return fail(cx, format!("E484: Can't open file {shown}"));
    };
    let new = lines_of(&contents);
    put(cx, below, &new, false, ranged);
    // the file read is the alternate file
    if !arguments.is_empty() {
        crate::vim::files::set_alternate(cx.editor, &helix_stdx::path::canonicalize(&path));
    }
    cx.editor
        .set_status(format!("\"{shown}\" {}L, {}B", new.len(), contents.len()));
    Ok(())
}

/// Puts `new` below line `below`, from 1. What a command wrote leaves the
/// cursor in the last of the lines, a file in the first one.
fn put(cx: &mut compositor::Context, below: usize, new: &[String], command: bool, ranged: bool) {
    let count = lines::line_count(cx.editor);
    let above = below.saturating_sub(1);
    // where an undo and a redo leave the cursor: in the line above, or
    // after a range of more than one line in the line below it
    let back = if ranged { below.min(count - 1) } else { above };
    if new.is_empty() {
        let end = below.checked_sub(1).map(|line| (line, 0));
        if command {
            // the line was saved for an undo already: there is an undo
            // step, of nothing
            let start = (below.min(count - 1), 0);
            let after = After {
                cursor: CursorAfter::At((back, 0)),
                changed: ChangedAfter::Keep,
                marks: Some([start, start]),
            };
            lines::change(cx, None, None, |cx| {
                cx.begin_change(cx.cursor());
                lines::step_of_nothing(cx, above);
                Some(UndoLines::Ex {
                    undo: after,
                    redo: after,
                    block: ExBlock::None,
                })
            });
        }
        helix_view::doc_mut!(cx.editor).change_marks = [Some((below, 0)), end];
        let line = if command { above } else { below };
        let pos = lines::first_nonblank(cx.editor, line);
        vim::set_cursor(cx.editor, pos);
        lines::forget_column(cx.editor);
        return;
    }
    let last = below + new.len() - 1;
    // the marks begin no later than the text ended before the step
    let start = (below.min(count - 1), 0);
    lines::change(cx, None, None, |cx| {
        cx.begin_change(cx.cursor());
        lines::insert_lines(cx, below, new);
        Some(UndoLines::Ex {
            undo: After {
                cursor: CursorAfter::At((back, 0)),
                changed: ChangedAfter::At((below, 0)),
                marks: Some([start, start]),
            },
            redo: After {
                cursor: CursorAfter::At((if ranged { below } else { above }, 0)),
                changed: ChangedAfter::At((below, 0)),
                marks: Some([start, (last, 0)]),
            },
            block: ExBlock::None,
        })
    });
    let pos = lines::first_nonblank(cx.editor, if command { last } else { below });
    vim::set_cursor(cx.editor, pos);
    lines::forget_column(cx.editor);
}
