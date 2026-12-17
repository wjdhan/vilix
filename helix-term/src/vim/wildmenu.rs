//! Command-line completion: what `<Tab>`, `<S-Tab>`, `CTRL-D`, `CTRL-A` and
//! `CTRL-L` complete on an Ex line, and the popup menu of the matches.
//!
//! What is completed depends on where the cursor is: the name of a command
//! at the begin of a command, an option after `:set`, the name of a file
//! after a command that takes one, the name of a buffer after one that takes
//! a buffer. A command inherited from Helix completes what Helix completes
//! for it. Where nothing is completed the keys are typed characters, as in
//! the Oracle.

use std::path::{Path, PathBuf};

use helix_view::options::{Opt, Value, DEFS};
use helix_view::Editor;

use super::ex::{line, names};
use crate::commands::typed;

/// Whether the cursor is in a command that shows the match of its pattern
/// while it is typed (`'incsearch'`): there `CTRL-L` is no typed character.
pub fn shows_match(before: &str) -> bool {
    let name = names::vim(line::locate(before).name).map(|name| name.full);
    matches!(name, Some("substitute" | "global" | "vglobal"))
}

/// One name the pattern in front of the cursor matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// What takes the place of the pattern on the command line.
    pub text: String,
    /// What the popup menu and the listing of `CTRL-D` show: of a file its
    /// name without the directory.
    pub shown: String,
}

impl Match {
    fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        Match {
            shown: text.clone(),
            text,
        }
    }
}

/// What is completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Names of files; `dirs` if only directories.
    Files { dirs: bool },
    /// Anything else.
    Names,
}

/// The matches of the pattern in front of the cursor.
#[derive(Debug, Clone)]
pub struct Expansion {
    /// Where on the command line the pattern begins.
    pub start: usize,
    pub kind: Kind,
    pub matches: Vec<Match>,
    /// What is in front of the pattern and belongs to every match: the
    /// `no` or `inv` of an option. `CTRL-A` inserts it with each match.
    pub prefix: &'static str,
}

/// The commands whose argument is the name of a file, by vim's name or the
/// name inherited from Helix.
const FILES: &[&str] = &[
    "edit", "write", "read", "saveas", "update", "wq", "xit", "exit", "split", "vsplit", "new",
    "vnew", "tabnew", "tabedit", "args", "next", "open",
];
/// Those whose argument is a directory.
const DIRECTORIES: &[&str] = &["cd", "change-current-directory", "push-directory"];
/// Those whose argument is the name of a buffer.
const BUFFERS: &[&str] = &["buffer", "bdelete"];
const SET: &[&str] = &["set", "setlocal", "setglobal"];

/// The end of a name that puts a file behind the others (`'suffixes'`).
const SUFFIXES: &[&str] = &[".bak", "~", ".o", ".h", ".info", ".swp", ".obj"];

/// Completes the pattern at the end of `before`, the Ex line in front of
/// the cursor. `None` where nothing is completed: the key is typed.
pub fn expand(editor: &Editor, before: &str) -> Option<Expansion> {
    let at = line::locate(before);
    let typed = &before[at.name_at..];
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if typed.chars().all(is_name) && !typed.starts_with(|c: char| c.is_ascii_digit()) {
        return Some(Expansion {
            start: at.name_at,
            kind: Kind::Names,
            matches: commands(typed),
            prefix: "",
        });
    }
    let arguments = &before[at.arguments_at..];
    // the name vim knows the command by, or the one inherited from Helix
    let name = match names::vim(at.name) {
        Some(name) => name.full,
        None => at.name,
    };
    // the argument the cursor is in begins after the last blank
    let word_at = at.arguments_at + last_word(arguments);
    let word = &before[word_at..];
    let names = |start, matches| Expansion {
        start,
        kind: Kind::Names,
        matches,
        prefix: "",
    };
    if SET.contains(&name) && arguments.starts_with([' ', '\t']) {
        let (start, prefix, matches) = options(editor, word)?;
        return Some(Expansion {
            prefix,
            ..names(word_at + start, matches)
        });
    }
    let dirs = DIRECTORIES.contains(&name);
    let takes_file = FILES.contains(&name);
    // the names of shell commands are not completed, and nothing is typed
    if takes_file && arguments.trim_start().starts_with('!') {
        return Some(names(word_at, Vec::new()));
    }
    if takes_file || dirs {
        return Some(Expansion {
            start: word_at,
            kind: Kind::Files { dirs },
            matches: files(word, dirs),
            prefix: "",
        });
    }
    if BUFFERS.contains(&name) {
        return Some(names(word_at, buffers(editor, word)));
    }
    // after a name that is no command nothing is completed, and nothing
    // is typed
    if matches!(names::find(at.name, false), names::Found::Unknown) {
        return Some(names(word_at, Vec::new()));
    }
    // what Helix completes for its command
    let command = line::command_of(&before[at.name_at..])?;
    if !arguments.starts_with([' ', '\t']) {
        return None;
    }
    let rest = &arguments[1..];
    let offset = at.arguments_at + 1;
    let completions =
        typed::complete_command_args(editor, command.signature, &command.completer, rest, offset);
    let start = completions.first()?.0.start;
    let matches = completions
        .into_iter()
        .filter(|(range, _)| range.start == start)
        .map(|(_, span)| Match::plain(span.content))
        .collect();
    Some(names(start, matches))
}

/// Where the last word of `arguments` begins: after the last blank that no
/// backslash is in front of.
fn last_word(arguments: &str) -> usize {
    let mut start = 0;
    let mut escaped = false;
    for (at, c) in arguments.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == ' ' || c == '\t' {
            start = at + 1;
        }
    }
    start
}

/// The names of the commands that begin with `typed`: vim's that are
/// built, and those inherited from Helix that an Ex line reaches under
/// their name.
fn commands(typed: &str) -> Vec<Match> {
    let vim = names::NAMES
        .iter()
        .filter(|name| names::find(name.full, false).command().is_some())
        .map(|name| name.full);
    let helix = typed::TYPABLE_COMMAND_LIST
        .iter()
        .map(|command| command.name)
        .filter(|name| !name.ends_with('!'))
        .filter(|name| line::command_of(name).is_some_and(|command| command.name == *name));
    let mut all: Vec<&str> = vim
        .chain(helix)
        .filter(|name| name.starts_with(typed))
        .collect();
    all.sort_unstable();
    all.dedup();
    all.into_iter().map(Match::plain).collect()
}

/// The matches of one argument of `:set`, where in it the pattern begins
/// and the `no` or `inv` in front of it: the names of the options, or after
/// `=` the value the option has.
fn options(editor: &Editor, word: &str) -> Option<(usize, &'static str, Vec<Match>)> {
    let name_len = word
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(word.len());
    let (name, rest) = word.split_at(name_len);
    match rest {
        "" => {}
        // nothing to complete, and nothing is typed
        "&" | "?" => return Some((0, "", Vec::new())),
        "=" | ":" | "+=" | "^=" | "-=" => {
            let opt = Opt::named(name)?;
            let value = match editor.option(opt) {
                Value::Bool(_) => return Some((word.len(), "", Vec::new())),
                Value::Number(value) => value.to_string(),
                Value::String(value) => value,
            };
            return Some((word.len(), "", vec![Match::plain(value)]));
        }
        _ => return None,
    }
    // after `no` and `inv` the name of a boolean option is completed
    let is_bool = |opt: Opt| matches!(editor.options.get(opt), Value::Bool(_));
    let prefix = ["no", "inv"]
        .into_iter()
        .find(|prefix| name.starts_with(prefix))
        .unwrap_or("");
    let typed = &name[prefix.len()..];
    let mut found: Vec<&str> = DEFS
        .iter()
        .filter(|def| prefix.is_empty() || is_bool(def.opt))
        .filter(|def| {
            def.name.starts_with(typed) || (!typed.is_empty() && def.short.starts_with(typed))
        })
        .map(|def| def.name)
        .collect();
    if prefix.is_empty() && "all".starts_with(typed) {
        found.push("all");
    }
    found.sort_unstable();
    let matches = found.into_iter().map(Match::plain).collect();
    Some((prefix.len(), prefix, matches))
}

/// The names of the buffers `typed` is in: at the begin of the name or of
/// its last part, and only if there is none such, anywhere.
fn buffers(editor: &Editor, typed: &str) -> Vec<Match> {
    let typed = unescape(typed);
    let names: Vec<String> = editor
        .documents()
        .filter_map(|doc| Some(doc.relative_path()?.display().to_string()))
        .collect();
    let tail = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
    let at_begin: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with(&typed) || tail(name).starts_with(&typed))
        .collect();
    let found = if at_begin.is_empty() {
        names.iter().filter(|name| name.contains(&typed)).collect()
    } else {
        at_begin
    };
    found
        .into_iter()
        .map(|name| Match {
            text: escape(name),
            shown: name.clone(),
        })
        .collect()
}

/// The characters of a file name that an Ex line reads as something else.
const ESCAPED: &[char] = &[' ', '\t', '#', '%', '|'];

fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if ESCAPED.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn unescape(typed: &str) -> String {
    let mut out = String::with_capacity(typed.len());
    let mut chars = typed.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(next) if c == '\\' && ESCAPED.contains(next) => {}
            _ => out.push(c),
        }
    }
    out
}

/// Whether `name` matches the wildcard pattern `pattern` (`*`, `?` and
/// `[…]`) from its begin to its end.
fn glob(pattern: &[char], name: &[char]) -> bool {
    let Some((&first, rest)) = pattern.split_first() else {
        return name.is_empty();
    };
    match first {
        '*' => (0..=name.len()).any(|skipped| glob(rest, &name[skipped..])),
        '?' => !name.is_empty() && glob(rest, &name[1..]),
        '[' => {
            let Some(close) = rest.iter().skip(1).position(|&c| c == ']') else {
                return name.first() == Some(&'[') && glob(rest, &name[1..]);
            };
            let (set, after) = rest.split_at(close + 1);
            let Some((&c, name)) = name.split_first() else {
                return false;
            };
            let (negated, set) = match set.split_first() {
                Some((&('!' | '^'), set)) => (true, set),
                _ => (false, set),
            };
            let mut inside = false;
            let mut at = 0;
            while at < set.len() {
                if at + 2 < set.len() && set[at + 1] == '-' {
                    inside |= set[at] <= c && c <= set[at + 2];
                    at += 3;
                } else {
                    inside |= set[at] == c;
                    at += 1;
                }
            }
            inside != negated && glob(&after[1..], name)
        }
        c => name.first() == Some(&c) && glob(rest, &name[1..]),
    }
}

fn has_wildcard(pattern: &str) -> bool {
    pattern.contains(['*', '?', '['])
}

/// The directory a typed one is: `~` is the home directory, and a relative
/// one is in the current directory.
fn directory(typed: &str) -> PathBuf {
    let path = helix_stdx::path::expand_tilde(Path::new(typed));
    if path.is_absolute() {
        path.into_owned()
    } else {
        helix_stdx::env::current_working_dir().join(path)
    }
}

/// The names in the directory `dir` (as typed, with its `/`) that match
/// `pattern`, each with whether it is a directory. A name that begins with
/// a dot matches only a pattern that does.
fn entries(dir: &str, pattern: &str) -> Vec<(String, bool)> {
    let pattern: Vec<char> = pattern.chars().collect();
    let hidden = pattern.first() == Some(&'.');
    let Ok(read) = std::fs::read_dir(directory(dir)) else {
        return Vec::new();
    };
    let mut found: Vec<(String, bool)> = read
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            Some((name, entry.path().is_dir()))
        })
        .collect();
    if hidden {
        found.push((".".into(), true));
        found.push(("..".into(), true));
    }
    found.retain(|(name, _)| {
        (hidden || !name.starts_with('.')) && glob(&pattern, &name.chars().collect::<Vec<_>>())
    });
    found.sort_unstable();
    found
}

/// The names of the files `typed` matches, as a pattern that anything may
/// follow: `a` matches what `a*` does. Directories end in a `/`.
fn files(typed: &str, dirs_only: bool) -> Vec<Match> {
    let typed = unescape(typed);
    let (dir, tail) = match typed.rfind('/') {
        Some(at) => typed.split_at(at + 1),
        None => ("", typed.as_str()),
    };
    // the directories a pattern in the directory part stands for
    let mut dirs = vec![String::new()];
    if has_wildcard(dir) {
        for part in dir.split_inclusive('/') {
            let name = part.trim_end_matches('/');
            dirs = dirs
                .into_iter()
                .flat_map(|dir| {
                    if has_wildcard(name) {
                        entries(&dir, name)
                            .into_iter()
                            .filter(|(_, is_dir)| *is_dir)
                            .map(|(name, _)| format!("{dir}{name}/"))
                            .collect()
                    } else {
                        vec![format!("{dir}{part}")]
                    }
                })
                .collect();
        }
    } else {
        dirs = vec![dir.to_string()];
    }
    let pattern = format!("{tail}*");
    let mut found: Vec<Match> = dirs
        .iter()
        .flat_map(|dir| {
            entries(dir, &pattern)
                .into_iter()
                .filter(|(_, is_dir)| *is_dir || !dirs_only)
                .map(move |(name, is_dir)| {
                    let slash = if is_dir { "/" } else { "" };
                    Match {
                        text: escape(&format!("{dir}{name}{slash}")),
                        shown: format!("{name}{slash}"),
                    }
                })
        })
        .collect();
    // the files of little interest come last
    found.sort_by_key(|found| SUFFIXES.iter().any(|suffix| found.text.ends_with(suffix)));
    found
}

/// The pattern that lists the directory above the one `pattern` is in:
/// `<Up>` in the popup menu of file names.
pub fn parent(pattern: &str) -> String {
    let dir = &pattern[..pattern.rfind('/').map_or(0, |at| at + 1)];
    if dir.is_empty() || dir.ends_with("../") || dir == "/" {
        return format!("{dir}../");
    }
    let above = dir[..dir.len() - 1].rfind('/').map_or(0, |at| at + 1);
    dir[..above].to_string()
}

/// The pattern that lists what `<Down>` in the popup menu of file names
/// goes into: the directory `selected`, or, where `pattern` lists a
/// directory above the current one (`../`), the one below that. `None` if
/// there is nothing to go into.
pub fn below(pattern: &str, selected: Option<&str>) -> Option<String> {
    if let Some(dir) = selected.filter(|selected| selected.ends_with('/')) {
        return Some(dir.to_string());
    }
    let dir = &pattern[..pattern.rfind('/').map_or(0, |at| at + 1)];
    let above = dir.trim_start_matches("../").is_empty();
    dir.strip_prefix("../")
        .filter(|_| above)
        .map(str::to_string)
}

/// The matches of the file pattern `pattern`, for `<Up>` and `<Down>`.
pub fn list(pattern: &str, dirs_only: bool) -> Vec<Match> {
    files(pattern, dirs_only)
}

/// What all `matches` begin with.
pub fn common(matches: &[Match]) -> String {
    let Some((first, rest)) = matches.split_first() else {
        return String::new();
    };
    let mut len = first.text.len();
    for other in rest {
        let same = first
            .text
            .char_indices()
            .zip(other.text.chars())
            .find(|((_, a), b)| a != b)
            .map_or(first.text.len().min(other.text.len()), |((at, _), _)| at);
        len = len.min(same);
    }
    first.text[..len].to_string()
}

/// The listing of `CTRL-D`: the names in columns as wide as the longest
/// and two blanks, as many as fit in `width`, filled from the top down.
pub fn listing(matches: &[Match], width: usize) -> Vec<String> {
    use helix_core::unicode::width::UnicodeWidthStr;
    if matches.is_empty() {
        return Vec::new();
    }
    let longest = matches.iter().map(|m| m.shown.width()).max().unwrap_or(0);
    let column = longest + 2;
    let columns = ((width + 2) / column).max(1);
    let rows = matches.len().div_ceil(columns);
    (0..rows)
        .map(|row| {
            let mut out = String::new();
            for at in (row..matches.len()).step_by(rows) {
                let name = &matches[at].shown;
                out.push_str(name);
                out.extend(std::iter::repeat_n(' ', column - name.width()));
            }
            out.trim_end().to_string()
        })
        .collect()
}

/// Where the popup menu is on the screen: its first column, how many
/// columns it has, and how many of them are a blank in front of the matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: usize,
    pub width: usize,
    pub blank: usize,
}

/// The fewest cells of a match the popup menu shows.
const LEAST_SHOWN: usize = 15;

/// The place of the popup menu of matches of which the widest has `widest`
/// columns, for a name in the column `name` of a screen of `columns`.
///
/// As observed in the Oracle: the matches begin in the column of the name,
/// with a blank in front and, where there is room, one behind the widest;
/// the popup menu is no narrower than 16 columns. Where the screen ends
/// before that it is cut there, and it only begins further left so that 15
/// cells of the matches are shown, or all of a narrower widest match. When a
/// match is wider than the whole screen and would be moved so, the popup
/// menu is at the left edge instead, with no blank, and leaves the last
/// column of the screen free.
pub fn place(name: usize, widest: usize, columns: usize) -> Place {
    if widest > columns && name + LEAST_SHOWN + 1 > columns {
        return Place {
            x: 0,
            width: columns.saturating_sub(1),
            blank: 0,
        };
    }
    let matches_at = name.min(columns.saturating_sub(widest.min(LEAST_SHOWN)));
    let x = matches_at.saturating_sub(1);
    let blank = matches_at - x;
    let width = (widest.max(LEAST_SHOWN - 1) + 2).min(columns.saturating_sub(x));
    Place { x, width, blank }
}

/// The popup menu of the matches: which one is selected, none standing
/// for what was typed.
#[derive(Debug, Clone)]
pub struct Menu {
    /// Where on the command line the pattern began.
    pub start: usize,
    /// The pattern as it was typed.
    pub original: String,
    pub kind: Kind,
    pub matches: Vec<Match>,
    pub selected: Option<usize>,
    /// The first match the popup menu shows.
    pub top: usize,
    pub display: Display,
    /// `<Tab>` was typed since the popup menu came: only then `<Left>` and
    /// `<Right>` select a match, as in the Oracle.
    pub by_tab: bool,
}

/// How command-line completion presents its candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Popup,
    /// Listed by CTRL-D; cycling remains active without a popup.
    Listing,
    /// File navigation found nothing below. Up can return to the parent.
    Hidden,
}

impl Menu {
    pub fn new(expansion: Expansion, original: String, last: bool) -> Self {
        let selected = if last {
            expansion.matches.len().checked_sub(1)
        } else {
            Some(0)
        };
        Menu {
            start: expansion.start,
            original,
            kind: expansion.kind,
            matches: expansion.matches,
            selected,
            top: 0,
            display: Display::Popup,
            by_tab: !last,
        }
    }

    /// What is on the command line in the place of the pattern.
    pub fn text(&self) -> &str {
        match self.selected {
            Some(at) => &self.matches[at].text,
            None => &self.original,
        }
    }

    /// The next match, or the one before: after the last one comes what
    /// was typed, then the first again.
    pub fn step(&mut self, forward: bool) {
        let last = self.matches.len() - 1;
        self.selected = match (self.selected, forward) {
            (None, true) => Some(0),
            (None, false) => Some(last),
            (Some(at), true) if at == last => None,
            (Some(0), false) => None,
            (Some(at), true) => Some(at + 1),
            (Some(at), false) => Some(at - 1),
        };
    }

    /// A match several entries on or back: as many as a popup menu of
    /// `height` lines shows, less two.
    pub fn page(&mut self, forward: bool, height: usize) {
        let last = self.matches.len() - 1;
        let step = if height > 3 {
            height - 2
        } else {
            height.saturating_sub(1).max(1)
        };
        self.selected = match (self.selected, forward) {
            (None, true) => Some(0),
            (None, false) => Some(last),
            (Some(at), true) if at == last => None,
            (Some(0), false) => None,
            (Some(at), true) => Some((at + step).min(last)),
            (Some(at), false) => Some(at.saturating_sub(step)),
        };
    }

    /// Scrolls the popup menu of `height` lines so that it shows the
    /// selected match.
    pub fn scroll(&mut self, height: usize) {
        let at = self.selected.unwrap_or(0);
        if at < self.top {
            self.top = at;
        } else if height > 0 && at >= self.top + height {
            self.top = at + 1 - height;
        }
        self.top = self.top.min(self.matches.len().saturating_sub(height));
    }
}
