//! Family `quickfix` (ticket 28): the quickfix list, the location lists
//! of the windows, the windows that show them, and the commands and keys
//! that go through them (tickets 59 and 28).
//!
//! `:vimgrep` and `:grep` make a list of the places they find, `:copen`,
//! `:cclose` and `:cwindow` show it in the quickfix window, `:cc`, `:cnext`
//! and their like go to an entry, `:colder`, `:cnewer` and `:chistory`
//! go through the ten lists made last, and `:cdo` and `:cfdo` run a
//! command at every entry or in every file. What they do, and what they
//! say, is the Oracle's.
//!
//! Every one of them has a twin whose name begins with `l` (`:lvimgrep`,
//! `:lopen`, `:lnext`, `:ldo`, …) that works on the location lists of the
//! current window. The keys `[q ]q [Q ]Q [CTRL-Q ]CTRL-Q` and
//! `[l ]l [L ]L [CTRL-L ]CTRL-L` are Neovim's default mappings to
//! `:cprevious`, `:cnext`, `:crewind`, `:clast`, `:cpfile`, `:cnfile` and
//! their twins.
//!
//! `:grep` is the searcher built into vilix in the place of the Oracle's
//! external `grepprg`: its pattern is a regular expression of that
//! searcher, and the directories it is given are searched as the global
//! search of the Leader menu searches them.
//!
//! Every command takes the [`Stack`] it works on from [`stack`], so the
//! commands of a location list are these commands on the stack of a
//! window ([`Which`]).
//!
//! The lists themselves, and how an entry follows the text of its buffer,
//! are in [`helix_view::quickfix`].

use std::path::{Path, PathBuf};

use helix_core::search::Pattern;
use helix_core::vim_pattern::PatternOptions;
use helix_core::{line_ending::LineEnding, Rope};
use helix_stdx::rope::RopeSliceExt;
use helix_view::{
    document::Mode,
    ex::{GlobalWaits, ListDo},
    input::KeyEvent,
    options::{Opt, Value},
    quickfix::{Entry, List, Stack, Which},
    tree::Layout,
    Editor, ViewId,
};

use super::{
    buffers::{self, Refused},
    files, text, Bindings, Command, Cx, Engine, Input,
};
use crate::{commands, compositor, ui::PromptEvent};

const E42: &str = "E42: No Errors";
const E553: &str = "E553: No more items";
const E380: &str = "E380: At bottom of quickfix stack";
const E381: &str = "E381: At top of quickfix stack";
const E683: &str = "E683: File name missing or invalid pattern";
const E35: &str = "E35: No previous regular expression";
const E16: &str = "E16: Invalid range";
const E37: &str = "E37: No write since last change (add ! to override)";
const E471: &str = "E471: Argument required";
const E776: &str = "E776: No location list";

/// The height of the quickfix window when none is given.
const HEIGHT: usize = 10;

const ENTER: KeyEvent = KeyEvent {
    code: helix_view::keyboard::KeyCode::Enter,
    modifiers: helix_view::keyboard::KeyModifiers::NONE,
};

/// Registers the bindings of this family: Neovim's default mappings.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("[q", "Previous quickfix entry"),
        ("]q", "Next quickfix entry"),
        ("[Q", "First quickfix entry"),
        ("]Q", "Last quickfix entry"),
        ("[<C-q>", "Previous quickfix file"),
        ("]<C-q>", "Next quickfix file"),
        ("[l", "Previous location entry"),
        ("]l", "Next location entry"),
        ("[L", "First location entry"),
        ("]L", "Last location entry"),
        ("[<C-l>", "Previous location file"),
        ("]<C-l>", "Next location file"),
    ]);
    bindings.normal("]q", Command::new(|cx| key(cx, "cnext")));
    bindings.normal("[q", Command::new(|cx| key(cx, "cprevious")));
    bindings.normal("]Q", Command::new(|cx| key(cx, "clast")));
    bindings.normal("[Q", Command::new(|cx| key(cx, "crewind")));
    bindings.normal("]<C-q>", Command::new(|cx| key(cx, "cnfile")));
    bindings.normal("[<C-q>", Command::new(|cx| key(cx, "cpfile")));
    bindings.normal("]l", Command::new(|cx| key(cx, "lnext")));
    bindings.normal("[l", Command::new(|cx| key(cx, "lprevious")));
    bindings.normal("]L", Command::new(|cx| key(cx, "llast")));
    bindings.normal("[L", Command::new(|cx| key(cx, "lrewind")));
    bindings.normal("]<C-l>", Command::new(|cx| key(cx, "lnfile")));
    bindings.normal("[<C-l>", Command::new(|cx| key(cx, "lpfile")));
}

/// A key that is `:{count}{name}`: the command runs when the key is over,
/// and says what it would say on the command line.
fn key(cx: &mut Cx, name: &str) {
    let line = match cx.count.take() {
        Some(count) => format!("{count}{name}"),
        None => name.to_string(),
    };
    cx.helix
        .callback
        .push(Box::new(move |_, cx: &mut compositor::Context| {
            if let Err(error) = super::ex::line::execute(cx, &line, false) {
                cx.editor.set_error(error.to_string());
            }
        }));
}

/// The commands read here, by vim's names.
const COMMANDS: &[&str] = &[
    "vimgrep",
    "vimgrepadd",
    "grep",
    "grepadd",
    "copen",
    "cclose",
    "cwindow",
    "cc",
    "cnext",
    "cprevious",
    "cNext",
    "cfirst",
    "crewind",
    "clast",
    "cnfile",
    "cpfile",
    "cNfile",
    "colder",
    "cnewer",
    "chistory",
    "cdo",
    "cfdo",
];

/// The commands of the location lists, each with the command of the
/// quickfix list it is the twin of.
const TWINS: &[(&str, &str)] = &[
    ("lvimgrep", "vimgrep"),
    ("lvimgrepadd", "vimgrepadd"),
    ("lgrep", "grep"),
    ("lgrepadd", "grepadd"),
    ("lopen", "copen"),
    ("lclose", "cclose"),
    ("lwindow", "cwindow"),
    ("ll", "cc"),
    ("lnext", "cnext"),
    ("lprevious", "cprevious"),
    ("lNext", "cNext"),
    ("lfirst", "cfirst"),
    ("lrewind", "crewind"),
    ("llast", "clast"),
    ("lnfile", "cnfile"),
    ("lpfile", "cpfile"),
    ("lNfile", "cNfile"),
    ("lolder", "colder"),
    ("lnewer", "cnewer"),
    ("lhistory", "chistory"),
    ("ldo", "cdo"),
    ("lfdo", "cfdo"),
];

static NO_LISTS: Stack = Stack::new();

fn stack(editor: &Editor, which: Which) -> &Stack {
    editor.lists(which).map_or(&NO_LISTS, |lists| &lists.stack)
}

fn stack_mut(editor: &mut Editor, which: Which) -> &mut Stack {
    &mut editor.lists_mut(which).stack
}

/// A command line taken apart: `[count]name[!] arguments`.
struct Line<'a> {
    count: &'a str,
    /// The command, by the name of the command of the quickfix list.
    name: &'static str,
    /// The name of the command itself: that of the twin for a command of
    /// the location lists.
    typed: &'static str,
    /// It is a command of the location lists of the current window.
    location: bool,
    bang: bool,
    arguments: &'a str,
}

fn parse(line: &str) -> Option<Line<'_>> {
    let line = line.trim_start_matches([' ', '\t', ':']);
    let start = line.find(|c: char| c.is_ascii_alphabetic())?;
    let count = line[..start].trim();
    let rest = &line[start..];
    let letters = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let full = super::ex::names::vim(&rest[..letters])?.full;
    let (typed, name, location) = match COMMANDS.iter().find(|name| **name == full) {
        Some(name) => (*name, *name, false),
        None => {
            let (twin, name) = TWINS.iter().find(|(twin, _)| *twin == full)?;
            (*twin, *name, true)
        }
    };
    let rest = &rest[letters..];
    let (bang, rest) = match rest.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    Some(Line {
        count,
        name,
        typed,
        location,
        bang,
        arguments: rest.trim(),
    })
}

/// Runs `line` if it is a command of the quickfix list or of the location
/// lists. `None` if it is another command.
pub(crate) fn run_line(
    cx: &mut compositor::Context,
    line: &str,
    event: PromptEvent,
) -> Option<anyhow::Result<()>> {
    let parsed = parse(line)?;
    if event == PromptEvent::Validate {
        if let Err(message) = execute(cx, &parsed) {
            cx.editor.set_error(message);
        }
    }
    Some(Ok(()))
}

/// The commands as entries of the command table.
pub(crate) fn listed(
    cx: &mut compositor::Context,
    name: &str,
    arguments: &str,
    event: PromptEvent,
) -> anyhow::Result<()> {
    run_line(cx, &format!("{name} {arguments}"), event).unwrap_or(Ok(()))
}

/// The number a command was given, before its name or after it.
fn count_of(line: &Line) -> Result<Option<usize>, String> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !line.arguments.is_empty() {
        if !digits(line.arguments) {
            return Err(format!("E488: Trailing characters: {}", line.arguments));
        }
        return line.arguments.parse().map(Some).map_err(|_| E16.into());
    }
    if line.count.is_empty() {
        return Ok(None);
    }
    if !digits(line.count) {
        return Err(E16.into());
    }
    line.count.parse().map(Some).map_err(|_| E16.into())
}

fn no_arguments(line: &Line) -> Result<(), String> {
    if !line.count.is_empty() {
        return Err("E481: No range allowed".into());
    }
    if line.arguments.is_empty() {
        Ok(())
    } else {
        Err(format!("E488: Trailing characters: {}", line.arguments))
    }
}

/// The lists the command `line` works on: the quickfix lists, or the
/// location lists of the current window. A window that has no location
/// list has one made by the commands that search, and for the others it
/// is `E776`, or what `:ll` and its like say or do not say instead.
fn lists_of(editor: &mut Editor, line: &Line) -> Result<Option<Which>, String> {
    if !line.location {
        return Ok(Some(Which::Quickfix));
    }
    let view = editor.tree.focus;
    let which = editor.tree.get(view).location.map(Which::Location);
    if let Some(which) = which.filter(|which| !stack(editor, *which).lists().is_empty()) {
        return Ok(Some(which));
    }
    match line.name {
        "vimgrep" | "vimgrepadd" | "grep" | "grepadd" => Ok(Some(editor.location_of(view))),
        "cc" => Err(E42.into()),
        "cclose" | "cdo" | "cfdo" => Ok(None),
        "chistory" => {
            no_arguments(line)?;
            editor.set_status("No entries");
            Ok(None)
        }
        _ => Err(E776.into()),
    }
}

fn execute(cx: &mut compositor::Context, line: &Line) -> Result<(), String> {
    let Some(which) = lists_of(cx.editor, line)? else {
        return Ok(());
    };
    match line.name {
        "vimgrep" | "vimgrepadd" => vimgrep(cx, line, which),
        "grep" | "grepadd" => grep(cx, line, which),
        "cdo" | "cfdo" => each(cx, line, which),
        "copen" => {
            let height = count_of(line)?;
            open_window(cx.editor, which, height)
        }
        "cclose" => {
            no_arguments(line)?;
            cx.editor.close_quickfix_window(which);
            Ok(())
        }
        "cwindow" => {
            let height = count_of(line)?;
            open_if_entries(cx.editor, which, height)
        }
        "colder" | "cnewer" => {
            let count = count_of(line)?.unwrap_or(1);
            let older = line.name == "colder";
            let stack = stack_mut(cx.editor, which);
            let whole = !stack.lists().is_empty() && stack.go(count, older);
            let message = stack.list().map(|_| described(stack, stack.current()));
            refresh(cx.editor, which);
            if !whole {
                return Err(if older { E380 } else { E381 }.into());
            }
            if let Some(message) = message {
                cx.editor.set_status(message);
            }
            Ok(())
        }
        "chistory" => {
            no_arguments(line)?;
            let stack = stack(cx.editor, which);
            if stack.lists().is_empty() {
                cx.editor.set_status("No entries");
                return Ok(());
            }
            let lines: Vec<String> = (0..stack.lists().len())
                .map(|index| {
                    let mark = if index == stack.current() { '>' } else { ' ' };
                    format!("{mark} {}", described(stack, index))
                })
                .collect();
            cx.editor.set_status(lines.join("\n"));
            Ok(())
        }
        name => {
            let count = count_of(line)?;
            let target = target(stack(cx.editor, which), name, count)?;
            jump(cx, which, target, line.bang)
        }
    }
}

/// What `:colder`, `:cnewer` and `:chistory` say of the list `index`.
fn described(stack: &Stack, index: usize) -> String {
    let list = &stack.lists()[index];
    format!(
        "error list {} of {}; {} errors     {}",
        index + 1,
        stack.lists().len(),
        list.entries.len(),
        list.title
    )
}

/// The entry the command `name` goes to, from 0.
fn target(stack: &Stack, name: &str, count: Option<usize>) -> Result<usize, String> {
    let list = stack
        .list()
        .filter(|list| !list.entries.is_empty())
        .ok_or(E42)?;
    let last = list.entries.len() - 1;
    let current = list.current.min(last);
    // a count of 0 is no count
    let numbered = |or: usize| match count {
        Some(count) if count > 0 => (count - 1).min(last),
        _ => or,
    };
    Ok(match name {
        "cc" => numbered(current),
        "cfirst" | "crewind" => numbered(0),
        "clast" => numbered(last),
        "cnext" => {
            if current == last {
                return Err(E553.into());
            }
            current.saturating_add(count.unwrap_or(1)).min(last)
        }
        "cprevious" | "cNext" => {
            if current == 0 {
                return Err(E553.into());
            }
            current.saturating_sub(count.unwrap_or(1))
        }
        "cnfile" => {
            let mut at = current;
            for _ in 0..count.unwrap_or(1).max(1) {
                let path = &list.entries[at].path;
                match (at..=last).find(|&index| list.entries[index].path != *path) {
                    Some(next) => at = next,
                    None if at == current => return Err(E553.into()),
                    None => break,
                }
            }
            at
        }
        "cpfile" | "cNfile" => {
            let mut at = current;
            for _ in 0..count.unwrap_or(1).max(1) {
                let path = &list.entries[at].path;
                match (0..at)
                    .rev()
                    .find(|&index| list.entries[index].path != *path)
                {
                    Some(previous) => at = previous,
                    None if at == current => return Err(E553.into()),
                    None => break,
                }
            }
            at
        }
        _ => unreachable!("a command of the quickfix list"),
    })
}

// ----- a command at every entry ----------------------------------------------

/// One address of the range of `:cdo`: a number, `.` for the current
/// entry or `$` for the last one, with `+N` and `-N` after it.
fn address(text: &str, current: usize, last: usize) -> Result<usize, String> {
    let text = text.trim();
    let digits = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (mut value, mut rest) = match text.chars().next() {
        Some('.') => (current, &text[1..]),
        Some('$') => (last, &text[1..]),
        Some('+' | '-') => (current, text),
        _ if digits > 0 => (text[..digits].parse().map_err(|_| E16)?, &text[digits..]),
        _ => return Err(E16.into()),
    };
    while let Some(sign) = rest.chars().next() {
        let after = rest[1..].trim_start();
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        let by: usize = if digits == 0 {
            1
        } else {
            after[..digits].parse().map_err(|_| E16)?
        };
        value = match sign {
            '+' => value.saturating_add(by),
            '-' => value.checked_sub(by).ok_or(E16)?,
            _ => return Err(E16.into()),
        };
        rest = after[digits..].trim_start();
    }
    Ok(value)
}

/// The range of `:cdo`, from 1: `current` is what `.` stands for and
/// `last` what `$` does. No range is every one.
fn range_of(text: &str, current: usize, last: usize) -> Result<(usize, usize), String> {
    let text = text.trim();
    let (from, to) = match text {
        "" | "%" => (1, last),
        _ => match text.split_once([',', ';']) {
            Some((from, to)) => {
                let from = if from.trim().is_empty() {
                    current
                } else {
                    address(from, current, last)?
                };
                let to = if to.trim().is_empty() {
                    current
                } else {
                    address(to, current, last)?
                };
                (from, to)
            }
            None => {
                let one = address(text, current, last)?;
                (one, one)
            }
        },
    };
    if from > last || to > last {
        return Err(E16.into());
    }
    // 0 is the first one
    Ok((from.max(1), to.max(1)))
}

/// The entries `:cdo` or, with `files`, `:cfdo` goes to: every entry, or
/// the first entry of every file.
fn stops(list: &List, files: bool) -> Vec<usize> {
    (0..list.entries.len())
        .filter(|&index| {
            !files || index == 0 || list.entries[index].path != list.entries[index - 1].path
        })
        .collect()
}

/// `:[range]cdo[!] {cmd}` and `:[range]cfdo[!] {cmd}`: goes to every
/// entry of the current list, or to the first entry of every file in it,
/// and runs the command there. What the command cannot do is said and the
/// next entry is gone to; an entry that cannot be gone to ends it.
///
/// The command runs as an Ex line of its own. Where it is a `:normal`, the
/// engine types its keys through the typeahead queue: the `:cdo` waits and
/// goes on with its next entry when the keys are over, as a `:global`
/// does ([`resume_after`]).
fn each(cx: &mut compositor::Context, line: &Line, which: Which) -> Result<(), String> {
    if line.arguments.is_empty() {
        return Err(E471.into());
    }
    let files = line.name == "cfdo";
    let (next, last) = {
        let Some(list) = stack(cx.editor, which).list() else {
            return Ok(());
        };
        let stops = stops(list, files);
        if stops.is_empty() {
            return Ok(());
        }
        let current = stops
            .iter()
            .rposition(|&index| index <= list.current)
            .map_or(1, |at| at + 1);
        range_of(line.count, current, stops.len())?
    };
    // changes the current buffer would lose are in the way from the start
    if !line.bang
        && !cx.editor.options.autowrite
        && super::windows::would_lose_changes(cx.editor, cx.editor.tree.focus)
    {
        return Err(E37.into());
    }
    cx.editor.ex.list_do = Some(ListDo {
        which,
        files,
        bang: line.bang,
        command: line.arguments.to_string(),
        next,
        last,
        begun: false,
        waits: GlobalWaits::Nothing,
        // the command of one that runs: that one goes on after this
        outer: cx.editor.ex.list_do.take().map(Box::new),
    });
    // its first entry is a jump of its own
    cx.editor.ex.keep_jumps = false;
    resume(cx);
    Ok(())
}

/// The `:cdo` that runs goes to its next entries and runs its command
/// there, until it has to wait or is over.
fn resume(cx: &mut compositor::Context) {
    loop {
        let Some(run) = cx.editor.ex.list_do.as_mut() else {
            return;
        };
        let (which, files, bang, at) = (run.which, run.files, run.bang, run.next);
        let begun = std::mem::replace(&mut run.begun, true);
        if at > run.last || cx.editor.tree.try_get(cx.editor.tree.focus).is_none() {
            // the one this was the command of goes on
            over(cx.editor);
            continue;
        }
        run.next += 1;
        let command = run.command.clone();
        // the command may have changed the list and its current entry:
        // after the first entry the next one is the one after that
        let index = stack(cx.editor, which).list().and_then(|list| {
            let stops = stops(list, files);
            if begun {
                stops.into_iter().find(|&index| index > list.current)
            } else {
                stops.get(at - 1).copied()
            }
        });
        let gone = match index {
            Some(index) => jump(cx, which, index, bang),
            None => Err(E553.into()),
        };
        if let Err(message) = gone {
            over(cx.editor);
            cx.editor.set_error(message);
            continue;
        }
        // the first entry is a jump; what follows it sets no mark `'`
        cx.editor.ex.keep_jumps = true;
        if let Err(error) = super::ex::line::run(cx, &command, false, false) {
            cx.editor.set_error(error.to_string());
        }
        let waits = if cx.editor.ex.confirming.is_some() {
            GlobalWaits::Answers
        } else if !cx.editor.ex.normal.is_empty() {
            GlobalWaits::Keys
        } else {
            continue;
        };
        if let Some(run) = cx.editor.ex.list_do.as_mut() {
            run.waits = waits;
        }
        return;
    }
}

/// The `:cdo` that runs is over.
fn over(editor: &mut Editor) {
    let outer = editor.ex.list_do.take().and_then(|run| run.outer);
    editor.ex.list_do = outer.map(|outer| *outer);
    editor.ex.keep_jumps = editor.ex.list_do.is_some();
}

/// Goes on with the `:cdo` that runs, if what it waited for is `waited`
/// for and no `:global` of its command still runs.
pub(crate) fn resume_after(cx: &mut compositor::Context, waited: GlobalWaits) {
    if cx.editor.ex.global.is_some() {
        return;
    }
    match cx.editor.ex.list_do.as_mut() {
        Some(run) if run.waits == waited => run.waits = GlobalWaits::Nothing,
        _ => return,
    }
    resume(cx);
    // one that waits for the keys of its command again is not over
    if cx.editor.ex.list_do.is_none() {
        super::jumps::check_pcmark(cx.editor);
    }
}

// ----- lists made elsewhere --------------------------------------------------

/// What becomes of the lists when a list is made of `entries` that no
/// search found (`vim::lsp_lists`).
pub(super) enum Made {
    /// It is a new list, the current one, after the one that was.
    New,
    /// It takes the place of the newest list of its title, which becomes
    /// the current list and keeps its current entry if that is among the
    /// new ones; with no such list it is a new list.
    Update,
}

/// The list titled `title` of `entries` becomes the current list of
/// `which`. Its current entry is the first one, and no entry is gone to.
pub(super) fn set_list(
    editor: &mut Editor,
    which: Which,
    title: &str,
    entries: Vec<Entry>,
    made: Made,
) {
    let stack = stack_mut(editor, which);
    let known = match made {
        Made::New => None,
        Made::Update => stack.titled(title),
    };
    match known {
        Some(index) => {
            stack.select(index);
            if let Some(list) = stack.list_mut() {
                let same = |a: &Entry, b: &Entry| {
                    a.path == b.path
                        && a.line() == b.line()
                        && a.col == b.col
                        && a.kind == b.kind
                        && a.text == b.text
                };
                let current = list
                    .entries
                    .get(list.current)
                    .and_then(|current| entries.iter().position(|entry| same(entry, current)));
                list.entries = entries;
                list.current = current.unwrap_or(0);
            }
        }
        None => stack.push(List {
            title: title.to_string(),
            entries,
            current: 0,
        }),
    }
    track(editor, which);
    refresh(editor, which);
}

/// `:copen` or `:lopen` with no height.
pub(super) fn open(editor: &mut Editor, which: Which) -> Result<(), String> {
    open_window(editor, which, None)
}

/// `:cwindow` or `:lwindow`: the window of the lists is opened, `height`
/// lines high if a height is given, if the current list has entries and
/// it is not open, and closed if the list has none.
pub(super) fn open_if_entries(
    editor: &mut Editor,
    which: Which,
    height: Option<usize>,
) -> Result<(), String> {
    let entries = stack(editor, which)
        .list()
        .is_some_and(|list| !list.entries.is_empty());
    if entries {
        if editor.quickfix_window(which).is_none() {
            open_window(editor, which, height)?;
        }
    } else {
        editor.close_quickfix_window(which);
    }
    Ok(())
}

// ----- the quickfix window ---------------------------------------------------

/// The lines of the quickfix window for the current list, and the line of
/// the current entry.
fn listing(editor: &Editor, which: Which) -> (Vec<String>, usize) {
    match stack(editor, which).list() {
        Some(list) if !list.entries.is_empty() => (
            list.entries
                .iter()
                .map(|entry| entry.shown(&files::shown(&entry.path)))
                .collect(),
            list.current,
        ),
        _ => (vec![String::new()], 0),
    }
}

/// The window of the lists, if it is open, shows the current list as it
/// is now.
fn refresh(editor: &mut Editor, which: Which) {
    if editor.quickfix_window(which).is_some() {
        let (lines, current) = listing(editor, which);
        editor.set_quickfix_lines(which, &lines, current);
    }
}

/// `:copen`: the window of the lists is opened, or gets the focus, and is
/// `height` lines high if a height is given.
fn open_window(editor: &mut Editor, which: Which, height: Option<usize>) -> Result<(), String> {
    let (lines, current) = listing(editor, which);
    if let Some(window) = editor.quickfix_window(which) {
        let here = editor.tree.traverse().any(|(id, _)| id == window.view);
        if here {
            editor.set_quickfix_lines(which, &lines, current);
            editor.focus(window.view);
            if let Some(height) = height {
                editor.tree.set_window_height(window.view, height);
                editor.windows_resized();
            }
            return Ok(());
        }
        editor.close_quickfix_window(which);
    }
    let height = height.filter(|height| *height > 0).unwrap_or(HEIGHT);
    editor.open_quickfix_window(which, &lines, current, height.min(u16::MAX.into()) as u16)
}

impl Engine {
    /// `<CR>` in the quickfix window, or in the window of location
    /// lists, goes to the entry of the line the cursor is in. Returns
    /// whether the key was that.
    pub(super) fn quickfix_key(&mut self, cx: &mut commands::Context, input: &Input) -> bool {
        if cx.editor.quickfix.window.is_none() && cx.editor.locations.is_empty() {
            return false;
        }
        let Some(which) = cx.editor.list_window(cx.editor.tree.focus) else {
            return false;
        };
        // where the cursor of the window is, for when the window is closed
        cx.editor.lists_mut(which).cursor_line = super::marks::cursor_pos(cx.editor).0;
        let Input::Key(key) = *input else {
            return false;
        };
        if cx.editor.mode != Mode::Normal {
            return false;
        }
        let enter = key == ENTER || key == crate::ctrl!('m');
        let pending = &self.state.pending;
        let idle = pending.wants_arg.is_none()
            && pending.special.is_none()
            && !pending.register_follows
            && self.state.reader.is_none()
            && pending.keys.is_empty()
            && pending.insert_keys.is_empty()
            && pending.operator.is_none();
        if !enter || !idle {
            return false;
        }
        let line = super::marks::cursor_pos(cx.editor).0;
        self.state.pending.count = None;
        cx.callback
            .push(Box::new(move |_, cx: &mut compositor::Context| {
                let has = stack(cx.editor, which)
                    .list()
                    .is_some_and(|list| line < list.entries.len());
                let result = if has {
                    jump(cx, which, line, false)
                } else {
                    Err(E42.into())
                };
                if let Err(message) = result {
                    cx.editor.set_error(message);
                }
                super::jumps::check_pcmark(cx.editor);
            }));
        true
    }
}

// ----- going to an entry -----------------------------------------------------

/// The window an entry of the lists `which`, in the file `path`, is shown
/// in becomes the current one: the current window, unless that is a
/// window that shows lists.
///
/// From the quickfix window it is the window the cursor was in before,
/// another one, or a new one above it. From the window of location lists
/// it is the window those are the lists of, a window that shows the file,
/// another one, or a new one above it; a window with no location list
/// gets the lists.
fn leave_window(editor: &mut Editor, which: Which, path: &Path) -> Result<(), String> {
    let focus = editor.tree.focus;
    if editor.list_window(focus).is_none() {
        return Ok(());
    }
    let windows: Vec<ViewId> = editor
        .tree
        .traverse()
        .map(|(id, _)| id)
        .filter(|id| editor.list_window(*id).is_none())
        .collect();
    let number = match which {
        Which::Quickfix => None,
        Which::Location(number) => Some(number),
    };
    let own = number.and_then(|number| {
        windows
            .iter()
            .copied()
            .find(|id| editor.tree.get(*id).location == Some(number))
    });
    let shows = number.and_then(|_| {
        let doc = editor.document_id_by_path(path)?;
        windows
            .iter()
            .copied()
            .find(|id| editor.tree.get(*id).doc == doc)
    });
    let other = own
        .or(shows)
        .or_else(|| editor.tree.previous().filter(|id| windows.contains(id)))
        .or_else(|| windows.first().copied());
    match other {
        Some(other) => editor.focus(other),
        None => {
            // a new window above takes what the window of the lists can
            // spare
            let height = editor.tree.window_height(focus);
            super::windows::prepare_split(editor, Layout::Horizontal, None)?;
            let sizing = editor.tree.sizing();
            let mut above = sizing;
            above.splitbelow = false;
            editor.tree.set_sizing(above, None);
            editor.new_file(helix_view::editor::Action::HorizontalSplit);
            editor.tree.set_sizing(sizing, None);
            let new = editor.tree.focus;
            editor.tree.get_mut(new).location = None;
            editor.focus(new);
            editor
                .tree
                .set_window_height(focus, height.min(HEIGHT as u16).into());
            editor.windows_resized();
        }
    }
    if let Some(number) = number {
        let view = editor.tree.focus;
        let has = editor
            .tree
            .get(view)
            .location
            .is_some_and(|own| !stack(editor, Which::Location(own)).lists().is_empty());
        if !has {
            editor.tree.get_mut(view).location = Some(number);
        }
    }
    Ok(())
}

/// Goes to the entry `index` of the current list: it becomes the current
/// entry, its buffer is shown and the cursor is put at its place.
fn jump(
    cx: &mut compositor::Context,
    which: Which,
    index: usize,
    bang: bool,
) -> Result<(), String> {
    let (entry, total) = {
        let list = stack(cx.editor, which).list().ok_or(E42)?;
        let entry = list.entries.get(index).ok_or(E42)?;
        (entry.clone(), list.entries.len())
    };
    leave_window(cx.editor, which, &entry.path)?;
    let target = match cx.editor.document_id_by_path(&entry.path) {
        Some(id) => id,
        None => cx
            .editor
            .open(&entry.path, helix_view::editor::Action::Load)
            .map_err(|_| format!("E484: Can't open file {}", files::shown(&entry.path)))?,
    };
    let same = helix_view::view!(cx.editor).doc == target;
    if same {
        super::jumps::set_pcmark(cx.editor);
    } else {
        let left = match buffers::abandon(cx, bang, buffers::Bang::Hides) {
            Ok(left) => left,
            Err(Refused::Message(message)) => return Err(message),
            Err(Refused::Ask(_)) => return Err(E37.into()),
        };
        let was = helix_view::view!(cx.editor).doc;
        cx.editor
            .switch(target, helix_view::editor::Action::Replace);
        cx.editor.ex.left_buffers.push(was);
        files::forget(cx.editor, left);
        // the buffer is entered at its start, and the jump is from there
        buffers::entered(cx.editor, Some(buffers::Context::Start));
    }
    if let Some(list) = stack_mut(cx.editor, which).list_mut() {
        list.current = index;
    }
    track(cx.editor, which);
    let (pos, column) = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        let slice = doc.text().slice(..);
        let line = entry.line().min(text::last_line(slice));
        let start = slice.line_to_byte(line);
        let end = slice.char_to_byte(text::line_end(slice, line));
        let mut byte = (start + entry.col).min(end);
        while !slice.is_char_boundary(byte) {
            byte -= 1;
        }
        let pos = slice.byte_to_char(byte);
        (pos, text::column_of(slice, pos, doc.tab_width()))
    };
    super::set_cursor(cx.editor, pos);
    super::fold::open_for(cx.editor, "quickfix");
    let column = {
        let (_, doc) = helix_view::current_ref!(cx.editor);
        let slice = doc.text().slice(..);
        text::column_of(slice, super::cursor(cx.editor), doc.tab_width()).min(column)
    };
    cx.editor.ex.kept_column = Some(column);
    {
        let scrolloff = cx.editor.options.scrolloff();
        let (view, doc) = helix_view::current!(cx.editor);
        view.ensure_cursor_in_view(doc, scrolloff);
    }
    let deleted = if entry.line_deleted() {
        " (line deleted)"
    } else {
        ""
    };
    let kind = entry
        .kind_name()
        .map_or_else(String::new, |kind| format!(" {kind}"));
    cx.editor.set_status(format!(
        "({} of {total}){deleted}{kind}: {}",
        index + 1,
        entry.text_line()
    ));
    refresh(cx.editor, which);
    Ok(())
}

/// The buffers of the files the entries are in move the lines of the
/// entries with their text from now on.
fn track(editor: &mut Editor, which: Which) {
    let entries: Vec<Entry> = stack(editor, which).entries().cloned().collect();
    for doc in editor.documents_mut() {
        let Some(path) = doc.path().map(|path| path.to_path_buf()) else {
            continue;
        };
        for entry in entries.iter().filter(|entry| entry.path == path) {
            doc.quickfix_lines.track(entry);
        }
    }
}

// ----- making a list ---------------------------------------------------------

/// The text of the file `path`: that of its buffer if it has one, as the
/// buffer may have changes, and that of the file otherwise.
pub(super) fn text_of(editor: &Editor, path: &Path) -> Option<(Rope, bool)> {
    if let Some(doc) = editor.document_by_path(path) {
        return Some((doc.text().clone(), doc.line_ending == LineEnding::Crlf));
    }
    if !path.is_file() {
        return None;
    }
    let content = std::fs::read(path).ok()?;
    // a file that is no UTF-8 is read as Latin-1, a character a byte, as
    // the Oracle falls back to it
    let content = String::from_utf8(content)
        .unwrap_or_else(|error| error.as_bytes().iter().map(|&byte| byte as char).collect());
    let crlf = content.contains("\r\n");
    Some((Rope::from(content), crlf))
}

/// The arguments of a command, taken apart at blanks; `\` before a blank
/// makes it part of an argument.
fn words(arguments: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut chars = arguments.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek().is_some_and(|next| *next == ' ') => {
                word.push(' ');
                chars.next();
            }
            ' ' | '\t' => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether one name of a path, `name`, is what `pattern` with its `*`,
/// `?` and `[...]` stands for.
fn wild_match(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| wild_match(rest, &name[skip..])),
        Some(('?', rest)) => !name.is_empty() && wild_match(rest, &name[1..]),
        Some(('[', rest)) => {
            let Some(close) = rest.iter().skip(1).position(|c| *c == ']').map(|at| at + 1) else {
                return name.first() == Some(&'[') && wild_match(rest, &name[1..]);
            };
            let Some((first, name)) = name.split_first() else {
                return false;
            };
            let (negated, set) = match rest[..close].split_first() {
                Some(('^' | '!', set)) => (true, set),
                _ => (false, &rest[..close]),
            };
            let mut inside = false;
            let mut at = 0;
            while at < set.len() {
                if at + 2 < set.len() && set[at + 1] == '-' {
                    inside |= (set[at]..=set[at + 2]).contains(first);
                    at += 3;
                } else {
                    inside |= set[at] == *first;
                    at += 1;
                }
            }
            inside != negated && wild_match(&rest[close + 1..], name)
        }
        Some((c, rest)) => name.first() == Some(c) && wild_match(rest, &name[1..]),
    }
}

fn is_wild(name: &str) -> bool {
    name.contains(['*', '?', '['])
}

/// The files under `dir` that the rest of a file pattern, `parts`, stands
/// for, in the order of their names.
fn expand_wild(dir: &Path, parts: &[&str], found: &mut Vec<PathBuf>) {
    let Some((part, rest)) = parts.split_first() else {
        if dir.is_file() {
            found.push(dir.to_path_buf());
        }
        return;
    };
    let entries = |dir: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        names.sort();
        names
    };
    if *part == "**" {
        // any number of directories, none too
        expand_wild(dir, rest, found);
        for name in entries(dir) {
            let below = dir.join(&name);
            if below.is_dir() && !name.to_string_lossy().starts_with('.') {
                expand_wild(&below, parts, found);
            }
        }
    } else if is_wild(part) {
        let pattern: Vec<char> = part.chars().collect();
        for name in entries(dir) {
            let shown = name.to_string_lossy();
            // a name that begins with a dot is matched by a dot only
            if shown.starts_with('.') && !part.starts_with('.') {
                continue;
            }
            let chars: Vec<char> = shown.chars().collect();
            if wild_match(&pattern, &chars) {
                expand_wild(&dir.join(&name), rest, found);
            }
        }
    } else {
        expand_wild(&dir.join(part), rest, found);
    }
}

/// The files the pattern `name` stands for, in the order of their names,
/// if it is one: a name with `*`, `?`, `[...]` or `**` in it.
pub(super) fn wild_files(name: &str) -> Option<Vec<PathBuf>> {
    if !is_wild(name) {
        return None;
    }
    let mut found = Vec::new();
    let expanded = helix_stdx::path::expand_tilde(PathBuf::from(name)).into_owned();
    let (root, pattern) = if expanded.is_absolute() {
        (
            PathBuf::from("/"),
            expanded.to_string_lossy()[1..].to_string(),
        )
    } else {
        (
            helix_stdx::env::current_working_dir(),
            expanded.to_string_lossy().into_owned(),
        )
    };
    let parts: Vec<&str> = pattern.split('/').filter(|part| !part.is_empty()).collect();
    expand_wild(&root, &parts, &mut found);
    Some(found)
}

/// The files the arguments `names` of `:vimgrep` stand for: `%` and `#`,
/// names, and patterns with `*`, `?`, `[...]` and `**`. A name that stands
/// for no file is in the second list.
fn files_of(editor: &Editor, names: &[String]) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut missing = Vec::new();
    for name in names {
        let mut found = Vec::new();
        if let Some(files) = wild_files(name) {
            found = files;
        } else {
            let path = files::file_name(editor, name)?;
            if editor.document_by_path(&path).is_some() || path.is_file() {
                found.push(path);
            }
        }
        if found.is_empty() {
            missing.push(name.clone());
        }
        // a file that is named twice is searched twice
        paths.extend(found);
    }
    Ok((paths, missing))
}

/// What follows the name of `:vimgrep`: the pattern, the flags `g` and
/// `j`, and the files.
struct Vimgrep<'a> {
    pattern: &'a str,
    every: bool,
    stay: bool,
    files: &'a str,
}

fn read_vimgrep(arguments: &str) -> Result<Vimgrep<'_>, String> {
    let first = arguments.chars().next().ok_or(E471)?;
    if first.is_alphanumeric() || first == '_' {
        let end = arguments.find([' ', '\t']).ok_or(E683)?;
        return Ok(Vimgrep {
            pattern: &arguments[..end],
            every: false,
            stay: false,
            files: arguments[end..].trim(),
        });
    }
    let body = &arguments[first.len_utf8()..];
    let end = super::ex::substitute::pattern_end(body, first);
    let rest = body.get(end + first.len_utf8()..).ok_or(E683)?;
    let flags = rest
        .find(|c: char| !matches!(c, 'g' | 'j' | 'f'))
        .unwrap_or(rest.len());
    if rest[..flags].contains('f') {
        return Err("E474: Invalid argument: the flag f of :vimgrep".into());
    }
    Ok(Vimgrep {
        pattern: &body[..end],
        every: rest[..flags].contains('g'),
        stay: rest[..flags].contains('j'),
        files: rest[flags..].trim(),
    })
}

/// The list a search made becomes the current list, or its entries are
/// added to the current one, and the first entry is gone to unless `stay`.
fn finish(
    cx: &mut compositor::Context,
    which: Which,
    line: &Line,
    title: String,
    entries: Vec<Entry>,
    stay: bool,
    no_match: String,
) -> Result<(), String> {
    let add = line.name.ends_with("add");
    let found = !entries.is_empty();
    let stack = stack_mut(cx.editor, which);
    match stack.list_mut().filter(|_| add) {
        Some(list) => list.entries.extend(entries),
        None => stack.push(List {
            title,
            entries,
            current: 0,
        }),
    }
    let any = stack.list().is_some_and(|list| !list.entries.is_empty());
    track(cx.editor, which);
    refresh(cx.editor, which);
    // adding nothing to a list that has entries is no failure
    let failed = if add { !any } else { !found };
    if failed {
        return Err(no_match);
    }
    if stay {
        if let Some(list) = stack_mut(cx.editor, which).list_mut() {
            list.current = 0;
        }
        refresh(cx.editor, which);
        return Ok(());
    }
    jump(cx, which, 0, line.bang)
}

/// `:vimgrep[add][!] /{pattern}/[g][j] {file} ...`
fn vimgrep(cx: &mut compositor::Context, line: &Line, which: Which) -> Result<(), String> {
    if !line.count.is_empty() {
        return Err("E481: No range allowed".into());
    }
    let read = read_vimgrep(line.arguments)?;
    if read.files.is_empty() {
        return Err(E683.into());
    }
    // no pattern is the pattern searched for last
    let typed = if read.pattern.is_empty() {
        cx.editor.search.borrow().last.clone().ok_or(E35)?.pattern
    } else {
        read.pattern.to_string()
    };
    // a `|` after the files ends the command
    let (names, rest) = match read.files.split_once('|') {
        Some((names, rest)) => (names, Some(rest.to_string())),
        None => (read.files, None),
    };
    if names.trim().is_empty() {
        return Err(E683.into());
    }
    let (paths, missing) = files_of(cx.editor, &words(names))?;
    let iskeyword = match helix_view::doc!(cx.editor).option(Opt::Iskeyword) {
        Value::String(iskeyword) => iskeyword,
        _ => unreachable!("iskeyword is a string option"),
    };
    let mut entries = Vec::new();
    for path in paths {
        let Some((rope, crlf)) = text_of(cx.editor, &path) else {
            continue;
        };
        let pattern = Pattern::new(
            &typed,
            &PatternOptions {
                // the Oracle reads the pattern of `:vimgrep` so: neither
                // `smartcase` nor `magic` being off changes it
                ignorecase: cx.editor.options.ignorecase,
                smartcase: false,
                magic: true,
                last_substitute: None,
                iskeyword: Some(&iskeyword),
                crlf,
                composing: helix_core::search::may_compose(rope.slice(..)),
            },
        )?;
        let slice = rope.slice(..);
        let mut last_line = None;
        for found in pattern.matches(slice, 0) {
            let line = slice.char_to_line(found.start);
            if !read.every && last_line == Some(line) {
                continue;
            }
            last_line = Some(line);
            let start = slice.line_to_byte(line);
            let end_line = slice.char_to_line(found.end);
            entries.push(Entry::new(
                path.clone(),
                line,
                slice.char_to_byte(found.start) - start,
                Some((
                    end_line,
                    slice.char_to_byte(found.end) - slice.line_to_byte(end_line),
                )),
                line_text(slice, line),
            ));
        }
    }
    let mut no_match = format!("E480: No match: {typed}");
    if let Some(name) = missing.first() {
        no_match = format!("Cannot open file \"{name}\"\n{no_match}");
    }
    // the title is the command with `%` and `#` in its file names read
    let command = line.arguments
        [..line.arguments.len() - rest.as_ref().map_or(0, |rest| rest.len() + 1)]
        .trim_end();
    let title = match (
        command.strip_suffix(names.trim()),
        files::expand_names(cx.editor, names.trim()),
    ) {
        (Some(before), Ok(names)) => format!(":{} {before}{names}", line.typed),
        _ => format!(":{} {command}", line.typed),
    };
    finish(cx, which, line, title, entries, read.stay, no_match)?;
    match rest {
        Some(rest) => {
            super::ex::line::run(cx, &rest, false, false).map_err(|error| error.to_string())
        }
        None => Ok(()),
    }
}

/// The text of the line `line` without its line ending.
pub(super) fn line_text(slice: helix_core::RopeSlice, line: usize) -> String {
    let start = slice.line_to_char(line);
    slice.slice(start..text::line_end(slice, line)).to_string()
}

/// The arguments of `:grep`, taken apart as a shell does: at blanks, with
/// `'...'` and `"..."` holding blanks and `\` taking the next character
/// as it is.
fn shell_words(arguments: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote = None;
    let mut chars = arguments.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some('\''), c) => word.push(c),
            (_, '\\') => match chars.next() {
                // only what the shell would take the `\` off
                Some(next) if quote.is_none() || matches!(next, '"' | '\\') => word.push(next),
                Some(next) => {
                    word.push('\\');
                    word.push(next);
                }
                None => word.push('\\'),
            },
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, ' ' | '\t') => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

/// `:grep[add][!] [-i] [-w] [-F] {pattern} [{file or directory} ...]`: the
/// searcher built into vilix looks for the regular expression in the
/// files, and in every file under the directories that the global search
/// would search. Without a file it searches the current directory.
fn grep(cx: &mut compositor::Context, line: &Line, which: Which) -> Result<(), String> {
    use grep_matcher::Matcher;
    use grep_regex::RegexMatcherBuilder;
    use grep_searcher::{sinks, BinaryDetection, SearcherBuilder};

    if !line.count.is_empty() {
        return Err("E481: No range allowed".into());
    }
    let mut builder = RegexMatcherBuilder::new();
    let mut pattern = None;
    let mut names = Vec::new();
    let mut flags = true;
    for word in shell_words(line.arguments) {
        match word.as_str() {
            "--" if flags => flags = false,
            "-i" if flags => {
                builder.case_insensitive(true);
            }
            "-w" if flags => {
                builder.word(true);
            }
            "-F" if flags => {
                builder.fixed_strings(true);
            }
            flag if flags && flag.starts_with('-') && flag.len() > 1 => {
                return Err(format!("E474: Invalid argument: {flag}"));
            }
            _ if pattern.is_none() => pattern = Some(word),
            _ => names.push(word),
        }
    }
    let pattern = pattern.ok_or(E471)?;
    let matcher = builder
        .build(&pattern)
        .map_err(|error| format!("E682: Invalid search pattern or delimiter: {error}"))?;
    if names.is_empty() {
        names.push(".".into());
    }

    let config = cx.editor.config();
    let picker = &config.file_picker;
    let mut paths: Vec<PathBuf> = Vec::new();
    for name in &names {
        let path = files::file_name(cx.editor, name)?;
        if path.is_dir() {
            let walk = ignore::WalkBuilder::new(&path)
                .hidden(picker.hidden)
                .parents(picker.parents)
                .ignore(picker.ignore)
                .follow_links(picker.follow_symlinks)
                .git_ignore(picker.git_ignore)
                .git_global(picker.git_global)
                .git_exclude(picker.git_exclude)
                .max_depth(picker.max_depth)
                .sort_by_file_name(|a, b| a.cmp(b))
                .add_custom_ignore_filename(helix_loader::config_dir().join("ignore"))
                .add_custom_ignore_filename(".vilix/ignore")
                .build();
            for entry in walk.flatten() {
                if entry.path().is_file() {
                    paths.push(entry.path().to_path_buf());
                }
            }
        } else {
            paths.push(path);
        }
    }
    drop(config);

    let mut searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::quit(b'\x00'))
        .build();
    let mut entries = Vec::new();
    for path in paths {
        let mut sink = sinks::UTF8(|number, content| {
            let shown = content.trim_end_matches(['\n', '\r']);
            let mut at = 0;
            while let Ok(Some(found)) = matcher.find_at(shown.as_bytes(), at) {
                entries.push(Entry::new(
                    path.clone(),
                    number as usize - 1,
                    found.start(),
                    None,
                    shown.to_string(),
                ));
                if found.end() >= shown.len() {
                    break;
                }
                at = found.end().max(found.start() + 1);
            }
            Ok(true)
        });
        // the buffer of a file may have changes the file does not have
        let result = match cx.editor.document_by_path(&path) {
            Some(doc) => {
                let text = doc.text().to_string();
                searcher.search_slice(&matcher, text.as_bytes(), &mut sink)
            }
            None => searcher.search_path(&matcher, &path, &mut sink),
        };
        if let Err(error) = result {
            log::info!("grep: {}: {error}", path.display());
        }
    }
    let no_match = format!("E480: No match: {pattern}");
    let arguments = files::expand_names(cx.editor, line.arguments);
    let arguments = arguments.as_deref().unwrap_or(line.arguments);
    let title = format!(":{} {arguments}", line.typed);
    finish(cx, which, line, title, entries, line.bang, no_match)
}
