use crate::compositor::{Component, Compositor, Context, Event, EventResult};
use crate::guidance::Label;
use crate::vim::{abbrev, cmdline, wildmenu, Focus};
use crate::{alt, ctrl, key, shift, ui};
use arc_swap::ArcSwap;
use helix_core::syntax;
use helix_view::cmdline::Kind;
use helix_view::document::Mode;
use helix_view::editor::InfoLanguage;
use helix_view::input::{KeyEvent, MouseButton, MouseEventKind};
use helix_view::keyboard::{KeyCode, KeyModifiers};
use helix_view::mappings::MapMode;
use std::sync::Arc;
use std::{borrow::Cow, ops::RangeFrom};
use tui::buffer::Buffer as Surface;
use tui::text::Span;
use tui::widgets::{Block, Paragraph, Widget, Wrap};

use helix_core::{
    unicode::segmentation::UnicodeSegmentation, unicode::width::UnicodeWidthStr, Position,
};
use helix_view::{
    graphics::{CursorKind, Margin, Rect},
    Editor,
};

pub type Completion = (RangeFrom<usize>, Span<'static>);
type CompletionFn = Box<dyn FnMut(&Editor, &str) -> Vec<Completion>>;
type CallbackFn = Box<dyn FnMut(&mut Context, &str, PromptEvent)>;
pub type DocFn = Box<dyn Fn(&str, InfoLanguage) -> Option<Cow<str>>>;

// Focus-loss cleanup runs asynchronously, after any already queued keys.
static NEXT_PROMPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub struct Prompt {
    sequence: usize,
    prompt: Cow<'static, str>,
    line: String,
    cursor: usize,
    // Fields used for Component callbacks and rendering:
    line_area: Rect,
    anchor: usize,
    truncate_start: bool,
    truncate_end: bool,
    // ---
    completion: Vec<Completion>,
    selection: Option<usize>,
    history_register: Option<char>,
    history_pos: Option<usize>,
    pub(crate) typed_in_prompt: bool,
    completion_fn: CompletionFn,
    callback_fn: CallbackFn,
    pub doc_fn: DocFn,
    /// The reader of the character being typed specially, after `CTRL-V`
    /// or `CTRL-K`.
    special: Option<crate::vim::digraphs::Reader>,
    /// `CTRL-R` was typed and waits for the name of a register or the key
    /// of what is under the cursor: whether that is inserted literally
    /// (`CTRL-R CTRL-R`, `CTRL-R CTRL-O`) and not as if it were typed.
    register: Option<bool>,
    /// What a line of the history must begin with for `<Up>` and `<Down>`
    /// to recall it, and what is on the command line again after the
    /// newest line: the line in front of the cursor when the first key
    /// that recalls was typed. Any other key but `<Left>` and `<Right>`
    /// forgets it.
    lookfor: Option<String>,
    /// The line of the history the command line recalled last, counted
    /// from the oldest.
    recalled: Option<usize>,
    /// `<Insert>` was typed: a typed character takes the place of the one
    /// under the cursor.
    overstrike: bool,
    /// `CTRL-\` was typed and waits for `CTRL-N` or `CTRL-G`.
    backslash: bool,
    /// The popup menu of the matches `<Tab>` completes the Ex line with.
    wild: Option<wildmenu::Menu>,
    /// `CTRL-D` listed the matches: the next key takes the listing away.
    listed: bool,
    language: Option<(&'static str, Arc<ArcSwap<syntax::Loader>>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PromptEvent {
    /// The prompt input has been updated.
    Update,
    /// Validate and finalize the change.
    Validate,
    /// Abort the change, reverting to the initial state.
    Abort,
}

pub enum CompletionDirection {
    Forward,
    Backward,
}

#[derive(Debug, Clone, Copy)]
pub enum Movement {
    BackwardChar(usize),
    BackwardWord(usize),
    ForwardChar(usize),
    ForwardWord(usize),
    StartOfLine,
    EndOfLine,
    None,
}

fn is_word_sep(c: char) -> bool {
    c == std::path::MAIN_SEPARATOR || c.is_whitespace()
}

impl Prompt {
    /// Capture the cutoff now, not when the compositor runs the cleanup.
    pub(crate) fn already_open() -> impl Fn(&Self) -> bool + Send + 'static {
        let cutoff = NEXT_PROMPT.load(std::sync::atomic::Ordering::Relaxed);
        move |prompt| prompt.sequence < cutoff
    }

    pub fn new(
        prompt: Cow<'static, str>,
        history_register: Option<char>,
        completion_fn: impl FnMut(&Editor, &str) -> Vec<Completion> + 'static,
        callback_fn: impl FnMut(&mut Context, &str, PromptEvent) + 'static,
    ) -> Self {
        Self {
            sequence: NEXT_PROMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            prompt,
            line: String::new(),
            cursor: 0,
            line_area: Rect::default(),
            anchor: 0,
            truncate_start: false,
            truncate_end: false,
            completion: Vec::new(),
            selection: None,
            history_register,
            history_pos: None,
            typed_in_prompt: false,
            completion_fn: Box::new(completion_fn),
            callback_fn: Box::new(callback_fn),
            doc_fn: Box::new(|_, _| None),
            special: None,
            register: None,
            lookfor: None,
            recalled: None,
            overstrike: false,
            backslash: false,
            wild: None,
            listed: false,
            language: None,
        }
    }

    /// Gets the byte index in the input representing the current cursor location.
    #[inline]
    pub(crate) fn position(&self) -> usize {
        self.cursor
    }

    pub fn with_line(mut self, line: String, editor: &Editor) -> Self {
        self.set_line(line, editor);
        self
    }

    /// The line was typed here, and the cursor is at the byte `cursor` of
    /// it: a command line the cmdline window gave back.
    pub(crate) fn typed_with_cursor(mut self, cursor: usize) -> Self {
        let mut cursor = cursor.min(self.line.len());
        while !self.line.is_char_boundary(cursor) {
            cursor -= 1;
        }
        self.cursor = cursor;
        self.typed_in_prompt = true;
        self
    }

    pub fn set_line(&mut self, line: String, editor: &Editor) {
        let cursor = line.len();
        self.line = line;
        self.cursor = cursor;
        self.recalculate_completion(editor);
    }

    pub fn line(&self) -> &String {
        &self.line
    }

    pub fn with_history_register(&mut self, history_register: Option<char>) -> &mut Self {
        self.history_register = history_register;
        self
    }

    pub(crate) fn history_register(&self) -> Option<char> {
        self.history_register
    }

    pub(crate) fn first_history_completion<'a>(
        &'a self,
        editor: &'a Editor,
    ) -> Option<Cow<'a, str>> {
        self.history_register
            .and_then(|reg| editor.registers.first(reg, editor))
    }

    pub fn recalculate_completion(&mut self, editor: &Editor) {
        self.exit_selection();
        // an Ex line shows its matches when `<Tab>` asks for them
        if self.is_ex_line() {
            self.completion.clear();
            return;
        }
        self.completion = (self.completion_fn)(editor, &self.line);
    }

    /// Whether this is the Ex line, whose keys complete as the Oracle's do.
    fn is_ex_line(&self) -> bool {
        matches!(self.history_kind(), Some(Kind::Command))
    }

    /// Types `text` where a completion key completes nothing.
    fn wild_typed(&mut self, text: &str, cx: &mut Context) {
        self.insert_str(text, cx.editor);
        (self.callback_fn)(cx, &self.line, PromptEvent::Update);
    }

    /// Puts `text` in the place of the pattern that begins at `start` and
    /// ends at the cursor.
    fn wild_put(&mut self, start: usize, text: &str, cx: &mut Context) {
        self.line.replace_range(start..self.cursor, text);
        self.cursor = start + text.len();
        (self.callback_fn)(cx, &self.line, PromptEvent::Update);
    }

    /// Changes what the popup menu has selected and puts that on the
    /// command line.
    fn wild_select(
        &mut self,
        mut menu: wildmenu::Menu,
        change: impl FnOnce(&mut wildmenu::Menu),
        cx: &mut Context,
    ) {
        change(&mut menu);
        self.wild_put(menu.start, menu.text(), cx);
        self.wild = Some(menu);
    }

    /// `<Up>` and `<Down>` in the popup menu of file names: lists what
    /// `pattern` matches and selects the first of it. With nothing to list
    /// the popup menu goes and the command line stays.
    fn wild_enter(&mut self, mut menu: wildmenu::Menu, pattern: Option<String>, cx: &mut Context) {
        let dirs = matches!(menu.kind, wildmenu::Kind::Files { dirs: true });
        let listed = pattern.map(|pattern| (wildmenu::list(&pattern, dirs), pattern));
        match listed {
            Some((matches, pattern)) if !matches.is_empty() => {
                self.wild_select(
                    menu,
                    |menu| {
                        menu.original = pattern;
                        menu.matches = matches;
                        menu.selected = Some(0);
                        menu.top = 0;
                        menu.display = wildmenu::Display::Popup;
                    },
                    cx,
                );
            }
            _ => {
                menu.display = wildmenu::Display::Hidden;
                self.wild = Some(menu);
            }
        }
    }

    /// `<Tab>` and `<S-Tab>` with no popup menu: inserts the only match,
    /// or the first (`last`: the last) of several and shows them all.
    fn wild_start(&mut self, last: bool, cx: &mut Context) {
        let Some(expansion) = wildmenu::expand(cx.editor, &self.line[..self.cursor]) else {
            return self.wild_typed(if last { "<S-Tab>" } else { "\t" }, cx);
        };
        match expansion.matches.as_slice() {
            [] => {}
            [only] => self.wild_put(expansion.start, &only.text.clone(), cx),
            _ => {
                let original = self.line[expansion.start..self.cursor].to_string();
                let menu = wildmenu::Menu::new(expansion, original, last);
                self.wild_select(menu, |_| {}, cx);
            }
        }
    }

    /// `CTRL-A`: inserts all matches.
    fn wild_all(&mut self, cx: &mut Context) {
        let Some(expansion) = wildmenu::expand(cx.editor, &self.line[..self.cursor]) else {
            return self.wild_typed("\x01", cx);
        };
        if expansion.matches.is_empty() {
            return;
        }
        let all: Vec<&str> = expansion.matches.iter().map(|m| m.text.as_str()).collect();
        let between = format!(" {}", expansion.prefix);
        self.wild_put(expansion.start, &all.join(&between), cx);
    }

    /// `CTRL-L`: inserts what all matches begin with, unless that is
    /// shorter than what is typed.
    fn wild_longest(&mut self, cx: &mut Context) {
        let before = &self.line[..self.cursor];
        let Some(expansion) = wildmenu::expand(cx.editor, before) else {
            // where the match of a pattern is shown it is no character
            if !(cx.editor.options.incsearch && wildmenu::shows_match(before)) {
                self.wild_typed("\x0c", cx);
            }
            return;
        };
        let common = wildmenu::common(&expansion.matches);
        if !expansion.matches.is_empty() && common.len() >= self.cursor - expansion.start {
            self.wild_put(expansion.start, &common, cx);
        }
    }

    /// `CTRL-D`: lists the matches.
    fn wild_list(&mut self, active: bool, cx: &mut Context) {
        let Some(expansion) = wildmenu::expand(cx.editor, &self.line[..self.cursor]) else {
            return self.wild_typed("\x04", cx);
        };
        let width = usize::from(cx.editor.tree.area().width);
        let lines = wildmenu::listing(&expansion.matches, width.saturating_sub(4));
        if lines.is_empty() {
            return;
        }
        let lines: Vec<(&str, &str)> = lines.iter().map(|line| (line.as_str(), "")).collect();
        let title = Label::new("Matches", "일치 항목").get(cx.editor.config().info_language);
        cx.editor.autoinfo = Some(helix_view::info::Info::new(title, &lines));
        self.listed = true;
        if active {
            // Cycle matches of the text on the line now, not the prefix
            // that first opened the popup.
            let original = self.line[expansion.start..self.cursor].to_owned();
            let mut menu = wildmenu::Menu::new(expansion, original, false);
            menu.display = wildmenu::Display::Listing;
            menu.selected = None;
            self.wild = Some(menu);
        }
    }

    /// The keys of command-line completion. Returns whether `event` was
    /// one; any other key takes the popup menu away and is read as ever.
    fn wild_key(&mut self, event: KeyEvent, cx: &mut Context) -> bool {
        let event = if event == ctrl!('i') {
            key!(Tab)
        } else {
            event
        };
        let cycling = matches!(event, key!(Tab) | shift!(Tab) | ctrl!('n') | ctrl!('p'));
        let listed = self
            .wild
            .as_ref()
            .is_some_and(|m| m.display == wildmenu::Display::Listing);
        if !(cycling && listed) && std::mem::take(&mut self.listed) {
            cx.editor.autoinfo = None;
        }
        // a search line completes nothing: the keys are typed
        if !self.is_ex_line() {
            match event {
                _ if !self.is_command_line() => return false,
                key!(Tab) => self.wild_typed("\t", cx),
                shift!(Tab) => self.wild_typed("<S-Tab>", cx),
                ctrl!('a') => self.wild_typed("\x01", cx),
                ctrl!('d') => self.wild_typed("\x04", cx),
                ctrl!('l') => {}
                _ => return false,
            }
            return true;
        }
        let menu = self.wild.take();
        let shown = menu
            .as_ref()
            .is_some_and(|m| m.display == wildmenu::Display::Popup);
        let files = menu
            .as_ref()
            .is_some_and(|menu| matches!(menu.kind, wildmenu::Kind::Files { .. }));
        // `<Left>` and `<Right>` select only after a `<Tab>`
        let sideways = shown && menu.as_ref().is_some_and(|menu| menu.by_tab);
        match (menu, event) {
            (Some(mut menu), ctrl!('l')) if shown => {
                // Keep the candidates, but the next Tab starts again at the first.
                menu.selected = None;
                self.wild_longest(cx);
                self.wild = Some(menu);
            }
            (Some(menu), _) if listed && cycling => {
                self.wild_select(
                    menu,
                    |menu| menu.step(event == key!(Tab) || event == ctrl!('n')),
                    cx,
                );
            }
            (Some(mut menu), key!(Tab)) if shown => {
                menu.by_tab = true;
                self.wild_select(menu, |menu| menu.step(true), cx)
            }
            (Some(menu), ctrl!('n')) if shown => self.wild_select(menu, |menu| menu.step(true), cx),
            (Some(menu), shift!(Tab) | ctrl!('p')) if shown => {
                self.wild_select(menu, |menu| menu.step(false), cx)
            }
            (Some(menu), key!(Right)) if sideways => {
                self.wild_select(menu, |menu| menu.step(true), cx)
            }
            (Some(menu), key!(Left)) if sideways => {
                self.wild_select(menu, |menu| menu.step(false), cx)
            }
            (Some(menu), key!(PageDown) | key!(PageUp)) if shown => {
                let height = usize::from(cx.editor.tree.area().height).min(menu.matches.len());
                self.wild_select(menu, |menu| menu.page(event == key!(PageDown), height), cx)
            }
            // back to what was typed
            (Some(menu), ctrl!('e')) if shown => self.wild_put(menu.start, &menu.original, cx),
            (Some(_), ctrl!('y')) if shown => {}
            (Some(menu), key!(Up)) if files => {
                let pattern = wildmenu::parent(&menu.original);
                self.wild_enter(menu, Some(pattern), cx)
            }
            (Some(menu), key!(Down)) if files => {
                let selected = menu.selected.map(|at| menu.matches[at].text.as_str());
                let pattern = wildmenu::below(&menu.original, selected);
                self.wild_enter(menu, pattern, cx)
            }
            (menu, ctrl!('a')) => {
                // all matches of what was typed
                if let Some(menu) = menu.filter(|_| shown) {
                    self.wild_put(menu.start, &menu.original, cx);
                }
                self.wild_all(cx)
            }
            (_, key!(Tab)) => self.wild_start(false, cx),
            (_, shift!(Tab)) => self.wild_start(true, cx),
            (_, ctrl!('l')) => self.wild_longest(cx),
            (_, ctrl!('d')) => self.wild_list(shown || listed, cx),
            _ => return false,
        }
        true
    }

    /// Compute the cursor position after applying movement
    /// Taken from: <https://github.com/wez/wezterm/blob/e0b62d07ca9bf8ce69a61e30a3c20e7abc48ce7e/termwiz/src/lineedit/mod.rs#L516-L611>
    fn eval_movement(&self, movement: Movement) -> usize {
        match movement {
            Movement::BackwardChar(rep) => {
                (0..rep).fold(self.cursor, |cursor, _| cmdline::left(&self.line, cursor))
            }
            Movement::BackwardWord(rep) => {
                let char_indices: Vec<(usize, char)> = self.line.char_indices().collect();
                if char_indices.is_empty() {
                    return self.cursor;
                }
                let mut char_position = char_indices
                    .iter()
                    .position(|(idx, _)| *idx == self.cursor)
                    .unwrap_or(char_indices.len() - 1);

                for _ in 0..rep {
                    if char_position == 0 {
                        break;
                    }

                    let mut found = None;
                    for prev in (0..char_position - 1).rev() {
                        if is_word_sep(char_indices[prev].1) {
                            found = Some(prev + 1);
                            break;
                        }
                    }

                    char_position = found.unwrap_or(0);
                }
                char_indices[char_position].0
            }
            Movement::ForwardWord(rep) => {
                let char_indices: Vec<(usize, char)> = self.line.char_indices().collect();
                if char_indices.is_empty() {
                    return self.cursor;
                }
                let mut char_position = char_indices
                    .iter()
                    .position(|(idx, _)| *idx == self.cursor)
                    .unwrap_or(char_indices.len());

                for _ in 0..rep {
                    // Skip any non-whitespace characters
                    while char_position < char_indices.len()
                        && !is_word_sep(char_indices[char_position].1)
                    {
                        char_position += 1;
                    }

                    // Skip any whitespace characters
                    while char_position < char_indices.len()
                        && is_word_sep(char_indices[char_position].1)
                    {
                        char_position += 1;
                    }

                    // We are now on the start of the next word
                }
                char_indices
                    .get(char_position)
                    .map(|(i, _)| *i)
                    .unwrap_or_else(|| self.line.len())
            }
            Movement::ForwardChar(rep) => {
                (0..rep).fold(self.cursor, |cursor, _| cmdline::right(&self.line, cursor))
            }
            Movement::StartOfLine => 0,
            Movement::EndOfLine => self.line.len(),
            Movement::None => self.cursor,
        }
    }

    pub fn insert_char(&mut self, c: char, cx: &Context) {
        self.type_char(c, cx.editor);
    }

    /// Puts a typed character at the cursor: after `<Insert>` in the place
    /// of the character under the cursor.
    fn type_char(&mut self, c: char, editor: &Editor) {
        self.put_char(c);
        self.recalculate_completion(editor);
    }

    /// [`Prompt::type_char`] for one character of many: what the line
    /// completes to is not looked up.
    fn put_char(&mut self, c: char) {
        if self.overstrike {
            let end = cmdline::right(&self.line, self.cursor);
            self.line.replace_range(self.cursor..end, "");
        }
        self.line.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }

    /// Which history of the Oracle the lines entered here go to: that of
    /// the Ex lines or that of the search lines. `None` for a prompt
    /// inherited from Helix, which keeps its lines in a Register.
    fn history_kind(&self) -> Option<Kind> {
        match (&*self.prompt, self.history_register) {
            (":", Some(':')) => Some(Kind::Command),
            ("/" | "?", Some('/')) => Some(Kind::Search),
            _ => None,
        }
    }

    fn backslash_choices(
        shadowed: &[KeyEvent],
        language: helix_view::editor::InfoLanguage,
    ) -> Vec<(String, &'static str)> {
        let keys = [ctrl!('n'), ctrl!('g')]
            .iter()
            .filter(|key| !shadowed.contains(key))
            .map(crate::vim::keys::display)
            .collect::<Vec<_>>()
            .join(", ");
        let mut rows = Vec::new();
        if !keys.is_empty() {
            rows.push((
                keys,
                Label::new("Abandon command line", "명령줄 취소").get(language),
            ));
        }
        rows.push((
            Label::new("text", "텍스트").get(language).into(),
            Label::new("Insert CTRL-\\ before text", "텍스트 앞에 CTRL-\\ 입력").get(language),
        ));
        rows
    }

    /// A register listing or completion owns its space. Only the explicit
    /// character readers of the Ex and search lines get passive discovery.
    pub(crate) fn next_input_hint(
        &self,
        vim: &crate::vim::Engine,
        editor: &Editor,
    ) -> Option<helix_view::info::Info> {
        use helix_view::info::Info;
        if self.history_kind().is_none()
            || self.register.is_some()
            || self.listed
            || self.wild.is_some()
            || !self.completion.is_empty()
        {
            return None;
        }
        let language = editor.config().info_language;
        if let Some(reader) = self.special {
            Some(reader.hint(language))
        } else if !self.backslash {
            vim.mapping_hint(editor, MapMode::Cmdline, |raw, shadowed| match &raw[..] {
                [key] if *key == ctrl!('\\') => Self::backslash_choices(shadowed, language),
                keys => crate::vim::digraphs::Reader::pending_hint(keys, true, editor)
                    .map(|(key, doc)| vec![(key.into(), doc)])
                    .unwrap_or_default(),
            })
        } else {
            Some(Info::new(
                Label::new("Command line", "명령줄").get(language),
                &Self::backslash_choices(&[], language),
            ))
        }
    }

    /// The command line is given up: what was typed on it is in its
    /// history all the same.
    fn remember_abandoned(&self, editor: &mut Editor) {
        if let Some(kind) = self.history_kind().filter(|_| self.typed_in_prompt) {
            editor.cmdline_history.of_mut(kind).add(&self.line);
        }
    }

    /// `<Up>`, `<Down>` and their like: puts an `older` or a newer line of
    /// the history on the command line; with `filtered` one that begins
    /// as the command line did in front of the cursor. Returns whether
    /// there was such a line.
    fn recall(&mut self, cx: &mut Context, kind: Kind, older: bool, filtered: bool) -> bool {
        let lookfor = self
            .lookfor
            .get_or_insert_with(|| self.line[..self.cursor].to_string())
            .clone();
        let entries = cx.editor.cmdline_history.of(kind).entries();
        let prefix = filtered.then_some(lookfor.as_str());
        let Some(at) = cmdline::recall(entries, self.recalled, older, prefix) else {
            return false;
        };
        self.line = match at {
            Some(at) => entries[at].line.clone(),
            None => lookfor,
        };
        self.recalled = at;
        self.move_end();
        self.recalculate_completion(cx.editor);
        (self.callback_fn)(cx, &self.line, PromptEvent::Update);
        true
    }

    /// The key after `CTRL-R`: inserts the register it names or what it
    /// asks for of the text under the cursor.
    fn read_register(&mut self, key: KeyEvent, literal: bool, cx: &mut Context) -> EventResult {
        use cmdline::Object;
        // without `incsearch` the whole word is inserted, whatever is
        // typed of it
        let whole = !cx.editor.options.incsearch;
        let object = |prompt: &Self, cx: &Context, object| {
            let before = if whole {
                ""
            } else {
                &prompt.line[..prompt.cursor]
            };
            cmdline::object(cx.editor, object, before)
        };
        let text = match key {
            ctrl!('r') | ctrl!('o') if !literal => {
                self.register = Some(true);
                return EventResult::Consumed(None);
            }
            // gives the command line up
            ctrl!('c') => return self.key(key, cx),
            ctrl!('w') => object(self, cx, Object::Word),
            ctrl!('a') => object(self, cx, Object::BigWord),
            ctrl!('l') => object(self, cx, Object::Line),
            ctrl!('f') => object(self, cx, Object::File),
            ctrl!('p') => object(self, cx, Object::FoundFile),
            KeyEvent {
                code: KeyCode::Char(name),
                modifiers,
            } if (modifiers - KeyModifiers::SHIFT).is_empty() => {
                cmdline::register_text(cx.editor, name)
            }
            _ => None,
        };
        // the list of the registers goes
        self.recalculate_completion(cx.editor);
        let Some(text) = text else {
            return EventResult::Consumed(None);
        };
        if literal {
            text.chars().for_each(|c| self.put_char(c));
            self.recalculate_completion(cx.editor);
            (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            return EventResult::Consumed(None);
        }
        self.paste_as_typed(&text, cx)
    }

    /// Inserts `text` as if it were typed: the characters that are keys of
    /// the command line do what the keys do, except those that would end
    /// it. If a `CTRL-H` leaves the command line all the same, what is left
    /// of the text is typed in the mode that follows.
    fn paste_as_typed(&mut self, text: &str, cx: &mut Context) -> EventResult {
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            let waits = self.special.is_some() || self.register.is_some();
            match c {
                // an abbreviation and the language mappings: nothing here
                '\x1d' | '\x1e' if !waits => continue,
                // with no character after it to take, `CTRL-V` is one itself
                '\x16' | '\x11' if !waits && chars.as_str().is_empty() => {
                    self.put_char(c);
                    continue;
                }
                // the keys that edit, read a character specially, insert
                // a register or recall a line
                '\x08' | '\x17' | '\x15' | '\x02' | '\x05' | '\x16' | '\x11' | '\x0b' | '\x12'
                | '\x10' | '\x0e' | '\x01' | '\x04' | '\x06' => {}
                '\x1a' if !waits && self.is_ex_line() => {
                    if wildmenu::expand(cx.editor, &self.line[..self.cursor]).is_some() {
                        self.wild_key(key!(Tab), cx);
                    } else {
                        self.put_char(c);
                    }
                    continue;
                }
                _ if waits => {}
                _ => {
                    self.wild = None;
                    if std::mem::take(&mut self.listed) {
                        cx.editor.autoinfo = None;
                    }
                    self.put_char(c);
                    continue;
                }
            }
            let recalls = !waits && self.wild.is_none() && matches!(c, '\x10' | '\x0e');
            let was = self.recalled;
            match self.key(cmdline::key_of(c), cx) {
                EventResult::Consumed(None) | EventResult::Ignored(None) => {}
                EventResult::Consumed(Some(callback)) | EventResult::Ignored(Some(callback)) => {
                    // Register input quotes command-line terminators before
                    // they are read. The quoting survives a CTRL-F that
                    // hands the rest of the register to the window.
                    let rest: Vec<KeyEvent> = chars
                        .flat_map(|c| {
                            let quote =
                                matches!(c, '\x1b' | '\r' | '\n' | '\x03').then(|| ctrl!('v'));
                            quote.into_iter().chain([cmdline::key_of(c)])
                        })
                        .collect();
                    return EventResult::Consumed(Some(Box::new(move |compositor, cx| {
                        callback(compositor, cx);
                        if let Some(view) = compositor.find::<ui::EditorView>() {
                            view.vim().typeahead().execute(rest);
                        }
                    })));
                }
            }
            // no line to recall: the rest is not typed
            if recalls && self.recalled == was {
                break;
            }
        }
        self.recalculate_completion(cx.editor);
        (self.callback_fn)(cx, &self.line, PromptEvent::Update);
        EventResult::Consumed(None)
    }

    pub fn insert_str(&mut self, s: &str, editor: &Editor) {
        self.line.insert_str(self.cursor, s);
        self.cursor += s.len();
        self.recalculate_completion(editor);
    }

    pub fn move_cursor(&mut self, movement: Movement) {
        let pos = self.eval_movement(movement);
        self.cursor = pos
    }

    pub fn move_start(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.line.len();
    }

    pub fn delete_char_backwards(&mut self, editor: &Editor) {
        let pos = self.eval_movement(Movement::BackwardChar(1));
        self.line.replace_range(pos..self.cursor, "");
        self.cursor = pos;

        self.recalculate_completion(editor);
    }

    pub fn delete_char_forwards(&mut self, editor: &Editor) {
        let pos = self.eval_movement(Movement::ForwardChar(1));
        self.line.replace_range(self.cursor..pos, "");

        self.recalculate_completion(editor);
    }

    /// `CTRL-W`: deletes the word in front of the cursor.
    fn delete_vim_word_backwards(&mut self, editor: &Editor) {
        let iskeyword = abbrev::keyword_option(editor);
        let pos = cmdline::word_before(&self.line, self.cursor, &iskeyword);
        self.line.replace_range(pos..self.cursor, "");
        self.cursor = pos;

        self.recalculate_completion(editor);
    }

    /// Whether this is a command line of the Oracle: `:`, `/` or `?`.
    pub(crate) fn is_command_line(&self) -> bool {
        matches!(&*self.prompt, ":" | "/" | "?")
    }

    /// `<LeftMouse>`: puts the cursor on the character that was clicked,
    /// after the last one for a click behind the line.
    fn click(&mut self, row: u16, column: u16) {
        let area = self.line_area;
        if area.height == 0 || row != area.y {
            return;
        }
        let anchor = self.anchor.min(self.line.len());
        let column = usize::from(column.saturating_sub(area.x));
        self.cursor = anchor + cmdline::at_column(&self.line[anchor..], column);
    }

    pub fn delete_word_backwards(&mut self, editor: &Editor) {
        let pos = self.eval_movement(Movement::BackwardWord(1));
        self.line.replace_range(pos..self.cursor, "");
        self.cursor = pos;

        self.recalculate_completion(editor);
    }

    pub fn delete_word_forwards(&mut self, editor: &Editor) {
        let pos = self.eval_movement(Movement::ForwardWord(1));
        self.line.replace_range(self.cursor..pos, "");

        self.recalculate_completion(editor);
    }

    pub fn kill_to_start_of_line(&mut self, editor: &Editor) {
        let pos = self.eval_movement(Movement::StartOfLine);
        self.line.replace_range(pos..self.cursor, "");
        self.cursor = pos;

        self.recalculate_completion(editor);
    }

    pub fn change_history(
        &mut self,
        cx: &mut Context,
        register: char,
        direction: CompletionDirection,
    ) {
        (self.callback_fn)(cx, &self.line, PromptEvent::Abort);
        let mut values = match cx.editor.registers.history(register, cx.editor) {
            Some(values) if values.len() > 0 => values.rev(),
            _ => return,
        };

        let end = values.len().saturating_sub(1);

        let index = match direction {
            CompletionDirection::Forward => self.history_pos.map_or(0, |i| i + 1),
            CompletionDirection::Backward => self
                .history_pos
                .unwrap_or_else(|| values.len())
                .saturating_sub(1),
        }
        .min(end);

        self.line = values.nth(index).unwrap().to_string();
        // Appease the borrow checker.
        drop(values);

        self.history_pos = Some(index);

        self.move_end();
        (self.callback_fn)(cx, &self.line, PromptEvent::Update);
        self.recalculate_completion(cx.editor);
    }

    pub fn change_completion_selection(&mut self, direction: CompletionDirection) {
        if self.completion.is_empty() {
            return;
        }

        let index = match direction {
            CompletionDirection::Forward => self.selection.map_or(0, |i| i + 1),
            CompletionDirection::Backward => {
                self.selection.unwrap_or(0) + self.completion.len() - 1
            }
        } % self.completion.len();

        self.selection = Some(index);

        let (range, item) = &self.completion[index];

        self.line.replace_range(range.clone(), &item.content);

        self.move_end();
    }

    pub fn exit_selection(&mut self) {
        self.selection = None;
    }
}

const BASE_WIDTH: u16 = 30;

impl Prompt {
    pub fn render_prompt(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        let theme = &cx.editor.theme;
        let prompt_color = theme.get("ui.text");
        let completion_color = theme.get("ui.menu");
        let selected_color = theme.get("ui.menu.selected");
        let suggestion_color = theme.get("ui.text.inactive");
        let background = theme.get("ui.background");
        // completion

        let max_len = self
            .completion
            .iter()
            .map(|(_, completion)| completion.content.len() as u16)
            .max()
            .unwrap_or(BASE_WIDTH)
            .max(BASE_WIDTH);

        let cols = std::cmp::max(1, area.width / max_len);
        let col_width = (area.width.saturating_sub(cols)) / cols;

        let height = (self.completion.len() as u16)
            .div_ceil(cols)
            .min(10) // at most 10 rows (or less)
            .min(area.height.saturating_sub(1));

        let completion_area = Rect::new(
            area.x,
            (area.height - height).saturating_sub(1),
            area.width,
            height,
        );

        if completion_area.height > 0 && !self.completion.is_empty() {
            let area = completion_area;
            let background = theme.get("ui.menu");

            let items = height as usize * cols as usize;

            let offset = self
                .selection
                .map(|selection| selection / items * items)
                .unwrap_or_default();

            surface.clear_with(area, background);

            let mut row = 0;
            let mut col = 0;

            for (i, (_range, completion)) in
                self.completion.iter().enumerate().skip(offset).take(items)
            {
                let is_selected = Some(i) == self.selection;

                let completion_item_style = if is_selected {
                    selected_color
                } else {
                    completion_color.patch(completion.style)
                };

                surface.set_stringn(
                    area.x + col * (1 + col_width),
                    area.y + row,
                    &completion.content,
                    col_width.saturating_sub(1) as usize,
                    completion_item_style,
                );

                row += 1;
                if row > area.height - 1 {
                    row = 0;
                    col += 1;
                }
            }
        }

        let wild_shown = self
            .wild
            .as_ref()
            .is_some_and(|menu| menu.display == wildmenu::Display::Popup);
        // the popup menu and the listing of `CTRL-D` are in its place
        let available = area.clip_bottom((height + 1).max(2)); // prompt, completions and status
        if !wild_shown && !self.listed && available.height >= 3 && available.width >= 6 {
            if let Some(doc) = (self.doc_fn)(&self.line, cx.editor.config().info_language) {
                let width = available.width.min(BASE_WIDTH * 3);
                let text = tui::text::Text::from(doc);
                let paragraph = Paragraph::new(&text).wrap(Wrap { trim: false });
                // Measure with the same word wrapping as rendering, inside
                // both borders and the one-cell margins.
                let (_, lines) = paragraph.required_size(width - 4);
                let height = (lines + 2).min(available.height);
                let area = Rect::new(available.x, available.bottom() - height, width, height);
                let background = theme.get("ui.help");
                surface.clear_with(area, background);
                let block = Block::bordered().border_style(background);
                let inner = block.inner(area).inner(Margin::horizontal(1));
                block.render(area, surface);
                paragraph.render(inner, surface);
            }
        }

        let line = area.height - 1;
        surface.clear_with(area.clip_top(line), background);
        // render buffer text
        surface.set_string(area.x, area.y + line, &self.prompt, prompt_color);

        self.line_area = area
            .clip_left(self.prompt.len() as u16)
            .clip_top(line)
            .clip_right(2);

        if self.line.is_empty() {
            self.anchor = 0;
            // Show the most recently entered value as a suggestion.
            let suggestion = match self.history_kind() {
                // the command line of the Oracle shows no line before one is typed
                Some(_) => None,
                None => self.first_history_completion(cx.editor),
            };
            if let Some(suggestion) = suggestion {
                surface.set_string(
                    self.line_area.x,
                    self.line_area.y,
                    &suggestion,
                    suggestion_color,
                );
            }
        } else if let Some((language, loader)) = self.language.as_ref() {
            let mut text: ui::text::Text = crate::ui::markdown::highlighted_code_block(
                &self.line,
                language,
                Some(&cx.editor.theme),
                &loader.load(),
                None,
            )
            .into();
            text.render(self.line_area, surface, cx);
        } else {
            let line_width = self.line_area.width as usize;

            if self.line.width() < line_width {
                self.anchor = 0;
            } else if self.cursor <= self.anchor {
                // Ensure the grapheme under the cursor is in view.
                self.anchor = self.line[..self.cursor]
                    .grapheme_indices(true)
                    .next_back()
                    .map(|(i, _)| i)
                    .unwrap_or_default();
            } else if self.line[self.anchor..self.cursor].width() > line_width {
                // Set the anchor to the last grapheme cluster before the width is exceeded.
                let mut width = 0;
                self.anchor = self.line[..self.cursor]
                    .grapheme_indices(true)
                    .rev()
                    .find_map(|(idx, g)| {
                        width += g.width();
                        if width > line_width {
                            Some(idx + g.len())
                        } else {
                            None
                        }
                    })
                    .unwrap();
            }

            self.truncate_start = self.anchor > 0;
            self.truncate_end = self.line[self.anchor..].width() > line_width;

            // if we keep inserting characters just before the end elipsis, we move the anchor
            // so that those new characters are displayed
            if self.truncate_end && self.line[self.anchor..self.cursor].width() >= line_width {
                // Move the anchor forward by one non-zero-width grapheme.
                self.anchor += self.line[self.anchor..]
                    .grapheme_indices(true)
                    .find_map(|(idx, g)| {
                        if g.width() > 0 {
                            Some(idx + g.len())
                        } else {
                            None
                        }
                    })
                    .unwrap();
            }

            surface.set_string_anchored(
                self.line_area.x,
                self.line_area.y,
                self.truncate_start,
                self.truncate_end,
                &self.line.as_str()[self.anchor..],
                line_width,
                |_| prompt_color,
            );
        }
        // the popup menu of the matches: above the command line, at the name
        // that is completed, where the command line shows it
        if let Some(menu) = self
            .wild
            .as_mut()
            .filter(|menu| menu.display == wildmenu::Display::Popup)
        {
            let height = menu
                .matches
                .len()
                .min(usize::from(area.height.saturating_sub(1)));
            menu.scroll(height);
            let widest = menu.matches.iter().map(|m| m.shown.width()).max();
            let text = menu.text();
            let name_at = match menu.kind {
                wildmenu::Kind::Files { .. } => {
                    text.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1)
                }
                wildmenu::Kind::Names => 0,
            };
            // a command line wider than the screen shows what is after
            // `anchor`; a name that begins before it is at the left edge
            let name_at = (menu.start + name_at).min(self.line.len());
            let before = self.line.get(self.anchor.min(name_at)..name_at);
            let column = self.prompt.len() + before.map_or(0, |before| before.width());
            let place = wildmenu::place(column, widest.unwrap_or(0), area.width.into());
            let top = area.height.saturating_sub(1) as usize - height;
            let shown = menu.matches.iter().enumerate().skip(menu.top).take(height);
            for (row, (at, found)) in shown.enumerate() {
                let style = if Some(at) == menu.selected {
                    selected_color
                } else {
                    completion_color
                };
                let y = area.y + (top + row) as u16;
                let row = Rect::new(area.x + place.x as u16, y, place.width as u16, 1);
                surface.clear_with(row, style);
                let cells = place.width - place.blank;
                surface.set_stringn(row.x + place.blank as u16, y, &found.shown, cells, style);
            }
        }
    }
}

impl Component for Prompt {
    fn handle_event(&mut self, event: &Event, cx: &mut Context) -> EventResult {
        let event = match event {
            Event::Paste(data) => {
                self.wild = None;
                self.insert_str(data, cx.editor);
                self.recalculate_completion(cx.editor);
                return EventResult::Consumed(None);
            }
            Event::Key(event) => *event,
            Event::Resize(..) => return EventResult::Consumed(None),
            // Prompt is a modal and should consume mouse events so clicks don't fall
            // through to the editor underneath
            Event::Mouse(mouse) => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    self.wild = None;
                    self.click(mouse.row, mouse.column);
                }
                return EventResult::Consumed(None);
            }
            _ => return EventResult::Ignored(None),
        };

        // a recalled line is looked for anew after any other key
        if !matches!(
            event,
            key!(Up)
                | key!(Down)
                | shift!(Up)
                | shift!(Down)
                | key!(PageUp)
                | key!(PageDown)
                | ctrl!('p')
                | ctrl!('n')
                | key!(Left)
                | key!(Right)
        ) {
            self.lookfor = None;
        }
        self.key(event, cx)
    }

    fn render(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        self.render_prompt(area, surface, cx)
    }

    /// Command-line mode mappings and abbreviations apply, except to the
    /// character a command such as `CTRL-V` waits for.
    fn typeahead_focus(&self, editor: &Editor) -> Option<Focus> {
        if self.register.is_some()
            || self.special.is_some()
            || self.backslash
            || !matches!(self.history_register, Some(':' | '/' | '?'))
        {
            return Some(Focus::default());
        }
        Some(Focus {
            mode: Some(MapMode::Cmdline),
            count_pending: false,
            before: abbrev::before_cmdline_cursor(editor, &self.line, self.cursor),
        })
    }

    fn cursor(&self, area: Rect, editor: &Editor) -> (Option<Position>, CursorKind) {
        let area = area
            .clip_left(self.prompt.len() as u16)
            .clip_right(if self.prompt.is_empty() { 2 } else { 0 });

        let mut col = area.left() as usize + self.line[self.anchor..self.cursor].width();

        // ensure the cursor does not go beyond elipses
        if self.truncate_end
            && self.line[self.anchor..self.cursor].width() >= self.line_area.width as usize
        {
            col -= 1;
        }

        if self.truncate_start && self.cursor == self.anchor {
            col += self.line[self.cursor..]
                .graphemes(true)
                .next()
                .map_or(0, |g| g.width());
        }

        let line = area.height as usize - 1;

        (
            Some(Position::new(area.y as usize + line, col)),
            editor.config().cursor_shape.from_mode(Mode::Insert),
        )
    }
}

impl Prompt {
    /// Takes one key: a typed one, or a character of a register that is
    /// inserted as if it were typed.
    fn key(&mut self, mut event: KeyEvent, cx: &mut Context) -> EventResult {
        // `CTRL-C` gives up a digraph and the command line with it
        if event == ctrl!('c') && self.special.is_some_and(|reader| reader.is_digraph()) {
            self.special = None;
        }
        if let Some(mut reader) = self.special.take() {
            use crate::vim::digraphs::Read;
            let unread = match reader.feed(event, &cx.editor.digraphs) {
                Read::More => {
                    self.special = Some(reader);
                    return EventResult::Consumed(None);
                }
                Read::Cancelled => return EventResult::Consumed(None),
                Read::Name { name, .. } => {
                    self.insert_str(&name, cx.editor);
                    None
                }
                Read::Char { c, unread } => {
                    // the line feed stands for the character NUL
                    let c = if c == '\n' { '\0' } else { c };
                    self.type_char(c, cx.editor);
                    unread
                }
            };
            (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            // the key that ended a number is typed after it
            match unread {
                Some(key) => event = key,
                None => return EventResult::Consumed(None),
            }
        }

        let close_fn = EventResult::Consumed(Some(Box::new(|compositor: &mut Compositor, _| {
            // remove the layer
            compositor.pop();
        })));

        // the keys that complete, unless a key waits for this one
        if self.register.is_none() && !self.backslash && self.wild_key(event, cx) {
            return EventResult::Consumed(None);
        }

        if let Some(literal) = self.register.take() {
            return self.read_register(event, literal, cx);
        }
        // `CTRL-V`, `CTRL-Q` and `CTRL-K` read a character specially
        if let Some(reader) = crate::vim::digraphs::Reader::started_by(event, true) {
            self.special = Some(reader);
            return EventResult::Consumed(None);
        }

        if std::mem::take(&mut self.backslash) {
            match event {
                // `CTRL-\ CTRL-N` and `CTRL-\ CTRL-G` abandon the line
                ctrl!('n') | ctrl!('g') => event = key!(Esc),
                // before any other key the `CTRL-\` is a typed character
                _ => {
                    self.insert_str("\x1c", cx.editor);
                    (self.callback_fn)(cx, &self.line, PromptEvent::Update);
                }
            }
        } else if event == ctrl!('\\') {
            self.backslash = true;
            return EventResult::Consumed(None);
        }
        // The keys that are another key: `CTRL-M` and `CTRL-J` (`<NL>`) are
        // `<CR>`, `CTRL-[` is `<Esc>`, `CTRL-H` is `<BS>`. `<BS>` and `<Del>`
        // on an empty command line leave it.
        event = match event {
            ctrl!('m') | ctrl!('j') => key!(Enter),
            ctrl!('[') => key!(Esc),
            ctrl!('h') => key!(Backspace),
            event => event,
        };
        if matches!(event, key!(Backspace) | key!(Delete))
            && self.line.is_empty()
            && self.is_command_line()
        {
            event = key!(Esc);
        }

        if self.history_register == Some('/') && matches!(&*self.prompt, "/" | "?") {
            match event {
                key!(Enter) | ctrl!('c') | key!(Esc) => {
                    let line = (event == key!(Enter)).then(|| self.line.clone());
                    if line.is_none() {
                        self.remember_abandoned(cx.editor);
                    }
                    (self.callback_fn)(cx, &self.line, PromptEvent::Abort);
                    return crate::vim::search::finish_line(line);
                }
                ctrl!('g') | ctrl!('t') => {
                    crate::vim::search::step_preview(cx.editor, event == ctrl!('g'));
                    return EventResult::Consumed(None);
                }
                _ => {}
            }
        }

        match event {
            ctrl!('c') | key!(Esc) => {
                self.remember_abandoned(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Abort);
                return close_fn;
            }
            // The keys of the Oracle's command line. The Helix keys the
            // Oracle leaves free stay beside them (`ALT-B`, `ALT-F`, …).
            shift!(Left) | ctrl!(Left) => self.cursor = cmdline::word_left(&self.line, self.cursor),
            shift!(Right) | ctrl!(Right) => {
                self.cursor = cmdline::word_right(&self.line, self.cursor)
            }
            alt!('b') => self.move_cursor(Movement::BackwardWord(1)),
            alt!('f') => self.move_cursor(Movement::ForwardWord(1)),
            key!(Left) => self.move_cursor(Movement::BackwardChar(1)),
            // `CTRL-F` (`cedit`): the cmdline window opens with the line
            ctrl!('f') if self.history_kind().is_some() => {
                if cx.editor.in_cmdwin() {
                    return EventResult::Consumed(None);
                }
                let kind = self.prompt.chars().next().unwrap_or(':');
                let (line, cursor) = (self.line.clone(), self.cursor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Abort);
                return EventResult::Consumed(Some(Box::new(move |compositor, cx| {
                    compositor.pop();
                    if let Some(view) = compositor.find::<ui::EditorView>() {
                        if let EventResult::Consumed(Some(callback)) =
                            view.open_cmdwin(kind, line, cursor, cx)
                        {
                            callback(compositor, cx);
                        }
                    }
                })));
            }
            ctrl!('f') | key!(Right) => self.move_cursor(Movement::ForwardChar(1)),
            ctrl!('e') | key!(End) => self.move_end(),
            ctrl!('b') | ctrl!('a') | key!(Home) => self.move_start(),
            key!(Insert) => self.overstrike = !self.overstrike,
            ctrl!('w') => {
                self.delete_vim_word_backwards(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            alt!(Backspace) | ctrl!(Backspace) => {
                self.delete_word_backwards(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            alt!('d') | alt!(Delete) | ctrl!(Delete) => {
                self.delete_word_forwards(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            ctrl!('u') => {
                self.kill_to_start_of_line(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            key!(Backspace) | shift!(Backspace) => {
                self.delete_char_backwards(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            // at the end of the line `<Del>` deletes the character in front
            // of the cursor
            key!(Delete) if self.cursor == self.line.len() => {
                self.delete_char_backwards(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            ctrl!('d') | key!(Delete) => {
                self.delete_char_forwards(cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            ctrl!('s') => {
                let (view, doc) = current!(cx.editor);
                let text = doc.text().slice(..);

                use helix_core::textobject;
                let range = textobject::textobject_word(
                    text,
                    doc.selection(view.id).primary(),
                    textobject::TextObject::Inside,
                    1,
                    false,
                );
                let line = text.slice(range.from()..range.to()).to_string();
                if !line.is_empty() {
                    self.insert_str(line.as_str(), cx.editor);
                    (self.callback_fn)(cx, &self.line, PromptEvent::Update);
                }
            }
            key!(Enter) => {
                if self.selection.is_some() && self.line.ends_with(std::path::MAIN_SEPARATOR) {
                    self.recalculate_completion(cx.editor);
                } else {
                    // an empty Ex line is entered as it is; an empty
                    // prompt of Helix stands for the line entered last
                    let last_item = match self.history_kind() {
                        Some(_) => None,
                        None => self.first_history_completion(cx.editor),
                    }
                    .map(|entry| entry.to_string())
                    .unwrap_or_default();
                    if let Some(kind) = self.history_kind().filter(|_| self.typed_in_prompt) {
                        cx.editor.cmdline_history.of_mut(kind).add(&self.line);
                    }

                    // handle executing with last command in history if nothing entered
                    cx.editor.ex.entered = false;
                    let input = if self.line.is_empty() {
                        &last_item
                    } else {
                        let by_normal =
                            self.history_register == Some(':') && cx.editor.ex.normal_of.is_some();
                        if by_normal {
                            // entered by the keys of a `:normal`: the
                            // register `:` takes the line of the `:normal`
                            let ex = &mut cx.editor.ex;
                            ex.normal_is_held |= ex.normal_of == cx.editor.registers.newest(':');
                        } else if last_item != self.line
                            && (self.history_register != Some(':') || self.typed_in_prompt)
                        {
                            // store in history
                            if let Some(register) = self.history_register {
                                if let Err(err) =
                                    cx.editor.registers.push(register, self.line.clone())
                                {
                                    cx.editor.set_error(err.to_string());
                                }
                                cx.editor.ex.entered = register == ':';
                            };
                        }

                        &self.line
                    };

                    (self.callback_fn)(cx, input, PromptEvent::Validate);

                    return close_fn;
                }
            }
            // `<Up>` and `<Down>` recall a line that begins as this one
            // does; the other keys recall the next one
            key!(Up)
            | key!(Down)
            | shift!(Up)
            | shift!(Down)
            | key!(PageUp)
            | key!(PageDown)
            | ctrl!('p')
            | ctrl!('n') => {
                let older = matches!(event, key!(Up) | shift!(Up) | key!(PageUp) | ctrl!('p'));
                let filtered = matches!(event, key!(Up) | key!(Down));
                match (self.history_kind(), self.history_register) {
                    (Some(kind), _) => {
                        self.recall(cx, kind, older, filtered);
                    }
                    (None, Some(register)) if older => {
                        self.change_history(cx, register, CompletionDirection::Backward)
                    }
                    (None, Some(register)) => {
                        self.change_history(cx, register, CompletionDirection::Forward)
                    }
                    (None, None) => {}
                }
            }
            // on a command line of the Oracle these complete or are typed
            key!(Tab) => {
                self.change_completion_selection(CompletionDirection::Forward);
                // if single completion candidate is a directory list content in completion
                if self.completion.len() == 1 && self.line.ends_with(std::path::MAIN_SEPARATOR) {
                    self.recalculate_completion(cx.editor);
                }
                (self.callback_fn)(cx, &self.line, PromptEvent::Update)
            }
            shift!(Tab) => {
                self.change_completion_selection(CompletionDirection::Backward);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update)
            }
            // `CTRL-Y`: there is no modeless selection to copy, and the
            // key is a typed character
            // No language mappings: consume the toggle without typing a caret.
            ctrl!('^') if self.is_command_line() => {}
            ctrl!('y') if self.is_command_line() => {
                self.type_char('\x19', cx.editor);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            // `CTRL-R`: the next key names what is inserted. The registers
            // are listed meanwhile.
            ctrl!('r') => {
                self.completion = cx
                    .editor
                    .registers
                    .iter_preview()
                    .map(|(ch, preview)| (0.., format!("{} {}", ch, &preview).into()))
                    .collect();
                self.register = Some(false);
                return EventResult::Consumed(None);
            }
            // any char event that's not mapped to any other combo
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers: _,
            } => {
                self.insert_char(c, cx);
                (self.callback_fn)(cx, &self.line, PromptEvent::Update);
            }
            _ => (),
        };

        EventResult::Consumed(None)
    }
}
