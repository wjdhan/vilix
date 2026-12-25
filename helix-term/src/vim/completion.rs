//! Family `completion` (ticket 31): Insert-mode completion.
//!
//! - `CTRL-N` and `CTRL-P` complete the keyword in front of the cursor with
//!   the words of the open buffers, in the order of the Oracle's `complete`
//!   (`.,w,b,u`): the current buffer from the cursor on, the buffers of the
//!   other windows of the tab page, then every other buffer.
//! - The first press puts the first match in the text (the last one for
//!   `CTRL-P`); further presses go through the matches and back to what was
//!   typed.
//! - While a completion is going on: `CTRL-Y` accepts, `CTRL-E` puts back
//!   what was typed, `<Up>` `<Down>` `<PageUp>` `<PageDown>` select a match
//!   of the popup menu without putting it in the text, `<CR>` puts in the
//!   match selected so. Every other key ends the completion with the text
//!   as it is and then does what it does in Insert mode.
//! - `<BS>` and `CTRL-H` delete one character and leave the matches that
//!   begin with the text that is left; shorter than what the matches were
//!   found for, the text is looked for again. Where the text is no match
//!   that was put in whole (after `<Up>` and its like, after `<BS>`, back
//!   at what was typed), a character of a keyword is added to the text and
//!   leaves the matches that begin with it, and `CTRL-L` adds the next
//!   character of the current match so.
//!
//! - `CTRL-X` begins the sub-mode that names what to complete with:
//!   `CTRL-N` and `CTRL-P` the words of the current buffer, `CTRL-L` whole
//!   lines, `CTRL-F` file names (a `$NAME` they begin with is the value of
//!   that environment variable), `CTRL-O` what the language server offers,
//!   as words. `CTRL-U` opens the menu of the language server instead, as
//!   it comes by itself with `auto-completion`: its items are put in with
//!   the edits and placeholders the server gives them.
//!   The key again goes to the next match (`CTRL-L` to the one before).
//!   `CTRL-X CTRL-N`, `CTRL-X CTRL-P` and `CTRL-X CTRL-L` after a match
//!   go on with what follows that match where it was found; `CTRL-X
//!   CTRL-X` does not. `CTRL-X CTRL-E` and `CTRL-X CTRL-Y` scroll the
//!   window, `CTRL-X CTRL-Z` ends the completion. Any other key leaves the
//!   sub-mode and is a key of Insert mode.
//! - `CTRL-R {register}` is typed as in Insert mode: the text of the
//!   register ends the sub-mode and the completion as typed text does, and
//!   a register that holds nothing leaves both as they are.
//!
//! The popup menu is there with two matches or more, as with the Oracle's
//! `completeopt` (`menu,popup`).

use crate::guidance::Label;
use std::collections::HashSet;

use helix_core::{syntax::config::LanguageServerFeature, RopeSlice};
use helix_lsp::lsp;
use helix_view::{
    info::Info,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    Document, DocumentId, Editor,
};

use super::{abbrev, insert, misc, scroll, typeahead::Input, Bindings, Command, Cx};

/// The lines the popup menu shows at most.
const MENU_ROOM: usize = 10;

/// How long the language server has to answer `CTRL-X CTRL-O`.
const OMNI_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

const NO_SERVER: &str = "E764: Option 'omnifunc' is not set";
/// What the Oracle says of `CTRL-X CTRL-U` with no function to complete
/// with; here the menu of the language server is what it completes with.
const NO_MENU: &str = "E764: Option 'completefunc' is not set";
const MENU_DOC: Label = Label::new(
    "Language server menu (edits, snippets)",
    "언어 서버 메뉴(편집, 스니펫)",
);

/// What a completion completes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// `CTRL-N` and `CTRL-P`: the words of the open buffers.
    Words,
    /// `CTRL-X CTRL-N` and `CTRL-X CTRL-P`: the words of the current buffer.
    Local,
    /// Current-buffer portion of include completion (no external traversal).
    Include,
    /// Known Ex names, not arbitrary command-line arguments.
    Commands,
    /// `CTRL-X CTRL-L`: whole lines.
    Lines,
    /// `CTRL-X CTRL-F`: file names.
    Files,
    /// `CTRL-X CTRL-O`: what the language server offers.
    Omni,
}

/// The sub-mode `CTRL-X` begins.
#[derive(Debug)]
pub enum CtrlX {
    /// The key that names what to complete with is awaited. After a
    /// completion that found matches, here is what it left in the text:
    /// the same completion again goes on with what follows that.
    Pending(Option<Accepted>),
    /// After `CTRL-X CTRL-E` and `CTRL-X CTRL-Y`: `CTRL-E` and `CTRL-Y`
    /// scroll on.
    Scroll,
    /// After `CTRL-X CTRL-O` with no language server: the keys that would
    /// ask again find nothing again.
    NoOmni,
}

/// The implemented CTRL-X sources. Dispatch and discovery use the same
/// selectors; recognized but unavailable sources are handled as misses below.
const SOURCES: &[(Kind, &[KeyEvent], Label)] = &[
    (
        Kind::Local,
        &[ctrl('n')],
        Label::new("Next local word", "현재 버퍼의 다음 단어"),
    ),
    (
        Kind::Local,
        &[ctrl('p')],
        Label::new("Previous local word", "현재 버퍼의 이전 단어"),
    ),
    (
        Kind::Lines,
        &[ctrl('l')],
        Label::new("Whole lines", "줄 전체"),
    ),
    (
        Kind::Files,
        &[ctrl('f')],
        Label::new("File names", "파일 이름"),
    ),
    (
        Kind::Include,
        &[ctrl('i'), crate::key!(Tab)],
        Label::new("Include words (current buffer)", "식별자 완성(현재 버퍼만)"),
    ),
    (
        Kind::Commands,
        &[ctrl('v')],
        Label::new("Ex command names", "Ex 명령 이름"),
    ),
    (
        Kind::Omni,
        &[ctrl('o')],
        Label::new("Language server completion", "언어 서버 자동 완성"),
    ),
];

const SCROLL: &[(KeyEvent, bool, Label)] = &[
    (
        ctrl('e'),
        true,
        Label::new("Scroll down one line", "한 줄 아래로 스크롤"),
    ),
    (
        ctrl('y'),
        false,
        Label::new("Scroll up one line", "한 줄 위로 스크롤"),
    ),
];

impl CtrlX {
    pub(super) fn choices(
        &self,
        editor: &Editor,
        shadowed: &[KeyEvent],
    ) -> Vec<(String, &'static str)> {
        let mut rows = Vec::new();
        let language = editor.config().info_language;
        let mut add = |keys: &[KeyEvent], doc: Label| {
            let shown: Vec<_> = keys
                .iter()
                .filter(|k| !shadowed.contains(&super::mapping::mapping_key(**k)))
                .map(super::keys::display)
                .collect();
            if !shown.is_empty() {
                rows.push((shown.join(", "), doc.get(language)));
            }
        };
        if matches!(self, Self::NoOmni) {
            return rows;
        }
        if matches!(self, Self::Pending(_)) {
            for &(kind, keys, doc) in SOURCES {
                if kind != Kind::Omni || has_server(editor) {
                    add(keys, doc);
                }
            }
            if has_server(editor) {
                add(&[ctrl('u')], MENU_DOC);
            }
            add(
                &[ctrl('x')],
                Label::new("Restart selection", "선택 다시 시작"),
            );
            add(&[ctrl('z')], Label::new("End completion", "완성 종료"));
        }
        for &(key, _, doc) in SCROLL {
            add(&[key], doc);
        }
        rows
    }
}

/// What a completion left in the text.
#[derive(Debug)]
pub struct Accepted {
    kind: Kind,
    line: usize,
    /// The character column the text starts in.
    start: usize,
    text: String,
    /// Where in the text the word begins that was taken from another line
    /// than the text before it.
    word: Option<usize>,
}

/// The Insert completion going on.
#[derive(Debug)]
pub struct Completion {
    kind: Kind,
    line: usize,
    /// The character column the keyword in front of the cursor starts in.
    start: usize,
    /// The keyword as it was typed when the completion began.
    leader: String,
    /// What counts as typed now: what the completion goes back to, and
    /// what the matches listed begin with.
    typed: String,
    /// How many characters the keyword has the matches were found for.
    sought: usize,
    /// `<BS>`, `CTRL-L` or a character changed what counts as typed.
    narrowed: bool,
    /// How many characters of the keyword as it was typed `<BS>` never took
    /// away.
    kept: usize,
    /// The last thing done was to select a match with `<Down>` or its like,
    /// which is not put in the text.
    only_selected: bool,
    /// The matches, in the order the popup menu lists them.
    matches: Vec<String>,
    /// The match that is selected; `None` for what was typed.
    shown: Option<usize>,
    /// What the text holds from `start` to the cursor.
    text: String,
    /// It began with `CTRL-P`: what was typed comes after the last match
    /// and not before the first.
    backward: bool,
    /// For each match, where in it the word begins that was taken from the
    /// line after the one the text was found in, if it was.
    joined: Vec<Option<usize>>,
    /// Where in the text the word of another line begins that the
    /// completion goes on from.
    word: Option<usize>,
    /// It goes on from the match of another completion, which is what was
    /// typed for it.
    continued: bool,
}

impl Completion {
    /// How many characters the keyword had as it was typed.
    fn sought_at_first(&self) -> usize {
        self.leader.chars().count()
    }

    /// What the completion has put in the text, for the completion that
    /// goes on from it. One that found nothing is not gone on from.
    fn accepted(&self) -> Option<Accepted> {
        let joined = |shown: usize| self.joined.get(shown).copied().flatten();
        (!self.matches.is_empty()).then(|| Accepted {
            kind: self.kind,
            line: self.line,
            start: self.start,
            text: self.text.clone(),
            word: self.shown.and_then(joined).or(self.word),
        })
    }

    /// The matches the popup menu lists: those that begin with what counts
    /// as typed.
    fn listed(&self) -> Vec<usize> {
        let fits = |index: &usize| !self.narrowed || self.matches[*index].starts_with(&self.typed);
        (0..self.matches.len()).filter(fits).collect()
    }

    /// Whether the popup menu is there.
    fn menu(&self) -> bool {
        self.matches.len() > 1 && !self.listed().is_empty()
    }

    fn text_of(&self, shown: Option<usize>) -> &str {
        shown.map_or(&self.typed, |index| &self.matches[index])
    }

    /// Whether the text is a match that was put in whole.
    fn whole(&self) -> bool {
        self.shown.is_some() && self.text == self.text_of(self.shown)
    }

    /// The match listed after `shown`, or before it; what was typed is
    /// between the last and the first.
    fn step(&self, shown: Option<usize>, forward: bool) -> Option<usize> {
        let listed = self.listed();
        let at = shown.and_then(|shown| listed.iter().position(|&index| index == shown));
        match (at, forward) {
            (None, true) => listed.first().copied(),
            (None, false) => listed.last().copied(),
            (Some(at), true) => listed.get(at + 1).copied(),
            (Some(at), false) => at.checked_sub(1).map(|at| listed[at]),
        }
    }

    /// Where `<PageUp>` and `<PageDown>` go in a popup menu of `height`
    /// lines: two matches less than the menu shows (all it shows, if those
    /// are three or less), at most to the end of the list. What was typed
    /// is the end the list began at: before the first match, or after the
    /// last one if the completion began with `CTRL-P`. From the end the
    /// keys go toward, they go to the other end.
    fn page(&self, forward: bool, height: usize) -> Option<usize> {
        let listed = self.listed();
        let len = listed.len();
        let at = self
            .shown
            .and_then(|shown| listed.iter().position(|&index| index == shown));
        // the place in the list with what was typed in it
        let pos = match (at, self.backward) {
            (Some(at), false) => at + 1,
            (Some(at), true) => at,
            (None, false) => 0,
            (None, true) => len,
        };
        let step = if height > 3 { height - 2 } else { height };
        let pos = match forward {
            true if pos == len => 0,
            true => (pos + step).min(len),
            false if pos == 0 => len,
            false => pos.saturating_sub(step),
        };
        match self.backward {
            false => pos.checked_sub(1).map(|at| listed[at]),
            true => listed.get(pos).copied(),
        }
    }
}

/// How many lines the popup menu of the Oracle has for `matches` matches:
/// all the lines of the screen below the line of the cursor, down to the
/// status line of the last window, or, if the matches do not fit there and
/// there are more lines above the cursor, the lines above it. `<PageUp>` and
/// `<PageDown>` go by that, however many lines vilix shows.
fn menu_height(editor: &Editor, matches: usize) -> usize {
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let row = view
        .screen_coords_at_pos(doc, text, cursor)
        .map_or(0, |at| at.row);
    let above = usize::from(view.inner_area(doc).y) + row;
    let below = usize::from(editor.tree.area().bottom()).saturating_sub(above + 1);
    if matches <= below || below >= above {
        matches.min(below)
    } else {
        matches.min(above)
    }
}

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.insert("<C-n>", Command::edit(|cx| complete(cx, true)));
    bindings.insert("<C-p>", Command::edit(|cx| complete(cx, false)));
    bindings.insert("<C-x>", Command::edit(ctrl_x));
}

/// `CTRL-X`: the next key names what to complete with.
fn ctrl_x(cx: &mut Cx) {
    insert::unrecord(cx);
    cx.state.ctrl_x = Some(CtrlX::Pending(None));
}

/// `CTRL-N` and `CTRL-P`: starts a completion, or goes to the next or the
/// previous match of the one going on.
fn complete(cx: &mut Cx, forward: bool) {
    // what is repeated is the text of the match, not the key
    insert::unrecord(cx);
    if !going_on(cx) {
        start(cx, Kind::Words, forward);
    }
    cycle(cx, forward);
}

/// Goes to the next or the previous match of the completion going on.
fn cycle(cx: &mut Cx, forward: bool) {
    let Some(completion) = cx.state.completion.as_ref() else {
        return;
    };
    let shown = completion.step(completion.shown, forward);
    select(cx, shown, true);
}

/// Whether the completion in the state is one of the text in front of the
/// cursor still.
fn going_on(cx: &mut Cx) -> bool {
    let (line, col) = insert::coords(cx);
    let chars = insert::line_chars(cx, line);
    let fits = cx.state.completion.as_ref().is_some_and(|completion| {
        let text: Vec<char> = completion.text.chars().collect();
        completion.line == line
            && completion.start + text.len() == col
            && chars.get(completion.start..col) == Some(&text[..])
    });
    if !fits {
        cx.state.completion = None;
    }
    fits
}

/// Begins a completion of `kind` of what is in front of the cursor, which
/// finds its matches forward or backward.
fn start(cx: &mut Cx, kind: Kind, forward: bool) {
    let (start, leader, matches) = seek(cx, kind, forward);
    open(cx, kind, start, leader, matches, forward);
}

/// What a completion of `kind` completes and with what: the column the
/// text in front of the cursor starts in that is completed, that text, and
/// its matches, found forward or backward, in the order of the popup menu.
fn seek(cx: &mut Cx, kind: Kind, forward: bool) -> (usize, String, Vec<String>) {
    let (line, col) = insert::coords(cx);
    let chars = insert::line_chars(cx, line);
    let iskeyword = abbrev::keyword_option(cx.helix.editor);
    let start = match kind {
        Kind::Words | Kind::Local | Kind::Include | Kind::Commands | Kind::Omni => chars[..col]
            .iter()
            .rposition(|&c| !abbrev::is_keyword(c, &iskeyword))
            .map_or(0, |at| at + 1),
        // the indent is not of the line that is looked for
        Kind::Lines => chars[..col]
            .iter()
            .position(|&c| !is_blank(c))
            .unwrap_or(col),
        Kind::Files => chars[..col]
            .iter()
            .rposition(|&c| !misc::in_file_name(c))
            .map_or(0, |at| at + 1),
    };
    let leader: String = chars[start..col].iter().collect();
    let editor = &*cx.helix.editor;
    let mut matches = match kind {
        Kind::Words | Kind::Local | Kind::Include => {
            let at = insert::pos_of(cx, line, start);
            let skip = !leader.is_empty();
            found(editor, kind == Kind::Words, at, forward, skip, |doc| {
                let mut words = words(doc.text().slice(..), &iskeyword);
                words.retain(|(_, word)| {
                    if leader.is_empty() {
                        // a single character is no word to complete to
                        word.chars().nth(1).is_some()
                    } else {
                        word.starts_with(&leader)
                    }
                });
                words
            })
        }
        Kind::Lines => {
            let at = insert::pos_of(cx, line, 0);
            let skip = !leader.is_empty();
            found(editor, true, at, forward, skip, |doc| {
                let mut lines = lines(doc.text().slice(..), false);
                lines.retain(|(_, text)| text.starts_with(&leader));
                lines
            })
        }
        Kind::Commands => super::ex::names::NAMES
            .iter()
            .map(|name| name.full)
            .filter(|name| name.starts_with(&leader))
            .map(str::to_owned)
            .collect(),
        Kind::Files => files(&leader),
        Kind::Omni => offered(editor, &leader),
    };
    if !forward {
        // found from the cursor backward, listed in the order of the text
        matches.reverse();
    }
    (start, leader, matches)
}

/// The completion of what the line of the cursor holds from `start` to the
/// cursor begins.
fn open<'c>(
    cx: &'c mut Cx,
    kind: Kind,
    start: usize,
    leader: String,
    matches: Vec<String>,
    forward: bool,
) -> &'c mut Completion {
    let (line, _) = insert::coords(cx);
    // Completion retypes the keyword, including text already in the line
    // before Replace mode began. Backspacing over that part restores it.
    if cx.helix.editor.replace_mode().is_some() {
        if let Some(session) = &mut cx.state.insert {
            let missing = leader
                .chars()
                .count()
                .saturating_sub(session.replaced.len());
            session.replaced.splice(
                0..0,
                leader
                    .chars()
                    .take(missing)
                    .map(|c| super::replace::Entry::Char {
                        old: c.to_string(),
                        pad: 0,
                    }),
            );
        }
    }
    cx.state.completion.insert(Completion {
        kind,
        line,
        start,
        text: leader.clone(),
        typed: leader.clone(),
        sought: leader.chars().count(),
        narrowed: false,
        kept: leader.chars().count(),
        only_selected: false,
        leader,
        matches,
        shown: None,
        backward: !forward,
        joined: Vec::new(),
        word: None,
        continued: false,
    })
}

/// The key `CTRL-{c}`.
const fn ctrl(c: char) -> KeyEvent {
    KeyEvent {
        code: KeyCode::Char(c),
        modifiers: KeyModifiers::CONTROL,
    }
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The buffers a completion looks in: the current one, then, if `all`, the
/// buffers of the other windows of the tab page, then every other buffer.
fn sources(editor: &Editor, all: bool) -> Vec<DocumentId> {
    let (view, doc) = helix_view::current_ref!(editor);
    let mut sources: Vec<DocumentId> = vec![doc.id()];
    if !all {
        return sources;
    }
    // the windows after this one, then those before it
    let views: Vec<_> = editor.tree.views().map(|(view, _)| view).collect();
    let here = views.iter().position(|other| other.id == view.id);
    let after = here.map_or(0, |here| here + 1);
    for other in views[after..].iter().chain(&views[..after]) {
        if !sources.contains(&other.doc) {
            sources.push(other.doc);
        }
    }
    // the buffers after this one, then those before it
    let ids: Vec<DocumentId> = editor.documents.keys().copied().collect();
    let after = ids
        .iter()
        .position(|&id| id == doc.id())
        .map_or(0, |i| i + 1);
    for &id in ids[after..].iter().chain(&ids[..after]) {
        if !sources.contains(&id) {
            sources.push(id);
        }
    }
    sources
}

/// What `items` gives for each buffer looked in (see [`sources`]), each
/// text once, in the order it is found in: in the current buffer from the
/// position `at` on and around the end of the buffer (backward if not
/// `forward`), then in the other buffers. `items` gives the texts of a
/// buffer with the positions they are at, in the order of the buffer; with
/// `skip`, what is at `at` itself is no match.
fn found_with<T>(
    editor: &Editor,
    all: bool,
    at: usize,
    forward: bool,
    skip: bool,
    items: impl Fn(&Document) -> Vec<(usize, T)>,
    text: impl Fn(&T) -> &str,
) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (index, id) in sources(editor, all).into_iter().enumerate() {
        let Some(doc) = editor.documents.get(&id) else {
            continue;
        };
        let mut items = items(doc);
        if index == 0 {
            // from the cursor on
            let split = items.partition_point(|(start, _)| *start < at);
            items.rotate_left(split);
            if skip {
                items.retain(|(start, _)| *start != at);
            }
        }
        if !forward {
            items.reverse();
        }
        for (_, item) in items {
            if seen.insert(text(&item).to_string()) {
                out.push(item);
            }
        }
    }
    out
}

fn found(
    editor: &Editor,
    all: bool,
    at: usize,
    forward: bool,
    skip: bool,
    items: impl Fn(&Document) -> Vec<(usize, String)>,
) -> Vec<String> {
    found_with(editor, all, at, forward, skip, items, |text| text.as_str())
}

/// The lines of `text` without their indent, each with the position it
/// starts at: those that are not blank, or, with `blank`, all of them.
fn lines(text: RopeSlice, blank: bool) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    for line in text.lines() {
        let whole: String = line.chars().collect();
        let content = whole
            .trim_end_matches(['\n', '\r'])
            .trim_start_matches(is_blank);
        // what follows the last line ending is no line
        let is_line = line.len_chars() > 0;
        if is_line && (blank || !content.is_empty()) {
            out.push((pos, content.to_string()));
        }
        pos += line.len_chars();
    }
    out
}

/// The file names that begin with `leader`, in the order of their names;
/// a directory ends with `/`. A name that begins with `.` is a match only
/// of a leader whose name does.
fn files(leader: &str) -> Vec<String> {
    let expanded = expand_variable(leader);
    let leader = expanded.as_deref().unwrap_or(leader);
    let split = leader.rfind('/').map_or(0, |at| at + 1);
    let (dir, prefix) = leader.split_at(split);
    let path = if dir.is_empty() {
        helix_stdx::env::current_working_dir()
    } else {
        let dir = helix_stdx::path::expand_tilde(std::path::Path::new(dir)).into_owned();
        helix_stdx::env::current_working_dir().join(dir)
    };
    let mut names: Vec<(String, bool)> = Vec::new();
    if prefix.starts_with('.') {
        names.extend([".", ".."].map(|name| (name.to_string(), true)));
    }
    if let Ok(entries) = std::fs::read_dir(&path) {
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let is_dir = entry.path().is_dir();
            names.push((name, is_dir));
        }
    } else {
        names.clear();
    }
    names.retain(|(name, _)| {
        name.starts_with(prefix) && (prefix.starts_with('.') || !name.starts_with('.'))
    });
    names.sort();
    names
        .into_iter()
        .map(|(name, is_dir)| format!("{dir}{name}{}", if is_dir { "/" } else { "" }))
        .collect()
}

/// `name` with the `$NAME` it begins with replaced by the value of that
/// environment variable, if it begins with one that is set. The Oracle
/// lists the file names with the value in them; `${NAME}` is no variable to
/// it, and `~` stays as it is.
fn expand_variable(name: &str) -> Option<String> {
    let rest = name.strip_prefix('$')?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (variable, rest) = rest.split_at(end);
    if variable.is_empty() || variable.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let value = std::env::var(variable).ok()?;
    Some(format!("{value}{rest}"))
}

/// Whether a language server completes in the current buffer.
fn has_server(editor: &Editor) -> bool {
    let (_, doc) = helix_view::current_ref!(editor);
    doc.language_servers_with_feature(LanguageServerFeature::Completion)
        .next()
        .is_some()
}

/// `CTRL-X CTRL-U`: asks for the menu of the language server at the
/// cursor, which the automatic popup shows when the answer comes. Its keys
/// are those of that popup.
fn menu(cx: &mut Cx) {
    let editor = &mut *cx.helix.editor;
    if !has_server(editor) {
        editor.set_error(NO_MENU);
        return;
    }
    let (view, doc) = helix_view::current_ref!(editor);
    let cursor = doc
        .selection(view.id)
        .primary()
        .cursor(doc.text().slice(..));
    let event = helix_view::handlers::completion::CompletionEvent::ManualTrigger {
        cursor,
        doc: doc.id(),
        view: view.id,
    };
    editor.handlers.completions.event(event);
}

/// What the language servers offer at the cursor that begins with
/// `leader`, in their order.
fn offered(editor: &Editor, leader: &str) -> Vec<String> {
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text();
    let cursor = doc.selection(view.id).primary().cursor(text.slice(..));
    let mut seen = HashSet::new();
    let requests: Vec<_> = doc
        .language_servers_with_feature(LanguageServerFeature::Completion)
        .filter(|server| seen.insert(server.id()))
        .filter_map(|server| {
            let pos = helix_lsp::util::pos_to_lsp_pos(text, cursor, server.offset_encoding());
            let context = lsp::CompletionContext {
                trigger_kind: lsp::CompletionTriggerKind::INVOKED,
                trigger_character: None,
            };
            server.completion(doc.identifier(), pos, None, context)
        })
        .collect();
    // the keys typed after it are of the completion: it is waited for
    let answers = helix_lsp::block_on(async {
        let all = futures_util::future::join_all(requests);
        tokio::time::timeout(OMNI_PATIENCE, all).await
    });
    let mut items: Vec<lsp::CompletionItem> = Vec::new();
    for answer in answers.unwrap_or_default() {
        match answer {
            Ok(Some(lsp::CompletionResponse::Array(list))) => items.extend(list),
            Ok(Some(lsp::CompletionResponse::List(list))) => items.extend(list.items),
            Ok(None) => {}
            Err(error) => log::error!("completion request failed: {error}"),
        }
    }
    items.sort_by(|a, b| {
        let a = a.sort_text.as_deref().unwrap_or(&a.label);
        let b = b.sort_text.as_deref().unwrap_or(&b.label);
        a.cmp(b)
    });
    let mut seen = HashSet::new();
    items
        .into_iter()
        .map(|item| match (item.text_edit, item.insert_text) {
            (Some(lsp::CompletionTextEdit::Edit(edit)), _) => edit.new_text,
            (Some(lsp::CompletionTextEdit::InsertAndReplace(edit)), _) => edit.new_text,
            (None, Some(text)) => text,
            (None, None) => item.label,
        })
        .filter(|word| word.starts_with(leader) && seen.insert(word.clone()))
        .collect()
}

/// `CTRL-X CTRL-N` and `CTRL-X CTRL-P` after the match `accepted`: the text
/// goes on as it does where the match is found, by one word.
fn continue_words(cx: &mut Cx, accepted: Accepted, forward: bool) {
    let iskeyword = abbrev::keyword_option(cx.helix.editor);
    let whole: Vec<char> = accepted.text.chars().collect();
    let from = accepted.word.unwrap_or(0);
    let leader = whole[from..].to_vec();
    let at = insert::pos_of(cx, accepted.line, accepted.start + from);
    // the word of another line is looked for where a line begins with it
    let anchored = accepted.word.is_some();
    let kw = |c: char| abbrev::is_keyword(c, &iskeyword);
    let items = |doc: &Document| -> Vec<(usize, (String, Option<usize>))> {
        let text = doc.text().slice(..);
        let lines: Vec<Vec<char>> = text
            .lines()
            .map(|line| line.chars().filter(|c| !matches!(c, '\n' | '\r')).collect())
            .collect();
        let mut out = Vec::new();
        let mut pos = 0;
        for (index, line) in lines.iter().enumerate() {
            let indent = line.iter().take_while(|&&c| is_blank(c)).count();
            let last = (line.len() + 1).saturating_sub(leader.len().max(1));
            for at in 0..last {
                if leader.is_empty() || line[at..at + leader.len()] != leader[..] {
                    continue;
                }
                let end = at + leader.len();
                let begins = at == 0 || !(kw(line[at - 1]) && kw(leader[0]));
                let ends = end == line.len() || !(kw(line[end]) && kw(leader[leader.len() - 1]));
                if !begins || !ends || (anchored && at != indent) {
                    continue;
                }
                let mut text = accepted.text.clone();
                let mut joined = None;
                if end < line.len() {
                    let rest = &line[end..];
                    let between = rest.iter().take_while(|&&c| !kw(c)).count();
                    let word = rest[between..].iter().take_while(|&&c| kw(c)).count();
                    text.extend(&rest[..between + word]);
                } else {
                    // the first word of the line after it
                    let Some(next) = lines.get(index + 1) else {
                        continue;
                    };
                    let indent = next.iter().take_while(|&&c| is_blank(c)).count();
                    let rest = &next[indent..];
                    let mut word = rest.iter().take_while(|&&c| kw(c)).count();
                    if word == 0 {
                        word = rest.iter().take_while(|&&c| !kw(c) && !is_blank(c)).count();
                    }
                    if word == 0 {
                        continue;
                    }
                    text.push(' ');
                    joined = Some(text.chars().count());
                    text.extend(&rest[..word]);
                }
                out.push((pos + at, (text, joined)));
            }
            pos += text.line(index).len_chars();
        }
        out
    };
    let all = accepted.kind == Kind::Words;
    let mut found = found_with(cx.helix.editor, all, at, forward, true, items, |item| {
        item.0.as_str()
    });
    if !forward {
        found.reverse();
    }
    let (matches, joined) = found.into_iter().unzip();
    let (kind, start, leader) = (accepted.kind, accepted.start, accepted.text);
    let completion = open(cx, kind, start, leader, matches, forward);
    completion.joined = joined;
    completion.word = accepted.word;
    completion.continued = true;
    cycle(cx, forward);
}

/// `CTRL-X CTRL-L` after the match `accepted`: a new line with the line
/// that follows the match where it is found.
fn continue_lines(cx: &mut Cx, accepted: Accepted) {
    let at = insert::pos_of(cx, accepted.line, 0);
    let mut matches = found(cx.helix.editor, true, at, false, true, |doc| {
        // a blank line is one too, here: an empty one
        let lines = lines(doc.text().slice(..), true);
        let mut out = Vec::new();
        for (index, (pos, line)) in lines.iter().enumerate() {
            match lines.get(index + 1) {
                Some((_, follows)) if *line == accepted.text => out.push((*pos, follows.clone())),
                _ => {}
            }
        }
        out
    });
    matches.reverse();
    insert::completed_line(cx);
    let (_, col) = insert::coords(cx);
    let completion = open(cx, Kind::Lines, col, String::new(), matches, false);
    let shown = completion.step(None, false);
    // an empty line is no text put in
    let put = shown.is_some_and(|shown| !completion.matches[shown].is_empty());
    select(cx, shown, put);
}

/// The keywords of `text`, each with the position it starts at.
fn words(text: RopeSlice, iskeyword: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut word: Option<(usize, String)> = None;
    for (pos, c) in text.chars().enumerate() {
        if abbrev::is_keyword(c, iskeyword) {
            word.get_or_insert((pos, String::new())).1.push(c);
        } else {
            out.extend(word.take());
        }
    }
    out.extend(word);
    out
}

/// Selects `shown`; with `put`, the text gets it too.
fn select(cx: &mut Cx, shown: Option<usize>, put: bool) {
    let Some(completion) = cx.state.completion.as_mut() else {
        return;
    };
    completion.shown = shown;
    completion.only_selected = !put;
    let (line, start) = (completion.line, completion.start);
    let new = completion.text_of(shown).to_string();
    if put {
        let old = std::mem::replace(&mut completion.text, new.clone());
        let back = completion.continued && shown.is_none() && !completion.matches.is_empty();
        // what the two have in common stays, as the Oracle keeps it
        let common = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let len = new.chars().count();
        let with: String = new.chars().skip(common).collect();
        let to = cx.cursor();
        let from = insert::pos_of(cx, line, start + common);
        let cursor = insert::pos_of(cx, line, start) + len;
        insert::completed(cx, from, to, &with, cursor);
        if back {
            // what the completion goes on from was not typed: it stays
            // and the mark `.` is where the match was taken from
            insert::changed_at(cx, cursor);
        }
    }
    show_menu(cx);
}

/// Draws the popup menu, if there is one.
fn show_menu(cx: &mut Cx) {
    let Some(completion) = cx.state.completion.as_ref() else {
        return;
    };
    if !completion.menu() {
        cx.helix.editor.autoinfo = None;
        return;
    }
    let listed = completion.listed();
    let at = |shown| listed.iter().position(|&index| index == shown);
    let first = completion
        .shown
        .and_then(at)
        .map_or(0, |at| at.saturating_sub(MENU_ROOM - 1));
    let lines: Vec<(&str, &str)> = listed
        .iter()
        .skip(first)
        .take(MENU_ROOM)
        .map(|&index| {
            let mark = if completion.shown == Some(index) {
                ">"
            } else {
                " "
            };
            (mark, completion.matches[index].as_str())
        })
        .collect();
    let title = Label::new("Completion", "완성 후보").get(cx.helix.editor.config().info_language);
    cx.helix.editor.autoinfo = Some(Info::new(title, &lines));
}

/// The completion ends with the text as it is: what was typed for it gives
/// way to the text of the match in what the dot command, a count and the
/// register `.` repeat.
fn finish(cx: &mut Cx) {
    let Some(completion) = cx.state.completion.take() else {
        return;
    };
    if completion.matches.len() > 1 {
        cx.helix.editor.autoinfo = None;
    }
    if completion.text == completion.leader && completion.kept == completion.sought_at_first() {
        return;
    }
    if completion.only_selected && !completion.narrowed {
        // after `<Down>` and its like the Oracle repeats the keyword as it
        // was typed, whatever match the text holds
        return;
    }
    // a file name whose variable gave way to its value has nothing of what
    // was typed: all of that is typed and deleted again
    let replaced = completion.kind == Kind::Files
        && expand_variable(&completion.leader).is_some()
        && !completion.text.starts_with(&completion.leader);
    let kept = if replaced { 0 } else { completion.kept };
    insert::retyped(cx.state, &completion.leader, &completion.text, kept);
}

/// A mouse button went down. As a key that is none of the completion, it
/// ends the sub-mode of `CTRL-X` and the completion with the text as it
/// is: the key typed next is a key of Insert mode.
pub(super) fn clicked(cx: &mut Cx) {
    cx.state.ctrl_x = None;
    finish(cx);
}

/// What counts as typed becomes `typed`, in the text too.
fn retype(cx: &mut Cx, typed: String) {
    let Some(completion) = cx.state.completion.as_mut() else {
        return;
    };
    let (line, start) = (completion.line, completion.start);
    let old = std::mem::replace(&mut completion.text, typed.clone());
    let common = old
        .chars()
        .zip(typed.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let with: String = typed.chars().skip(common).collect();
    let len = typed.chars().count();
    completion.typed = typed;
    completion.narrowed = true;
    completion.only_selected = false;
    completion.kept = completion.kept.min(len);
    let from = insert::pos_of(cx, line, start + common);
    let to = insert::pos_of(cx, line, start) + old.chars().count();
    let cursor = insert::pos_of(cx, line, start) + len;
    insert::completed(cx, from, to, &with, cursor);
}

/// After what counts as typed changed: the match selected stays if it is
/// listed still, else the first one listed is; with none selected, none is.
fn reselect(completion: &mut Completion) {
    let listed = completion.listed();
    if listed.is_empty() {
        // no match is left: the one selected before is the one `CTRL-Y`
        // accepts still
        return;
    }
    completion.shown = completion.shown.and_then(|shown| {
        let stays = listed.contains(&shown);
        if stays {
            Some(shown)
        } else {
            listed.first().copied()
        }
    });
}

/// `<BS>` and `CTRL-H` while a completion is going on. False if the
/// completion is over and the key is one of Insert mode.
fn backspace(cx: &mut Cx) -> bool {
    let Some(completion) = cx.state.completion.as_ref() else {
        return false;
    };
    let mut typed = completion.text.clone();
    let goes_on = !completion.matches.is_empty() && typed.pop().is_some();
    let len = typed.chars().count();
    // with nothing left of the keyword the completion is over
    if !goes_on || (len == 0 && completion.sought > 0) {
        finish(cx);
        return false;
    }
    let (kind, sought, forward) = (completion.kind, completion.sought, !completion.backward);
    // back at the keyword as it was typed, the mark `.` stays
    let mark = (typed == completion.leader)
        .then(|| helix_view::doc!(cx.helix.editor).marks.get('.'))
        .flatten();
    retype(cx, typed);
    if let Some(mark) = mark {
        let (view, doc) = helix_view::current!(cx.helix.editor);
        doc.marks.relocate_change(view.id, mark);
    }
    let again = (len < sought).then(|| seek(cx, kind, forward));
    let Some(completion) = cx.state.completion.as_mut() else {
        return true;
    };
    if let Some((_, _, matches)) = again {
        // shorter than what the matches were found for: found again
        completion.matches = matches;
        completion.joined.clear();
        completion.sought = len;
        completion.narrowed = false;
        completion.shown = None;
    } else if len == sought && completion.shown.is_some() {
        // back at what the matches were found for, the Oracle selects
        // the first of them, the second if they were found backward
        let listed = completion.listed();
        let nth = usize::from(completion.backward).min(listed.len().saturating_sub(1));
        completion.shown = listed.get(nth).copied();
    } else {
        reselect(completion);
    }
    show_menu(cx);
    true
}

/// A character is typed where the text is no match put in whole: it is
/// added to what counts as typed.
fn add(cx: &mut Cx, c: char) {
    let Some(completion) = cx.state.completion.as_ref() else {
        return;
    };
    let mut typed = completion.text.clone();
    typed.push(c);
    retype(cx, typed);
    if let Some(completion) = cx.state.completion.as_mut() {
        reselect(completion);
    }
    show_menu(cx);
}

/// Whether a character typed goes on with a completion of `kind`.
fn goes_on_with(cx: &Cx, kind: Kind, c: char) -> bool {
    match kind {
        Kind::Words | Kind::Local | Kind::Include | Kind::Commands | Kind::Omni => {
            abbrev::is_keyword(c, &abbrev::keyword_option(cx.helix.editor))
        }
        Kind::Files => !is_blank(c) && misc::in_file_name(c),
        Kind::Lines => !c.is_control(),
    }
}

/// A key is typed while a completion is going on. True if the key was one
/// of the completion and is done with; otherwise the completion is over and
/// the key does what it does in Insert mode.
pub(super) fn key(cx: &mut Cx, input: Input) -> bool {
    // `CTRL-R {register}` is the command of Insert mode it is and ends
    // nothing by itself: the text of the register does, as it is typed.
    // A register that holds nothing leaves the sub-mode and the completion
    // as they are.
    let pending = &cx.state.pending;
    let in_ctrl_r = pending.insert_keys.first() == Some(&ctrl('r'));
    if in_ctrl_r
        || (pending.insert_keys.is_empty() && matches!(input, Input::Key(key) if key == ctrl('r')))
    {
        return false;
    }
    if let Some(mode) = cx.state.ctrl_x.take() {
        cx.state.completion = None;
        return match input {
            Input::Key(key) => sub_mode(cx, mode, key),
            Input::Text(_) => false,
        };
    }
    if !going_on(cx) {
        return false;
    }
    let Input::Key(key) = input else {
        finish(cx);
        return false;
    };
    let Some(completion) = cx.state.completion.as_ref() else {
        return false;
    };
    let menu = completion.menu();
    // a match selected with `<Down>` and its like is not in the text yet
    let selected = completion.text != completion.text_of(completion.shown);
    let shown = completion.shown;
    let plain = |code: KeyCode| KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
    };
    if key == plain(KeyCode::Backspace) || key == ctrl('h') {
        return backspace(cx);
    }
    // where the text is no match put in whole, what is typed is of the
    // completion
    let narrows = !completion.whole() && !completion.matches.is_empty();
    if narrows
        && key == ctrl('l')
        && (completion.kind != Kind::Lines || completion.narrowed || completion.only_selected)
    {
        // of the match selected, or of the first one listed
        let current =
            shown.or_else(|| completion.step(None, true).filter(|_| !completion.backward));
        let at = completion.text.chars().count();
        if let Some(c) = current.and_then(|index| completion.matches[index].chars().nth(at)) {
            add(cx, c);
        }
        return true;
    }
    if let (true, KeyCode::Char(c)) = (narrows, key.code) {
        let typed = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        if typed && goes_on_with(cx, completion.kind, c) {
            add(cx, c);
            return true;
        }
    }
    if key == ctrl('n') || key == ctrl('p') {
        // their bindings go on with the completion
        return false;
    }
    if key == ctrl('x') {
        // the completion named next may go on from this one
        let accepted = completion.accepted();
        finish(cx);
        cx.state.ctrl_x = Some(CtrlX::Pending(accepted));
        return true;
    }
    // the key that began the completion goes on with it
    match (completion.kind, key) {
        (Kind::Include, key) if include_key(key) => {
            cycle(cx, true);
            return true;
        }
        (Kind::Commands, key) if key == ctrl('v') => {
            cycle(cx, true);
            return true;
        }
        (Kind::Lines, key) if key == ctrl('l') => {
            cycle(cx, false);
            return true;
        }
        (Kind::Files, key) if key == ctrl('f') => {
            cycle(cx, true);
            return true;
        }
        _ => {}
    }
    if key == ctrl('e') {
        select(cx, None, true);
        finish(cx);
        return true;
    }
    if key == ctrl('y') && completion.narrowed && completion.listed().is_empty() {
        // typed characters left no match: the match selected before is
        // put in, and the key is the one of Insert mode
        select(cx, shown, true);
        finish(cx);
        return false;
    }
    if !menu {
        finish(cx);
        return false;
    }
    if key == ctrl('y') || (selected && (key == plain(KeyCode::Enter) || key == ctrl('m'))) {
        select(cx, shown, true);
        finish(cx);
        return true;
    }
    let moved = match key.code {
        _ if key.modifiers != KeyModifiers::NONE => None,
        KeyCode::Down => Some(completion.step(shown, true)),
        KeyCode::Up => Some(completion.step(shown, false)),
        KeyCode::PageDown | KeyCode::PageUp => {
            let height = menu_height(cx.helix.editor, completion.listed().len());
            Some(completion.page(key.code == KeyCode::PageDown, height))
        }
        _ => None,
    };
    match moved {
        Some(shown) => {
            select(cx, shown, false);
            true
        }
        None => {
            finish(cx);
            false
        }
    }
}

fn include_key(key: KeyEvent) -> bool {
    key == ctrl('i') || (key.code == KeyCode::Tab && key.modifiers.is_empty())
}

/// Which reader owns this selector key, and what it will do with it.
pub(super) enum Selector {
    Insert,
    Restart,
    Scroll(bool),
    Source(Kind),
    /// `CTRL-U`: the menu of the language server.
    Menu,
    NoServer,
    End,
}

impl CtrlX {
    pub(super) fn select(&self, key: KeyEvent) -> Selector {
        if matches!(self, Self::NoOmni) {
            return if [ctrl('o'), ctrl('n'), ctrl('p')].contains(&key) {
                Selector::NoServer
            } else {
                Selector::Insert
            };
        }
        if let Some(forward) = SCROLL.iter().find_map(|&(k, f, _)| (k == key).then_some(f)) {
            return Selector::Scroll(forward);
        }
        if matches!(self, Self::Scroll) {
            return Selector::Insert;
        }
        if key == ctrl('x') {
            Selector::Restart
        } else if let Some(kind) = SOURCES
            .iter()
            .find_map(|&(kind, keys, _)| keys.contains(&key).then_some(kind))
        {
            Selector::Source(kind)
        } else if key == ctrl('u') {
            Selector::Menu
        } else if "zktds]".chars().any(|c| key == ctrl(c)) || key == crate::key!('s') {
            // CTRL-Z ends selection; unavailable completion sources consume their key too.
            Selector::End
        } else {
            Selector::Insert
        }
    }
}

fn sub_mode(cx: &mut Cx, mode: CtrlX, key: KeyEvent) -> bool {
    let source = match mode.select(key) {
        Selector::Insert => return false,
        Selector::End => return true,
        Selector::Restart => {
            cx.state.ctrl_x = Some(CtrlX::Pending(None));
            return true;
        }
        Selector::Scroll(forward) => {
            scroll::line_in_insert(cx, forward);
            cx.state.ctrl_x = Some(CtrlX::Scroll);
            return true;
        }
        Selector::NoServer => {
            cx.helix.editor.set_error(NO_SERVER);
            cx.state.ctrl_x = Some(CtrlX::NoOmni);
            return true;
        }
        Selector::Menu => {
            menu(cx);
            return true;
        }
        Selector::Source(kind) => kind,
    };
    let CtrlX::Pending(accepted) = mode else {
        unreachable!()
    };
    // the match is one to go on from only where it was put
    let (line, col) = insert::coords(cx);
    let accepted = accepted.filter(|accepted| {
        accepted.line == line && accepted.start + accepted.text.chars().count() == col
    });
    if source == Kind::Local {
        let forward = key == ctrl('n');
        match accepted {
            Some(accepted) if matches!(accepted.kind, Kind::Words | Kind::Local) => {
                continue_words(cx, accepted, forward)
            }
            _ => {
                start(cx, Kind::Local, forward);
                cycle(cx, forward);
            }
        }
    } else if source == Kind::Lines {
        match accepted {
            Some(accepted) if accepted.kind == Kind::Lines => continue_lines(cx, accepted),
            _ => {
                start(cx, Kind::Lines, false);
                cycle(cx, false);
            }
        }
    } else if matches!(source, Kind::Files | Kind::Include | Kind::Commands) {
        start(cx, source, true);
        cycle(cx, true);
    } else if source == Kind::Omni {
        if has_server(cx.helix.editor) {
            start(cx, Kind::Omni, true);
            cycle(cx, true);
        } else {
            cx.helix.editor.set_error(NO_SERVER);
            cx.state.ctrl_x = Some(CtrlX::NoOmni);
        }
    }
    true
}
