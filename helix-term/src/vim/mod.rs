//! The vim engine: the only key handler of the editor.
//!
//! Keys reach it through one [typeahead queue](typeahead). In Normal mode it
//! is a state machine that reads `[count] ["register] [count] command`, where
//! a command is a Motion, an Operator followed by `[count]` and a Motion or
//! Text object, or any other Normal-mode command. In Insert mode a key is an
//! Insert-mode command or text.
//!
//! What each key does is not written here. Every key family has a module
//! that adds its bindings to the [`Bindings`] in its `register` function;
//! adding a binding to one family needs no edit in another family's module.
//! A key no family has bound does nothing.

pub mod bindings;
mod fallback;
pub mod keys;
pub mod text;
pub mod typeahead;

// The key families.
pub mod abbrev;
pub mod arglist;
pub mod buffers;
pub mod cmdline;
pub mod completion;
pub mod digraphs;
pub mod ex;
pub mod files;
pub mod fold;
mod goto_file;
pub mod help;
mod inherited;
pub mod insert;
pub mod jumps;
pub mod language;
pub mod leader;
pub mod lsp;
pub mod lsp_lists;
pub mod macros;
pub mod mapping;
pub mod marks;
pub mod misc;
mod modifiable;
pub mod motions;
mod objects;
pub mod operators;
pub mod options;
pub mod persist;
pub mod quickfix;
pub(crate) mod ranges;
pub mod registers;
pub mod repeat;
pub mod replace;
pub mod scroll;
pub mod search;
pub mod surround;
pub mod tabs;
pub mod tags;
pub mod textobjects;
pub mod ts_objects;
pub mod tutor;
pub mod undo;
pub mod visual;
pub mod visual_block;
pub mod visual_objects;
pub mod wildmenu;
pub mod windows;
mod word_search;

use helix_core::{Range, RopeSlice, Selection, Transaction};
use helix_view::{
    document::Mode,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    mappings::MapMode,
    Editor,
};

use crate::{
    commands::{self, MappableCommand},
    events::{EditKind, OnModeSwitch, PostCommand},
    guidance::{self, Label},
};

pub use bindings::{
    Arg, Bindings, Command, Motion, MotionCx, MotionKind, Operator, Refused, Region, RegionKind,
    Target, TextObject,
};
pub use insert::InsertSession;
pub use typeahead::{Focus, Input, Next};

use bindings::{Found, Lookup};
use repeat::Change;
use typeahead::Typeahead;

/// The largest count that can be typed; further digits are ignored.
const MAX_COUNT: usize = 99_999_999;

/// The type `v`, `V` or `CTRL-V` forces on the Motion of an Operator.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Forced {
    Charwise,
    Linewise,
    Blockwise,
}

/// What a command that asked for one more character does with it.
type Reader = Box<dyn FnOnce(&mut Cx, char)>;

/// The Normal-mode command being typed.
#[derive(Default)]
struct Pending {
    /// The product of the counts that are complete.
    count: Option<usize>,
    /// The digits of the count being typed.
    digits: Option<usize>,
    register: Option<char>,
    /// `"` was typed and the register name follows.
    register_follows: bool,
    forced: Option<Forced>,
    /// The Operator that waits for its Motion or Text object, with its keys.
    operator: Option<(Operator, Vec<KeyEvent>)>,
    /// A search entered through the cmdline window moved the cursor, but
    /// the Operator still begins at the position before that search.
    search_origin: Option<usize>,
    /// The keys typed so far of a command of several keys.
    keys: Vec<KeyEvent>,
    /// The count typed between the keys of the command, as in `z5l`.
    inner_count: Option<usize>,
    /// The binding that waits for its character argument.
    wants_arg: Option<Found>,
    /// The binding that waits for the line being typed on the command line.
    wants_line: Option<Found>,
    /// The reader of the character being typed specially, after `CTRL-V`
    /// or `CTRL-K`: in Insert mode, or as the argument `wants_arg` waits for.
    special: Option<digraphs::Reader>,
    /// The Insert-mode keys typed so far of a command of several keys.
    insert_keys: Vec<KeyEvent>,
    /// Every key typed for this command, for the pending-key display.
    shown: Vec<KeyEvent>,
}

impl Pending {
    /// Ends the count being typed and multiplies it into the count.
    fn end_count(&mut self) {
        if let Some(digits) = self.digits.take() {
            self.count = Some(
                self.count
                    .map_or(digits, |count| count.saturating_mul(digits).min(MAX_COUNT)),
            );
        }
    }
}

impl Forced {
    fn by_key(key: KeyEvent) -> Option<Self> {
        match key.unmodified_char() {
            Some('v') => Some(Self::Charwise),
            Some('V') => Some(Self::Linewise),
            _ if key == crate::ctrl!('v') => Some(Self::Blockwise),
            _ => None,
        }
    }
}

/// A digit or Delete at the beginning of a command or Operator's Motion.
fn advance_count(key: KeyEvent, digits: &mut Option<usize>) -> bool {
    if key.modifiers != KeyModifiers::NONE {
        return false;
    }
    match key.code {
        KeyCode::Char(d @ '0'..='9') if d != '0' || digits.is_some() => {
            *digits = Some((digits.unwrap_or(0) * 10 + (d as usize - '0' as usize)).min(MAX_COUNT));
        }
        KeyCode::Delete if digits.is_some() => *digits = digits.map(|n| n / 10).filter(|&n| n > 0),
        _ => return false,
    }
    true
}

/// What the engine remembers between keys, apart from the bindings.
#[derive(Default)]
pub struct State {
    pub typeahead: Typeahead,
    pending: Pending,
    pub insert: Option<InsertSession>,
    visual_anchor: usize,
    visual_shape: Option<visual::Shape>,
    /// The Visual region was selected by the dot command, for the Change
    /// it repeats.
    visual_repeated: bool,
    /// The command being run ended Visual mode itself.
    visual_finished: bool,
    /// How much the dot command selected for the Change it repeats: the
    /// Change stays one of that much text, however much of it was there.
    repeated_amount: Option<repeat::Amount>,
    /// What blockwise Visual mode remembers.
    block: visual_block::Memory,
    /// The screen column vertical Motions aim for; `None` when it is the
    /// column of the cursor.
    pub want_column: Option<usize>,
    /// Where the Motion being run starts from in place of the cursor: a
    /// Motion over words and a search leave a closed fold from its end
    /// or its start.
    motion_from: Option<usize>,
    /// The character search `;` and `,` repeat.
    pub last_find: std::cell::Cell<Option<motions::Find>>,
    /// The character search across lines that `:repeat-find-char` repeats.
    last_wide_find: Option<inherited::WideFind>,
    /// The motion of the Leader menu that `:repeat-last-motion` does again,
    /// by its Ex name.
    last_motion: Option<&'static str>,
    /// The window does not follow the cursor for now: typed text is being
    /// repeated for a count.
    follow_held: Option<insert::FollowHeld>,
    /// The last Change, which the dot command repeats.
    pub redo: Option<Change>,
    /// The Change being made.
    change: Option<Change>,
    /// Line and column of the cursor when the Change being made began: where
    /// undo and redo of it put the cursor.
    change_origin: Option<(usize, usize)>,
    /// The command that ran waits for one more character.
    reader: Option<(Label, Reader)>,
    /// The command that runs could not do what it was asked.
    failed: bool,
    /// The character argument of the command that runs was typed after
    /// `CTRL-V`, or is the `CTRL-K` no digraph followed: it is taken as it
    /// is, so a tab is no indent and the character NUL no line break.
    pub(crate) literal_arg: bool,
    /// The Operator that runs was typed doubled, as `gcc`.
    doubled: bool,
    /// The Operator that runs was given a Text object.
    on_object: bool,
    /// Where the Operator started before its object selected Visual lines.
    object_origin: Option<usize>,
    /// The Motion of the Operator that runs went to the end of the line and
    /// wants to stay there, as `$` does.
    to_line_end: bool,
    /// The screen column the Motion of the Operator that runs sets for
    /// vertical Motions, if it sets one: `|`, `<Home>`, `g$` and `g_` do.
    motion_want: Option<usize>,
    /// The Operator that runs was given a Motion, in Normal mode.
    by_motion: bool,
    /// What the Motion that ran last has to say: why it could not move, or
    /// why it is no jump although it moved.
    motion_error: std::cell::Cell<Option<&'static str>>,
    undo_lines: Option<helix_view::marks::UndoLines>,
    /// Where the text typed in this stay in Insert mode begins: an
    /// abbreviation is looked for after it only.
    insert_start: Option<usize>,
    /// The window `want_column` belongs to, and what the other windows
    /// left behind: the column is kept by window.
    window: windows::WantColumns,
    /// What was typed in the Insert-mode session that ended last: what
    /// Insert-mode `CTRL-A` types again.
    last_insert: Vec<Input>,
    /// Insert-mode `CTRL-O` was typed: Insert mode goes on after one
    /// Normal-mode command.
    insert_restart: Option<insert::Restart>,
    /// The Insert completion going on.
    completion: Option<completion::Completion>,
    /// The sub-mode of Insert mode `CTRL-X` began.
    ctrl_x: Option<completion::CtrlX>,
    /// Recipient at an actual partial mapping wait, including an untimed one.
    mapping_wait: Option<MapMode>,
    /// The cmdline window the command that ran asked for.
    cmdwin_request: Option<cmdline::Request>,
    /// What the engine was doing when the cmdline window opened.
    cmdwin: Option<cmdline::Stash>,
    /// The registers recorded and executed last.
    macros: macros::Memory,
    /// The buffers whose history is held while a mapping or an executed
    /// register types: what it changes is one undo step.
    held: Vec<helix_view::DocumentId>,
    held_changes: HeldChanges,
}

/// Changes made while a mapping or register holds the buffer history.
#[derive(Default)]
struct HeldChanges {
    commands: usize,
    version: Option<i32>,
    first: Option<usize>,
}

/// What a command, an Operator or an Insert-mode key gets to work with.
pub struct Cx<'a, 'b> {
    /// The editor, as the commands inherited from Helix get it.
    pub helix: &'a mut commands::Context<'b>,
    pub state: &'a mut State,
    /// The count typed before the command, if any.
    pub count: Option<usize>,
    /// The register named before the command, if any.
    pub register: Option<char>,
    /// A motion for which even a small delete goes into register 1.
    pub numbered_delete: bool,
    /// The character typed after a binding with [`Arg::Char`].
    pub arg: Option<char>,
    /// The count typed between the keys of the command, as in `z5l`.
    pub inner_count: Option<usize>,
}

impl Cx<'_, '_> {
    /// The count, or 1 if none was typed.
    pub fn count1(&self) -> usize {
        self.count.unwrap_or(1)
    }

    /// The position of the cursor.
    pub fn cursor(&self) -> usize {
        cursor(self.helix.editor)
    }

    /// Runs `f` on the text of the current buffer.
    pub fn with_text<'a, T>(&'a self, f: impl FnOnce(RopeSlice<'a>) -> T) -> T {
        self.with_buffer_text(|text| f(text.raw))
    }

    pub fn with_buffer_text<'a, T>(
        &'a self,
        f: impl FnOnce(helix_core::DocumentText<'a>) -> T,
    ) -> T {
        let (_, doc) = helix_view::current_ref!(self.helix.editor);
        f(doc.buffer_text())
    }

    /// Puts the cursor on the character at `pos`, as Normal mode shows it.
    pub fn set_cursor(&mut self, pos: usize) {
        set_cursor(self.helix.editor, pos);
        self.state.want_column = None;
    }

    /// Puts the Insert-mode cursor before the character at `pos`.
    pub fn set_insert_cursor(&mut self, pos: usize) {
        let (view, doc) = helix_view::current!(self.helix.editor);
        doc.set_selection(view.id, Selection::point(pos));
        self.state.want_column = None;
    }

    /// Begins a Change at `pos`: undo and redo of the Change put the cursor
    /// there. Called before the first edit of a Change; later calls in the
    /// same Change change nothing.
    pub fn begin_change(&mut self, pos: usize) {
        if self.state.change_origin.is_some() {
            return;
        }
        let origin = self.with_text(|text| {
            let line = text::line_of(text, pos);
            (line, pos.saturating_sub(text::line_start(text, line)))
        });
        self.state.change_origin = Some(origin);
        // the history takes the cursor of an undo from the selection the
        // first edit finds
        let (view, doc) = helix_view::current!(self.helix.editor);
        doc.set_selection(view.id, Selection::point(pos));
    }

    /// The screen column vertical Motions aim for.
    pub fn want_column(&self) -> usize {
        self.state.want_column.unwrap_or_else(|| {
            let (_, doc) = helix_view::current_ref!(self.helix.editor);
            let text = doc.buffer_text();
            if fold::closed_at(self.helix.editor, text::line_of(text, self.cursor())).is_some() {
                // in a closed fold the cursor counts as in the first column
                return 0;
            }
            text::column_of(text, self.cursor(), doc.tab_width())
        })
    }

    /// Puts the cursor in `line`, in the column vertical Motions aim for,
    /// which stays what it is.
    pub fn set_cursor_in_line(&mut self, line: usize, want_column: usize) {
        let pos = {
            let (_, doc) = helix_view::current_ref!(self.helix.editor);
            text::at_column(doc.buffer_text(), line, want_column, doc.tab_width())
        };
        set_cursor(self.helix.editor, pos);
        self.state.want_column = Some(want_column);
    }

    /// Asks for one more character, as the `)` of `ysiw)`. `then` runs with
    /// it, with no count and no register, as part of the Change being made:
    /// the dot command repeats the character with the command. A key that is
    /// no character gives the command up.
    pub fn read_char(&mut self, hint: &'static str, then: impl FnOnce(&mut Cx, char) + 'static) {
        // Caller-supplied text is literal, even if identical to a built-in label.
        self.read_char_with_label(Label::new(hint, hint), then);
    }

    fn read_char_with_label(&mut self, hint: Label, then: impl FnOnce(&mut Cx, char) + 'static) {
        self.state.reader = Some((hint, Box::new(then)));
    }

    /// Makes what a mapping or an executed register changed so far an
    /// undo step, though it is not through: a command that walks the
    /// history starts from a step.
    pub fn flush_step(&mut self) {
        let id = helix_view::doc!(self.helix.editor).id();
        if let Some(held) = self.state.held.iter().position(|held| *held == id) {
            self.state.held.remove(held);
            helix_view::doc_mut!(self.helix.editor).history_held = false;
            commit_step(self.state, self.helix.editor);
            helix_view::doc_mut!(self.helix.editor).history_held = true;
            self.state.held.push(id);
        }
    }

    /// The command cannot do what it was asked: what was typed ahead is
    /// dropped, as after a Motion that fails.
    pub fn fail(&mut self) {
        self.state.failed = true;
    }

    /// Applies an edit to the current buffer as part of the Change being made.
    pub fn apply(&mut self, transaction: &Transaction) {
        let (view, doc) = helix_view::current!(self.helix.editor);
        doc.apply(transaction, view.id);
    }

    /// Switches between Normal and Insert mode.
    pub fn set_mode(&mut self, mode: Mode) {
        let old_mode = self.helix.editor.mode;
        if old_mode == mode {
            return;
        }
        if mode == Mode::Normal {
            // also removes the indent of a line nothing was typed on
            self.helix.editor.enter_normal_mode();
        }
        self.helix.editor.mode = mode;
        helix_event::dispatch(OnModeSwitch {
            old_mode,
            new_mode: mode,
            cx: self.helix,
        });
    }

    /// Runs one of the commands inherited from Helix, with the count and the
    /// register of this command.
    pub fn inherited(&mut self, command: &MappableCommand) {
        self.helix.count = self.count.and_then(std::num::NonZeroUsize::new);
        self.helix.register = self.register;
        command.execute(self.helix);
        helix_event::dispatch(PostCommand {
            kind: EditKind::Other,
            cx: self.helix,
        });
    }
}

/// The position of the cursor in the current buffer.
pub fn cursor(editor: &Editor) -> usize {
    let (view, doc) = helix_view::current_ref!(editor);
    doc.selection(view.id).primary().cursor(doc.buffer_text())
}

/// Whether `virtualedit` lets the Normal-mode cursor rest after the last
/// character of a line (`onemore` and `all`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VirtualSpace {
    None,
    OneMore,
    All,
}

impl VirtualSpace {
    fn of(editor: &Editor) -> Self {
        use helix_view::options::{Opt, Value};
        let Value::String(value) = editor.option(Opt::Virtualedit) else {
            return Self::None;
        };
        if value.split(',').any(|flag| flag == "all")
            || (editor.mode == Mode::VisualBlock && value.split(',').any(|flag| flag == "block"))
        {
            Self::All
        } else if value.split(',').any(|flag| flag == "onemore")
            || (editor.mode.is_visual() && editor.options.selection != "old")
        {
            Self::OneMore
        } else {
            Self::None
        }
    }
}

fn past_end(editor: &Editor) -> bool {
    VirtualSpace::of(editor) != VirtualSpace::None
}

/// Whether the cursor of Normal mode rests after the last character of
/// its line: a command line begun in Visual mode leaves it where the
/// region started, and the cmdline window where the cursor of the command
/// line was. It is put on a character when it moves next.
/// As [`rests_past_end`], outside the cmdline window: there a Motion that
/// has nowhere to go from the end of the last line takes nothing, and no
/// register is written.
fn rests_after_line(editor: &Editor) -> bool {
    editor.cmdwin.is_none() && rests_past_end(editor)
}

fn rests_past_end(editor: &Editor) -> bool {
    if editor.mode != Mode::Normal {
        return false;
    }
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let pos = doc.selection(view.id).primary().cursor(text);
    let text = doc.buffer_text();
    let line = text::line_of(text, pos);
    pos == text::line_end(text, line) && pos > text::line_start(text, line)
}

/// `pos` moved to where the cursor may rest in Normal mode: on a character
/// of a line or, if `virtualedit` allows it, after the last one.
fn resting<'a>(text: impl Into<helix_core::DocumentText<'a>>, pos: usize, past_end: bool) -> usize {
    let text = text.into();
    if past_end {
        let line = text::line_of(text, pos);
        pos.clamp(text::line_start(text, line), text::line_end(text, line))
    } else {
        text::on_character(text, pos)
    }
}

/// Puts the cursor of the current window on the character at `pos`, moved
/// onto a character if it is past the end of its line.
pub fn set_cursor(editor: &mut Editor, pos: usize) {
    let past_end = past_end(editor);
    let (view, doc) = helix_view::current!(editor);
    let text = doc.buffer_text();
    let pos = resting(text, pos, past_end);
    let range = Range::new(pos, text.next(pos));
    doc.set_selection(view.id, Selection::single(range.anchor, range.head));
}

pub struct Engine {
    bindings: Bindings,
    state: State,
}

impl Default for Engine {
    fn default() -> Self {
        let mut bindings = Bindings::default();
        for register in [
            abbrev::register,
            arglist::register,
            buffers::register,
            cmdline::register,
            completion::register,
            digraphs::register,
            ex::register,
            files::register,
            fold::register,
            goto_file::register,
            help::register,
            insert::register,
            jumps::register,
            language::register,
            leader::register,
            lsp::register,
            lsp_lists::register,
            macros::register,
            mapping::register,
            marks::register,
            misc::register,
            motions::register,
            operators::register,
            options::register,
            persist::register,
            quickfix::register,
            registers::register,
            repeat::register,
            replace::register,
            scroll::register,
            search::register,
            surround::register,
            tabs::register,
            tags::register,
            textobjects::register,
            ts_objects::register,
            undo::register,
            visual::register,
            visual_block::register,
            windows::register,
            word_search::register,
        ] {
            register(&mut bindings);
        }
        Engine {
            bindings,
            state: State::default(),
        }
    }
}

/// The character `key` is as the argument of a command, if it is one.
fn char_arg(key: KeyEvent) -> Option<char> {
    match (key.code, key.modifiers) {
        (KeyCode::Enter, KeyModifiers::NONE) => Some('\n'),
        (KeyCode::Tab, KeyModifiers::NONE) => Some('\t'),
        _ => key.unmodified_char(),
    }
}

/// The control character a key with CTRL stands for: `CTRL-A` is U+0001.
fn control_arg(key: KeyEvent) -> Option<char> {
    match (key.code, key.modifiers) {
        (KeyCode::Char(c), KeyModifiers::CONTROL) => match c.to_ascii_uppercase() {
            c @ ('@'..='_') => Some((c as u8 ^ 0x40) as char),
            '?' => Some('\x7f'),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) const ESC: KeyEvent = KeyEvent {
    code: KeyCode::Esc,
    modifiers: KeyModifiers::NONE,
};

pub(crate) const ENTER: KeyEvent = KeyEvent {
    code: KeyCode::Enter,
    modifiers: KeyModifiers::NONE,
};

impl Engine {
    /// Whether `keys`, typed in Normal mode with nothing pending, run a
    /// binding of the engine or begin one: the first of them alone, or some
    /// more of them together.
    pub fn binds_in_normal(&self, keys: &[KeyEvent]) -> bool {
        (1..=keys.len()).any(|end| {
            matches!(
                self.bindings.normal_lookup(&keys[..end], false),
                Lookup::Found(_)
            )
        }) || matches!(self.bindings.normal_lookup(keys, false), Lookup::Prefix)
    }

    /// The typeahead queue. `Compositor::handle_event` fills and empties it.
    pub fn typeahead(&mut self) -> &mut Typeahead {
        &mut self.state.typeahead
    }

    /// Whether the next input is one the engine replays.
    pub fn replay_waits(&self) -> bool {
        self.state.typeahead.replay_waits()
    }

    fn map_mode(mode: Mode) -> MapMode {
        match mode {
            Mode::Normal => MapMode::Normal,
            Mode::Insert => MapMode::Insert,
            Mode::OperatorPending => MapMode::OperatorPending,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => MapMode::Visual,
        }
    }

    /// Which mappings and abbreviations apply to the next key, if the
    /// engine takes it.
    pub fn focus(&self, editor: &Editor) -> Focus {
        let pending = &self.state.pending;
        let mode = Self::map_mode(editor.mode);
        let mid_command = if mode == MapMode::Insert {
            !pending.insert_keys.is_empty()
        } else {
            !pending.keys.is_empty()
        };
        // an argument and the later keys of a command are read as they are
        if mid_command
            || pending.wants_arg.is_some()
            || pending.special.is_some()
            || pending.register_follows
            || self.state.reader.is_some()
        {
            return Focus::default();
        }
        Focus {
            mode: Some(mode),
            count_pending: pending.digits.is_some(),
            before: (mode == MapMode::Insert)
                .then(|| abbrev::before_cursor(editor, self.state.insert_start))
                .flatten(),
        }
    }

    /// Whether `key` is, or continues, an Insert-mode command and not text.
    pub fn is_insert_command(&self, key: KeyEvent) -> bool {
        let mut keys = self.state.pending.insert_keys.clone();
        keys.push(key);
        self.state.pending.wants_arg.is_some()
            || self.state.pending.special.is_some()
            || !matches!(self.bindings.insert.get(&keys), Lookup::None)
    }

    /// Whether the next key is read as part of a character typed specially,
    /// after `CTRL-V` or `CTRL-K`, or names what to complete with, after
    /// `CTRL-X`.
    pub fn reads_specially(&self) -> bool {
        self.state.pending.special.is_some() || self.state.ctrl_x.is_some()
    }

    /// Whether an Insert completion begun with a key is going on, or
    /// `CTRL-X` waits for the key that names one.
    pub fn completes(&self) -> bool {
        self.state.completion.is_some() || self.state.ctrl_x.is_some()
    }

    /// The automatic popup of completions put `new` where `old` was typed
    /// in front of the cursor: the dot command repeats the text put there.
    pub fn popup_completed(&mut self, cx: &mut commands::Context, old: &str, new: &str) {
        let mut cx = Cx {
            helix: cx,
            state: &mut self.state,
            count: None,
            register: None,
            arg: None,
            numbered_delete: false,
            inner_count: None,
        };
        insert::popup_completed(&mut cx, old, new);
    }

    /// The count and keys of the command being typed.
    pub fn pending_keys(&self) -> String {
        // with the keys that wait for the rest of a mapping
        let waiting = self.state.typeahead.waiting_keys();
        let shown = self.state.pending.shown.iter().chain(waiting);
        shown.map(keys::display).collect()
    }

    /// The register named for the command being typed.
    pub fn pending_register(&self) -> Option<char> {
        self.state.pending.register
    }

    /// Runs the Inherited command an Ex line asked for by its name (see
    /// [`leader::request`]), with the count and the register typed before
    /// the mapping that ran the line.
    pub fn inherited(&mut self, cx: &mut commands::Context, name: &str) {
        // the pickers and their like would leave the cmdline window
        if cx.editor.in_cmdwin() {
            return self.fail(cx.editor);
        }
        let mut pending = std::mem::take(&mut self.state.pending);
        pending.end_count();
        if cx.editor.mode == Mode::OperatorPending {
            cx.editor.mode = Mode::Normal;
        }
        let was_insert = cx.editor.mode == Mode::Insert;
        let mut ctx = Cx {
            helix: cx,
            state: &mut self.state,
            count: pending.count,
            register: pending.register,
            numbered_delete: false,
            arg: None,
            inner_count: None,
        };
        leader::run(&mut ctx, name);
        if std::mem::take(&mut self.state.failed) {
            self.state.typeahead.clear();
        }
        self.settle(cx, was_insert);
    }

    const REGISTER_NAMES: &'static str = "a-z A-Z 0-9 \"-_.:%#/*+";

    /// Observe the reader at a partial mapping wait or after typeahead drains.
    /// Neither discovery path starts a deadline or owns autoinfo.
    pub(crate) fn next_input_hint(&self, editor: &Editor) -> Option<helix_view::info::Info> {
        let pending = &self.state.pending;
        let language = editor.config().info_language;
        use helix_view::info::Info;
        if self.state.mapping_wait.is_some() {
            return self.mapping_hint(editor, Self::map_mode(editor.mode), |mut raw, shadowed| {
                self.on_mapping_miss(editor, &mut raw, shadowed)
            });
        }
        if !self.state.typeahead.is_empty() || pending.wants_line.is_some() {
            return None;
        }
        if let Some(reader) = &pending.special {
            return Some(reader.hint(language));
        }
        if editor.mode == Mode::Insert {
            if !pending.insert_keys.is_empty() {
                if matches!(pending.wants_arg, Some(Found::Command(command)) if command.refused.is_some())
                    && modifiable::is_off(editor)
                {
                    return None;
                }
                let mut rows = self
                    .bindings
                    .insert_choices(&pending.insert_keys, &[], language);
                if let Some(command) = pending.wants_arg {
                    rows.extend(command.arg().choices(&[], language));
                }
                let mode = if editor.replace_mode().is_some() {
                    Label::new("Replace", "덮어쓰기 모드")
                } else {
                    Label::new("Insert", "입력 모드")
                }
                .get(language);
                let prefix: String = pending.insert_keys.iter().map(keys::display).collect();
                return (!rows.is_empty()).then(|| Info::new(format!("{mode} {prefix}"), &rows));
            }
            let selector = self.state.ctrl_x.as_ref()?;
            if matches!(selector, completion::CtrlX::NoOmni) {
                return None;
            }
            let rows = leader::reader_rows(
                &editor.mappings,
                language,
                self.focus(editor).mode?,
                &[],
                false,
                |claimed| selector.choices(editor, claimed),
            );
            return (!rows.is_empty()).then(|| {
                Info::new(
                    Label::new("Insert completion", "입력 완성").get(language),
                    &rows,
                )
            });
        }
        if pending.register_follows {
            return Some(Info::new(
                guidance::SELECT_REGISTER.get(language),
                &[(guidance::NAME.get(language), Self::REGISTER_NAMES)],
            ));
        }
        if let Some((hint, _)) = &self.state.reader {
            return Some(Info::new(
                guidance::CHARACTER_INPUT.get(language),
                &[(guidance::CHARACTER.get(language), hint.get(language))],
            ));
        }
        if pending.keys.is_empty() && pending.operator.is_none() {
            return None;
        }
        let (name, context) = self.choice_context(editor)?;
        let title = format!("{} {}", name.get(language), self.pending_keys());
        if let Some(mode) = self.focus(editor).mode {
            let rows = leader::reader_rows(
                &editor.mappings,
                language,
                mode,
                &[],
                pending.digits.is_some(),
                |claimed| {
                    self.bindings
                        .choices_except(&pending.keys, context, claimed, language)
                },
            );
            return (!rows.is_empty()).then(|| Info::new(title, &rows));
        }
        let mut rows = pending
            .wants_arg
            .map_or_else(Vec::new, |found| found.arg().choices(&[], language));
        // Only outside an Operator can a longer binding win over an argument.
        if pending.wants_arg.is_none() || pending.operator.is_none() {
            rows.extend(
                self.bindings
                    .choices_except(&pending.keys, context, &[], language),
            );
        }
        (!rows.is_empty()).then(|| Info::new(title, &rows))
    }

    fn choice_context<'a>(
        &'a self,
        editor: &Editor,
    ) -> Option<(Label, bindings::ChoiceContext<'a>)> {
        let pending = &self.state.pending;
        use bindings::Recipient;
        let (name, recipient) = match editor.mode {
            Mode::OperatorPending => (
                Label::new("Operator", "연산자"),
                Recipient::Operator {
                    operator: &pending.operator.as_ref()?.1,
                    counting: pending.digits.is_some(),
                    blockwise: pending.forced == Some(Forced::Blockwise),
                },
            ),
            Mode::Normal => (
                Label::new("Normal", "일반 모드"),
                Recipient::Normal {
                    tildeop: editor.options.tildeop,
                },
            ),
            mode if mode.is_visual() => (
                match mode {
                    Mode::VisualLine => Label::new("Visual line", "줄 단위 비주얼 모드"),
                    Mode::VisualBlock => Label::new("Visual block", "블록 단위 비주얼 모드"),
                    _ => Label::new("Visual", "비주얼 모드"),
                },
                Recipient::Visual {
                    block: mode == Mode::VisualBlock,
                },
            ),
            _ => return None,
        };
        Some((
            name,
            bindings::ChoiceContext {
                recipient,
                cmdwin: editor.cmdwin.is_some(),
                manual_folds: fold::manual(editor),
                modifiable: !modifiable::is_off(editor),
            },
        ))
    }

    pub(crate) fn set_mapping_wait(&mut self, mode: Option<MapMode>) {
        self.state.mapping_wait = mode;
    }

    /// Whether keys wait for the rest of a mapping, with the box of the
    /// keys that can follow shown.
    pub(crate) fn mapping_waits(&self) -> bool {
        self.state.mapping_wait.is_some()
    }

    pub(crate) fn mapping_hint<D: Into<String>>(
        &self,
        editor: &Editor,
        mode: MapMode,
        fallback: impl FnOnce(Vec<KeyEvent>, &[KeyEvent]) -> Vec<(String, D)>,
    ) -> Option<helix_view::info::Info> {
        if self.state.mapping_wait != Some(mode) {
            return None;
        }
        let raw: Vec<_> = self.state.typeahead.waiting_keys().copied().collect();
        let waiting: Vec<_> = raw.iter().copied().map(mapping::mapping_key).collect();
        leader::menu(
            &editor.mappings,
            editor.config().info_language,
            mode,
            &waiting,
            |shadowed| fallback(raw, shadowed),
        )
    }

    /// The keys a command of the Ex line typed are over, and the command
    /// goes on: the column vertical Motions aim for is what the keys left.
    pub fn keys_left_column(&mut self, editor: &mut Editor) {
        if !editor.tree.contains(editor.tree.focus) {
            return;
        }
        let column = self.state.want_column.unwrap_or_else(|| {
            let (_, doc) = helix_view::current_ref!(editor);
            text::column_of(doc.buffer_text(), cursor(editor), doc.tab_width())
        });
        editor.ex.want_column = Some(column);
    }

    /// The next input is scripted: a mapping or an executed register
    /// types it. What such input changes is one undo step with what it
    /// changed before, so the history of the buffer is held.
    pub fn hold_step(&mut self, editor: &mut Editor) {
        if !editor.tree.contains(editor.tree.focus) {
            return;
        }
        // what the scripted input changed in a buffer it has left is an
        // undo step of that buffer by now
        let current = helix_view::doc!(editor).id();
        // also in the current one, if a jump left it and came back
        let gone = std::mem::take(&mut editor.ex.left_buffers);
        let stays = |held: &helix_view::DocumentId| *held == current && !gone.contains(held);
        if !self.state.held.iter().all(stays) {
            let left: Vec<_> = self
                .state
                .held
                .iter()
                .copied()
                .filter(|held| !stays(held))
                .collect();
            self.state.held.retain(stays);
            for id in left {
                commit_left(editor, id);
            }
            if self.state.held.is_empty() {
                self.state.held_changes = HeldChanges::default();
            }
        }
        let normal = editor.ex.normal_depth != 0;
        let doc = helix_view::doc_mut!(editor);
        if !doc.history_held {
            doc.history_held = true;
            if normal {
                doc.save_lines();
            }
            if self.state.held.is_empty() {
                self.state.held_changes = HeldChanges {
                    version: Some(doc.version()),
                    ..Default::default()
                };
            }
            self.state.held.push(doc.id());
        }
    }

    /// No scripted input is next: what the scripted input changed is one
    /// undo step now. Left in Insert mode, it is one with what is typed
    /// there.
    pub fn release_step(&mut self, editor: &mut Editor) {
        if editor.ex.normal_depth == 0 {
            ex::line::finish_normal_step(editor);
        }
        if self.state.held.is_empty() {
            return;
        }
        let current = editor
            .tree
            .contains(editor.tree.focus)
            .then(|| helix_view::doc!(editor).id());
        let mut saved = None;
        for id in std::mem::take(&mut self.state.held) {
            if Some(id) == current {
                if let Some(doc) = editor.documents.get_mut(&id) {
                    doc.history_held = false;
                    saved = doc.take_saved_lines();
                }
            } else {
                commit_left(editor, id);
            }
        }
        let HeldChanges {
            commands, first, ..
        } = std::mem::take(&mut self.state.held_changes);
        if editor.tree.contains(editor.tree.focus) {
            if commands > 1 {
                // what one command says of its lines is not true of all
                let made_last = helix_view::doc!(editor).marks.get('.');
                self.state.undo_lines = made_last
                    .map(|(last, _)| helix_view::marks::UndoLines::Scripted { first, last });
            }
            if editor.mode != Mode::Insert {
                let before = helix_view::doc_mut!(editor).get_current_revision();
                commit_step(&mut self.state, editor);
                let doc = helix_view::doc_mut!(editor);
                let made = doc.get_current_revision();
                if let Some(saved) =
                    saved.filter(|step| (commands > 1 || step.commands.len() > 1) && made != before)
                {
                    doc.saved_steps.insert(made, saved);
                }
            }
        }
    }

    /// Forgets the command being typed, as `<Esc>` and input that is not a
    /// key do.
    pub fn cancel(&mut self, editor: &mut Editor) {
        self.state.pending = Pending::default();
        if self.state.reader.take().is_some() {
            // the command that waited for a character is no Change
            self.state.change = None;
        }
        if editor.mode == Mode::OperatorPending {
            editor.mode = Mode::Normal;
        }
    }

    /// A command failed: what was typed ahead is dropped with it.
    fn fail(&mut self, editor: &mut Editor) {
        self.cancel(editor);
        self.state.typeahead.clear();
    }

    /// Handles one input in the mode the editor is in.
    pub fn handle(&mut self, cx: &mut commands::Context, input: Input) {
        // an Ex command that moved the cursor left the column vertical
        // Motions aim for what it was
        if let Some(column) = cx.editor.ex.kept_column.take() {
            self.state.want_column = Some(column);
        }
        self.sync_cmdwin(cx.editor);
        cx.editor.sync_folds();
        if cx.editor.cmdwin.is_some() && self.cmdwin_key(cx, &input) {
            return;
        }
        if self.quickfix_key(cx, &input) {
            return;
        }
        let state = &mut self.state;
        // the output of a command is shown until the next key
        if std::mem::take(&mut cx.editor.output_shown) {
            cx.editor.autoinfo = None;
        }
        state.window.follow(cx.editor, &mut state.want_column);
        // the keys the command after Insert-mode `CTRL-O` typed are over:
        // this one is typed in Insert mode
        let (executed, normal) = state.typeahead.depth();
        let keys_over = state.insert_restart.as_ref().is_some_and(|restart| {
            restart.waits_for_keys && executed <= restart.depth.0 && normal <= restart.depth.1
        });
        if keys_over {
            self.restart_insert(cx);
        }
        let was_insert = cx.editor.mode == Mode::Insert;
        let version = helix_view::doc!(cx.editor).version();
        // a key that moves the cursor in its line
        let in_line = matches!(
            input,
            Input::Key(KeyEvent {
                code: KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End,
                modifiers: KeyModifiers::NONE,
            })
        );
        if was_insert {
            self.insert_input(cx, input);
        } else {
            let key = match input {
                Input::Key(key) => key,
                Input::Text(c) => KeyEvent {
                    code: KeyCode::Char(c),
                    modifiers: KeyModifiers::NONE,
                },
            };
            self.normal_key(cx, digraphs::without_shift(key));
        }
        if let Some(request) = self.state.cmdwin_request.take() {
            self.open_cmdwin(cx, request);
        }
        // Insert mode that goes on after `CTRL-O` did not start: it opens
        // no fold
        self.restart_insert(cx);
        let went_on = insert::went_on(&self.state);
        if cx.editor.mode == Mode::Insert && cx.editor.tree.contains(cx.editor.tree.focus) {
            let changed = helix_view::doc!(cx.editor).version() != version;
            let started = !was_insert && !went_on;
            fold::after_insert_key(cx.editor, changed || started, was_insert && in_line);
        }
        self.settle(cx, was_insert);
    }

    /// What comes before the editor waits for a key in Normal or Visual
    /// mode: no key is typed ahead, and none is part of a command not yet
    /// complete.
    pub fn before_waiting(&mut self, editor: &mut Editor) {
        let waits = !editor.typed_ahead
            && self.state.typeahead.is_empty()
            && self.state.pending.operator.is_none()
            && self.state.pending.keys.is_empty()
            && self.state.reader.is_none();
        let in_window = editor.tree.try_get(editor.tree.focus).is_some();
        if waits && in_window && editor.mode != Mode::Insert {
            fold::before_waiting(editor);
        }
    }

    /// `CTRL-F` on a command line: the cmdline window opens with what was
    /// typed on it. The command that waits for the line goes on waiting.
    pub fn cmdwin_from_line(
        &mut self,
        cx: &mut commands::Context,
        kind: char,
        line: String,
        cursor: usize,
    ) {
        self.sync_cmdwin(cx.editor);
        self.open_cmdwin(
            cx,
            cmdline::Request {
                kind,
                line,
                cursor,
                typed: true,
            },
        );
        let focus = cx.editor.tree.focus;
        cx.editor.ensure_cursor_in_view(focus);
    }

    /// The line the command being typed waits for was read on the command
    /// line: the command runs with it. `None` if the line was given up, and
    /// the command with it.
    pub fn line_read(&mut self, cx: &mut commands::Context, line: Option<String>) {
        let Some(found) = self.state.pending.wants_line.take() else {
            return;
        };
        match line {
            Some(line) => {
                // the line belongs to the command, as the dot command
                // repeats it
                let typed = line.chars().map(|c| KeyEvent {
                    code: KeyCode::Char(c),
                    modifiers: KeyModifiers::NONE,
                });
                self.state.pending.keys.extend(typed.chain([ENTER]));
                cx.editor.search.borrow_mut().line = Some(line);
                self.run(cx, found, None);
            }
            None => self.cancel(cx.editor),
        }
        self.restart_insert(cx);
        self.settle(cx, false);
    }

    /// What follows every command: a finished Change is stored, and the
    /// window follows the cursor.
    fn settle(&mut self, cx: &mut commands::Context, was_insert: bool) {
        search::report(cx.editor);
        cx.editor.insert_normal = self.state.insert_restart.is_some();
        if cx.editor.mode != Mode::Insert {
            // a command that waits for a character is not complete
            if self.state.reader.is_none() {
                self.end_change(cx.editor);
            }
            self.state.insert_start = None;
            jumps::check_pcmark_of_keys(cx.editor);
        } else {
            let cursor = cursor(cx.editor);
            let start = self.state.insert_start.filter(|_| was_insert);
            self.state.insert_start = Some(start.map_or(cursor, |start| start.min(cursor)));
        }
        cx.editor.sync_folds();
        fold::settle_visual(&mut self.state, cx.editor);
        // the window follows the cursor after every command, not only after
        // the last one of a mapping or a macro
        let focus = cx.editor.tree.focus;
        if !cx.editor.tree.contains(focus) {
            self.state.follow_held = None;
            return;
        }
        match self.state.follow_held {
            Some(held)
                if cx.editor.mode == Mode::Insert && self.state.typeahead.len() > held.until => {}
            Some(held) => {
                self.state.follow_held = None;
                cx.editor.ensure_cursor_in_view_from(focus, held.bottom);
            }
            None => cx.editor.ensure_cursor_in_view(focus),
        }
    }

    // ----- Insert mode ------------------------------------------------------

    /// An Ex command run from Insert mode asked for keys to be typed, as
    /// `:normal` does: they are typed in Normal mode, and Insert mode goes
    /// on after them.
    pub(crate) fn leave_insert_for_keys(&mut self, cx: &mut commands::Context) {
        if cx.editor.mode != Mode::Insert || cx.editor.ex.normal.is_empty() {
            return;
        }
        let mut cx = Cx {
            helix: cx,
            state: &mut self.state,
            count: None,
            register: None,
            arg: None,
            numbered_delete: false,
            inner_count: None,
        };
        insert::leave_for_keys(&mut cx);
    }

    /// Whether Insert mode waits to go on until the keys are over that the
    /// command after `CTRL-O` typed.
    pub fn insert_waits_for_keys(&self) -> bool {
        let restart = self.state.insert_restart.as_ref();
        restart.is_some_and(|restart| restart.waits_for_keys)
    }

    /// After Insert-mode `CTRL-O`, goes back to Insert mode once the one
    /// Normal-mode command is over.
    pub(crate) fn restart_insert(&mut self, cx: &mut commands::Context) {
        let Some(restart) = self.state.insert_restart.as_mut() else {
            return;
        };
        if !std::mem::replace(&mut restart.armed, true) {
            // `CTRL-O` itself was the key
            return;
        }
        // the command was one that types keys, a register or `:normal`:
        // it is over when they are
        let typeahead = &self.state.typeahead;
        if typeahead.deeper_waits(restart.depth) || !cx.editor.ex.normal.is_empty() {
            restart.waits_for_keys = true;
            return;
        }
        restart.waits_for_keys = false;
        let replaying = self.state.typeahead.replay_waits();
        let pending = &self.state.pending;
        let idle = pending.keys.is_empty()
            && pending.digits.is_none()
            && pending.count.is_none()
            && pending.register.is_none()
            && !pending.register_follows
            && pending.operator.is_none()
            && pending.wants_arg.is_none()
            && pending.wants_line.is_none();
        match cx.editor.mode {
            // the command started Insert mode itself, or the keys it
            // typed did and left it on
            Mode::Insert if !replaying => self.state.insert_restart = None,
            Mode::Normal if idle && !replaying => {
                self.end_change(cx.editor);
                let mut cx = Cx {
                    helix: cx,
                    state: &mut self.state,
                    count: None,
                    register: None,
                    arg: None,
                    numbered_delete: false,
                    inner_count: None,
                };
                insert::restart(&mut cx);
            }
            _ => {}
        }
        cx.editor.insert_normal = self.state.insert_restart.is_some();
    }

    fn insert_input(&mut self, cx: &mut commands::Context, input: Input) {
        if self.state.completion.is_some() || self.state.ctrl_x.is_some() {
            let mut ctx = Cx {
                helix: cx,
                state: &mut self.state,
                count: None,
                register: None,
                arg: None,
                numbered_delete: false,
                inner_count: None,
            };
            if completion::key(&mut ctx, input) {
                insert::after_key(&mut self.state, None);
                return;
            }
        }
        let pending = &mut self.state.pending;
        let key = match input {
            // replayed text is text, unless a command waits for it
            Input::Text(c) if pending.wants_arg.is_none() && pending.special.is_none() => {
                return self.insert_text(cx, c)
            }
            Input::Text(c) => KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers::NONE,
            },
            Input::Key(key) => key,
        };
        if let Some(mut reader) = pending.special.take() {
            let read = reader.feed(key, &cx.editor.digraphs);
            if read == digraphs::Read::More {
                self.state.pending.special = Some(reader);
                return;
            }
            // a digraph ends an abbreviation as the key of its character
            // would; a character typed after `CTRL-V` ends none
            if let (true, digraphs::Read::Char { c, .. }) = (reader.is_digraph(), &read) {
                let before = abbrev::before_cursor(cx.editor, self.state.insert_start);
                let state = &mut self.state;
                if before.is_some_and(|before| {
                    *c != '\n' && state.typeahead.expand_before(cx.editor, &before, *c)
                }) {
                    if let Some(session) = state.insert.as_mut().filter(|s| s.recording) {
                        session.typed.push(Input::Key(crate::ctrl!('v')));
                    }
                    return;
                }
            }
            let mut ctx = Cx {
                helix: cx,
                state: &mut self.state,
                count: None,
                register: None,
                arg: None,
                numbered_delete: false,
                inner_count: None,
            };
            digraphs::typed(&mut ctx, &read, reader.is_digraph());
            // the key that ended a number is typed after it
            if let digraphs::Read::Char {
                unread: Some(key), ..
            } = read
            {
                self.insert_input(cx, Input::Key(key));
            }
            return;
        }
        if let Some(Found::Command(command)) = pending.wants_arg.take() {
            // a longer binding goes before the argument, as `CTRL-R CTRL-O`
            // before `CTRL-R {register}`
            let mut longer = pending.insert_keys.clone();
            longer.push(key);
            if matches!(self.bindings.insert.get(&longer), Lookup::None) {
                let keys = std::mem::take(&mut pending.insert_keys);
                if let Some(arg) = key.unmodified_char() {
                    self.run_insert_command(cx, command, Some(arg), &keys);
                }
                return;
            }
        }
        pending.insert_keys.push(key);
        match self.bindings.insert.get(&pending.insert_keys) {
            Lookup::Found((command, _)) if matches!(command.arg, Arg::Char(_)) => {
                pending.wants_arg = Some(Found::Command(command));
                // the key is no text, whatever follows it
                if let Some(session) = self.state.insert.as_mut() {
                    session.end_ascii_run();
                }
            }
            Lookup::Found((command, _)) => {
                let keys = std::mem::take(&mut pending.insert_keys);
                self.run_insert_command(cx, command, None, &keys);
            }
            Lookup::Prefix => {}
            Lookup::None => {
                let typed = std::mem::take(&mut pending.insert_keys);
                // a key that is no command is text, if it is a character
                if let ([key], Some(c)) = (typed.as_slice(), key.unmodified_char()) {
                    if key.code == KeyCode::Char(c) {
                        self.insert_text(cx, c);
                    }
                } else if let [KeyEvent {
                    code: KeyCode::Char(c @ ('b' | 'f' | 'l' | 'z' | '_')),
                    modifiers: KeyModifiers::CONTROL,
                }] = typed.as_slice()
                {
                    // a control key the Oracle does not use in Insert mode
                    // is typed as its control character
                    let control = char::from(*c as u8 & 0x1f);
                    self.insert_text(cx, control);
                }
            }
        }
    }

    fn insert_text(&mut self, cx: &mut commands::Context, c: char) {
        let mut cx = Cx {
            helix: cx,
            state: &mut self.state,
            count: None,
            register: None,
            arg: None,
            numbered_delete: false,
            inner_count: None,
        };
        insert::text(&mut cx, c);
    }

    fn run_insert_command(
        &mut self,
        cx: &mut commands::Context,
        command: Command,
        arg: Option<char>,
        keys: &[KeyEvent],
    ) {
        if command.refused.is_some() && modifiable::refuse_in_insert(cx.editor) {
            // the key is no part of what was typed
            if let Some(session) = self.state.insert.as_mut() {
                session.end_ascii_run();
            }
            return;
        }
        if let Some(session) = self.state.insert.as_mut() {
            session.end_ascii_run();
            session.typed_mark = session.typed.len();
            if session.recording && keys != [ESC] {
                session.typed.extend(keys.iter().copied().map(Input::Key));
                session.typed.extend(arg.map(Input::Text));
            }
        }
        let mut cx = Cx {
            helix: cx,
            state: &mut self.state,
            count: None,
            register: None,
            numbered_delete: false,
            arg,
            inner_count: None,
        };
        (command.run)(&mut cx);
        insert::after_key(&mut self.state, None);
    }

    // ----- Normal and Operator-pending mode ---------------------------------

    /// Gives `key` to the command that waits for one more character.
    fn read(&mut self, cx: &mut commands::Context, reader: Reader, key: KeyEvent) {
        let Some(arg) = char_arg(key) else {
            self.state.change = None;
            return self.fail(cx.editor);
        };
        if let Some(change) = &mut self.state.change {
            change.keys.push(key);
        }
        let mut cx = Cx {
            helix: cx,
            state: &mut self.state,
            count: None,
            register: None,
            numbered_delete: false,
            arg: Some(arg),
            inner_count: None,
        };
        reader(&mut cx, arg);
        if std::mem::take(&mut self.state.failed) {
            self.state.typeahead.clear();
        }
    }

    fn normal_key(&mut self, cx: &mut commands::Context, key: KeyEvent) {
        if let Some((_, reader)) = self.state.reader.take() {
            return self.read(cx, reader, key);
        }
        let pending = &mut self.state.pending;

        if pending.register_follows {
            pending.register_follows = false;
            match key.unmodified_char() {
                Some(name) if registers::is_register(name) => {
                    pending.register = Some(name);
                    pending.shown.push(key);
                }
                _ => self.fail(cx.editor),
            }
            return;
        }

        // a longer binding goes before the argument, as `grn` before
        // `gr{char}`
        if pending.wants_arg.is_some() && pending.special.is_none() && pending.operator.is_none() {
            let mut longer = pending.keys.clone();
            longer.push(key);
            let lookup = if cx.editor.mode.is_visual() {
                // as `q:` before `q{register}`
                self.bindings
                    .visual_lookup(&longer, cx.editor.mode == Mode::VisualBlock)
            } else {
                self.bindings.normal_lookup(&longer, false)
            };
            if !matches!(lookup, Lookup::None) {
                pending.wants_arg = None;
            }
        }
        if let Some(found) = pending.wants_arg.take() {
            let kind = found.arg();
            let (mut literal, mut unread) = (false, None);
            let arg = if let Some(mut reader) = pending.special.take() {
                pending.keys.push(key);
                pending.shown.push(key);
                match reader.feed(key, &cx.editor.digraphs) {
                    digraphs::Read::More => {
                        pending.special = Some(reader);
                        pending.wants_arg = Some(found);
                        return;
                    }
                    digraphs::Read::Char { c, unread: after } => {
                        if after.is_some() {
                            // the key that ended the number is no part of
                            // the command
                            pending.keys.pop();
                        }
                        unread = after;
                        // a digraph is the character as if it were typed:
                        // that of the carriage return is `<CR>`
                        literal = !reader.is_digraph();
                        Some(match c {
                            '\r' if !literal => '\n',
                            // the line feed stands for NUL
                            '\n' if literal => '\0',
                            c => c,
                        })
                    }
                    // no digraph followed: the argument is `CTRL-K` itself
                    _ if reader.is_digraph() => {
                        literal = true;
                        Some('\x0b')
                    }
                    _ => None,
                }
            } else if let Some(reader) = digraphs::Reader::started_by(key, kind == Arg::Literal)
                .filter(|_| matches!(kind, Arg::Digraph | Arg::Literal))
            {
                pending.keys.push(key);
                pending.shown.push(key);
                pending.special = Some(reader);
                pending.wants_arg = Some(found);
                return;
            } else {
                let mut arg = char_arg(key);
                // a CTRL key is its control character where the character
                // can be any: for `f` and its like, and for `r`, where it
                // is as if typed after `CTRL-V`
                if let (None, Arg::Digraph | Arg::Literal) = (arg, kind) {
                    arg = control_arg(key);
                    literal = arg.is_some() && kind == Arg::Literal;
                }
                if arg.is_some() {
                    pending.keys.push(key);
                }
                arg
            };
            match arg {
                Some(arg) => {
                    self.state.literal_arg = literal;
                    self.run(cx, found, Some(arg));
                    self.state.literal_arg = false;
                }
                None => self.fail(cx.editor),
            }
            if let Some(key) = unread {
                self.normal_key(cx, key);
            }
            return;
        }

        if key == ESC && !cx.editor.mode.is_visual() {
            return self.cancel(cx.editor);
        }

        // where a command begins, `q` ends the recording; a count or a
        // register before it is given up. An executed register neither
        // ends a recording nor begins one: its `q` does nothing.
        if pending.keys.is_empty() && pending.operator.is_none() && key == crate::key!('q') {
            let executing = self.state.typeahead.executing();
            if executing || cx.editor.macro_recording.is_some() {
                self.state.pending = Pending::default();
                if !executing {
                    macros::stop(&mut self.state, cx.editor);
                }
                return;
            }
        }

        if pending.keys.is_empty() {
            if advance_count(key, &mut pending.digits) {
                if key.code == KeyCode::Delete {
                    pending.shown.pop();
                } else {
                    pending.shown.push(key);
                }
                return;
            }
            if key == crate::key!('"') {
                pending.end_count();
                pending.register_follows = true;
                pending.shown.push(key);
                return;
            }
        }

        // a count between the keys of a command, as in `z5l`
        if pending.operator.is_none() {
            if let Some(digit) = self.bindings.inner_digit(&mut pending.keys, key) {
                let digits = pending.inner_count.unwrap_or(0) * 10 + digit;
                pending.inner_count = Some(digits.min(MAX_COUNT));
                pending.shown.push(key);
                return;
            }
        }

        pending.end_count();
        if pending.operator.is_some() && pending.keys.is_empty() {
            // the last of several wins
            if let Some(kind) = Forced::by_key(key) {
                pending.forced = Some(kind);
                pending.shown.push(key);
                return;
            }
        }
        pending.keys.push(key);
        pending.shown.push(key);
        let found = match &pending.operator {
            Some((_, operator)) => self.bindings.after_operator(operator, &pending.keys),
            None if cx.editor.mode.is_visual() => self
                .bindings
                .visual_lookup(&pending.keys, cx.editor.mode == Mode::VisualBlock),
            None => self
                .bindings
                .normal_lookup(&pending.keys, cx.editor.options.tildeop),
        };
        match found {
            // keys that are bound nowhere yet can be refused there too
            Lookup::Found(_) | Lookup::None if !self.runs_in_cmdwin(cx) => {}
            Lookup::Found(found) => {
                let pending = &mut self.state.pending;
                match found.arg() {
                    Arg::Char(_) | Arg::Digraph | Arg::Literal => pending.wants_arg = Some(found),
                    Arg::Line(prompt) => {
                        pending.wants_line = Some(found);
                        search::read_line(cx, prompt, pending.count);
                    }
                    Arg::None => {
                        let place = visual::place(cx.editor);
                        self.state.visual_finished = false;
                        self.run(cx, found, None);
                        if let Some(place) = place {
                            visual::stay_behind(&mut self.cx(cx), place);
                        }
                    }
                }
            }
            Lookup::Prefix => {}
            Lookup::None => self.fail(cx.editor),
        }
    }

    /// Runs the command that is now complete.
    fn run(&mut self, cx: &mut commands::Context, found: Found, arg: Option<char>) {
        if let Found::Cancel = found {
            return self.cancel(cx.editor);
        }
        if let Found::Operator(operator) = found {
            if cx.editor.mode.is_visual() {
                let p = std::mem::take(&mut self.state.pending);
                let mut ctx = Cx {
                    helix: cx,
                    state: &mut self.state,
                    count: p.count,
                    register: p.register,
                    numbered_delete: false,
                    arg,
                    inner_count: None,
                };
                match operator.refused {
                    Some(how) if modifiable::is_off(ctx.helix.editor) => {
                        modifiable::refuse(&mut ctx, how, None)
                    }
                    _ => {
                        if operator.repeat {
                            // repeated on as much text from the cursor
                            let visual = repeat::Amount::selected(&mut ctx);
                            ctx.state.change = Some(Change {
                                register: p.register,
                                count: p.count,
                                keys: p.keys,
                                inserted: Vec::new(),
                                visual,
                                filter: false,
                            });
                        }
                        let r = visual::take_region(&mut ctx);
                        let line_before = marks::cursor_pos(ctx.helix.editor).0;
                        let lines_before = helix_view::doc!(ctx.helix.editor).text().len_lines();
                        (operator.run)(&mut ctx, &r);
                        // from the last line of the buffer, in a closed
                        // fold, the cursor goes to the first line of it
                        let lines = helix_view::doc!(ctx.helix.editor).text().len_lines();
                        if lines < lines_before
                            && ctx.helix.editor.mode == Mode::Normal
                            && !(r.repeated.is_some() && r.kind == RegionKind::Charwise)
                        {
                            fold::rest_at_start(ctx.helix.editor, line_before);
                        }
                    }
                }
                if std::mem::take(&mut ctx.state.failed) {
                    ctx.state.typeahead.clear();
                }
                return;
            }
            if operator.typed.is_some_and(|typed| !typed(cx.editor)) {
                return self.fail(cx.editor);
            }
            // after another Operator, its keys come before these
            let pending = &mut self.state.pending;
            let mut keys = pending
                .operator
                .take()
                .map_or_else(Vec::new, |(_, keys)| keys);
            keys.append(&mut pending.keys);
            pending.operator = Some((operator, keys));
            cx.editor.mode = Mode::OperatorPending;
            return;
        }

        let pending = std::mem::take(&mut self.state.pending);
        if cx.editor.mode == Mode::OperatorPending {
            cx.editor.mode = Mode::Normal;
        }
        let Pending {
            count,
            register,
            operator,
            keys,
            inner_count,
            ..
        } = pending;
        // A put over selected lines positions the cursor itself, even when
        // the preceding line at EOF is inside a still-closed fold.
        let visual_line_put = cx.editor.mode == Mode::VisualLine
            && matches!(
                found,
                Found::Command(Command {
                    refused: Some(Refused::Put),
                    ..
                })
            );
        let forced = pending.forced;
        let change = |mut command: Vec<KeyEvent>| {
            // the key that forced the type of the Motion is part of the
            // Change; the blockwise one is added where the block is made
            match forced {
                Some(Forced::Charwise) => command.push(crate::key!('v')),
                Some(Forced::Linewise) => command.push(crate::key!('V')),
                Some(Forced::Blockwise) | None => {}
            }
            command.extend(marks::keys_of_change(&keys));
            Change {
                register,
                count,
                keys: command,
                inserted: Vec::new(),
                visual: None,
                filter: false,
            }
        };

        // `foldopen` is not asked after an Operator
        let waited = operator.is_some();
        let version = helix_view::doc!(cx.editor).version();
        let line_before = marks::cursor_pos(cx.editor).0;
        // how many lines there are: a command may take some away
        let lines_before = helix_view::doc!(cx.editor).text().len_lines();
        // what a search that only shows has to show where it is the
        // Motion of an Operator
        let shown = match (&found, &operator) {
            (Found::Motion(_), Some(_)) => word_search::after_operator(cx.editor, &keys, count),
            _ => None,
        };
        let failed = match (found, operator) {
            (Found::Command(command), _)
                if command.refused.is_some()
                    && cx.editor.mode != Mode::Insert
                    && modifiable::is_off(cx.editor) =>
            {
                let mut cx = Cx {
                    helix: cx,
                    state: &mut self.state,
                    count,
                    register,
                    numbered_delete: false,
                    arg,
                    inner_count,
                };
                modifiable::refuse(&mut cx, command.refused.unwrap(), None);
                std::mem::take(&mut self.state.failed)
            }
            (Found::Command(command), operator) => {
                if command.repeat {
                    // a command found after an Operator begins with its keys
                    let before = operator.map_or_else(Vec::new, |(_, keys)| keys);
                    self.state.change = Some(change(before));
                }
                let mut cx = Cx {
                    helix: cx,
                    state: &mut self.state,
                    count,
                    register,
                    numbered_delete: false,
                    arg,
                    inner_count,
                };
                if command.repeat {
                    // a Visual-mode command is repeated on as much text
                    let visual = repeat::Amount::selected(&mut cx);
                    if let Some(change) = cx.state.change.as_mut() {
                        change.visual = visual;
                    }
                }
                (command.run)(&mut cx);
                std::mem::take(&mut self.state.failed)
            }
            (Found::Motion(motion), None) => {
                match self.target_over_folds(cx.editor, motion, count, arg, &keys) {
                    Some(target) => {
                        // a Motion that moves and has a message all the
                        // same is no jump, and it fails once it has moved
                        let said = self.state.motion_error.take();
                        if !target.failed || target.pos != cursor(cx.editor) {
                            self.state.want_column = target.want_column;
                            if fold::sets_column(&keys) {
                                // these aim for the column they end in,
                                // also in a closed fold
                                let (_, doc) = helix_view::current_ref!(cx.editor);
                                let column = text::column_of(
                                    doc.text().slice(..),
                                    target.pos,
                                    doc.tab_width(),
                                );
                                self.state.want_column.get_or_insert(column);
                            }
                            if motion.jump && said.is_none() {
                                jumps::set_pcmark(cx.editor);
                            }
                        } else if matches!(keys.as_slice(), [k] if matches!(k.unmodified_char(), Some('w' | 'W')))
                        {
                            // At the end of the last word even a failed `w` makes
                            // this column the one vertical Motions aim for.
                            self.state.want_column = None;
                        }
                        if cx.editor.mode == Mode::VisualBlock {
                            visual_block::moved(&mut self.state, cx.editor, target.pos);
                        } else if cx.editor.mode.is_visual() {
                            visual::extend(cx.editor, self.state.visual_anchor, target.pos);
                        } else if !(target.failed
                            && target.pos == cursor(cx.editor)
                            && rests_past_end(cx.editor))
                        {
                            // (a cursor that rests after its line stays
                            // there when the Motion fails)
                            set_cursor(cx.editor, target.pos);
                        }
                        if let Some(error) = said {
                            cx.editor.set_error(error);
                        }
                        target.failed || said.is_some()
                    }
                    None => {
                        self.show_motion_error(cx.editor);
                        true
                    }
                }
            }
            (Found::TextObject(object), None) if cx.editor.mode.is_visual() => {
                let visits = Default::default();
                let mut m = self.motion_cx(cx.editor, count, arg, None);
                let kind = keys.last().and_then(|key| key.unmodified_char());
                // An enclosing block or tag sets pcmark on the first
                // selection, not each time the selection grows.
                if m.pos == self.state.visual_anchor || kind == Some('s') {
                    m.jumps = Some(&visits);
                }
                let anchor = self.state.visual_anchor;
                let include = keys
                    .first()
                    .is_some_and(|key| key.unmodified_char() == Some('a'));
                // the cursor may be on the stop after a line
                let head = cursor(cx.editor);
                if let Some(grown) = visual_objects::grow(&m, anchor, head, include, kind)
                    .or_else(|| objects::select(&m, anchor, include, kind))
                    .or_else(|| textobjects::select(&m, anchor, head, include, kind))
                {
                    jumps::record_visits(cx.editor, visits.into_inner());
                    cx.editor.mode = grown.mode;
                    self.state.visual_anchor = grown.anchor;
                    visual::extend(cx.editor, grown.anchor, grown.head);
                    // the column of the stop after a line, if a failed
                    // object left the cursor there
                    let (_, doc) = helix_view::current_ref!(cx.editor);
                    self.state.want_column = Some(text::column_of(
                        doc.text().slice(..),
                        grown.head,
                        doc.tab_width(),
                    ));
                    if grown.failed {
                        self.state.typeahead.clear();
                    }
                    return;
                }
                let result = visual::object_region(object, m, self.state.visual_anchor, kind);
                jumps::record_visits(cx.editor, visits.into_inner());
                match result {
                    Ok(region) => {
                        let block = cx.editor.mode == Mode::VisualBlock;
                        visual::object(cx.editor, &mut self.state.visual_anchor, region);
                        if block {
                            visual_block::object(&mut self.state, cx.editor, kind);
                        }
                        false
                    }
                    Err(_) => {
                        // an object may say why it is not there
                        self.show_motion_error(cx.editor);
                        true
                    }
                }
            }
            (found, Some((operator, operator_keys)))
                if pending.forced == Some(Forced::Blockwise) =>
            {
                let mut command = operator_keys.clone();
                command.push(crate::ctrl!('v'));
                let change = operator.repeat.then(|| change(command));
                let operator = (operator, operator_keys.as_slice());
                self.block_operator(cx, found, operator, change, count, register, arg)
            }
            (found, Some((operator, operator_keys))) => {
                let numbered_delete = match keys.as_slice() {
                    [key] => key.unmodified_char().is_some_and(|c| "%(){}".contains(c)),
                    // a mark by its exact position
                    [key, _] => key.unmodified_char() == Some('`'),
                    _ => false,
                } || search::deletes_into_register_one(&keys)
                    || pending.search_origin.is_some();
                // what a Motion that moves all the same has to say: the
                // Operator still takes the text, and then the Motion fails
                let mut said = None;
                let origin = cursor(cx.editor);
                let mut folds_taken = false;
                // the Motion ended before its target, in the line of it
                let mut before_last = false;
                // the Motion went forward, and so took closed folds whole
                let mut went_forward = false;
                let region = match found {
                    Found::Motion(motion) => {
                        let start = cursor(cx.editor);
                        self.state.motion_from = fold::motion_start(cx.editor, &keys, start);
                        let target =
                            self.target(cx.editor, motion, count, arg, Some(&operator_keys));
                        self.state.motion_from = None;
                        if target.is_none() {
                            self.show_motion_error(cx.editor);
                            if search::gives_up_operator(&keys) {
                                jumps::set_pcmark(cx.editor);
                            }
                        }
                        self.state.to_line_end = target
                            .as_ref()
                            .is_some_and(|target| target.want_column == Some(usize::MAX));
                        self.state.motion_want = target.as_ref().and_then(|target| {
                            let (_, doc) = helix_view::current_ref!(cx.editor);
                            let column =
                                text::column_of(doc.buffer_text(), target.pos, doc.tab_width());
                            motion_sets_column(&keys, target.want_column.unwrap_or(column))
                        });
                        target.and_then(|mut target| {
                            said = self.state.motion_error.take();
                            if motion.jump && said.is_none() {
                                jumps::set_pcmark(cx.editor);
                            }
                            target.kind = match pending.forced {
                                None | Some(Forced::Blockwise) => target.kind,
                                Some(Forced::Linewise) => MotionKind::Linewise,
                                Some(Forced::Charwise) if target.kind == MotionKind::Exclusive => {
                                    MotionKind::Inclusive
                                }
                                Some(_) => MotionKind::Exclusive,
                            };
                            if target.failed {
                                set_cursor(cx.editor, target.pos);
                                return None;
                            }
                            let start = pending.search_origin.unwrap_or_else(|| cursor(cx.editor));
                            // a charwise Motion takes closed folds whole
                            // here, if it goes forward
                            folds_taken = target.kind != MotionKind::Linewise;
                            let (region, given) = fold::of_motion(cx.editor, start, &target);
                            before_last = given.exclusive && !given.end_adjusted;
                            went_forward = target.pos > start;
                            Some(Region {
                                exact: pending.forced.is_some(),
                                ..region
                            })
                        })
                    }
                    Found::TextObject(object) => {
                        let visits = Default::default();
                        let mut motion_cx =
                            self.motion_cx(cx.editor, count, arg, Some(&operator_keys));
                        motion_cx.jumps = Some(&visits);
                        let result = (object.run)(&motion_cx);
                        jumps::record_visits(cx.editor, visits.into_inner());
                        search::mark_selected(cx.editor);
                        match result {
                            Ok(region) => {
                                // An Operator has nothing to do with an
                                // empty region but starts from it.
                                if region.kind == RegionKind::Charwise && region.start == region.end
                                {
                                    set_cursor(cx.editor, region.start);
                                }
                                if region.visual {
                                    // the column vertical Motions aim for
                                    // stays the cursor's, though the last
                                    // line is shorter
                                    let column = {
                                        let (_, doc) = helix_view::current_ref!(cx.editor);
                                        let t = doc.text().slice(..);
                                        text::column_of(t, cursor(cx.editor), doc.tab_width())
                                    };
                                    self.state.want_column.get_or_insert(column);
                                    visual::select_lines_of_object(cx.editor, &region);
                                }
                                Some(region)
                            }
                            // the cursor stays where the search left it
                            Err(pos) => {
                                set_cursor(cx.editor, pos);
                                self.state.want_column = None;
                                // an object may say why it is not there
                                self.show_motion_error(cx.editor);
                                None
                            }
                        }
                    }
                    Found::Doubled => {
                        fold::doubled(cx.editor, cursor(cx.editor), count.unwrap_or(1))
                    }
                    Found::Operator(_) | Found::Command(_) | Found::Cancel => None,
                };
                // a closed fold is taken whole; a charwise Motion has done so
                let given = region;
                let region = region.map(|region| match folds_taken {
                    true => region,
                    false => fold::whole(cx.editor, region),
                });
                // the last line of a closed fold that a region of
                // characters was made to end in, from the cursor on
                let fold_end = region
                    .filter(|_| given.is_some_and(|given| given.start != given.end))
                    .filter(|_| !folds_taken || went_forward)
                    .filter(|_| !before_last)
                    .and_then(|region| fold::end_marked(cx.editor, &region, origin));
                // the Operator starts from the first line of the fold
                if let Some(region) = &region {
                    fold::start_at_fold(cx.editor, region);
                }
                match region {
                    Some(region) => {
                        let refused = operator.refused.filter(|_| modifiable::is_off(cx.editor));
                        if operator.repeat && refused.is_none() {
                            self.state.change = Some(change(operator_keys));
                        }
                        let mut cx = Cx {
                            helix: cx,
                            state: &mut self.state,
                            count,
                            register,
                            numbered_delete,
                            arg,
                            inner_count,
                        };
                        match refused {
                            Some(how) => {
                                let doubled = matches!(found, Found::Doubled);
                                let start = modifiable::start(&cx, &region, how, doubled);
                                modifiable::refuse(&mut cx, how, start);
                            }
                            None => {
                                cx.state.doubled = matches!(found, Found::Doubled);
                                // what an object selected as Visual
                                // mode does is to the Operator what
                                // Visual mode selected
                                cx.state.on_object =
                                    matches!(found, Found::TextObject(_)) && !region.visual;
                                cx.state.by_motion = matches!(found, Found::Motion(_));
                                cx.state.object_origin = (matches!(found, Found::TextObject(_))
                                    && region.visual)
                                    .then_some(origin);
                                (operator.run)(&mut cx, &region);
                                if let Some(line) = fold_end {
                                    fold::mark_end(cx.helix.editor, line);
                                }
                                cx.state.object_origin = None;
                                cx.state.doubled = false;
                                cx.state.on_object = false;
                                cx.state.to_line_end = false;
                                cx.state.motion_want = None;
                                cx.state.by_motion = false;
                            }
                        }
                        if matches!(found, Found::TextObject(_)) {
                            // A second object starts from the cursor that the first
                            // left, even if a shorter line clipped its column.
                            cx.state.want_column = None;
                        }
                        if let Some(error) = said {
                            cx.helix.editor.set_error(error);
                        }
                        std::mem::take(&mut self.state.failed) || said.is_some()
                    }
                    None => true,
                }
            }
            (Found::TextObject(_) | Found::Doubled | Found::Operator(_) | Found::Cancel, None) => {
                true
            }
        };
        if let Some(shown) = shown {
            word_search::display(cx.editor, shown);
        }
        if failed {
            self.state.typeahead.clear();
        } else if (cx.editor.mode == Mode::Normal || cx.editor.mode.is_visual())
            && cx.editor.tree.contains(cx.editor.tree.focus)
        {
            let changed = helix_view::doc!(cx.editor).version() != version;
            let fewer = helix_view::doc!(cx.editor).text().len_lines() < lines_before;
            let redo = keys == keys::parse("<C-r>");
            if changed && fewer && !visual_line_put && (redo || !fold::is_undo(&keys)) {
                // a command that took the last lines away, other than
                // undo, and leaves the cursor in a closed fold above them
                // leaves it in the first line of the fold: a redo too
                fold::rest_at_start(cx.editor, line_before);
            }
            // the keys of a `:normal` open no fold as `foldopen` says
            if !waited && !self.state.typeahead.in_normal() {
                fold::after_command(cx.editor, &keys, changed);
            }
        }
    }

    /// Runs an Operator on the block between the cursor and where its
    /// Motion or Text object ends: `CTRL-V` made it blockwise. Returns
    /// whether that failed.
    #[allow(clippy::too_many_arguments)]
    fn block_operator(
        &mut self,
        cx: &mut commands::Context,
        found: Found,
        (operator, operator_keys): (Operator, &[KeyEvent]),
        change: Option<Change>,
        count: Option<usize>,
        register: Option<char>,
        arg: Option<char>,
    ) -> bool {
        let start = cursor(cx.editor);
        // what a Motion that moves all the same has to say
        let mut said = None;
        // the corners, whether the block reaches the ends of its lines,
        // and whether the Motion includes its end
        let (anchor, head, to_end, inclusive) = match found {
            Found::Motion(motion) => {
                let Some(target) = self.target(cx.editor, motion, count, arg, Some(operator_keys))
                else {
                    self.show_motion_error(cx.editor);
                    return true;
                };
                said = self.state.motion_error.take();
                if motion.jump && said.is_none() {
                    jumps::set_pcmark(cx.editor);
                }
                if target.failed {
                    set_cursor(cx.editor, target.pos);
                    return true;
                }
                let (_, doc) = helix_view::current_ref!(cx.editor);
                let head = text::on_character(doc.buffer_text(), target.pos);
                let inclusive = target.kind == MotionKind::Inclusive || head != target.pos;
                let to_end = target.want_column == Some(usize::MAX);
                (start, head, to_end, inclusive)
            }
            Found::TextObject(object) => {
                let visits = Default::default();
                let mut motion_cx = self.motion_cx(cx.editor, count, arg, Some(operator_keys));
                motion_cx.jumps = Some(&visits);
                let text = motion_cx.text;
                let corners = (object.run)(&motion_cx).map(|region| match region.kind {
                    RegionKind::Charwise => (
                        region.start,
                        text::prev_char(text, region.end).max(region.start),
                        false,
                        true,
                    ),
                    RegionKind::Linewise => {
                        let (first, last) = region.lines(text);
                        (
                            text::line_start(text, first),
                            text::line_start(text, last),
                            false,
                            false,
                        )
                    }
                });
                jumps::record_visits(cx.editor, visits.into_inner());
                match corners {
                    Ok(corners) => corners,
                    Err(pos) => {
                        set_cursor(cx.editor, pos);
                        self.state.want_column = None;
                        return true;
                    }
                }
            }
            _ => {
                // the doubled Operator selects nothing
                let (_, doc) = helix_view::current!(cx.editor);
                let here = text::coords(doc.buffer_text(), start);
                doc.marks.set_visual_block(here, here);
                return true;
            }
        };
        self.state.change = change;
        let block = self.bindings.block_command(operator_keys);
        let mut cx = Cx {
            helix: cx,
            state: &mut self.state,
            // the count was the Motion's
            count: None,
            register,
            numbered_delete: false,
            arg,
            inner_count: None,
        };
        visual_block::force(&mut cx, anchor, head, to_end, inclusive);
        if let Some(how) = operator
            .refused
            .filter(|_| modifiable::is_off(cx.helix.editor))
        {
            cx.state.change = None;
            modifiable::refuse(&mut cx, how, None);
            return std::mem::take(&mut self.state.failed);
        }
        let version = helix_view::doc!(cx.helix.editor).version();
        match block {
            Some(command) => (command.run)(&mut cx),
            None => {
                let region = visual::take_region(&mut cx);
                (operator.run)(&mut cx, &region);
            }
        }
        if operator.repeat
            && anchor == head
            && !inclusive
            && helix_view::doc!(cx.helix.editor).version() == version
        {
            // a block of no columns: nothing changed, and it is an undo
            // step of the line all the same
            let line = cx.with_text(|text| text::line_of(text, anchor));
            cx.begin_change(anchor);
            registers::step_of_nothing(&mut cx, line, line);
        }
        if let Some(error) = said {
            cx.helix.editor.set_error(error);
        }
        std::mem::take(&mut self.state.failed) || said.is_some()
    }

    /// Shows why the Motion that just ran could not move, if it said so.
    fn show_motion_error(&mut self, editor: &mut Editor) {
        if let Some(error) = self.state.motion_error.take() {
            editor.set_error(error);
        }
    }

    fn motion_cx<'a>(
        &'a self,
        editor: &'a Editor,
        count: Option<usize>,
        arg: Option<char>,
        operator: Option<&[KeyEvent]>,
    ) -> MotionCx<'a> {
        let (_, doc) = helix_view::current_ref!(editor);
        let text = doc.buffer_text();
        let virtual_space = VirtualSpace::of(editor);
        // The cursor the cmdline window opens with can be after the last
        // character of the command line, and a Motion starts there.
        let past_end = virtual_space != VirtualSpace::None || rests_past_end(editor);
        let pos = self
            .state
            .motion_from
            .unwrap_or_else(|| resting(text, cursor(editor), past_end));
        let tab_width = doc.tab_width();
        MotionCx {
            editor,
            text: text.raw,
            line_ending: doc.line_ending,
            pos,
            count: count.unwrap_or(1),
            has_count: count.is_some(),
            operator: operator.is_some(),
            operator_char: operator.and_then(|keys| match keys {
                [key] => key.unmodified_char(),
                _ => None,
            }),
            virtual_space,
            last_find: &self.state.last_find,
            want_column: self.state.want_column.unwrap_or_else(|| {
                let line = text::line_of(text, cursor(editor));
                if fold::closed_at(editor, line).is_some() {
                    // in a closed fold the cursor counts as in the first column
                    0
                } else if virtual_space == VirtualSpace::All && text.get_char(pos) == Some('\t') {
                    // A cursor entering a tab in virtual space starts at its first cell.
                    text::cells(text, text::line_of(text, pos), tab_width)
                        .find(|&(at, _, _)| at == pos)
                        .map_or(0, |(_, col, _)| col)
                } else {
                    text::column_of(text, pos, tab_width)
                }
            }),
            tab_width,
            arg,
            error: &self.state.motion_error,
            jumps: None,
        }
    }

    /// Where a Motion typed in Normal or Visual mode ends. A Motion over
    /// words takes the lines of a closed fold as one line, and a search
    /// finds nothing in the closed fold it starts in: each of the `count`
    /// steps that starts in one starts from its end or its start.
    fn target_over_folds(
        &mut self,
        editor: &Editor,
        motion: Motion,
        count: Option<usize>,
        arg: Option<char>,
        keys: &[KeyEvent],
    ) -> Option<Target> {
        let by_words = fold::leaves_fold_by_words(keys).is_some();
        if !by_words || !fold::any_closed(editor) {
            // a search leaves the fold it starts in, and no other
            self.state.motion_from = fold::motion_start(editor, keys, cursor(editor));
            let target = self.target(editor, motion, count, arg, None);
            self.state.motion_from = None;
            return target;
        }
        let mut target: Option<Target> = None;
        for _ in 0..count.unwrap_or(1) {
            let pos = target.map_or_else(|| cursor(editor), |target| target.pos);
            self.state.motion_from = Some(fold::motion_start(editor, keys, pos).unwrap_or(pos));
            let next = self.target(editor, motion, Some(1), arg, None);
            self.state.motion_from = None;
            match next {
                Some(next) if next.failed => {
                    target = Some(next);
                    break;
                }
                Some(next) => target = Some(next),
                None => {
                    // as far as it got
                    target = target.map(|target| Target {
                        failed: true,
                        ..target
                    });
                    break;
                }
            }
        }
        target
    }

    fn target(
        &self,
        editor: &Editor,
        motion: Motion,
        count: Option<usize>,
        arg: Option<char>,
        operator: Option<&[KeyEvent]>,
    ) -> Option<Target> {
        (motion.run)(&self.motion_cx(editor, count, arg, operator))
    }

    /// Ends the Change being made, if the editor is back in Normal mode: it
    /// becomes one undo step and what the dot command repeats.
    fn end_change(&mut self, editor: &mut Editor) {
        if let Some(change) = self.state.change.take() {
            self.state.redo = Some(change);
        }
        // Even within one :global iteration, :normal can type several
        // Changes. Each has its own entries in the shared undo step.
        if (editor.ex.each_line || editor.ex.normal_step.is_some()) && editor.ex.normal_depth != 0 {
            helix_view::doc_mut!(editor).next_saved_lines();
        }
        commit_step(&mut self.state, editor);
    }
}

/// The screen column vertical Motions aim for after an Operator with the
/// Motion typed as `keys`, if that Motion sets one: `column` after `|`,
/// `<Home>`, `g$` and `g<End>`, the end of the line after `g_`. After any
/// other Motion the column stays what it was.
fn motion_sets_column(keys: &[KeyEvent], column: usize) -> Option<usize> {
    use helix_view::keyboard::KeyCode;
    let g = |key: &KeyEvent| key.unmodified_char() == Some('g');
    match keys {
        [key] if key.unmodified_char() == Some('|') || key.code == KeyCode::Home => Some(column),
        [first, key] if g(first) && key.unmodified_char() == Some('_') => Some(usize::MAX),
        [first, key]
            if g(first) && (key.unmodified_char() == Some('$') || key.code == KeyCode::End) =>
        {
            Some(column)
        }
        _ => None,
    }
}

/// The history of the buffer `id` is held no longer, and what scripted
/// input changed in it is an undo step: the input is through, or went on
/// in another buffer.
fn commit_left(editor: &mut Editor, id: helix_view::DocumentId) {
    let view = editor
        .tree
        .views()
        .find_map(|(view, _)| (view.doc == id).then_some(view.id));
    let Some(doc) = editor.documents.get_mut(&id) else {
        return;
    };
    doc.history_held = false;
    let saved = doc.take_saved_lines();
    if let Some(view) = view {
        let view = editor.tree.get_mut(view);
        let before = doc.get_current_revision();
        doc.append_changes_to_history(view);
        let made = doc.get_current_revision();
        if let Some(saved) = saved.filter(|s| s.commands.len() > 1 && made != before) {
            doc.saved_steps.insert(made, saved);
        }
    }
}

/// Makes the edits made since the last undo step one undo step.
pub(super) fn commit_step(state: &mut State, editor: &mut Editor) {
    // not while a mapping or an executed register types: the step is made
    // when it is through, and begins where its first Change began
    if state.held.contains(&helix_view::doc!(editor).id()) {
        let doc = helix_view::doc_mut!(editor);
        doc.next_saved_lines();
        let version = Some(doc.version());
        if state.held_changes.version != version {
            if state.held_changes.commands == 0 {
                state.held_changes.first = doc.pending_lines().map(|lines| lines.first);
            }
            state.held_changes.commands += 1;
            state.held_changes.version = version;
        }
        return;
    }
    let origin = state.change_origin.take();
    let (view, doc) = helix_view::current!(editor);
    // the command that holds the history makes the step
    if doc.history_held {
        state.undo_lines = None;
        return;
    }
    let revision = doc.get_current_revision();
    if doc.changed_to_nothing() {
        // text that was typed and deleted again: the line is saved for an
        // undo, which is an undo step that changes nothing
        let text = doc.text().slice(..);
        let line = match origin {
            Some((line, _)) => line.min(text::last_line(text)),
            None => text::line_of(text, doc.selection(view.id).primary().cursor(text)),
        };
        let (from, to) = (
            text::line_end(text, line),
            text.line_to_char((line + 1).min(text.len_lines())),
        );
        if from < to {
            let same = helix_core::Tendril::from(text.slice(from..to).to_string());
            let transaction =
                helix_core::Transaction::change(doc.text(), [(from, to, Some(same))].into_iter());
            doc.apply_same_text(&transaction, view.id);
            state
                .undo_lines
                .get_or_insert(helix_view::marks::UndoLines::Typed {
                    first: line,
                    undo_end: line,
                    redo_end: line,
                });
        }
    }
    let Some((line, column)) = origin else {
        doc.append_changes_to_history(view);
        if doc.get_current_revision() != revision {
            undo::step_made(editor);
        }
        return;
    };
    // Undo puts the cursor back where it was when the Change began. Redo
    // puts it where the history finds it now, so it is put there for
    // the moment the Change is stored.
    let after = doc.selection(view.id).clone();
    let text = doc.text().slice(..);
    let line = line.min(text::last_line(text));
    let origin = (text::line_start(text, line) + column).min(text::line_end(text, line));
    doc.set_selection(view.id, Selection::point(origin));
    doc.append_changes_to_history(view);
    if let Some(lines) = state.undo_lines.take() {
        let revision = doc.get_current_revision();
        doc.undo_lines.insert(revision, lines);
    }
    doc.set_selection(view.id, after);
    if doc.get_current_revision() != revision {
        undo::step_made(editor);
    }
}
