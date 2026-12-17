//! Family `persist` (tickets 63 and 35): state that survives a restart.
//!
//! One file in the vilix data directory, [`FILE_NAME`], holds what the next
//! run starts with: the registers with their type, the command and the
//! search history, the last search pattern and the last substitute pattern
//! and string, the uppercase and the numbered marks, the jumplist, and of
//! each of the last [`MAX_FILES`] files its lowercase marks, the marks
//! `"`, `^` and `.` and its changelist. It is read when the application
//! starts and written when it is closed. What is kept and what is not is
//! what Neovim 0.11.5 does with its default `shada`; the format is vilix's
//! own: JSON with a `version`.
//!
//! Everything in the file has the time it was set at. A run that ends
//! reads the file again and writes what it leaves merged with what other
//! runs wrote in the meantime ([`State::merged`]): of two things of one
//! name the newer one stays, and nothing is dropped wholesale.
//!
//! A file that cannot be read, or that a newer vilix wrote, is refused: the
//! run starts without it, says so, and leaves the file as it is.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use helix_core::{
    search::{LastPattern, Offset},
    vim_pattern::Replacement,
};
use helix_view::{
    cmdline::History,
    marks::{FileMarks, GlobalMarks, Pos, LIST_SIZE},
    register::{Content, RegisterKind},
    view::JumpEntry,
    Editor,
};
use serde::{Deserialize, Serialize};

use super::Bindings;

/// Registers the bindings of this family: it has none.
pub(super) fn register(_bindings: &mut Bindings) {}

/// The name of the state file in the data directory.
pub const FILE_NAME: &str = "state.json";

/// The version of the format this build writes, and the newest it reads.
pub const VERSION: u64 = 1;

/// For how many files marks are remembered: the `'100` of the Oracle's
/// default `shada`.
pub const MAX_FILES: usize = 100;

/// A register of more lines is not kept: the `<50` of the Oracle's default
/// `shada`.
pub const MAX_REGISTER_LINES: usize = 50;

/// A register or a history line of more bytes is not kept: the `s10` (KiB)
/// of the Oracle's default `shada`.
pub const MAX_ITEM_BYTES: usize = 10 * 1024;

/// How many lines of a history are kept: as many as a history holds.
const MAX_HISTORY: usize = 10_000;

/// The registers that are kept: the numbered and the named ones and the
/// small delete register. The others are read-only or belong to the
/// system.
const REGISTERS: &str = "0123456789abcdefghijklmnopqrstuvwxyz-";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct State {
    version: u64,
    registers: Vec<Register>,
    /// The register the unnamed register shows.
    unnamed: Option<char>,
    /// The Ex lines that were entered, oldest first.
    command_history: Vec<Line>,
    /// The search lines that were entered, oldest first.
    search_history: Vec<Line>,
    search: Option<Search>,
    substitute: Substitute,
    /// The uppercase and the numbered marks.
    marks: Vec<FileMark>,
    /// The marks of each file, the file that was left last first.
    files: Vec<File>,
    /// The jumplist, oldest first.
    jumps: Vec<Place>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Charwise,
    Linewise,
    Blockwise,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Register {
    name: char,
    kind: Kind,
    /// The screen columns of a blockwise register.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<usize>,
    text: String,
    /// When it was written. Every `time` of the file is in nanoseconds
    /// since the Unix epoch; what has none is older than what has one.
    #[serde(default)]
    time: u64,
}

/// One line of a history. A line alone, as ticket 63 wrote it, is read as
/// a line with no time.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "LineAsWritten")]
struct Line {
    line: String,
    time: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LineAsWritten {
    Alone(String),
    Timed {
        line: String,
        #[serde(default)]
        time: u64,
    },
}

impl From<LineAsWritten> for Line {
    fn from(written: LineAsWritten) -> Self {
        match written {
            LineAsWritten::Alone(line) => Line { line, time: 0 },
            LineAsWritten::Timed { line, time } => Line { line, time },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Pattern {
    pattern: String,
    magic: bool,
    #[serde(default)]
    no_smartcase: bool,
}

/// The last search pattern and where `n` goes with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Search {
    #[serde(flatten)]
    pattern: Pattern,
    forward: bool,
    #[serde(default)]
    offset_line: bool,
    #[serde(default)]
    offset_end: bool,
    #[serde(default)]
    offset_count: i64,
    #[serde(default)]
    time: u64,
}

impl Search {
    /// Whether the two are the same but for their time.
    fn same(&self, other: &Search) -> bool {
        (
            &self.pattern,
            self.forward,
            self.offset_line,
            self.offset_end,
            self.offset_count,
        ) == (
            &other.pattern,
            other.forward,
            other.offset_line,
            other.offset_end,
            other.offset_count,
        )
    }
}

/// The pattern and the string of the last `:substitute`. Its flags are not
/// kept, as the Oracle does not keep them.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Substitute {
    pattern: Option<Pattern>,
    string: Option<SubstituteString>,
    time: u64,
}

impl Substitute {
    /// Whether the two are the same but for their time.
    fn same(&self, other: &Substitute) -> bool {
        self.pattern == other.pattern && self.string == other.string
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SubstituteString {
    text: String,
    magic: bool,
}

/// A place in a file, and when it was set or left: an entry of the
/// jumplist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Place {
    file: PathBuf,
    /// The line, from 0.
    line: usize,
    /// The byte column.
    column: usize,
    #[serde(default)]
    time: u64,
}

/// An uppercase or a numbered mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileMark {
    name: char,
    #[serde(flatten)]
    place: Place,
}

/// A lowercase mark of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LocalMark {
    name: char,
    line: usize,
    column: usize,
    #[serde(default)]
    time: u64,
}

/// What is kept of one file: its marks and its changelist. A position is
/// a line, from 0, and a byte column.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    file: PathBuf,
    /// When the file was left.
    time: u64,
    /// The mark `"`: where the cursor was then.
    cursor: Option<Pos>,
    marks: Vec<LocalMark>,
    /// The mark `^`.
    last_insert: Option<Pos>,
    /// The mark `.`.
    last_change: Option<Pos>,
    /// The changelist, oldest first.
    changes: Vec<Pos>,
}

impl File {
    fn of(file: PathBuf, marks: &FileMarks) -> File {
        File {
            file,
            time: marks.time,
            cursor: marks.cursor,
            marks: marks
                .named
                .iter()
                .map(|&(name, (line, column), time)| LocalMark {
                    name,
                    line,
                    column,
                    time,
                })
                .collect(),
            last_insert: marks.last_insert,
            last_change: marks.last_change,
            changes: marks.changelist.clone(),
        }
    }

    fn marks(&self) -> FileMarks {
        FileMarks {
            time: self.time,
            cursor: self.cursor,
            named: self
                .marks
                .iter()
                .filter(|mark| mark.name.is_ascii_lowercase())
                .map(|mark| (mark.name, (mark.line, mark.column), mark.time))
                .collect(),
            last_insert: self.last_insert,
            last_change: self.last_change,
            changelist: self.changes.clone(),
            changed: [None; 2],
        }
    }
}

impl From<&LastPattern> for Pattern {
    fn from(last: &LastPattern) -> Self {
        Pattern {
            pattern: last.pattern.clone(),
            magic: last.magic,
            no_smartcase: last.no_smartcase,
        }
    }
}

impl From<Pattern> for LastPattern {
    fn from(pattern: Pattern) -> Self {
        LastPattern {
            pattern: pattern.pattern,
            magic: pattern.magic,
            no_smartcase: pattern.no_smartcase,
        }
    }
}

/// Whether a register that holds `content` is kept.
fn register_is_kept(content: &Content) -> bool {
    content.lines().len() <= MAX_REGISTER_LINES && content.text.len() <= MAX_ITEM_BYTES
}

fn history_lines(history: &History) -> Vec<Line> {
    history
        .entries()
        .iter()
        .filter(|entry| entry.line.len() <= MAX_ITEM_BYTES)
        .map(|entry| Line {
            line: entry.line.clone(),
            time: entry.time,
        })
        .collect()
}

impl State {
    /// What the run that ends leaves. `loaded` is what it started with.
    fn of(editor: &Editor, loaded: &State) -> State {
        let now = helix_view::stamp::now();
        let registers = REGISTERS
            .chars()
            .filter_map(|name| Some((name, editor.registers.stored(name)?)))
            .filter(|(_, content)| register_is_kept(content))
            .map(|(name, content)| {
                let (kind, width) = match content.kind {
                    RegisterKind::Charwise => (Kind::Charwise, None),
                    RegisterKind::Linewise => (Kind::Linewise, None),
                    RegisterKind::Blockwise { width } => (Kind::Blockwise, Some(width)),
                };
                Register {
                    name,
                    kind,
                    width,
                    text: content.text,
                    time: editor.registers.time(name),
                }
            })
            .collect::<Vec<_>>();
        let unnamed = editor
            .registers
            .unnamed()
            .filter(|unnamed| registers.iter().any(|register| register.name == *unnamed));
        // the editor does not say when a pattern became the last one: one
        // that is not what the run started with is as new as the run's end
        let search = {
            let state = editor.search.borrow();
            state.last.as_ref().map(|last| Search {
                pattern: last.into(),
                forward: state.forward,
                offset_line: state.offset.line,
                offset_end: state.offset.end,
                offset_count: state.offset.count,
                time: now,
            })
        };
        let search = search.map(|search| match &loaded.search {
            Some(was) if was.same(&search) => was.clone(),
            _ => search,
        });
        let last = &editor.ex.substitute;
        let substitute = Substitute {
            pattern: last.pattern.as_ref().map(Pattern::from),
            string: last.replacement.as_ref().map(|string| SubstituteString {
                text: string.as_str().to_string(),
                magic: string.magic(),
            }),
            time: now,
        };
        let substitute = if loaded.substitute.same(&substitute) {
            loaded.substitute.clone()
        } else {
            substitute
        };

        // the current window, or the one that was it when the windows
        // were closed
        let window = editor
            .window_places(editor.tree.focus)
            .or_else(|| editor.files.left.clone())
            .unwrap_or_default();
        // where the run ends, if that is in a file: the mark `0` and the
        // newest entry of the jumplist
        let exit = window.cursor.clone().map(|(file, (line, column))| Place {
            file,
            line,
            column,
            time: now,
        });

        let mut marks: Vec<FileMark> = editor
            .global_marks
            .iter()
            .filter_map(|(name, mark)| {
                let doc = mark.doc.and_then(|id| editor.document(id));
                let file = match doc {
                    Some(doc) => doc.path()?.to_path_buf(),
                    None => mark.path.clone()?,
                };
                let (line, column) = match doc {
                    Some(doc) => mark.pos(&doc.marks),
                    None => mark.pos_in_file(),
                };
                Some(FileMark {
                    name,
                    place: Place {
                        file,
                        line,
                        column,
                        time: mark.time,
                    },
                })
            })
            .collect();
        // the name is given when the numbered marks are put in order
        marks.extend(exit.clone().map(|place| FileMark { name: '0', place }));

        let mut files: Vec<File> = editor
            .files
            .marks
            .iter()
            .map(|(path, marks)| File::of(path.clone(), marks))
            .collect();
        for doc in editor.documents() {
            let Some(path) = doc.path() else {
                continue;
            };
            // the cursor of a window that shows the buffer, the current
            // one before the others
            let shown = editor
                .tree
                .all_views()
                .filter(|(view, _)| view.doc == doc.id())
                .filter_map(|(view, _)| editor.window_places(view.id)?.cursor);
            let cursor = window
                .cursor
                .clone()
                .into_iter()
                .chain(shown)
                .find(|(file, _)| file == path)
                .map(|(_, pos)| pos)
                .or_else(|| editor.files.closed_at.get(path).copied());
            files.retain(|file| file.file != path);
            files.push(File::of(path.to_path_buf(), &doc.marks.for_file(cursor)));
        }

        let mut jumps: Vec<Place> = window
            .jumps
            .into_iter()
            .map(|(file, (line, column), time)| Place {
                file,
                line,
                column,
                time,
            })
            .collect();
        jumps.extend(exit);

        State {
            version: VERSION,
            registers,
            unnamed,
            command_history: history_lines(&editor.cmdline_history.command),
            search_history: history_lines(&editor.cmdline_history.search),
            search,
            substitute,
            marks,
            files,
            jumps,
        }
    }

    /// Gives a new editor what the run before left.
    fn restore(self, editor: &mut Editor) {
        for register in self.registers {
            if !REGISTERS.contains(register.name) {
                continue;
            }
            let kind = match register.kind {
                Kind::Charwise => RegisterKind::Charwise,
                Kind::Linewise => RegisterKind::Linewise,
                Kind::Blockwise => RegisterKind::Blockwise {
                    width: register.width.unwrap_or_default(),
                },
            };
            editor.registers.set_at(
                register.name,
                Content::new(register.text, kind),
                register.time,
            );
        }
        if let Some(unnamed) = self.unnamed {
            if editor.registers.stored(unnamed).is_some() {
                editor.registers.point_unnamed_at(unnamed);
            }
        }
        let history = |lines: &[Line]| {
            History::of_lines(lines.iter().map(|line| (line.line.as_str(), line.time)))
        };
        editor.cmdline_history.command = history(&self.command_history);
        editor.cmdline_history.search = history(&self.search_history);
        if let Some(search) = self.search {
            let mut state = editor.search.borrow_mut();
            state.last = Some(search.pattern.into());
            state.forward = search.forward;
            state.offset = Offset {
                line: search.offset_line,
                end: search.offset_end,
                count: search.offset_count,
            };
            // nothing is highlighted until the next search command, as with
            // the `h` of the Oracle's default `shada`
            state.highlight = false;
        }
        let last = &mut editor.ex.substitute;
        last.pattern = self.substitute.pattern.map(LastPattern::from);
        last.replacement = self
            .substitute
            .string
            .map(|string| Replacement::resolved(string.text, string.magic));

        for mark in self.marks {
            if GlobalMarks::is_name(mark.name) {
                let Place {
                    file,
                    line,
                    column,
                    time,
                } = mark.place;
                editor
                    .global_marks
                    .set_in_file(mark.name, file, (line, column), time);
            }
        }
        for file in &self.files {
            editor.files.marks.insert(file.file.clone(), file.marks());
        }
        let jumps: Vec<JumpEntry> = self
            .jumps
            .iter()
            .map(|jump| {
                let pos = (jump.line, jump.column);
                match editor.document_by_path(&jump.file) {
                    Some(doc) => JumpEntry::made_at(doc, pos, jump.time),
                    None => JumpEntry::in_file(editor.files.id_of(&jump.file), pos, jump.time),
                }
            })
            .collect();
        for (view, _) in editor.tree.views_mut() {
            view.jumps.restore(jumps.clone());
        }
        // the files that are open already are files that were just opened
        let open: Vec<_> = editor
            .documents()
            .filter_map(|doc| Some((doc.id(), doc.path()?.to_path_buf())))
            .collect();
        for (id, path) in open {
            editor.file_opened(id, &path);
        }
    }

    /// What the state file holds after a run that leaves `self` wrote to a
    /// file that held `disk`, which other runs may have written since this
    /// one read `loaded` from it. Of two things of one name the one that
    /// was set last stays (`:help shada-merging` of the Oracle).
    fn merged(self, disk: State, loaded: &State) -> State {
        let ours = self;

        let mut registers = ours.registers;
        for register in disk.registers {
            match registers.iter_mut().find(|own| own.name == register.name) {
                Some(own) if own.time >= register.time => {}
                Some(own) => *own = register,
                None => registers.push(register),
            }
        }
        registers.retain(|register| REGISTERS.contains(register.name));
        registers.sort_by_key(|register| REGISTERS.find(register.name));
        // the register the unnamed one shows is the one of the run that
        // writes, if it has one
        let unnamed = ours
            .unnamed
            .or(disk.unnamed)
            .filter(|unnamed| registers.iter().any(|register| register.name == *unnamed));

        let search = match (ours.search, disk.search) {
            (Some(own), Some(other)) if other.time > own.time => Some(other),
            (own, other) => own.or(other),
        };
        let substitute = if disk.substitute.time > ours.substitute.time {
            disk.substitute
        } else {
            ours.substitute
        };

        // a mark this run started with and no longer has was deleted in it
        let deleted = |mark: &FileMark| {
            loaded.marks.contains(mark) && !ours.marks.iter().any(|own| own.name == mark.name)
        };
        let (mut numbered, mut marks): (Vec<FileMark>, Vec<FileMark>) = ours
            .marks
            .iter()
            .cloned()
            .partition(|mark| mark.name.is_ascii_digit());
        for mark in disk.marks {
            if mark.name.is_ascii_digit() {
                numbered.push(mark);
            } else if deleted(&mark) {
            } else if let Some(own) = marks.iter_mut().find(|own| own.name == mark.name) {
                if mark.place.time > own.place.time {
                    *own = mark;
                }
            } else {
                marks.push(mark);
            }
        }
        marks.retain(|mark| mark.name.is_ascii_uppercase());
        marks.sort_by_key(|mark| mark.name);
        // the numbered marks are where the last ten runs ended, the last
        // one first, no place twice (`:help shada-file-marks`)
        numbered.sort_by_key(|mark| std::cmp::Reverse(mark.place.time));
        let mut places: Vec<Place> = Vec::new();
        for mark in numbered {
            let twice =
                |place: &Place| (&place.file, place.line) == (&mark.place.file, mark.place.line);
            if !places.iter().any(twice) {
                places.push(mark.place);
            }
        }
        marks.extend(
            ('0'..='9')
                .zip(places)
                .map(|(name, place)| FileMark { name, place }),
        );

        let mut files = ours.files;
        for mut file in disk.files {
            let Some(own) = files.iter_mut().find(|own| own.file == file.file) else {
                files.push(file);
                continue;
            };
            let was = loaded.files.iter().find(|was| was.file == file.file);
            for mark in std::mem::take(&mut file.marks) {
                let deleted = was.is_some_and(|was| was.marks.contains(&mark));
                match own.marks.iter_mut().find(|other| other.name == mark.name) {
                    Some(other) if mark.time > other.time => *other = mark,
                    Some(_) => {}
                    None if deleted => {}
                    None => own.marks.push(mark),
                }
            }
            own.marks.sort_by_key(|mark| mark.name);
            if file.time > own.time {
                let marks = std::mem::take(&mut own.marks);
                *own = File { marks, ..file };
            }
        }
        files.sort_by_key(|file| std::cmp::Reverse(file.time));
        files.truncate(MAX_FILES);

        let mut jumps = ours.jumps;
        jumps.extend(disk.jumps);
        jumps.sort_by_key(|jump| jump.time);
        // an entry in the line of a later one is dropped, as in a jumplist
        let mut kept: Vec<Place> = Vec::new();
        for jump in jumps.into_iter().rev() {
            let later = |later: &Place| (&later.file, later.line) == (&jump.file, jump.line);
            if !kept.iter().any(later) {
                kept.push(jump);
            }
        }
        kept.truncate(LIST_SIZE);
        kept.reverse();

        State {
            version: VERSION,
            registers,
            unnamed,
            command_history: merged_lines(ours.command_history, disk.command_history),
            search_history: merged_lines(ours.search_history, disk.search_history),
            search,
            substitute,
            marks,
            files,
            jumps: kept,
        }
    }
}

/// The lines of two histories in the order they were entered in, each line
/// once, at the last time it was entered.
fn merged_lines(ours: Vec<Line>, theirs: Vec<Line>) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    // of two lines of one time ours is the later one
    let mut all: Vec<Line> = theirs.into_iter().chain(ours).collect();
    all.sort_by_key(|line| line.time);
    for line in all.into_iter().rev() {
        if !lines.iter().any(|later| later.line == line.line) {
            lines.push(line);
        }
    }
    lines.truncate(MAX_HISTORY);
    lines.reverse();
    lines
}

/// Why a state file is refused.
#[derive(Debug)]
enum Refused {
    Unreadable(String),
    Newer(u64),
}

/// Reads the state file `path`. `Ok(None)`: there is none.
fn read(path: &Path) -> Result<Option<State>, Refused> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Refused::Unreadable(error.to_string())),
    };
    let not_this_format = || Refused::Unreadable("it is no vilix state file".to_string());
    // the version first: what a newer vilix wrote need not be what this
    // one expects, whatever else is in it
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| not_this_format())?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .filter(|version| *version > 0)
        .ok_or_else(not_this_format)?;
    if version > VERSION {
        return Err(Refused::Newer(version));
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|_| not_this_format())
}

/// Creates the file `path` for its owner only: registers hold whatever was
/// yanked, a password as well as anything else.
fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes `state` as the state file `path`: to a file beside it first, so
/// that the file is never half written.
fn write(path: &Path, state: &State) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut partial = path.as_os_str().to_owned();
    partial.push(format!(".{}.tmp", std::process::id()));
    let partial = PathBuf::from(partial);
    let written = create_private(&partial)
        .and_then(|mut file| file.write_all(&serde_json::to_vec_pretty(state)?))
        .and_then(|()| std::fs::rename(&partial, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// The state file of a run of the application.
#[derive(Debug)]
pub struct StateFile {
    path: PathBuf,
    /// The file was refused when the run started: it is not written.
    refused: bool,
    /// What the file held when the run started.
    loaded: State,
}

impl StateFile {
    /// Reads the state file of the data directory `dir` into a new editor.
    /// A file that is not there is nothing to read. One that cannot be read
    /// or that a newer vilix wrote is refused with a message, and the
    /// editor starts as without one.
    pub fn load(dir: &Path, editor: &mut Editor) -> StateFile {
        let path = dir.join(FILE_NAME);
        let mut loaded = State::default();
        let refused = match read(&path) {
            Ok(Some(state)) => {
                loaded = state.clone();
                state.restore(editor);
                false
            }
            Ok(None) => {
                log::info!("No state file {}: starting without one", path.display());
                false
            }
            Err(refused) => {
                let why = match refused {
                    Refused::Unreadable(why) => why,
                    Refused::Newer(version) => format!(
                        "a newer vilix wrote it (format {version}, this one reads {VERSION})"
                    ),
                };
                let message = format!(
                    "State file {} is not read and will not be written: {why}",
                    path.display()
                );
                log::error!("{message}");
                editor.set_error(message);
                true
            }
        };
        StateFile {
            path,
            refused,
            loaded,
        }
    }

    /// Writes what the next run starts with. A file that was refused stays
    /// as it is.
    pub fn save(&self, editor: &Editor) {
        if self.refused {
            log::warn!(
                "State file {} was refused at start: the state of this run is not saved",
                self.path.display()
            );
            return;
        }
        // Lock a stable sibling, not the state file: rename replaces the
        // latter's inode. Never unlink the lock file while waiters may exist.
        let lock = || -> std::io::Result<std::fs::File> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut name = self.path.as_os_str().to_owned();
            name.push(".lock");
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(name)?;
            file.lock()?;
            Ok(file)
        };
        let _guard = match lock() {
            Ok(file) => file,
            Err(error) => {
                log::error!("Cannot lock state file {}: {error}", self.path.display());
                return;
            }
        };
        // what other runs wrote since this one started
        let disk = match read(&self.path) {
            Ok(disk) => disk.unwrap_or_default(),
            Err(_) => {
                log::warn!(
                    "State file {} cannot be read any more: the state of this run is not saved",
                    self.path.display()
                );
                return;
            }
        };
        let state = State::of(editor, &self.loaded).merged(disk, &self.loaded);
        if let Err(error) = write(&self.path, &state) {
            log::error!("Cannot write state file {}: {error}", self.path.display());
        }
    }
}
