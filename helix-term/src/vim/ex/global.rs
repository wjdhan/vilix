//! `:[range]g[lobal]/{pattern}/[cmd]`, `:g!` and `:v`, of family
//! `substitute` (ticket 22).
//!
//! The lines of the range in which a match of the pattern begins are
//! marked first ([`marked`]); then the command runs at each of them, the
//! cursor at its start, as far as the line is still there ([`resume`]). A
//! command that says an error ends it. What the commands change is one undo
//! step, and the place the cursor left is the context mark once.
//!
//! The command runs as an Ex line of its own. Where it is a `:normal`, its
//! keys are typed by the engine as ever, through the typeahead queue: the
//! `:global` waits, and goes on with its next line where the queue says
//! that the keys are over ([`Next::Resume`](crate::vim::typeahead::Next)).
//! It waits the same way for the answers a `:substitute` with the flag `c`
//! asks for.

use helix_core::{command_line::Args, search::LastPattern};
use helix_view::{
    ex::{Global, GlobalWaits, SubstituteFlags},
    info::Info,
    Editor,
};

use super::{line, lines, substitute};
use crate::{
    compositor,
    guidance::Label,
    ui::PromptEvent,
    vim::{self, jumps, marks, text, Bindings},
};

const RECURSIVE: &str = "E147: Cannot do :global recursive with a range";
const NO_PATTERN: &str = "E35: No previous regular expression";
const NO_SUBSTITUTE: &str = "E33: No previous substitute regular expression";
const LETTERS: &str = "E146: Regular expressions can't be delimited by letters";
const BACKSLASH: &str = "E10: \\ should be followed by /, ? or &";

/// Registers the bindings of this module: it has none, `:global` is an Ex
/// command.
pub(super) fn register(_bindings: &mut Bindings) {}

pub fn global(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), false);
    }
    Ok(())
}

/// `:g!` and `:v`: the command runs at the lines no match begins in.
pub fn vglobal(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        run(cx, args.first().unwrap_or_default(), true);
    }
    Ok(())
}

/// The pattern a `:global` names.
#[derive(Debug, PartialEq, Eq)]
enum Named<'a> {
    Typed(&'a str),
    /// No pattern, and `\/`: the pattern used last.
    Last,
    /// `\&`: the last substitute pattern.
    Substitute,
}

/// Reads what follows the name of `:global`: the pattern between its
/// delimiters, and the command after it.
fn read(arguments: &str) -> Result<(Named<'_>, &str), &'static str> {
    let arguments = arguments.trim_start_matches([' ', '\t']);
    let Some(first) = arguments.chars().next() else {
        return Err(NO_PATTERN);
    };
    if first == '\\' {
        let named = match arguments[1..].chars().next() {
            Some('/' | '?') => Named::Last,
            Some('&') => Named::Substitute,
            _ => return Err(BACKSLASH),
        };
        return Ok((named, &arguments[2..]));
    }
    if first.is_alphanumeric() {
        return Err(LETTERS);
    }
    let body = &arguments[first.len_utf8()..];
    let end = substitute::pattern_end(body, first);
    let command = body.get(end + first.len_utf8()..).unwrap_or_default();
    let pattern = &body[..end];
    let named = if pattern.is_empty() {
        Named::Last
    } else {
        Named::Typed(pattern)
    };
    Ok((named, command))
}

/// The kinds of command that only show the line they run at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    /// `:print`, which no command is the same as.
    Line,
    /// `:number` and `:#`.
    Numbered,
    /// `:list`.
    Listed,
}

/// Whether `command` is one that shows the line: none at all, `:p[rint]`,
/// `:P[rint]`, `:nu[mber]`, `:#` or `:l[ist]`, with nothing after it but a
/// comment.
fn shows(command: &str) -> Option<Shows> {
    let command = command.trim_start_matches([' ', '\t', ':']);
    let name = command
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(command.len());
    let (name, rest) = match command.strip_prefix('#') {
        Some(rest) => ("#", rest),
        None => command.split_at(name),
    };
    let rest = rest.trim_start_matches([' ', '\t']);
    if !(rest.is_empty() || rest.starts_with('"')) {
        return None;
    }
    let is = |full: &str, short: usize| name.len() >= short && full.starts_with(name);
    match name {
        "" => (!rest.starts_with('"')).then_some(Shows::Line),
        "#" => Some(Shows::Numbered),
        _ if is("print", 1) || is("Print", 1) => Some(Shows::Line),
        _ if is("number", 2) => Some(Shows::Numbered),
        _ if is("list", 1) => Some(Shows::Listed),
        _ => None,
    }
}

/// The lines `first..=last`, from 0, in which a match of `pattern` begins,
/// or with `invert` those in which none does.
fn marked(
    editor: &Editor,
    pattern: &helix_core::search::Pattern,
    (first, last): (usize, usize),
    invert: bool,
) -> Vec<usize> {
    let (_, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let mut matching = Vec::new();
    let mut line = first;
    while line <= last {
        let Some(found) = pattern.submatches_at(text, text.line_to_byte(line)) else {
            break;
        };
        // after the last line ending there is no line
        let at = text.byte_to_line(found.began);
        if at > last || (found.began > 0 && found.began >= text.len_bytes()) {
            break;
        }
        matching.push(at);
        line = at + 1;
    }
    if invert {
        (first..=last)
            .filter(|line| matching.binary_search(line).is_err())
            .collect()
    } else {
        matching
    }
}

fn run(cx: &mut compositor::Context, arguments: &str, invert: bool) {
    if let Err(message) = start(cx, arguments, invert) {
        cx.editor.set_error(message);
    }
}

fn start(cx: &mut compositor::Context, arguments: &str, invert: bool) -> Result<(), String> {
    let (named, command) = read(arguments)?;
    // a `:global` in the command of another one runs at the line the
    // other one is at, and takes no range of its own
    let nested = cx.editor.ex.global.is_some();
    let whole = (0, lines::line_count(cx.editor) - 1);
    let given = cx.editor.ex.range.map(|_| line::lines(cx.editor));
    if nested && given.is_some_and(|given| given != whole) {
        return Err(RECURSIVE.into());
    }
    let last = cx.editor.ex.substitute.clone();
    let pattern = match named {
        Named::Typed(pattern) => LastPattern {
            pattern: pattern.to_string(),
            magic: cx.editor.options.magic,
            no_smartcase: false,
        },
        Named::Last => cx.editor.search.borrow().last.clone().ok_or(NO_PATTERN)?,
        Named::Substitute => last.pattern.clone().ok_or(NO_SUBSTITUTE)?,
    };
    // the pattern is the last search pattern and the last substitute
    // pattern from now on
    cx.editor.ex.substitute.pattern = Some(pattern.clone());
    {
        let state = cx.editor.search.get_mut();
        state.last = Some(pattern.clone());
        state.highlight = true;
        if let Named::Typed(typed) = named {
            state.history.push(typed.to_string());
        }
    }
    vim::search::report(cx.editor);
    let compiled = substitute::compile(cx.editor, &pattern, &SubstituteFlags::default(), &last)?;
    let command = command.trim_start_matches([' ', '\t', ':']).to_string();

    if nested {
        let line = marks::cursor_pos(cx.editor).0;
        if !marked(cx.editor, &compiled, (line, line), invert).is_empty() {
            run_at(cx, &command);
        }
        return Ok(());
    }

    let found = marked(cx.editor, &compiled, given.unwrap_or(whole), invert);
    if found.is_empty() {
        let what = if invert {
            "Pattern found in every line"
        } else {
            "Pattern not found"
        };
        cx.editor.set_status(format!("{what}: {}", pattern.pattern));
        return Ok(());
    }
    run_at_lines(cx, found, command, false);
    Ok(())
}

/// Runs `command` at each of `lines`, from 0, as `:global` does at the
/// lines it marked and `:folddoopen` at the lines it found: what the
/// command changes is one undo step, and a command that types keys or
/// asks is waited for.
///
/// With `keeps_mark` the mark `'` stays where the cursor was also if the
/// cursor ends there.
pub fn run_at_lines(
    cx: &mut compositor::Context,
    found: Vec<usize>,
    command: String,
    keeps_mark: bool,
) {
    // the place the cursor leaves is the context mark, set this once
    jumps::set_pcmark(cx.editor);
    let (_, doc) = helix_view::current!(cx.editor);
    let held = std::mem::replace(&mut doc.history_held, true);
    // an undo and a redo go through what each command saved
    if !held {
        doc.save_lines();
    }
    // a command aims for the column vertical Motions aimed for before
    if cx.editor.ex.want_column.is_none() {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        let column = text::column_of(
            doc.text().slice(..),
            vim::cursor(cx.editor),
            doc.tab_width(),
        );
        cx.editor.ex.want_column = Some(column);
    }
    let doc = helix_view::doc!(cx.editor);
    let origin = {
        let text = doc.text().slice(..);
        let cursor = vim::cursor(cx.editor);
        let line = text::line_of(text, cursor);
        (line, cursor - text::line_start(text, line))
    };
    cx.editor.ex.global = Some(Global {
        doc: doc.id(),
        lines: found
            .into_iter()
            .map(|line| doc.marks.anchor((line, 0)))
            .collect(),
        before: None,
        command,
        waits: GlobalWaits::Nothing,
        held,
        shown: Vec::new(),
        substituted: false,
        origin,
        keeps_mark,
    });
    cx.editor.ex.each_line = true;
    resume(cx);
}

/// Runs the command of a `:global` where the cursor is.
fn run_at(cx: &mut compositor::Context, command: &str) {
    if let Some(shows) = shows(command) {
        let line = marks::cursor_pos(cx.editor).0;
        line::go_to_line(cx.editor, line + 1);
        let mut shown = lines::text_of(cx.editor, line, line).remove(0);
        match shows {
            Shows::Line => {}
            Shows::Numbered => shown = format!("{:>3} {shown}", line + 1),
            Shows::Listed => shown = shown.replace('\t', "^I") + "$",
        }
        if let Some(global) = cx.editor.ex.global.as_mut() {
            global.shown.push(shown);
        }
        return;
    }
    if let Err(error) = line::run(cx, command, false, false) {
        cx.editor.set_error(error.to_string());
    }
}

/// Goes on with the `:global` that runs, if what it waited for is `waited`
/// for: its command runs at the marked lines that are left, until it has
/// to wait again.
pub fn resume_after(cx: &mut compositor::Context, waited: GlobalWaits) {
    match cx.editor.ex.global.as_mut() {
        Some(global) if global.waits == waited => global.waits = GlobalWaits::Nothing,
        _ => return,
    }
    // what was waited for said an error
    if cx.editor.is_err() {
        return finish(cx);
    }
    resume(cx);
}

fn resume(cx: &mut compositor::Context) {
    loop {
        let Some(global) = cx.editor.ex.global.as_mut() else {
            return;
        };
        // the command may have left the buffer, or the last window
        let here = cx.editor.tree.try_get(cx.editor.tree.focus).is_some()
            && helix_view::doc!(cx.editor).id() == global.doc;
        let Some(anchor) = global.lines.pop_front().filter(|_| here) else {
            return finish(cx);
        };
        // a line a command deleted is left out, and one it joined to the
        // line before
        let before = global.before.replace(anchor);
        let command = global.command.clone();
        let marks = &helix_view::doc!(cx.editor).marks;
        let Some((line, _)) = marks.resolve(anchor, false) else {
            continue;
        };
        let joined = before
            .and_then(|before| marks.resolve(before, false))
            .is_some_and(|(before, _)| before == line);
        if joined {
            continue;
        }
        let start = {
            let text = helix_view::doc!(cx.editor).text().slice(..);
            text::line_start(text, line.min(text::last_line(text)))
        };
        vim::set_cursor(cx.editor, start);
        helix_view::doc_mut!(cx.editor).next_saved_lines();
        cx.editor.clear_status();
        // the column vertical Motions aim for stays what it is, and a
        // command that sets it sets it for the commands after it
        cx.editor.ex.kept_column = cx.editor.ex.want_column;
        run_at(cx, &command);
        if let Some(column) = cx.editor.ex.kept_column {
            cx.editor.ex.want_column = Some(column);
        }
        // an error ends it
        if cx.editor.is_err() {
            return finish(cx);
        }
        let waits = if cx.editor.ex.confirming.is_some() {
            GlobalWaits::Answers
        } else if !cx.editor.ex.normal.is_empty() {
            GlobalWaits::Keys
        } else {
            continue;
        };
        if let Some(global) = cx.editor.ex.global.as_mut() {
            global.waits = waits;
        }
        return;
    }
}

/// The `:global` is over: what its commands changed is one undo step, and
/// the lines they showed are shown.
fn finish(cx: &mut compositor::Context) {
    let Some(global) = cx.editor.ex.global.take() else {
        return;
    };
    cx.editor.ex.each_line = false;
    let here = cx.editor.tree.try_get(cx.editor.tree.focus).is_some()
        && helix_view::doc!(cx.editor).id() == global.doc;
    if here && global.substituted {
        let line = marks::cursor_pos(cx.editor).0;
        let pos = lines::first_nonblank(cx.editor, line);
        vim::set_cursor(cx.editor, pos);
        lines::forget_column(cx.editor);
    }
    if !global.held {
        if let Some(doc) = cx.editor.documents.get_mut(&global.doc) {
            doc.history_held = false;
        }
        let saved = cx
            .editor
            .documents
            .get_mut(&global.doc)
            .and_then(|doc| doc.take_saved_lines());
        if here {
            let mut state = vim::State {
                change_origin: Some(global.origin),
                ..Default::default()
            };
            let revision = helix_view::doc_mut!(cx.editor).get_current_revision();
            vim::commit_step(&mut state, cx.editor);
            // what one command says of its lines is not true of all: an
            // undo and a redo go through what each of them saved
            let doc = helix_view::doc_mut!(cx.editor);
            let made = doc.get_current_revision();
            if let Some(saved) = saved.filter(|_| made != revision) {
                doc.saved_steps.insert(made, saved);
            }
        }
    }
    if here && !global.keeps_mark {
        jumps::check_pcmark(cx.editor);
    }
    if cx.editor.is_err() {
        return;
    }
    match &global.shown[..] {
        [] => {}
        [line] => cx.editor.set_status(line.clone()),
        lines => {
            let rows: Vec<(&str, &str)> = lines.iter().map(|line| (line.as_str(), "")).collect();
            let title = Label::new("Lines", "줄 목록").get(cx.editor.config().info_language);
            let mut info = Info::new(title, &rows);
            info.width = info
                .width
                .min(cx.editor.tree.area().width.saturating_sub(4));
            cx.editor.show_output(info);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_global_command_is_read() {
        assert_eq!(read("/one/d"), Ok((Named::Typed("one"), "d")));
        assert_eq!(read(" #a/b#s/x/y/"), Ok((Named::Typed("a/b"), "s/x/y/")));
        assert_eq!(read("/one"), Ok((Named::Typed("one"), "")));
        assert_eq!(read("/one/"), Ok((Named::Typed("one"), "")));
        assert_eq!(read("//d"), Ok((Named::Last, "d")));
        assert_eq!(read("/"), Ok((Named::Last, "")));
        // a delimiter after a backslash or in a collection is none
        assert_eq!(read(r"/a\/[/]/d"), Ok((Named::Typed(r"a\/[/]"), "d")));
        assert_eq!(read("|one|d"), Ok((Named::Typed("one"), "d")));
        assert_eq!(read(r"\/d"), Ok((Named::Last, "d")));
        assert_eq!(read(r"\&d"), Ok((Named::Substitute, "d")));
        assert_eq!(read(r"\xd"), Err(BACKSLASH));
        assert_eq!(read("xonexd"), Err(LETTERS));
        assert_eq!(read(""), Err(NO_PATTERN));
    }

    #[test]
    fn the_commands_that_show_a_line_are_told_from_the_others() {
        assert_eq!(shows(""), Some(Shows::Line));
        assert_eq!(shows("p"), Some(Shows::Line));
        assert_eq!(shows(" :print \"x"), Some(Shows::Line));
        assert_eq!(shows("#"), Some(Shows::Numbered));
        assert_eq!(shows("nu"), Some(Shows::Numbered));
        assert_eq!(shows("l"), Some(Shows::Listed));
        assert_eq!(shows("pu"), None);
        assert_eq!(shows("n"), None);
        assert_eq!(shows("d"), None);
        assert_eq!(shows("p x"), None);
        assert_eq!(shows("\"x"), None);
    }
}
