//! Family `files` (ticket 26): the buffer list. The argument list is in
//! [`super::arglist`], which runs through the command lines read here.
//!
//! Here are `:buffer`, `:bnext`, `:bprevious`, `:bfirst`, `:blast`,
//! `:bdelete`, `:bwipeout`, `:ls` and the forms of them that split the
//! window, and the keys `CTRL-^`, `[b`, `]b`, `[B` and `]B`. What they do,
//! and what they say, is the Oracle's.
//!
//! The buffer list is every buffer of the editor, in the order of their
//! numbers. A buffer that is deleted is forgotten: vilix has no unlisted
//! buffers, so `:bdelete` is `:bwipeout`.
//!
//! A window that is to show another buffer leaves the one it shows
//! ([`abandon`]). With `hidden` off the changes of a buffer no other
//! window shows are in the way: `autowrite` writes them, `!` hides the
//! buffer, `confirm` asks, and otherwise the command is `E37`.

use helix_view::{doc, editor::Action, tree::Layout, view, DocumentId, Editor};

use super::{arglist, files, goto_file, windows, Bindings, Command, Cx};
use crate::{compositor, ui::PromptEvent};
use helix_view::ex::{FileJump, Retry};

const E37: &str = "E37: No write since last change (add ! to override)";
const E939: &str = "E939: Positive count required";
const INVALID_RANGE: &str = "E16: Invalid range";
const NO_RANGE: &str = "E481: No range allowed";

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("[b", "Previous buffer"),
        ("]b", "Next buffer"),
        ("[B", "First or numbered buffer"),
        ("]B", "Last or numbered buffer"),
    ]);
    for keys in ["<C-^>", "<C-6>"] {
        bindings.normal(keys, Command::new(alternate_key));
    }
    // Neovim's default mappings
    bindings.normal("]b", Command::new(|cx| counted(cx, "bnext")));
    bindings.normal("[b", Command::new(|cx| counted(cx, "bprevious")));
    bindings.normal("[B", Command::new(|cx| numbered(cx, "buffer", "brewind")));
    bindings.normal("]B", Command::new(|cx| numbered(cx, "buffer", "blast")));
}

/// Runs `line` as a key does: when the key is over, with what it says shown
/// as an Ex line shows it.
pub(super) fn run_for_key(cx: &mut Cx, line: String) {
    cx.count = None;
    cx.helix
        .callback
        .push(Box::new(move |_, cx: &mut compositor::Context| {
            run(cx, &line, PromptEvent::Validate);
        }));
}

/// A key that is `:{count}{name}`.
pub(super) fn counted(cx: &mut Cx, name: &str) {
    let line = match cx.count {
        Some(count) => format!("{count}{name}"),
        None => name.to_string(),
    };
    run_for_key(cx, line);
}

/// A key that is `:{count}{with_count}`, and `:{without}` with no count.
pub(super) fn numbered(cx: &mut Cx, with_count: &str, without: &str) {
    let line = match cx.count {
        Some(count) => format!("{count}{with_count}"),
        None => without.to_string(),
    };
    run_for_key(cx, line);
}

/// `CTRL-^`: the alternate file, and with a count the buffer of that
/// number.
fn alternate_key(cx: &mut Cx) {
    let line = match cx.count {
        Some(count) => format!("{count}alternate"),
        None => "alternate".to_string(),
    };
    run_for_key(cx, line);
}

// ----- the command line ------------------------------------------------------

/// The commands read here, by vim's names. The keys `CTRL-^`, `[A` and
/// `]A` also use the internal names `alternate` and `argument`.
const COMMANDS: &[&str] = &[
    "buffer",
    "sbuffer",
    "bnext",
    "sbnext",
    "bNext",
    "sbNext",
    "bprevious",
    "sbprevious",
    "bfirst",
    "sbfirst",
    "brewind",
    "sbrewind",
    "blast",
    "sblast",
    "bdelete",
    "bwipeout",
    "buffers",
    "files",
    "ls",
    "args",
    "next",
    "Next",
    "previous",
    "first",
    "rewind",
    "last",
];

/// A command line taken apart: `[range]name[!] arguments`.
pub(super) struct Line<'a> {
    pub range: &'a str,
    pub name: &'static str,
    pub bang: bool,
    pub arguments: &'a str,
    /// The window a command splits is split into two side by side.
    pub vertical: bool,
}

fn parse(line: &str) -> Option<Line<'_>> {
    let line = line.trim_start_matches([' ', '\t', ':']);
    let start = line.find(|c: char| c.is_ascii_alphabetic())?;
    let range = line[..start].trim();
    let rest = &line[start..];
    let letters = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let typed = &rest[..letters];
    let name = match typed {
        "alternate" => "alternate",
        "argument" => "argument",
        _ => {
            let full = super::ex::names::vim(typed)?.full;
            COMMANDS.iter().copied().find(|name| *name == full)?
        }
    };
    let rest = &rest[letters..];
    let (bang, rest) = match rest.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    Some(Line {
        range,
        name,
        bang,
        arguments: rest.trim(),
        vertical: false,
    })
}

/// Runs `line` if it is a command of the buffer list or the argument
/// list. `None` if it is another command.
pub(crate) fn run_line(
    cx: &mut compositor::Context,
    line: &str,
    event: PromptEvent,
) -> Option<anyhow::Result<()>> {
    parse(line)?;
    run(cx, line, event);
    Some(Ok(()))
}

/// Runs `line` after `:vertical`. `None` if it is no command of this
/// family that splits a window.
pub(crate) fn run_vertical(cx: &mut compositor::Context, line: &str) -> Option<()> {
    let mut parsed = parse(line).filter(|line| line.name.starts_with("sb"))?;
    parsed.vertical = true;
    finish(cx, line, parsed);
    Some(())
}

fn run(cx: &mut compositor::Context, line: &str, event: PromptEvent) {
    if event != PromptEvent::Validate {
        return;
    }
    if let Some(parsed) = parse(line) {
        finish(cx, line, parsed);
    }
}

fn finish(cx: &mut compositor::Context, line: &str, parsed: Line) {
    let vertical = parsed.vertical;
    match execute(cx, parsed) {
        Ok(()) => {}
        Err(Refused::Message(message)) => cx.editor.set_error(message),
        Err(Refused::Ask(doc)) => ask(
            cx.editor,
            doc,
            Retry::Ex {
                line: line.into(),
                vertical,
            },
        ),
    }
    cx.editor.ex.confirmed = None;
}

pub(super) fn run_file(cx: &mut compositor::Context, jump: FileJump) {
    match goto_file::execute(cx, &jump) {
        Ok(()) => {}
        Err(Refused::Message(message)) => cx.editor.set_error(message),
        Err(Refused::Ask(doc)) => ask(cx.editor, doc, Retry::File(jump)),
    }
    cx.editor.ex.confirmed = None;
}

/// The commands as entries of the command table.
pub(crate) fn listed(
    cx: &mut compositor::Context,
    name: &str,
    arguments: &str,
    event: PromptEvent,
) -> anyhow::Result<()> {
    run(cx, &format!("{name} {arguments}"), event);
    Ok(())
}

/// Why a command did not run.
pub(super) enum Refused {
    /// An error in vim's words.
    Message(String),
    /// `confirm` asks what to do with the changes of this buffer.
    Ask(DocumentId),
}

impl From<String> for Refused {
    fn from(message: String) -> Self {
        Refused::Message(message)
    }
}

impl From<&str> for Refused {
    fn from(message: &str) -> Self {
        Refused::Message(message.to_string())
    }
}

pub(super) type Outcome = Result<(), Refused>;

pub(super) fn no_arguments(arguments: &str) -> Outcome {
    if arguments.is_empty() {
        Ok(())
    } else {
        Err(format!("E488: Trailing characters: {arguments}").into())
    }
}

/// A count, as the range before a command or its argument gives it.
pub(super) fn count_of(line: &Line) -> Result<Option<usize>, Refused> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !line.arguments.is_empty() {
        if !digits(line.arguments) {
            return Err(format!("E488: Trailing characters: {}", line.arguments).into());
        }
        return match line.arguments.parse() {
            Ok(0) => Err(E939.into()),
            Ok(count) => Ok(Some(count)),
            Err(_) => Err(INVALID_RANGE.into()),
        };
    }
    if line.range.is_empty() {
        return Ok(None);
    }
    if !digits(line.range) {
        return Err(INVALID_RANGE.into());
    }
    line.range
        .parse()
        .map(Some)
        .map_err(|_| INVALID_RANGE.into())
}

fn execute(cx: &mut compositor::Context, line: Line) -> Outcome {
    let split = line.name.starts_with("sb").then_some(if line.vertical {
        Layout::Vertical
    } else {
        Layout::Horizontal
    });
    let how = Enter {
        bang: line.bang,
        split,
        edits: line.name == "alternate",
    };
    match line.name {
        "buffer" | "sbuffer" => {
            let target = match buffer_named(cx.editor, &line)? {
                Some(target) => target,
                None if split.is_some() => view!(cx.editor).doc,
                None => return Ok(()),
            };
            enter(cx, target, how)
        }
        "alternate" => {
            no_arguments(line.arguments)?;
            let target = match count_of(&line)? {
                Some(number) => numbered_buffer(cx.editor, number)
                    .ok_or(format!("E92: Buffer {number} not found"))?,
                None => files::alternate_buffer(cx.editor).ok_or("E23: No alternate file")?,
            };
            enter(cx, target, how)
        }
        "bnext" | "sbnext" => step(cx, &line, how, true),
        "bNext" | "sbNext" | "bprevious" | "sbprevious" => step(cx, &line, how, false),
        "bfirst" | "sbfirst" | "brewind" | "sbrewind" | "blast" | "sblast" => {
            no_arguments(line.arguments)?;
            let list = list(cx.editor);
            let target = if line.name.ends_with("last") {
                list.last()
            } else {
                list.first()
            };
            match target {
                Some(&target) => enter(cx, target, how),
                None => Ok(()),
            }
        }
        "bdelete" | "bwipeout" => delete(cx, &line),
        "buffers" | "files" | "ls" => {
            if !line.range.is_empty() {
                return Err(NO_RANGE.into());
            }
            show_list(cx.editor);
            Ok(())
        }
        _ => arglist::execute(cx, &line),
    }
}

// ----- the buffer list -------------------------------------------------------

/// The buffers of the buffer list, in the order of their numbers.
pub(super) fn list(editor: &Editor) -> Vec<DocumentId> {
    let cmdwin = editor.cmdwin.as_ref().map(|window| window.doc);
    // nor is the buffer of the help window in the list
    let help = editor.help.map(|window| window.doc);
    editor
        .documents()
        .map(|doc| doc.id())
        .filter(|id| Some(*id) != cmdwin && Some(*id) != help)
        .collect()
}

/// The number of a buffer.
fn number(id: DocumentId) -> usize {
    id.to_string().parse().unwrap_or(0)
}

fn numbered_buffer(editor: &Editor, number: usize) -> Option<DocumentId> {
    list(editor)
        .into_iter()
        .find(|id| self::number(*id) == number)
}

/// The name `:ls` gives a buffer, and a name finds it by.
fn name(editor: &Editor, id: DocumentId) -> Option<String> {
    let path = editor.document(id)?.relative_path()?;
    Some(path.to_string_lossy().into_owned())
}

/// The buffer `:buffer` is to show: `None` if it names none.
fn buffer_named(editor: &Editor, line: &Line) -> Result<Option<DocumentId>, Refused> {
    let argument = line.arguments;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if argument.is_empty() || digits(argument) {
        return match count_of(line)? {
            Some(number) => numbered_buffer(editor, number)
                .map(Some)
                .ok_or_else(|| format!("E86: Buffer {number} does not exist").into()),
            None => Ok(None),
        };
    }
    match argument {
        "%" => Ok(Some(view!(editor).doc)),
        "#" => files::alternate(editor)
            .filter(|id| editor.document(*id).is_some())
            .map(Some)
            .ok_or_else(|| "E23: No alternate file".into()),
        _ => named(editor, argument).map(Some),
    }
}

/// The buffer the name `typed` is of: the one of that name, or else the
/// only one whose name it is a part of. A `*` in it is any text, and `^`
/// and `$` are the start and the end of the name.
fn named(editor: &Editor, typed: &str) -> Result<DocumentId, Refused> {
    let buffers: Vec<(DocumentId, String)> = list(editor)
        .into_iter()
        .filter_map(|id| Some((id, name(editor, id)?)))
        .collect();
    if let Some((id, _)) = buffers.iter().find(|(_, name)| name == typed) {
        return Ok(*id);
    }
    let from_start = typed.starts_with('^');
    let to_end = typed.ends_with('$') && typed.len() > 1;
    let pattern = &typed[usize::from(from_start)..typed.len() - usize::from(to_end)];
    let parts: Vec<String> = pattern.split('*').map(helix_core::regex::escape).collect();
    let pattern = format!(
        "{}{}{}",
        if from_start { "^" } else { "" },
        parts.join(".*"),
        if to_end { "$" } else { "" }
    );
    let Ok(pattern) = helix_core::regex::Regex::new(&pattern) else {
        return Err(format!("E94: No matching buffer for {typed}").into());
    };
    let matches = |name: &str| pattern.is_match(name);
    let mut found = buffers.iter().filter(|(_, name)| matches(name));
    match (found.next(), found.next()) {
        (Some((id, _)), None) => Ok(*id),
        (Some(_), Some(_)) => Err(format!("E93: More than one match for {typed}").into()),
        _ => Err(format!("E94: No matching buffer for {typed}").into()),
    }
}

/// `:[N]bnext [N]` and `:[N]bprevious [N]`: N buffers on or back in the
/// list, around its ends.
fn step(cx: &mut compositor::Context, line: &Line, how: Enter, forward: bool) -> Outcome {
    let count = count_of(line)?.unwrap_or(1).max(1);
    let list = list(cx.editor);
    if list.is_empty() {
        return Ok(());
    }
    let current = view!(cx.editor).doc;
    let len = list.len();
    let at = list.iter().position(|id| *id == current).unwrap_or(0);
    let count = count % len;
    let target = if forward {
        (at + count) % len
    } else {
        (at + len - count) % len
    };
    enter(cx, list[target], how)
}

/// `:ls`: the buffers, each with its number, what it is to the current
/// window (`%` its buffer, `#` the alternate one), whether a window shows
/// it (`a`) or none (`h`), `-` or `=` if it cannot be changed or is
/// `readonly`, `+` if it has changes, its name and the line of its cursor.
fn show_list(editor: &mut Editor) {
    let current = view!(editor).doc;
    let alternate = files::alternate(editor);
    let lines: Vec<String> = list(editor)
        .into_iter()
        .filter_map(|id| {
            let doc = editor.document(id)?;
            let views: Vec<_> = editor
                .tree
                .all_views()
                .filter(|(view, _)| view.doc == id)
                .map(|(view, _)| view.id)
                .collect();
            let view = if id == current {
                Some(editor.tree.focus)
            } else {
                views
                    .first()
                    .copied()
                    .or_else(|| doc.selections().keys().next().copied())
            };
            let line = view
                .and_then(|view| doc.selections().get(&view))
                .map_or(0, |selection| {
                    doc.text()
                        .char_to_line(selection.primary().cursor(doc.text().slice(..)))
                        + 1
                });
            let name = match name(editor, id) {
                Some(name) => format!("\"{name}\""),
                None if editor
                    .quickfix
                    .window
                    .is_some_and(|window| window.doc == id) =>
                {
                    "\"[Quickfix List]\"".to_string()
                }
                None if editor
                    .locations
                    .values()
                    .any(|lists| lists.window.is_some_and(|window| window.doc == id)) =>
                {
                    "\"[Location List]\"".to_string()
                }
                None => "\"[No Name]\"".to_string(),
            };
            Some(format!(
                "{:>3} {}{}{}{} {:<30} line {}",
                number(id),
                if id == current {
                    '%'
                } else if Some(id) == alternate {
                    '#'
                } else {
                    ' '
                },
                if views.is_empty() { 'h' } else { 'a' },
                if !doc.options.values.modifiable {
                    '-'
                } else if doc.readonly {
                    '='
                } else {
                    ' '
                },
                if doc.is_modified() { '+' } else { ' ' },
                name,
                line
            ))
        })
        .collect();
    editor.set_status(lines.join("\n"));
}

// ----- showing another buffer ------------------------------------------------

/// How a command shows a buffer.
#[derive(Clone, Copy)]
pub(super) struct Enter {
    pub bang: bool,
    /// In a new window, split off this way.
    pub split: Option<Layout>,
    /// As a command that edits a file does (`CTRL-^` is `:edit #`), not as
    /// one of the buffer list.
    pub edits: bool,
}

/// What `!` does with the changes that are in the way.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Bang {
    /// The buffer is hidden with them: the commands of the buffer list.
    Hides,
    /// They are given up: the commands of the argument list.
    Discards,
}

/// The current window is about to show another buffer. Returns the buffer
/// if it is to be forgotten once the window shows another.
pub(super) fn abandon(
    cx: &mut compositor::Context,
    bang: bool,
    with_bang: Bang,
) -> Result<Option<DocumentId>, Refused> {
    let editor = &mut *cx.editor;
    if !windows::would_lose_changes(editor, editor.tree.focus) {
        return Ok(None);
    }
    let (id, has_file, readonly) = {
        let doc = doc!(editor);
        (doc.id(), doc.path().is_some(), doc.readonly)
    };
    // the answer `n` to the question of `confirm`
    if editor.ex.confirmed == Some(id) {
        return Ok(files::give_up_changes(editor)?);
    }
    if editor.options.autowrite && has_file && (bang || !readonly) {
        files::save_whole(cx, id, bang)?;
        return Ok(None);
    }
    if bang {
        return match with_bang {
            Bang::Hides => Ok(None),
            Bang::Discards => Ok(files::give_up_changes(editor)?),
        };
    }
    if editor.options.confirm {
        return Err(Refused::Ask(id));
    }
    Err(E37.into())
}

/// The current window shows the buffer `target`, or a new window does.
fn enter(cx: &mut compositor::Context, target: DocumentId, how: Enter) -> Outcome {
    let context = if how.edits {
        Context::Start
    } else {
        left(cx.editor)
    };
    if let Some(layout) = how.split {
        // the new window is a copy of the one it is split off
        let other = view!(cx.editor).doc != target;
        windows::split_with(cx.editor, target, layout, None)?;
        entered(cx.editor, other.then_some(context));
        return Ok(());
    }
    if view!(cx.editor).doc == target {
        return Ok(());
    }
    let left = abandon(cx, how.bang, Bang::Hides)?;
    cx.editor.switch(target, Action::Replace);
    files::forget(cx.editor, left);
    entered(cx.editor, Some(context));
    Ok(())
}

/// The line and the byte column of the cursor, from 0.
fn cursor(editor: &Editor) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(cursor);
    (line, text.char_to_byte(cursor) - text.line_to_byte(line))
}

/// What the mark `'` is in a window that a command made show another
/// buffer, as it was seen in the Oracle.
pub(super) enum Context {
    /// A command that edits a file (`:edit`, `CTRL-^`, `gf`): the start of
    /// the buffer.
    Start,
    /// A command of the buffer list (`:buffer`, `:bnext`): the line and the
    /// column the cursor had in the buffer the window showed before, even
    /// where the buffer shown now has no such line. If the cursor is put
    /// at that very place, the mark is the line and the column it was in
    /// the buffer before.
    Left {
        cursor: (usize, usize),
        mark: Option<(usize, usize)>,
    },
    /// A command of the argument list (`:next`, `:first`): where the cursor
    /// is put.
    Cursor,
}

/// The [`Context::Left`] of the current window: call before the command
/// shows another buffer.
pub(super) fn left(editor: &Editor) -> Context {
    let (view, doc) = helix_view::current_ref!(editor);
    Context::Left {
        cursor: cursor(editor),
        mark: view.pcmark(doc),
    }
}

/// The current window shows a buffer it did not show before. If the file
/// of the buffer was changed by something else, `autoread` reads it again,
/// unless the buffer has changes of its own; otherwise a warning says so.
///
/// In a window that showed another buffer the mark `'` is what `context`
/// says.
pub(super) fn entered(editor: &mut Editor, context: Option<Context>) {
    if let Some(context) = context {
        let here = cursor(editor);
        let (view, doc) = helix_view::current!(editor);
        let mark = match context {
            Context::Start => Some((0, 0)),
            Context::Left { cursor, mark } if cursor == here => mark,
            Context::Left { cursor, .. } => Some(cursor),
            Context::Cursor => Some(here),
        };
        if let Some(mark) = mark {
            view.jumps.set_context(doc, mark);
        }
    }
    let doc = doc!(editor);
    if !doc.changed_on_disk() {
        return;
    }
    let name = doc.path().map(files::shown).unwrap_or_default();
    if doc.is_modified() {
        editor.set_error(format!(
            "W12: Warning: File \"{name}\" has changed and the buffer was changed in Vim as well"
        ));
    } else if editor.options.autoread {
        if let Err(message) = files::reload(editor) {
            editor.set_error(message);
        }
    } else {
        editor.set_error(format!(
            "W11: Warning: File \"{name}\" has changed since editing started"
        ));
    }
}

// ----- deleting buffers ------------------------------------------------------

/// The numbers a range before `:bdelete` names.
fn range_of(editor: &Editor, range: &str) -> Result<Option<(usize, usize)>, Refused> {
    if range.is_empty() {
        return Ok(None);
    }
    let current = number(view!(editor).doc);
    let all = list(editor);
    let first = all.first().map_or(1, |id| number(*id));
    let last = all.last().map_or(1, |id| number(*id));
    if range == "%" {
        return Ok(Some((first, last)));
    }
    let address = |text: &str| -> Result<usize, Refused> {
        let text = text.trim();
        let (base, offset) = match text.find(['+', '-']) {
            Some(at) => (&text[..at], &text[at..]),
            None => (text, ""),
        };
        let base = match base.trim() {
            "." | "" => current,
            "$" => last,
            digits => digits.parse().map_err(|_| INVALID_RANGE)?,
        };
        let by = |digits: &str| -> Result<usize, Refused> {
            match digits.trim() {
                "" => Ok(1),
                digits => digits.parse().map_err(|_| INVALID_RANGE.into()),
            }
        };
        match offset.as_bytes().first() {
            Some(b'+') => Ok(base + by(&offset[1..])?),
            Some(b'-') => Ok(base.saturating_sub(by(&offset[1..])?)),
            _ => Ok(base),
        }
    };
    match range.split_once(',') {
        Some((from, to)) => Ok(Some((address(from)?, address(to)?))),
        None => {
            let one = address(range)?;
            Ok(Some((one, one)))
        }
    }
}

/// `:bdelete` and `:bwipeout`: the buffers a range, numbers or names give,
/// or the current one, are forgotten.
fn delete(cx: &mut compositor::Context, line: &Line) -> Outcome {
    let wipe = line.name == "bwipeout";
    let editor = &mut *cx.editor;
    let mut targets = Vec::new();
    let range = range_of(editor, line.range)?;
    if let Some((from, to)) = range {
        no_arguments(line.arguments)?;
        targets.extend(
            list(editor)
                .into_iter()
                .filter(|id| (from..=to).contains(&number(*id))),
        );
    } else if line.arguments.is_empty() {
        targets.push(view!(editor).doc);
    } else {
        for word in line.arguments.split_whitespace() {
            if word.bytes().all(|b| b.is_ascii_digit()) {
                let number = word.parse().unwrap_or(0);
                targets.extend(numbered_buffer(editor, number));
            } else {
                targets.push(named(editor, word)?);
            }
        }
    }
    // the only buffer, with no name and no text, stays what it is
    if let [only] = targets[..] {
        let doc = doc!(editor, &only);
        if list(editor).len() == 1 && doc.path().is_none() && doc.is_blank() && !doc.is_modified() {
            return Ok(());
        }
    }
    let one = targets.len() == 1 && range.is_none();
    let mut deleted = 0;
    for id in targets {
        let Some(doc) = cx.editor.document(id) else {
            continue;
        };
        if doc.is_modified() && !line.bang && cx.editor.ex.confirmed != Some(id) {
            if cx.editor.options.confirm {
                return Err(Refused::Ask(id));
            }
            let message = format!(
                "E89: No write since last change for buffer {} (add ! to override)",
                number(id)
            );
            if one {
                return Err(message.into());
            }
            cx.editor.set_error(message);
            continue;
        }
        forget(cx.editor, id);
        deleted += 1;
    }
    match deleted {
        0 if cx.editor.is_err() => {}
        0 if wipe => return Err("E517: No buffers were wiped out".into()),
        0 => return Err("E516: No buffers were deleted".into()),
        1 => {}
        _ if wipe => cx.editor.set_status(format!("{deleted} buffers wiped out")),
        _ => cx.editor.set_status(format!("{deleted} buffers deleted")),
    }
    Ok(())
}

/// Forgets the buffer `id`. The windows that show it close; the last
/// window there is shows the buffer it showed before instead, or else the
/// next one of the list, or a new, empty one.
fn forget(editor: &mut Editor, id: DocumentId) {
    let showing: Vec<_> = editor
        .tree
        .all_views()
        .filter(|(view, _)| view.doc == id)
        .map(|(view, _)| view.id)
        .collect();
    let others = editor.tree.all_views().any(|(view, _)| view.doc != id);
    let keep = if others {
        None
    } else if showing.contains(&editor.tree.focus) {
        Some(editor.tree.focus)
    } else {
        showing.first().copied()
    };
    for view in showing {
        if Some(view) != keep {
            editor.close(view);
        }
    }
    if let Some(view) = keep {
        editor.focus(view);
        let all = list(editor);
        let before = view!(editor)
            .docs_access_history
            .iter()
            .rev()
            .copied()
            .find(|other| *other != id && all.contains(other));
        let at = all.iter().position(|other| *other == id).unwrap_or(0);
        let next = all
            .get(at + 1)
            .or_else(|| at.checked_sub(1).and_then(|at| all.get(at)))
            .copied();
        match before.or(next) {
            Some(other) => editor.switch(other, Action::Replace),
            None => {
                editor.new_file(Action::Replace);
            }
        }
    }
    let _ = editor.close_document(id, true);
}

// ----- the question of `confirm` ---------------------------------------------

/// Asks what to do with the changes of `doc` that are in the way of the
/// command `line`.
fn ask(editor: &mut Editor, doc: DocumentId, retry: Retry) {
    let name = name(editor, doc).unwrap_or_else(|| "Untitled".to_string());
    let several = editor
        .documents()
        .any(|other| other.id() != doc && other.is_modified());
    editor.ex.confirm = Some(helix_view::ex::Confirm {
        doc,
        retry,
        rest: None,
        several,
    });
    let answers = if several {
        "[Y]es, (N)o, Save (A)ll, (D)iscard All, (C)ancel: "
    } else {
        "[Y]es, (N)o, (C)ancel: "
    };
    editor.set_status(format!("Save changes to \"{name}\"? {answers}"));
}

/// The command `line` ran and said that changes are in the way of it. With
/// `confirm`, and without a `!`, it asks what to do with them instead: the
/// commands that quit, close windows and edit files ask as those of the
/// buffer list do.
pub(crate) fn ask_for(editor: &mut Editor, line: &str, bang: bool) {
    if bang || !editor.options.confirm || editor.ex.confirm.is_some() {
        return;
    }
    if !editor.tree.contains(editor.tree.focus) {
        return;
    }
    let Some((message, _)) = editor.get_status() else {
        return;
    };
    let current = view!(editor).doc;
    let doc = if message.starts_with("E37: No write since last change") {
        Some(current)
    } else if let Some(name) = message.strip_prefix("E162: No write since last change for buffer ")
    {
        // `:qa` may already have switched to the buffer the error names.
        editor
            .documents()
            .find(|doc| doc.is_modified() && doc.display_name() == name.trim_matches('"'))
            .map(|doc| doc.id())
    } else if message.starts_with("E445: Other window contains changes") {
        let focus = editor.tree.focus;
        editor
            .tree
            .views()
            .map(|(view, _)| view)
            .find(|view| view.id != focus && windows::would_lose_changes(editor, view.id))
            .map(|view| view.doc)
    } else {
        None
    };
    if let Some(doc) = doc.filter(|doc| editor.document(*doc).is_some_and(|doc| doc.is_modified()))
    {
        editor.clear_status();
        ask(
            editor,
            doc,
            Retry::Ex {
                line: line.into(),
                vertical: false,
            },
        );
    }
}

/// Gives up the changes of the buffer `id` for the answer `n`: it is read
/// from its file again where a window shows it and the file is there, and
/// counts as written otherwise.
fn give_up(editor: &mut Editor, id: DocumentId) {
    let view = editor
        .tree
        .views()
        .find_map(|(view, _)| (view.doc == id).then_some(view.id));
    let trust_full = crate::commands::typed::doc_trust_full(editor);
    let Some(doc) = editor.documents.get_mut(&id) else {
        return;
    };
    let read = match (view, doc.path().is_some_and(|path| path.exists())) {
        (Some(view), true) => doc
            .reload(
                editor.tree.get_mut(view),
                &editor.diff_providers,
                trust_full,
            )
            .is_ok(),
        _ => false,
    };
    if !read {
        doc.reset_modified();
    }
}

/// A key typed while `confirm` waits for its answer: `y` writes the buffer
/// and runs the command, `n` runs it and gives the changes up, and `c` and
/// `<Esc>` give the command up; where several buffers have changes, `a`
/// writes them all and `d` gives the changes of all of them up. What
/// followed the command in its line runs then, whatever the answer was.
/// Returns whether the question took the key.
pub fn answer(cx: &mut compositor::Context, key: helix_view::input::KeyEvent) -> bool {
    use helix_view::keyboard::{KeyCode, KeyModifiers};
    let Some(question) = cx.editor.ex.confirm.take() else {
        return false;
    };
    cx.editor.clear_status();
    // a command of the buffer list knows the answer; any other runs again
    // with the changes written or given up
    let listed = match &question.retry {
        Retry::File(_) => true,
        Retry::Ex { line, .. } => parse(line).is_some(),
    };
    let again = |cx: &mut compositor::Context| match question.retry {
        Retry::File(jump) => run_file(cx, jump),
        Retry::Ex { line, vertical } => {
            if let Some(mut parsed) = parse(&line) {
                parsed.vertical = vertical;
                finish(cx, &line, parsed);
            } else if let Err(error) = super::ex::line::run(cx, &line, false, false) {
                cx.editor.set_error(error.to_string());
            }
        }
    };
    let changed = |editor: &Editor| -> Vec<DocumentId> {
        editor
            .documents()
            .filter(|doc| doc.is_modified())
            .map(|doc| doc.id())
            .collect()
    };
    let ctrl = key.modifiers == KeyModifiers::CONTROL;
    let mut ran = true;
    match key.code {
        KeyCode::Char('y' | 'Y') | KeyCode::Enter if !ctrl => {
            match files::save_whole(cx, question.doc, false) {
                Ok(()) => again(cx),
                Err(message) => {
                    cx.editor.set_error(message);
                    ran = false;
                }
            }
        }
        KeyCode::Char('n' | 'N') if !ctrl => {
            if listed {
                cx.editor.ex.confirmed = Some(question.doc);
            } else {
                give_up(cx.editor, question.doc);
            }
            again(cx);
        }
        KeyCode::Char('a' | 'A') if !ctrl && question.several => {
            let failed = changed(cx.editor)
                .into_iter()
                .find_map(|id| files::save_whole(cx, id, false).err());
            match failed {
                None => again(cx),
                Some(message) => {
                    cx.editor.set_error(message);
                    ran = false;
                }
            }
        }
        KeyCode::Char('d' | 'D') if !ctrl && question.several => {
            for id in changed(cx.editor) {
                give_up(cx.editor, id);
            }
            again(cx);
        }
        // `c`, `<Esc>` and any other key: the command is given up
        _ => {}
    }
    // the rest of the line: after a question the command asked in turn
    match (cx.editor.ex.confirm.as_mut(), question.rest) {
        (Some(next), rest) => next.rest = rest,
        (None, Some(rest)) if ran && cx.editor.tree.contains(cx.editor.tree.focus) => {
            if let Err(error) = super::ex::line::run(cx, &rest, false, false) {
                cx.editor.set_error(error.to_string());
            }
        }
        _ => {}
    }
    true
}
