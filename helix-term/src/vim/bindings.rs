//! What a key family can bind, and the tables the engine looks keys up in.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

use helix_core::RopeSlice;
use helix_view::{
    editor::InfoLanguage,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    Editor,
};

use super::{keys, motions::Find, text, Cx};

/// What a binding takes after its keys: nothing, one more character as `f`
/// does, or a line as `/` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    None,
    /// One raw character, with the input forms accepted by this binding.
    Char(&'static [(&'static str, &'static str)]),
    /// One more character that can be typed as a digraph after `CTRL-K`,
    /// as that of `f`.
    Digraph,
    /// One more character that can be typed as a digraph or, after
    /// `CTRL-V`, literally or by its value, as that of `r`.
    Literal,
    /// A line read on the command line, after the character it shows as
    /// its prompt: the pattern of `/` and `?`.
    Line(char),
}

impl Arg {
    pub(super) fn choices(
        self,
        shadowed: &[KeyEvent],
        language: InfoLanguage,
    ) -> Vec<(String, &'static str)> {
        use crate::guidance::{self, Label};
        let hidden: Vec<_> = shadowed.iter().map(keys::display).collect();
        self.forms()
            .iter()
            .filter_map(|&(forms, doc)| {
                let doc = guidance::binding(language, doc);
                // Only these registered forms are placeholders. Literal forms
                // participate in mapping shadowing under their original keys.
                let placeholder = match forms {
                    "character" => Some(guidance::CHARACTER),
                    "register" => Some(Label::new("register", "레지스터")),
                    "delimiter" => Some(Label::new("delimiter", "구분 기호")),
                    _ => None,
                };
                if let Some(label) = placeholder {
                    return Some((label.get(language).into(), doc));
                }
                let keys = forms
                    .split(", ")
                    .filter(|key| !hidden.iter().any(|h| h == key))
                    .collect::<Vec<_>>()
                    .join(", ");
                (!keys.is_empty()).then_some((keys, doc))
            })
            .collect()
    }

    pub(super) fn forms(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Char(forms) => forms,
            Self::Digraph => &[("character", "Character to find"), ("^K", "Enter digraph")],
            Self::Literal => &[
                ("character", "Replacement character"),
                ("^K", "Enter digraph"),
                ("^V, ^Q", "Enter literal character"),
            ],
            Self::None | Self::Line(_) => &[],
        }
    }
}

/// How a Motion covers text for an Operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionKind {
    /// Charwise, without the character the Motion ends on.
    Exclusive,
    /// Charwise, with the character the Motion ends on.
    Inclusive,
    /// Every line from the one the Motion starts in to the one it ends in.
    Linewise,
}

/// What a Motion or Text object gets to work with.
#[derive(Clone)]
pub struct MotionCx<'a> {
    pub editor: &'a Editor,
    /// The text of the current buffer.
    pub text: RopeSlice<'a>,
    pub line_ending: helix_core::LineEnding,
    /// The position of the cursor, on a character.
    pub pos: usize,
    /// The count, 1 if none was typed.
    pub count: usize,
    pub has_count: bool,
    /// Whether an Operator waits for this Motion.
    pub operator: bool,
    /// The single-character Operator, when there is one (`cw` and `d<BS>`
    /// treat their targets specially).
    pub operator_char: Option<char>,
    /// The virtual columns the cursor can occupy in this window.
    pub virtual_space: super::VirtualSpace,
    /// The character search `;` and `,` repeat. A search sets it, found or
    /// not.
    pub last_find: &'a Cell<Option<Find>>,
    /// The screen column vertical Motions aim for.
    pub want_column: usize,
    pub tab_width: usize,
    /// The character typed after a binding with [`Arg::Char`].
    pub arg: Option<char>,
    /// Why the Motion cannot move, if it has a message for that. The engine
    /// shows it.
    pub error: &'a Cell<Option<&'static str>>,
    /// Intermediate cursor positions visited while finding a Text object.
    pub jumps: Option<&'a std::cell::RefCell<std::collections::VecDeque<usize>>>,
}

impl<'a> MotionCx<'a> {
    pub fn buffer_text(&self) -> helix_core::DocumentText<'a> {
        helix_core::DocumentText::new(self.text, self.line_ending)
    }

    pub fn record_jump(&self, from: usize) {
        if let Some(jumps) = self.jumps {
            let mut jumps = jumps.borrow_mut();
            if jumps.len() == helix_view::marks::LIST_SIZE {
                jumps.pop_front();
            }
            jumps.push_back(from);
        }
    }
}

/// Where a Motion ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// The position the Motion ends on. After an Operator it may be the
    /// position after the last character of a line.
    pub pos: usize,
    pub kind: MotionKind,
    /// The screen column later vertical Motions aim for: `None` for the
    /// column of the new cursor, `usize::MAX` for the end of the line.
    pub want_column: Option<usize>,
    /// The Motion went over a line break to take it: the rule that an
    /// exclusive Motion ending in column 0 ends in the line before does not
    /// apply. `d<BS>` in column 0 joins two lines.
    pub takes_line_break: bool,
    /// The Motion could not move as far as asked. The cursor still moves to
    /// `pos`, but a waiting Operator is given up.
    pub failed: bool,
}

/// A Motion: `None` if it cannot move at all.
#[derive(Clone, Copy)]
pub struct Motion {
    pub run: fn(&MotionCx) -> Option<Target>,
    pub arg: Arg,
    /// The Motion is a jump: the position it leaves is the mark `'` and an
    /// entry of the jumplist.
    pub jump: bool,
}

impl Motion {
    pub fn new(run: fn(&MotionCx) -> Option<Target>) -> Self {
        Motion {
            run,
            arg: Arg::None,
            jump: false,
        }
    }

    /// A Motion that is a jump.
    pub fn jump(run: fn(&MotionCx) -> Option<Target>) -> Self {
        Motion {
            jump: true,
            ..Motion::new(run)
        }
    }
}

/// A Text object: the region it names around the cursor. If there is none,
/// the position the cursor is left on, because vim moves it while it looks.
#[derive(Clone, Copy)]
pub struct TextObject {
    pub doc: &'static str,
    pub run: fn(&MotionCx) -> Result<Region, usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    Charwise,
    Linewise,
}

/// The text an Operator acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub kind: RegionKind,
    /// Charwise: the first position of the region. Linewise: the position in
    /// its first line the cursor starts from.
    pub start: usize,
    /// Charwise: the position after the last character of the region.
    /// Linewise: a position in its last line.
    pub end: usize,
    /// The region was charwise and ended in column 0 of a later line, so it
    /// gave that line up (and, from the indent, became linewise).
    /// After such a region an Operator does not put the cursor back in its
    /// old column.
    pub end_adjusted: bool,
    /// The region comes from an inclusive Motion. It matters only where the
    /// region is empty: on an empty line `c$` and `y$` take text of no
    /// characters, while `cl` and `yl` take nothing.
    pub inclusive: bool,
    /// The region ends before the target of an exclusive Motion, in the
    /// line of that target. The mark `]` of such a region is at the start of
    /// its last character; of any other, at the last byte of it.
    pub exclusive: bool,
    /// The region is taken as it is: it was selected in Visual mode, or the
    /// type of its Motion was forced with `v`, `V` or `CTRL-V`. Only a
    /// region that an Operator got from a plain Motion or Text object may
    /// still become linewise when it is deleted (`:help d`).
    pub exact: bool,
    /// The region was selected in Visual mode, or is what the dot command
    /// made of one.
    pub visual: bool,
    /// The dot command made the region of what was selected in Visual mode:
    /// it begins at the cursor, in whatever column that is, lines too.
    /// This is where the cursor was and where the region was made to,
    /// which can be a line break.
    pub repeated: Option<(usize, usize)>,
}

impl Region {
    /// The region between the cursor and the target of a Motion, by vim's
    /// rules for exclusive, inclusive and linewise Motions (`:help exclusive`).
    pub fn of_motion(text: helix_core::DocumentText, cursor: usize, target: &Target) -> Region {
        let (start, mut end) = (cursor.min(target.pos), cursor.max(target.pos));
        let linewise = Region {
            kind: RegionKind::Linewise,
            start,
            end,
            end_adjusted: false,
            inclusive: false,
            exclusive: false,
            exact: false,
            visual: false,
            repeated: None,
        };
        let mut end_adjusted = false;
        match target.kind {
            MotionKind::Linewise => return linewise,
            MotionKind::Inclusive => end = text::next_char(text, end),
            MotionKind::Exclusive => {
                let (first, last) = (text::line_of(text, start), text::line_of(text, end));
                if last > first && end == text::line_start(text, last) && !target.takes_line_break {
                    // an exclusive Motion that ends in column 0 ends at the
                    // end of the line before
                    end_adjusted = true;
                    end = text::line_end(text, last - 1);
                    if text::in_indent(text, start) {
                        return Region {
                            end,
                            end_adjusted: true,
                            ..linewise
                        };
                    }
                }
            }
        }
        Region {
            kind: RegionKind::Charwise,
            start,
            end,
            end_adjusted,
            inclusive: target.kind == MotionKind::Inclusive,
            // a Motion that stopped at the end of its line, or gave up the
            // line after it, takes that line's last character whole
            exclusive: target.kind == MotionKind::Exclusive
                && end != text::line_end(text, text::line_of(text, end)),
            exact: false,
            visual: false,
            repeated: None,
        }
    }

    /// `count` lines from the line of the cursor: the region of a doubled
    /// Operator such as `dd`. `None` if a count asks for lines after the
    /// last one.
    pub fn of_lines(text: RopeSlice, cursor: usize, count: usize) -> Option<Region> {
        let (line, last) = (text::line_of(text, cursor), text::last_line(text));
        if count > 1 && line == last {
            return None;
        }
        Some(Region {
            kind: RegionKind::Linewise,
            start: cursor,
            end: text::line_start(text, (line + count - 1).min(last)),
            end_adjusted: false,
            inclusive: false,
            exclusive: false,
            exact: false,
            visual: false,
            repeated: None,
        })
    }

    /// Where the mark `]` is after an Operator that leaves the text of the
    /// region in place, as line from 0 and byte column, if the region is
    /// charwise and ends after the first character of a line.
    pub fn last_mark(&self, text: RopeSlice) -> Option<(usize, usize)> {
        let (line, column) = text::coords(text, self.end);
        if self.kind != RegionKind::Charwise || self.end <= self.start || column == 0 {
            None
        } else if self.exclusive {
            Some(text::coords(text, text::prev_char(text, self.end)))
        } else {
            Some((line, column - 1))
        }
    }

    /// The first and the last line the region touches.
    pub fn lines(&self, text: RopeSlice) -> (usize, usize) {
        (
            text::line_of(text, self.start),
            text::line_of(text, self.end),
        )
    }

    /// The first and the last line the region has text of: characters
    /// selected up to a line break end in the line of that break.
    pub fn lines_of_text(&self, text: RopeSlice) -> (usize, usize) {
        let end = if self.visual && self.kind == RegionKind::Charwise && self.end > self.start {
            self.end - 1
        } else {
            self.end
        };
        (text::line_of(text, self.start), text::line_of(text, end))
    }
}

/// What a command that changes text does in a buffer that takes no change
/// (the `modifiable` option is off), where it fails with E21.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The cursor goes to the start of the region that was to be changed,
    /// and Visual mode ends. For the doubled Operator that is the first
    /// character of the line that is no blank.
    AtStart,
    /// The same, but the doubled Operator leaves the cursor where it is:
    /// `dd`, `>>`, `<<`.
    AtStartOrInLine,
    /// The cursor stays where it is, and Visual mode ends: `gq`, `gw`.
    InPlace,
    /// A command of Visual mode on the lines of the region: Visual mode
    /// ends, and the cursor goes to the start of the first of the lines
    /// unless it is in that line. `S`, `R`.
    Lines,
    /// A put: the marks `[` and `]` are set as if nothing had been put, and
    /// Visual mode goes on from the start of its region.
    Put,
}

/// An Operator: acts on the region its Motion or Text object gave.
#[derive(Clone, Copy)]
pub struct Operator {
    pub run: fn(&mut Cx, &Region),
    /// Whether it is a Change, which the dot command repeats.
    pub repeat: bool,
    /// Whether it changes text, and what it does where that cannot be.
    pub refused: Option<Refused>,
    /// What it does as soon as its keys are typed in Normal mode, before
    /// its Motion is read: `zf` sets `foldenable` then. It says whether
    /// the Operator goes on to read its Motion: `zf` gives up there where
    /// folds are not made by hand.
    pub typed: Option<fn(&mut Editor) -> bool>,
}

impl Operator {
    /// An Operator that changes text, which the dot command repeats.
    pub fn change(run: fn(&mut Cx, &Region)) -> Self {
        Operator {
            run,
            repeat: true,
            refused: Some(Refused::AtStart),
            typed: None,
        }
    }

    /// An Operator that changes no text.
    pub fn new(run: fn(&mut Cx, &Region)) -> Self {
        Operator {
            run,
            repeat: false,
            refused: None,
            typed: None,
        }
    }
}

/// A Normal-mode command that is neither a Motion nor an Operator, or an
/// Insert-mode command.
#[derive(Clone, Copy)]
pub struct Command {
    pub run: fn(&mut Cx),
    pub arg: Arg,
    /// Whether it is a Change, which the dot command repeats.
    pub repeat: bool,
    /// Whether it changes text, and what it does where that cannot be.
    pub refused: Option<Refused>,
}

impl Command {
    /// A command that changes no text.
    pub fn new(run: fn(&mut Cx)) -> Self {
        Command {
            run,
            arg: Arg::None,
            repeat: false,
            refused: None,
        }
    }

    /// A command that is a Change.
    pub fn change(run: fn(&mut Cx)) -> Self {
        Command {
            repeat: true,
            refused: Some(Refused::AtStart),
            ..Command::new(run)
        }
    }

    /// A command that changes text but is no Change the dot command
    /// repeats.
    pub fn edit(run: fn(&mut Cx)) -> Self {
        Command {
            refused: Some(Refused::AtStart),
            ..Command::new(run)
        }
    }

    /// A command that puts text.
    pub fn put(self) -> Self {
        Command {
            refused: Some(Refused::Put),
            ..self
        }
    }
}

/// Stands in the keys of a binding for the count typed there, as the `5` of
/// `z5l`. No key the user types is this one.
pub(super) const COUNT: KeyEvent = KeyEvent {
    code: KeyCode::Null,
    modifiers: KeyModifiers::NONE,
};

pub(super) enum Lookup<T> {
    Found(T),
    /// More keys are needed.
    Prefix,
    None,
}

/// What a key sequence is bound to in Normal or Operator-pending mode.
#[derive(Clone, Copy)]
pub(super) enum Found {
    Motion(Motion),
    TextObject(TextObject),
    Operator(Operator),
    /// The Operator typed again: it acts on lines.
    Doubled,
    Command(Command),
    /// The Operator that waits is given up, and nothing else happens.
    Cancel,
}

impl Found {
    pub(super) fn arg(self) -> Arg {
        match self {
            Self::Motion(motion) => motion.arg,
            Self::Command(command) => command.arg,
            _ => Arg::None,
        }
    }
}

pub(super) struct Table<T> {
    bound: HashMap<Vec<KeyEvent>, T>,
    prefixes: HashSet<Vec<KeyEvent>>,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Table {
            bound: HashMap::new(),
            prefixes: HashSet::new(),
        }
    }
}

impl<T: Copy> Table<T> {
    fn bind(&mut self, keys: &str, binding: T) {
        self.bind_parsed(keys::parse(keys), binding);
    }

    fn bind_parsed(&mut self, keys: Vec<KeyEvent>, binding: T) {
        for end in 1..keys.len() {
            self.prefixes.insert(keys[..end].to_vec());
        }
        self.bound.insert(keys, binding);
    }

    fn found(&self, keys: &[KeyEvent]) -> Option<T> {
        self.bound.get(keys).copied()
    }

    pub(super) fn get(&self, keys: &[KeyEvent]) -> Lookup<T> {
        match self.found(keys) {
            Some(binding) => Lookup::Found(binding),
            None if self.prefixes.contains(keys) => Lookup::Prefix,
            None => Lookup::None,
        }
    }
}

/// Every binding of the engine. Keys are written in vim key notation.
#[derive(Default)]
pub struct Bindings {
    /// Keys that stand for other keys at the start of a command.
    aliases: Vec<(Vec<KeyEvent>, Vec<KeyEvent>)>,
    visual_docs: HashMap<Vec<KeyEvent>, &'static str>,
    block_docs: HashMap<Vec<KeyEvent>, &'static str>,
    doubled_docs: HashMap<Vec<KeyEvent>, &'static str>,
    normal_docs: HashMap<Vec<KeyEvent>, &'static str>,
    motions: Table<Motion>,
    text_objects: Table<TextObject>,
    operators: Table<Operator>,
    /// What an Operator's keys lead to with further keys that are neither
    /// a Motion nor a Text object, under the keys of both: `ys`, `ds`.
    after_operators: Table<Found>,
    commands: Table<Command>,
    /// The commands that take the place of a Motion in Normal mode.
    in_normal: Table<Command>,
    /// The keys of the Motions that are jumps without saying so themselves.
    jumps: HashSet<Vec<KeyEvent>>,
    /// Keys that give up the Operator that waits for them.
    cancels: Table<()>,
    /// Keys that begin commands of the Oracle that vilix leaves out.
    left_out: HashSet<Vec<KeyEvent>>,
    /// The keys after which Visual mode has the commands of Normal mode:
    /// `CTRL-W`.
    in_visual_too: Vec<Vec<KeyEvent>>,
    visual: Table<Command>,
    visual_block: Table<Command>,
    visual_operators: Table<Operator>,
    pub(super) insert: Table<(Command, Option<&'static str>)>,
}

#[derive(Clone, Copy)]
pub(super) enum Recipient<'a> {
    Normal {
        tildeop: bool,
    },
    Visual {
        block: bool,
    },
    Operator {
        operator: &'a [KeyEvent],
        counting: bool,
        blockwise: bool,
    },
}

#[derive(Clone, Copy)]
pub(super) struct ChoiceContext<'a> {
    pub recipient: Recipient<'a>,
    pub cmdwin: bool,
    pub manual_folds: bool,
    pub modifiable: bool,
}

impl Bindings {
    /// Descriptions of this family's effective Normal bindings. Descriptions
    /// never introduce a path; discovery walks the same tables as lookup.
    pub(super) fn describe_normal(&mut self, docs: &[(&str, &'static str)]) {
        self.normal_docs
            .extend(docs.iter().map(|&(path, doc)| (keys::parse(path), doc)));
    }

    pub(super) fn describe_visual(&mut self, docs: &[(&str, &'static str)]) {
        self.visual_docs
            .extend(docs.iter().map(|&(path, doc)| (keys::parse(path), doc)));
    }

    pub(super) fn describe_block(&mut self, docs: &[(&str, &'static str)]) {
        self.block_docs
            .extend(docs.iter().map(|&(path, doc)| (keys::parse(path), doc)));
    }

    pub(super) fn describe_counted(&mut self, prefix: &str, suffix: &str, doc: &'static str) {
        self.normal_docs.insert(Self::counted(prefix, suffix), doc);
    }

    fn normal_paths(&self) -> impl Iterator<Item = &Vec<KeyEvent>> {
        self.motions
            .bound
            .keys()
            .chain(self.in_normal.bound.keys())
            .chain(self.commands.bound.keys())
            .chain(self.operators.bound.keys())
            .chain(self.aliases.iter().map(|(alias, _)| alias))
    }

    fn normal_children(&self, prefix: &[KeyEvent]) -> HashSet<KeyEvent> {
        let resolved = self.resolve(prefix);
        self.normal_paths()
            .filter_map(|path| path.strip_prefix(resolved.as_ref())?.first().copied())
            .collect()
    }

    fn children(&self, prefix: &[KeyEvent], recipient: Recipient) -> HashSet<KeyEvent> {
        let child = |path: &[KeyEvent]| path.strip_prefix(prefix)?.first().copied();
        let common = self
            .motions
            .bound
            .keys()
            .chain(self.text_objects.bound.keys());
        match recipient {
            Recipient::Normal { .. } => self.normal_children(prefix),
            Recipient::Visual { block } => {
                let mut children: HashSet<_> = common
                    .chain(self.visual.bound.keys())
                    .chain(self.visual_operators.bound.keys())
                    .chain(self.operators.bound.keys())
                    .filter_map(|p| child(p))
                    .collect();
                if block {
                    children.extend(self.visual_block.bound.keys().filter_map(|p| child(p)));
                }
                // Shared Normal groups can start with, or contain, a prefix alias.
                if self
                    .in_visual_too
                    .iter()
                    .any(|p| self.resolve(prefix).starts_with(p))
                {
                    children.extend(self.normal_children(prefix));
                }
                children
            }
            Recipient::Operator { operator, .. } => common
                .filter_map(|p| child(p))
                .chain(child(operator))
                .chain(child(&operator[operator.len() - 1..]))
                .chain(
                    self.after_operators
                        .bound
                        .keys()
                        .filter_map(|p| child(p.strip_prefix(operator)?)),
                )
                .collect(),
        }
    }

    fn normal_doc(&self, path: &[KeyEvent]) -> Option<&'static str> {
        if let Some(&doc) = self.normal_docs.get(path) {
            return Some(doc);
        }
        if path.contains(&COUNT) {
            let plain: Vec<_> = path.iter().copied().filter(|key| *key != COUNT).collect();
            return self.normal_docs.get(&plain).copied();
        }
        None
    }

    /// A group is actionable only if a continuation survives lookup and
    /// the actual recipient's restrictions. Keep typed paths for cmdwin:
    /// it checks those, not the resolved alias.
    fn choice_label(&self, path: &[KeyEvent], context: ChoiceContext) -> Option<&'static str> {
        let resolved = self.resolve(path);
        match self.lookup_for(path, context.recipient) {
            Lookup::Found(Found::Cancel) => None,
            Lookup::Found(found) => {
                if !self.available(found, context)
                    || (!context.manual_folds && super::fold::requires_manual(&resolved))
                {
                    return None;
                }
                let doc = match (context.recipient, found) {
                    (
                        Recipient::Operator {
                            blockwise: true, ..
                        },
                        Found::Doubled,
                    ) => None,
                    (_, Found::TextObject(object)) => Some(object.doc),
                    (Recipient::Operator { operator, .. }, Found::Doubled) => {
                        self.doubled_docs.get(operator).copied()
                    }
                    (
                        Recipient::Operator { operator, .. },
                        Found::Command(_) | Found::Operator(_),
                    ) => self.normal_doc(&[operator, path].concat()),
                    (Recipient::Visual { block }, _) => block
                        .then(|| self.block_docs.get(path))
                        .flatten()
                        .or_else(|| self.visual_docs.get(path))
                        .copied()
                        .or_else(|| self.normal_doc(&resolved)),
                    _ => self.normal_doc(&resolved),
                };
                if context.cmdwin {
                    super::cmdline::window_label(path, doc)
                } else {
                    doc
                }
            }
            Lookup::Prefix
                if self
                    .children(path, context.recipient)
                    .into_iter()
                    .any(|key| {
                        let mut next = path.to_vec();
                        next.push(key);
                        self.choice_label(&next, context).is_some()
                    }) =>
            {
                Some(self.group_label(path, context.recipient))
            }
            _ => None,
        }
    }

    pub(super) fn available(&self, found: Found, context: ChoiceContext) -> bool {
        context.modifiable
            || match found {
                Found::Command(c) => c.refused.is_none(),
                Found::Operator(o) => o.refused.is_none(),
                Found::Motion(_) | Found::TextObject(_) | Found::Doubled => match context.recipient
                {
                    Recipient::Operator { operator, .. } => self
                        .operators
                        .found(operator)
                        .or_else(|| match self.after_operators.found(operator) {
                            Some(Found::Operator(op)) => Some(op),
                            _ => None,
                        })
                        .is_none_or(|op| op.refused.is_none()),
                    _ => true,
                },
                Found::Cancel => false,
            }
    }

    pub(super) fn lookup_for(&self, path: &[KeyEvent], recipient: Recipient) -> Lookup<Found> {
        match recipient {
            Recipient::Normal { tildeop } => self.normal_lookup(path, tildeop),
            Recipient::Visual { block } => self.visual_lookup(path, block),
            Recipient::Operator { operator, .. } => self.after_operator(operator, path),
        }
    }

    /// A mapping miss hands its prefix to the reader as raw keys. Never
    /// run a terminal command to guess which reader its side effects leave.
    pub(super) fn raw_choices(
        &self,
        prefix: &[KeyEvent],
        context: ChoiceContext,
        shadowed: &[KeyEvent],
        language: InfoLanguage,
    ) -> Vec<(String, &'static str)> {
        match self.lookup_for(prefix, context.recipient) {
            Lookup::Prefix => self.choices_except(prefix, context, shadowed, language),
            Lookup::Found(found)
                if self.available(found, context) && !found.arg().forms().is_empty() =>
            {
                let mut rows = found.arg().choices(shadowed, language);
                if !matches!(context.recipient, Recipient::Operator { .. }) {
                    rows.extend(self.choices_except(prefix, context, shadowed, language));
                }
                rows
            }
            _ => Vec::new(),
        }
    }

    fn group_label(&self, path: &[KeyEvent], recipient: Recipient) -> &'static str {
        if path.last() == Some(&COUNT) {
            return "Enter command count";
        }
        if let [key] = path {
            if !matches!(recipient, Recipient::Normal { .. }) {
                match key.unmodified_char() {
                    Some('a') => return "Around text objects",
                    Some('i') => return "Inner text objects",
                    Some('g') => {
                        return match recipient {
                            Recipient::Operator { .. } => "More motions and text objects",
                            _ => "Selection commands and motions",
                        }
                    }
                    Some('[') => return "Previous boundaries and matches",
                    Some(']') => return "Next boundaries and matches",
                    Some('z') => return "Fold motions",
                    _ => {}
                }
            }
        }
        if matches!(recipient, Recipient::Visual { .. }) {
            if let Some(doc) = self.visual_docs.get(path) {
                return doc;
            }
        }
        self.normal_doc(&self.resolve(path))
            .unwrap_or("More commands")
    }

    #[cfg(test)]
    fn choices(&self, prefix: &[KeyEvent], context: ChoiceContext) -> Vec<(String, &'static str)> {
        self.choices_except(prefix, context, &[], InfoLanguage::En)
    }

    pub(super) fn choices_except(
        &self,
        prefix: &[KeyEvent],
        context: ChoiceContext,
        shadowed: &[KeyEvent],
        language: InfoLanguage,
    ) -> Vec<(String, &'static str)> {
        if let Recipient::Operator { operator, .. } = context.recipient {
            // g@ still reads its input, but cannot apply any region: this
            // build has no operatorfunc. Its registration has no line action.
            if !self.doubled_docs.contains_key(operator) {
                return Vec::new();
            }
        }
        let mut groups = HashMap::<_, Vec<_>>::new();
        let allows = |key| !shadowed.contains(&super::mapping::mapping_key(key));
        let count_keys = |first| {
            let digits: Vec<_> = (first..='9').filter(|c| allows(crate::key!(*c))).collect();
            if digits.len() == (b'9' - first as u8 + 1) as usize {
                Some(format!("{first}–9"))
            } else if digits.is_empty() {
                None
            } else {
                Some(
                    digits
                        .iter()
                        .map(char::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            }
        };
        let operator_count = match context.recipient {
            Recipient::Operator { counting, .. } if prefix.is_empty() => Some(counting),
            _ => None,
        };
        for key in self.children(prefix, context.recipient) {
            if shadowed.contains(&super::mapping::mapping_key(key)) {
                continue;
            }
            if operator_count == Some(true) && key.unmodified_char() == Some('0') {
                continue; // extends the count instead of moving to the start of the line
            }
            let mut path = prefix.to_vec();
            path.push(key);
            if let Some(doc) = self.choice_label(&path, context) {
                let shown = if key == COUNT {
                    let first = if self.takes_count(prefix, '0') {
                        '0'
                    } else {
                        '1'
                    };
                    let Some(digits) = count_keys(first) else {
                        continue;
                    };
                    digits
                } else if key.unmodified_char() == Some(' ') {
                    "<Space>".into()
                } else {
                    keys::display(&key)
                };
                groups.entry(doc).or_default().push(shown);
            }
        }
        if let Some(counting) = operator_count {
            if let Some(digits) = count_keys(if counting { '0' } else { '1' }) {
                groups.entry("Motion count").or_default().push(digits);
            }
            for (key, doc) in [
                (crate::key!(Delete), "Remove last count digit"),
                (crate::key!('v'), "Force characterwise motion"),
                (crate::key!('V'), "Force linewise motion"),
                (crate::ctrl!('v'), "Force blockwise motion"),
                (crate::key!('"'), "Select register"),
            ] {
                if allows(key) && (key != crate::key!(Delete) || counting) {
                    groups.entry(doc).or_default().push(keys::display(&key));
                }
            }
        }
        if prefix.last() == Some(&COUNT) && !groups.is_empty() {
            if let Some(digits) = count_keys('0') {
                groups.entry("Continue count").or_default().push(digits);
            }
        }
        let mut rows: Vec<_> = groups
            .into_iter()
            .map(|(doc, mut keys)| {
                keys.sort();
                keys.dedup();
                (keys.join(", "), doc)
            })
            .collect();
        let priority = |key: &str, doc: &str| {
            if let Recipient::Operator { operator, .. } = context.recipient {
                if prefix.is_empty() {
                    if self.doubled_docs.get(operator).copied() == Some(doc) {
                        return 0;
                    }
                    return match key {
                        "i" | "a" => 1,
                        "g" | "s" => 2,
                        "1–9" | "0–9" | "v" | "V" | "^V" => 3,
                        _ => 4,
                    };
                }
            }
            match key {
                "g" => 0,
                "d" => 1,
                "w" => 2,
                _ => 3,
            }
        };
        rows.sort_by(|(a, x), (b, y)| priority(a, x).cmp(&priority(b, y)).then_with(|| a.cmp(b)));
        for (_, doc) in &mut rows {
            *doc = crate::guidance::binding(language, doc);
        }
        rows
    }

    /// Binds a Motion, in Normal mode and after an Operator.
    pub fn motion(&mut self, keys: &str, motion: Motion) {
        self.motions.bind(keys, motion);
    }

    /// Binds a Text object, after an Operator.
    pub fn text_object(&mut self, keys: &str, object: TextObject) {
        self.text_objects.bind(keys, object);
    }

    /// Binds an Operator. Typed twice it acts on lines; so does an Operator
    /// of several keys followed by its last key, as in `gUU`.
    pub fn operator(&mut self, keys: &str, doubled: Option<&'static str>, operator: Operator) {
        let keys = keys::parse(keys);
        // None marks an unavailable Operator (g@ requires operatorfunc).
        if let Some(doc) = doubled {
            self.doubled_docs.insert(keys.clone(), doc);
        } else {
            self.doubled_docs.remove(&keys);
        }
        self.operators.bind_parsed(keys, operator);
    }

    /// Binds an Operator on keys that begin with the keys of another
    /// Operator, as `ys` begins with `y`. The rest of the keys must be no
    /// Motion and no Text object: those stay what follows the first Operator.
    pub fn operator_after_operator(
        &mut self,
        keys: &str,
        doubled: &'static str,
        operator: Operator,
    ) {
        let keys = keys::parse(keys);
        self.doubled_docs.insert(keys.clone(), doubled);
        self.after_operators
            .bind_parsed(keys, Found::Operator(operator));
    }

    /// Binds a command on keys that begin with the keys of an Operator, as
    /// `ds` begins with `d`, under the rule of
    /// [`operator_after_operator`](Self::operator_after_operator).
    pub fn command_after_operator(&mut self, keys: &str, command: Command) {
        self.after_operators.bind(keys, Found::Command(command));
    }

    /// Binds a Normal-mode command that is neither a Motion nor an Operator.
    pub fn normal(&mut self, keys: &str, command: Command) {
        self.commands.bind(keys, command);
    }

    /// Binds a command that Normal mode runs in place of the Motion with the
    /// same keys. After an Operator the keys are still the Motion. A mark
    /// is this: only in Normal mode can it lead to another file.
    pub fn normal_for_motion(&mut self, keys: &str, command: Command) {
        self.in_normal.bind(keys, command);
    }

    /// Makes the Motion with these keys a jump, whichever family binds it:
    /// the position it leaves is the mark `'` and an entry of the jumplist.
    pub fn jump(&mut self, keys: &str) {
        self.jumps.insert(keys::parse(keys));
    }

    fn motion_at(&self, keys: &[KeyEvent]) -> Option<Motion> {
        let motion = self.motions.found(keys)?;
        Some(Motion {
            jump: motion.jump || self.jumps.contains(keys),
            ..motion
        })
    }

    /// Binds keys that give up the Operator that waits for its Motion, as
    /// `<Esc>` does: nothing fails, so what was typed ahead is still read.
    pub fn cancel(&mut self, keys: &str) {
        self.cancels.bind(keys, ());
    }

    /// Binds a Normal-mode command that takes a count between `prefix` and
    /// `keys`, as `zl` does in `z5l`. The command finds it in
    /// [`Cx::inner_count`]. After such a count only the commands bound this
    /// way are found.
    pub fn normal_with_count(&mut self, prefix: &str, keys: &str, command: Command) {
        self.commands
            .bind_parsed(Self::counted(prefix, keys), command);
    }

    pub fn visual_with_count(&mut self, prefix: &str, keys: &str, command: Command) {
        self.visual
            .bind_parsed(Self::counted(prefix, keys), command);
    }

    fn counted(prefix: &str, keys: &str) -> Vec<KeyEvent> {
        let mut all = keys::parse(prefix);
        all.push(COUNT);
        all.extend(keys::parse(keys));
        all
    }

    /// Makes `keys` the begin of a Normal-mode command although nothing is
    /// bound after them: the Oracle has commands there that vilix leaves
    /// out, as `zuw` after `zu`. The key typed after them is theirs and does
    /// nothing; without this it would be a command of its own.
    pub fn prefix(&mut self, keys: &str) {
        self.left_out.insert(keys::parse(keys));
    }

    /// Gives Visual mode every Normal-mode command that begins with
    /// `prefix`, now or later, where Visual mode has no binding of its own.
    pub fn in_visual_too(&mut self, prefix: &str) {
        self.in_visual_too.push(keys::parse(prefix));
    }

    /// Makes the keys `alias` at the start of a Normal-mode command stand
    /// for the keys `prefix`, whatever follows them: every command bound
    /// after `prefix`, now or later, is found after `alias` too.
    pub fn prefix_alias(&mut self, alias: &str, prefix: &str) {
        self.aliases.push((keys::parse(alias), keys::parse(prefix)));
    }

    /// `keys` with an alias at their start replaced by what it stands for.
    fn resolve<'a>(&self, keys: &'a [KeyEvent]) -> std::borrow::Cow<'a, [KeyEvent]> {
        for (alias, prefix) in &self.aliases {
            if let Some(rest) = keys.strip_prefix(alias.as_slice()) {
                return [prefix.as_slice(), rest].concat().into();
            }
        }
        keys.into()
    }

    /// Advance the binding path through an inner count (z5l, CTRL-W 2w).
    /// Text-producing modified chords aren't digits in this reader.
    pub(super) fn inner_digit(&self, path: &mut Vec<KeyEvent>, key: KeyEvent) -> Option<usize> {
        let (KeyCode::Char(digit @ '0'..='9'), KeyModifiers::NONE) = (key.code, key.modifiers)
        else {
            return None;
        };
        if path.last() != Some(&COUNT) {
            if !self.takes_count(path, digit) {
                return None;
            }
            path.push(COUNT);
        }
        Some(digit as usize - '0' as usize)
    }

    /// Whether a count that begins with `digit` may be typed after `keys`.
    /// Only after `z` can it begin with `0`: `CTRL-W 0` is no command.
    pub(super) fn takes_count(&self, keys: &[KeyEvent], digit: char) -> bool {
        let mut counted = self.resolve(keys).into_owned();
        if digit == '0' && counted != keys::parse("z") {
            return false;
        }
        counted.push(COUNT);
        self.commands.prefixes.contains(&counted)
    }

    /// Binds an Insert-mode command.
    pub fn insert(&mut self, keys: &str, command: Command) {
        self.insert.bind(keys, (command, None));
    }

    pub(super) fn insert_continuation(
        &mut self,
        keys: &[&str],
        doc: &'static str,
        command: Command,
    ) {
        for keys in keys {
            self.insert.bind(keys, (command, Some(doc)));
        }
    }

    pub(super) fn raw_insert_choices(
        &self,
        prefix: &[KeyEvent],
        shadowed: &[KeyEvent],
        editor: &Editor,
    ) -> Vec<(String, &'static str)> {
        let mut rows = Vec::new();
        let language = editor.config().info_language;
        if let Some((command, _)) = self.insert.found(prefix) {
            if command.refused.is_some() && super::modifiable::is_off(editor) {
                return rows;
            }
            rows.extend(command.arg.choices(shadowed, language));
        }
        if let Some((key, doc)) = super::digraphs::Reader::pending_hint(prefix, true, editor) {
            if self.insert.found(&prefix[..1]).is_some_and(|(command, _)| {
                command.refused.is_none() || !super::modifiable::is_off(editor)
            }) {
                rows.push((key.into(), doc));
            }
        }
        rows.extend(self.insert_choices(prefix, shadowed, language));
        rows
    }

    pub(super) fn insert_choices(
        &self,
        prefix: &[KeyEvent],
        shadowed: &[KeyEvent],
        language: InfoLanguage,
    ) -> Vec<(String, &'static str)> {
        let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
        for (path, (_, label)) in &self.insert.bound {
            if let (Some([key]), Some(label)) = (path.strip_prefix(prefix), label) {
                if shadowed.contains(&super::mapping::mapping_key(*key)) {
                    continue;
                }
                groups.entry(*label).or_default().push(keys::display(key));
            }
        }
        groups
            .into_iter()
            .map(|(doc, mut keys)| {
                keys.sort();
                (keys.join(", "), crate::guidance::binding(language, doc))
            })
            .collect()
    }

    pub fn visual_operator(&mut self, keys: &str, run: fn(&mut Cx, &Region)) {
        self.visual_operators.bind(keys, Operator::change(run));
    }

    pub fn visual(&mut self, keys: &str, command: Command) {
        self.visual.bind(keys, command);
    }

    /// Binds a command of blockwise Visual mode. There it is found before
    /// what the keys do in the other Visual modes, and it is what the
    /// Operator with these keys does to a Motion that `CTRL-V` forced
    /// blockwise.
    pub fn visual_block(&mut self, keys: &str, command: Command) {
        self.visual_block.bind(keys, command);
    }

    /// What `keys` do to a block, if that is not what they do to a region.
    pub(super) fn block_command(&self, keys: &[KeyEvent]) -> Option<Command> {
        self.visual_block.found(keys)
    }

    pub(super) fn visual_lookup(&self, keys: &[KeyEvent], block: bool) -> Lookup<Found> {
        if let Some(cmd) = self.block_command(keys).filter(|_| block) {
            Lookup::Found(Found::Command(cmd))
        } else if let Some(cmd) = self.visual.found(keys) {
            Lookup::Found(Found::Command(cmd))
        } else if let Some(op) = self
            .visual_operators
            .found(keys)
            .or_else(|| self.operators.found(keys))
        {
            Lookup::Found(Found::Operator(op))
        } else if let Some(obj) = self.text_objects.found(keys) {
            Lookup::Found(Found::TextObject(obj))
        } else if let Some(m) = self.motion_at(keys) {
            Lookup::Found(Found::Motion(m))
        } else if (block && self.visual_block.prefixes.contains(keys))
            || self.visual.prefixes.contains(keys)
            || self.visual_operators.prefixes.contains(keys)
            || self.operators.prefixes.contains(keys)
            || self.text_objects.prefixes.contains(keys)
            || self.motions.prefixes.contains(keys)
            || self.left_out.contains(keys)
        {
            Lookup::Prefix
        } else {
            let keys = &*self.resolve(keys);
            if !self.in_visual_too.iter().any(|p| keys.starts_with(p)) {
                return Lookup::None;
            }
            match self.commands.get(keys) {
                Lookup::Found(command) => Lookup::Found(Found::Command(command)),
                Lookup::Prefix => Lookup::Prefix,
                Lookup::None => Lookup::None,
            }
        }
    }

    pub(super) fn normal_lookup(&self, keys: &[KeyEvent], tildeop: bool) -> Lookup<Found> {
        let keys = &*self.resolve(keys);
        if !tildeop && keys.len() == 1 && keys[0].unmodified_char() == Some('~') {
            if let Some(command) = self.commands.found(keys) {
                return Lookup::Found(Found::Command(command));
            }
        }
        if let Some(operator) = self.operators.found(keys) {
            Lookup::Found(Found::Operator(operator))
        } else if let Some(command) = self.in_normal.found(keys) {
            Lookup::Found(Found::Command(command))
        } else if let Some(motion) = self.motion_at(keys) {
            Lookup::Found(Found::Motion(motion))
        } else if let Some(command) = self.commands.found(keys) {
            Lookup::Found(Found::Command(command))
        } else if self.operators.prefixes.contains(keys)
            || self.motions.prefixes.contains(keys)
            || self.commands.prefixes.contains(keys)
            || self.left_out.contains(keys)
        {
            Lookup::Prefix
        } else {
            Lookup::None
        }
    }

    /// Looks up the keys typed after the Operator with the keys `operator`.
    pub(super) fn after_operator(&self, operator: &[KeyEvent], keys: &[KeyEvent]) -> Lookup<Found> {
        // A motion on the final key wins over the short doubled form:
        // `2gww` formats through two words, not necessarily two lines.
        let last_key = operator.len() > 1
            && operator.last() == keys.first()
            && keys.len() == 1
            // but `g??` is the doubled form, not `g?` to a search backward
            && self
                .motions
                .found(keys)
                .is_none_or(|motion| matches!(motion.arg, Arg::Line(_)));
        // a Text object on the keys of its Operator is the object: `gcgc`
        let object = self.text_objects.found(keys);
        if (keys == operator && object.is_none()) || last_key {
            Lookup::Found(Found::Doubled)
        } else if let Some(object) = object {
            Lookup::Found(Found::TextObject(object))
        } else if let Some(motion) = self.motion_at(keys) {
            Lookup::Found(Found::Motion(motion))
        } else if self.cancels.found(keys).is_some() {
            Lookup::Found(Found::Cancel)
        } else if operator.starts_with(keys)
            || self.text_objects.prefixes.contains(keys)
            || self.motions.prefixes.contains(keys)
            || self.cancels.prefixes.contains(keys)
        {
            Lookup::Prefix
        } else {
            self.after_operators.get(&[operator, keys].concat())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_descriptions_and_conditional_groups_have_korean_guidance() {
        let b = super::super::Engine::default().bindings;
        for &doc in b
            .normal_docs
            .values()
            .chain(b.visual_docs.values())
            .chain(b.block_docs.values())
            .chain(b.doubled_docs.values())
            .chain(b.text_objects.bound.values().map(|object| &object.doc))
            .chain(b.insert.bound.values().filter_map(|(_, doc)| doc.as_ref()))
        {
            let ko = crate::guidance::binding(InfoLanguage::Ko, doc);
            assert!(!ko.is_empty() && ko != doc, "{doc}");
        }

        // Include synthetic groups, counts, forced kinds and the special
        // close action in the command-line window, not just leaf bindings.
        let delete = keys::parse("d");
        for recipient in [
            Recipient::Normal { tildeop: false },
            Recipient::Visual { block: false },
            Recipient::Visual { block: true },
            Recipient::Operator {
                operator: &delete,
                counting: true,
                blockwise: false,
            },
        ] {
            for cmdwin in [false, true] {
                let context = ChoiceContext {
                    recipient,
                    cmdwin,
                    manual_folds: true,
                    modifiable: true,
                };
                for prefix in [vec![], keys::parse("<C-w>"), Bindings::counted("z", "")] {
                    let en = b.choices(&prefix, context);
                    let ko = b.choices_except(&prefix, context, &[], InfoLanguage::Ko);
                    assert_eq!(en.len(), ko.len());
                    for ((key, english), (localized_key, korean)) in en.iter().zip(&ko) {
                        assert_eq!(key, localized_key);
                        assert!(!korean.is_empty() && korean != english, "{key}: {english}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_argument_keeps_literal_keys_and_localizes_placeholders() {
        let b = super::super::Engine::default().bindings;
        let commands = b
            .commands
            .bound
            .values()
            .chain(b.in_normal.bound.values())
            .chain(b.visual.bound.values())
            .chain(b.visual_block.bound.values())
            .chain(b.insert.bound.values().map(|(command, _)| command));
        for arg in commands
            .map(|command| command.arg)
            .chain(b.motions.bound.values().map(|motion| motion.arg))
            .chain(b.after_operators.bound.values().map(|found| found.arg()))
        {
            let ko = arg.choices(&[], InfoLanguage::Ko);
            assert_eq!(arg.forms().len(), ko.len());
            for (&(key, english), (shown, korean)) in arg.forms().iter().zip(ko) {
                assert!(!korean.is_empty() && korean != english, "{key}: {english}");
                let expected = match key {
                    "character" => "글자",
                    "register" => "레지스터",
                    "delimiter" => "구분 기호",
                    literal => literal,
                };
                assert_eq!(shown, expected);
            }
        }
    }

    #[test]
    fn every_registered_selection_continuation_has_a_label() {
        let b = super::super::Engine::default().bindings;
        // These definition motions always fail: 'define' is empty. There
        // is no operatorfunc either, so g@ cannot apply to a region.
        let inert = ["[<C-d>", "]<C-d>", "g@"].map(keys::parse);
        let check = |path: &[KeyEvent], recipient| {
            let ctx = ChoiceContext {
                recipient,
                modifiable: true,
                manual_folds: true,
                cmdwin: false,
            };
            let doc = b.choice_label(path, ctx);
            assert_eq!(
                doc.is_some(),
                !inert.iter().any(|p| p == path),
                "path: {path:?}, doc: {doc:?}"
            );
            if let Some(doc) = doc {
                assert!(!doc.is_empty() && !doc.starts_with("More "), "{doc}");
            }
        };
        let delete = keys::parse("d");
        let after_delete = Recipient::Operator {
            operator: &delete,
            counting: false,
            blockwise: false,
        };
        for path in b.motions.bound.keys().chain(b.text_objects.bound.keys()) {
            check(path, after_delete);
        }
        for path in b.operators.bound.keys().chain(
            b.after_operators
                .bound
                .keys()
                .filter(|p| matches!(b.after_operators.found(p), Some(Found::Operator(_)))),
        ) {
            assert_eq!(
                b.doubled_docs.contains_key(path),
                *path != keys::parse("g@"),
                "{path:?}"
            );
        }
        // The surround registrations begin with another Operator's keys:
        // their suffix must resolve here, not as an ordinary Normal path.
        for path in b.after_operators.bound.keys() {
            let n = (1..path.len())
                .find(|&n| b.operators.found(&path[..n]).is_some())
                .unwrap();
            check(
                &path[n..],
                Recipient::Operator {
                    operator: &path[..n],
                    counting: false,
                    blockwise: false,
                },
            );
        }
        for block in [false, true] {
            let paths = b
                .visual
                .bound
                .keys()
                .chain(b.visual_operators.bound.keys())
                .chain(b.operators.bound.keys())
                .chain(b.visual_block.bound.keys().filter(|_| block))
                .chain(b.motions.bound.keys())
                .chain(b.text_objects.bound.keys());
            for path in paths.filter(|p| p.len() > 1) {
                check(path, Recipient::Visual { block });
            }
        }
    }

    #[test]
    fn every_actionable_normal_path_has_a_visible_key_and_meaning() {
        let b = super::super::Engine::default().bindings;
        let context = ChoiceContext {
            modifiable: true,
            cmdwin: false,
            manual_folds: true,
            recipient: Recipient::Normal { tildeop: false },
        };
        // Closed inventory of deliberate exceptions, not a list of commands:
        // unavailable operatorfunc, preview window and definition patterns,
        // and mere cancellation (CTRL-\\ CTRL-N closes only in cmdwin).
        let inert: HashSet<_> = [
            "g@",
            "<C-w>z",
            "<C-w><C-z>",
            "<C-w>P",
            "<C-w>}",
            "<C-w>g}",
            "<C-w><C-c>",
            "[<C-d>",
            "]<C-d>",
            "<C-\\><C-n>",
            "<C-\\><C-g>",
        ]
        .into_iter()
        .map(keys::parse)
        .collect();
        for path in b.normal_paths().filter(|p| p.len() > 1) {
            let plain: Vec<_> = path.iter().copied().filter(|k| *k != COUNT).collect();
            let (key, prefix) = path.split_last().unwrap();
            let rows = b.choices(prefix, context);
            let visible = if key.unmodified_char() == Some(' ') {
                "<Space>".into()
            } else {
                keys::display(key)
            };
            let doc = rows
                .iter()
                .find_map(|(keys, doc)| keys.split(", ").any(|k| k == visible).then_some(*doc));
            assert_eq!(
                doc.is_some(),
                !inert.contains(&plain),
                "path: {plain:?}, rows: {rows:?}"
            );
            if let Some(doc) = doc {
                assert!(
                    !doc.is_empty() && doc != "More commands" && doc != visible,
                    "{plain:?}: {doc}"
                );
            }
        }
    }

    #[test]
    fn normal_g_describes_every_actionable_next_key() {
        let bindings = super::super::Engine::default().bindings;
        let prefix = keys::parse("g");
        let choices = bindings.choices(
            &prefix,
            ChoiceContext {
                modifiable: true,
                recipient: Recipient::Normal { tildeop: false },
                cmdwin: false,
                manual_folds: true,
            },
        );
        let advertised: HashSet<_> = choices
            .iter()
            .flat_map(|(keys, _)| keys.split(", "))
            .collect();
        // g@ requires operatorfunc, which this editor cannot set.
        assert!(!advertised.contains("@"));
        for key in bindings.normal_children(&prefix) {
            let key = keys::display(&key);
            assert!(
                key == "@" || advertised.contains(key.as_str()),
                "missing g{key}"
            );
        }
        assert!(choices.iter().any(|(keys, _)| keys == "<down>, j"));
    }
}
