//! The mappings and abbreviations of the editor: what `:map`, `:ab` and the
//! mapping tables of `config.toml` define.
//!
//! This is the store only. Key notation is read, and the Ex commands are
//! run, by `helix-term/src/vim/mapping.rs` and `abbrev.rs`; the typeahead
//! queue (`helix-term/src/vim/typeahead.rs`) resolves keys against it.

use crate::input::KeyEvent;
use crate::keyboard::{KeyCode, KeyModifiers};

/// A mode a mapping can be defined for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapMode {
    Normal,
    Visual,
    OperatorPending,
    Insert,
    Cmdline,
}

/// A set of [`MapMode`]s: the modes of one map command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modes(u8);

impl Modes {
    pub const NONE: Modes = Modes(0);
    pub const NORMAL: Modes = Modes(1);
    pub const VISUAL: Modes = Modes(2);
    pub const OPERATOR_PENDING: Modes = Modes(4);
    pub const INSERT: Modes = Modes(8);
    pub const CMDLINE: Modes = Modes(16);
    /// The modes of `:map`.
    pub const MAP: Modes = Modes(1 | 2 | 4);
    /// Normal and Visual mode: where most of the Leader menu is.
    pub const NORMAL_VISUAL: Modes = Modes(1 | 2);
    /// The modes of `:map!` and of `:ab`.
    pub const INSERT_CMDLINE: Modes = Modes(8 | 16);

    /// The set that `bits` stands for, as [`Modes::bits`] gives them.
    pub const fn from_bits(bits: u8) -> Modes {
        Modes(bits & 31)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn of(mode: MapMode) -> Modes {
        match mode {
            MapMode::Normal => Modes::NORMAL,
            MapMode::Visual => Modes::VISUAL,
            MapMode::OperatorPending => Modes::OPERATOR_PENDING,
            MapMode::Insert => Modes::INSERT,
            MapMode::Cmdline => Modes::CMDLINE,
        }
    }

    pub const fn contains(self, mode: MapMode) -> bool {
        self.0 & Modes::of(mode).0 != 0
    }

    pub const fn intersects(self, other: Modes) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn without(self, other: Modes) -> Modes {
        Modes(self.0 & !other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The modes as vim lists them in the first column of `:map`.
    pub fn letters(self) -> &'static str {
        match self.0 {
            7 => " ",
            24 => "!",
            1 => "n",
            2 => "x",
            4 => "o",
            8 => "i",
            16 => "c",
            3 => "nx",
            5 => "no",
            6 => "xo",
            _ => "?",
        }
    }
}

/// One step of the right-hand side of a mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mapped {
    Key(KeyEvent),
    /// `<Cmd>…<CR>`: an Ex command line that runs without leaving the mode.
    Cmd(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub modes: Modes,
    pub lhs: Vec<KeyEvent>,
    pub rhs: Vec<Mapped>,
    /// Defined by a `noremap` command: the right-hand side is not mapped again.
    pub noremap: bool,
    /// Both sides as they were written, for the listing.
    pub lhs_text: String,
    pub rhs_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abbreviation {
    /// Insert mode, Command-line mode or both.
    pub modes: Modes,
    pub lhs: String,
    pub rhs: Vec<Mapped>,
    pub noremap: bool,
    pub rhs_text: String,
}

/// What a key sequence is in the mappings of a mode.
#[derive(Debug, PartialEq, Eq)]
pub enum Found<'a> {
    /// The longest mapping whose left-hand side the keys begin with.
    Mapping(&'a Mapping),
    /// The keys are the beginning of a longer left-hand side.
    Partial,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mappings {
    /// The keys `<Leader>` stands for in a mapping defined from now on.
    pub leader: Vec<KeyEvent>,
    maps: Vec<Mapping>,
    abbreviations: Vec<Abbreviation>,
    /// Vim keeps checking word boundaries once an abbreviation has been defined,
    /// even if the last abbreviation was removed.
    pub check_abbreviation_boundaries: bool,
}

/// The Leader menu: the mappings vilix starts with. Each is the keys typed
/// after `<Leader>`, the modes it is defined in, and the Ex command that
/// `<Leader>{keys}` is mapped to as `<Cmd>{command}<CR>`.
///
/// They are mappings like any other: one a user defines for the same keys
/// replaces the one here, and `:unmap` removes it. The keys are characters
/// only, so that this table needs no reader of key notation.
pub const LEADER_MENU: &[(&str, Modes, &str)] = {
    const N: Modes = Modes::NORMAL;
    const X: Modes = Modes::VISUAL;
    const NX: Modes = Modes::NORMAL_VISUAL;
    &[
        // pickers
        ("f", N, "file-picker"),
        ("F", N, "file-picker-cwd"),
        ("e", N, "file-explorer"),
        ("E", N, "file-explorer-buffer-directory"),
        ("b", N, "buffer-picker"),
        ("j", N, "jumplist-picker"),
        ("s", N, "symbol-picker"),
        ("S", N, "workspace-symbol-picker"),
        ("d", N, "diagnostics-picker"),
        ("D", N, "workspace-diagnostics-picker"),
        ("c", N, "changed-file-picker"),
        ("m", NX, "ranges"),
        ("h", N, "reference-ranges"),
        ("M", N, "saved-ranges"),
        ("/", N, "global-search"),
        ("?", N, "command-palette"),
        ("'", N, "last-picker"),
        // the gotos of the language server the Oracle has no key for
        ("gd", N, "goto-definition"),
        ("gD", N, "goto-declaration"),
        ("gy", N, "goto-type-definition"),
        ("gi", N, "goto-implementation"),
        ("gr", N, "goto-reference"),
        ("gm", N, "goto-last-modified-file"),
        // the debugger
        ("Gl", N, "debug-launch"),
        ("Gr", N, "debug-restart"),
        ("Gb", N, "debug-toggle-breakpoint"),
        ("Gc", N, "debug-continue"),
        ("Gh", N, "debug-pause"),
        ("Gi", N, "debug-step-in"),
        ("Go", N, "debug-step-out"),
        ("Gn", N, "debug-step-over"),
        ("Gv", N, "debug-variables"),
        ("Gt", N, "debug-terminate"),
        ("GC", N, "debug-edit-condition"),
        ("GL", N, "debug-edit-log"),
        ("Gst", N, "debug-switch-thread"),
        ("Gsf", N, "debug-switch-frame"),
        ("Ge", N, "debug-enable-exceptions"),
        ("GE", N, "debug-disable-exceptions"),
        // the syntax tree
        ("to", NX, "syntax-expand"),
        ("ti", NX, "syntax-shrink"),
        ("tn", NX, "syntax-next-sibling"),
        ("tp", NX, "syntax-previous-sibling"),
        ("te", NX, "syntax-parent-end"),
        ("tb", NX, "syntax-parent-start"),
        ("tm", NX, "match-brackets"),
        // tree-sitter motions
        ("]f", NX, "goto-next-function"),
        ("[f", NX, "goto-previous-function"),
        ("]t", NX, "goto-next-class"),
        ("[t", NX, "goto-previous-class"),
        ("]a", NX, "goto-next-argument"),
        ("[a", NX, "goto-previous-argument"),
        ("]c", NX, "goto-next-comment"),
        ("[c", NX, "goto-previous-comment"),
        ("]T", NX, "goto-next-test"),
        ("[T", NX, "goto-previous-test"),
        ("]e", NX, "goto-next-entry"),
        ("[e", NX, "goto-previous-entry"),
        ("]x", NX, "goto-next-xml-element"),
        ("[x", NX, "goto-previous-xml-element"),
        // the changes against the last commit
        ("]g", NX, "goto-next-change"),
        ("[g", NX, "goto-previous-change"),
        ("]G", NX, "goto-last-change"),
        ("[G", NX, "goto-first-change"),
        // sub-words, after the keys of the word Motions
        ("uw", NX, "goto-next-sub-word-start"),
        ("ub", NX, "goto-previous-sub-word-start"),
        ("ue", NX, "goto-next-sub-word-end"),
        ("uge", NX, "goto-previous-sub-word-end"),
        // a character on whichever line it is, after `f F t T ; ,`
        ("af", NX, "find-next-char"),
        ("aF", NX, "find-previous-char"),
        ("at", NX, "till-next-char"),
        ("aT", NX, "till-previous-char"),
        ("a;", NX, "repeat-find-char"),
        ("a,", NX, "repeat-find-char-reverse"),
        (".", NX, "repeat-last-motion"),
        // dates and times
        ("+", NX, "increment"),
        ("-", NX, "decrement"),
        // jump labels
        ("l", NX, "jump-label"),
        // surround, which has `ys` in Normal mode
        ("s", X, "surround-add"),
        // windows
        ("ww", N, "window-next"),
        ("ws", N, "split"),
        ("wv", N, "vsplit"),
        ("wq", N, "close"),
        ("wo", N, "only"),
        ("wh", N, "window-left"),
        ("wj", N, "window-down"),
        ("wk", N, "window-up"),
        ("wl", N, "window-right"),
        ("wH", N, "window-move-left"),
        ("wJ", N, "window-move-down"),
        ("wK", N, "window-move-up"),
        ("wL", N, "window-move-right"),
        ("wxh", N, "window-swap-left"),
        ("wxj", N, "window-swap-down"),
        ("wxk", N, "window-swap-up"),
        ("wxl", N, "window-swap-right"),
        ("wt", N, "window-transpose"),
        ("wns", N, "new"),
        ("wnv", N, "vnew"),
        // the clipboard
        ("y", X, "clipboard-yank"),
        ("Y", N, "clipboard-yank"),
        ("p", N, "clipboard-paste-after"),
        ("P", N, "clipboard-paste-before"),
        ("R", X, "clipboard-paste-replace"),
    ]
};

/// The groups of the Leader menu: the keys typed after `<Leader>` that
/// several of its mappings begin with, and what the info box calls them.
pub const LEADER_GROUPS: &[(&str, &str)] = &[
    ("", "Leader"),
    ("g", "Goto"),
    ("G", "Debug"),
    ("Gs", "Switch"),
    ("t", "Syntax tree"),
    ("]", "Next"),
    ("[", "Previous"),
    ("w", "Window"),
    ("wn", "New buffer"),
    ("wx", "Swap"),
    ("u", "Sub-word"),
    ("ug", "Backward"),
    ("a", "Across lines"),
];

fn character(c: char) -> KeyEvent {
    KeyEvent {
        code: KeyCode::Char(c),
        modifiers: KeyModifiers::NONE,
    }
}

impl Default for Mappings {
    /// The mappings vilix starts with: the Leader menu after `\`.
    fn default() -> Self {
        Mappings::with_leader(vec![character('\\')])
    }
}

impl Mappings {
    /// The mappings vilix starts with when `<Leader>` is `leader`: the
    /// [Leader menu](LEADER_MENU) after those keys.
    pub fn with_leader(leader: Vec<KeyEvent>) -> Self {
        let maps = LEADER_MENU
            .iter()
            .map(|(keys, modes, command)| Mapping {
                modes: *modes,
                lhs: leader
                    .iter()
                    .copied()
                    .chain(keys.chars().map(character))
                    .collect(),
                rhs: vec![Mapped::Cmd(command.to_string())],
                noremap: true,
                lhs_text: format!("<Leader>{keys}"),
                rhs_text: format!("<Cmd>{command}<CR>"),
            })
            .collect();
        Mappings {
            leader,
            maps,
            abbreviations: Vec::new(),
            check_abbreviation_boundaries: false,
        }
    }

    /// The keys of `group` of the [Leader menu](LEADER_GROUPS) as they are
    /// typed: after `<Leader>`.
    pub fn leader_keys(&self, group: &str) -> Vec<KeyEvent> {
        let typed = group.chars().map(character);
        self.leader.iter().copied().chain(typed).collect()
    }
}

impl Mappings {
    /// Defines a mapping. It replaces, in its modes, a mapping of the same
    /// left-hand side.
    pub fn map(&mut self, mapping: Mapping) {
        self.unmap(mapping.modes, &mapping.lhs);
        self.maps.push(mapping);
    }

    /// Removes the mapping of `lhs` from `modes`. Returns whether there was one.
    pub fn unmap(&mut self, modes: Modes, lhs: &[KeyEvent]) -> bool {
        let mut found = false;
        for mapping in &mut self.maps {
            if mapping.lhs == lhs && mapping.modes.intersects(modes) {
                mapping.modes = mapping.modes.without(modes);
                found = true;
            }
        }
        self.maps.retain(|mapping| !mapping.modes.is_empty());
        found
    }

    /// Removes every mapping from `modes`.
    pub fn clear(&mut self, modes: Modes) {
        for mapping in &mut self.maps {
            mapping.modes = mapping.modes.without(modes);
        }
        self.maps.retain(|mapping| !mapping.modes.is_empty());
    }

    /// The mappings that have one of `modes`, in the order they were defined.
    pub fn maps(&self, modes: Modes) -> impl Iterator<Item = &Mapping> {
        self.maps
            .iter()
            .filter(move |mapping| mapping.modes.intersects(modes))
    }

    /// Maximum lookahead needed for any mapping in this mode.
    pub fn longest_lhs(&self, mode: MapMode) -> usize {
        self.maps(Modes::of(mode))
            .map(|m| m.lhs.len())
            .max()
            .unwrap_or(0)
    }

    /// Whether `lhs` is mapped in one of `modes`.
    pub fn is_mapped(&self, modes: Modes, lhs: &[KeyEvent]) -> bool {
        self.maps(modes).any(|mapping| mapping.lhs == lhs)
    }

    /// Looks `keys` up in the mappings of `mode`. A longer left-hand side
    /// that `keys` only begin counts unless `timed_out`: the wait for more
    /// keys is over.
    pub fn find(&self, mode: MapMode, keys: &[KeyEvent], timed_out: bool) -> Found<'_> {
        let mut longest: Option<&Mapping> = None;
        for mapping in self.maps(Modes::of(mode)) {
            if mapping.lhs.len() > keys.len() {
                if !timed_out && mapping.lhs.starts_with(keys) {
                    return Found::Partial;
                }
            } else if keys.starts_with(&mapping.lhs)
                && longest.is_none_or(|longest| mapping.lhs.len() > longest.lhs.len())
            {
                longest = Some(mapping);
            }
        }
        longest.map_or(Found::None, Found::Mapping)
    }

    /// Defines an abbreviation. It replaces, in its modes, an abbreviation
    /// of the same left-hand side.
    pub fn abbreviate(&mut self, abbreviation: Abbreviation) {
        self.unabbreviate(abbreviation.modes, |old| old.lhs == abbreviation.lhs);
        self.abbreviations.push(abbreviation);
        self.check_abbreviation_boundaries = true;
    }

    /// Removes from `modes` the abbreviations `which` picks. Returns whether
    /// there was one.
    pub fn unabbreviate(&mut self, modes: Modes, which: impl Fn(&Abbreviation) -> bool) -> bool {
        let mut found = false;
        for abbreviation in &mut self.abbreviations {
            if abbreviation.modes.intersects(modes) && which(abbreviation) {
                abbreviation.modes = abbreviation.modes.without(modes);
                found = true;
            }
        }
        self.abbreviations
            .retain(|abbreviation| !abbreviation.modes.is_empty());
        found
    }

    /// The abbreviations that have one of `modes`, in the order they were
    /// defined.
    pub fn abbreviations(&self, modes: Modes) -> impl Iterator<Item = &Abbreviation> {
        self.abbreviations
            .iter()
            .filter(move |abbreviation| abbreviation.modes.intersects(modes))
    }
}
