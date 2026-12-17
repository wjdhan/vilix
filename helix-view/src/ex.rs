//! What the Ex line keeps in the editor: the range of the command that runs
//! and the question a backwards range asks.

use helix_core::{search::LastPattern, vim_pattern::Replacement};

/// The lines an Ex command was given, as line numbers from 1. Line 0 is an
/// address too: before the first line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: usize,
    pub end: usize,
    /// How many addresses were typed: 1 for `:3`, 2 for `:3,5` and `:%`.
    pub addresses: usize,
}

/// The flags of `:substitute` that `&` keeps for the next one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubstituteFlags {
    /// `g`: every match of a line.
    pub all: bool,
    /// `c`: ask for each match.
    pub confirm: bool,
    /// `n`: count the matches and change nothing.
    pub count: bool,
    /// `e`: no match is no error.
    pub quiet: bool,
    /// `i` and `I`: ignore case, or do not, whatever the options say.
    pub ignore_case: Option<bool>,
    /// `p`, `#` and `l`: show the line of the last substitution, with its
    /// number, as `:list` does.
    pub print: bool,
    pub number: bool,
    pub list: bool,
}

/// What the last `:substitute` leaves for the next one.
#[derive(Debug, Clone, Default)]
pub struct Substitute {
    /// The pattern of the last `:substitute` or `:global`.
    pub pattern: Option<LastPattern>,
    /// The last substitute string.
    pub replacement: Option<Replacement>,
    pub flags: SubstituteFlags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePlace {
    Here,
    Split,
    Tab,
}

/// A file key retains its target even when a confirmation interrupts it.
#[derive(Debug, Clone)]
pub struct FileJump {
    pub place: FilePlace,
    pub count: usize,
    pub name: String,
    pub line: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum Retry {
    Ex { line: String, vertical: bool },
    File(FileJump),
}

/// The question `confirm` asks about the changes of a buffer that are in
/// the way of a command.
#[derive(Debug, Clone)]
pub struct Confirm {
    /// The buffer whose changes are asked about.
    pub doc: crate::DocumentId,
    pub retry: Retry,
    /// What follows the command in its line after a `|`: it runs once the
    /// question is answered, whatever the answer.
    pub rest: Option<String>,
    /// Other buffers have changes too: the question offers to write or to
    /// give up all of them.
    pub several: bool,
}

/// What a `:normal` asks for: keys to be read as if they were typed.
#[derive(Debug, Clone)]
pub struct Normal {
    /// The keys, as the text they are in a register.
    pub keys: String,
    /// The first and the last line of the range, from 1: the keys are
    /// typed once at each of them. `None` without a range: they are typed
    /// where the cursor is.
    pub lines: Option<(usize, usize)>,
    /// Mappings apply to the keys: no `!` was given.
    pub remap: bool,
}

/// What a `:global` that runs waits for before it goes on with its next
/// line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GlobalWaits {
    /// Nothing: it runs.
    #[default]
    Nothing,
    /// The keys of a `:normal` of its command, which the engine types.
    Keys,
    /// The answers to the questions of a `:substitute` with the flag `c`.
    Answers,
}

/// A `:global` that runs: its command runs at each of the lines it marked,
/// one after the other.
#[derive(Debug)]
pub struct Global {
    /// The buffer the lines were marked in.
    pub doc: crate::DocumentId,
    /// The marked lines the command is still to run at.
    pub lines: std::collections::VecDeque<crate::marks::Anchor>,
    /// The marked line the command ran at last.
    pub before: Option<crate::marks::Anchor>,
    /// The command, as it was typed.
    pub command: String,
    pub waits: GlobalWaits,
    /// The history of the buffer was held when it began: whoever held it
    /// makes the undo step.
    pub held: bool,
    /// The lines the command showed, if it is one that shows lines.
    pub shown: Vec<String>,
    /// A `:substitute` of the command made a substitution: it left the
    /// cursor at the start of its line, and when the `:global` is over the
    /// cursor goes to the first character of its line that is no blank.
    pub substituted: bool,
    /// Where the cursor was when it began: line and character.
    pub origin: (usize, usize),
    /// The mark `'` it set stays also if the cursor ends where it was:
    /// `:folddoopen` and `:folddoclosed`.
    pub keeps_mark: bool,
}

/// A `:cdo`, `:cfdo`, `:ldo` or `:lfdo` that runs: its command runs at
/// each entry of a list, or in each file of it, one after the other.
#[derive(Debug)]
pub struct ListDo {
    /// The lists the entries are in.
    pub which: crate::quickfix::Which,
    /// It goes to the first entry of each file only.
    pub files: bool,
    /// It was given a `!`.
    pub bang: bool,
    /// The command, as it was typed.
    pub command: String,
    /// The entry, or the file, it goes to next, and the last one it goes
    /// to, both from 1.
    pub next: usize,
    pub last: usize,
    /// It has gone to its first entry: from there it goes on to the entry
    /// after the current one of the list, wherever its command left that.
    pub begun: bool,
    pub waits: GlobalWaits,
    /// The one whose command this one is, which goes on when this is over.
    pub outer: Option<Box<ListDo>>,
}

/// A substitution a `:substitute` with the flag `c` asks about: the
/// characters `from..to` of the text as it was when the command began
/// become `new`.
#[derive(Debug, Clone)]
pub struct Asked {
    pub from: usize,
    pub to: usize,
    pub new: String,
}

/// A `:substitute` with the flag `c` that waits for the answer to one of
/// its questions.
#[derive(Debug)]
pub struct Confirming {
    pub doc: crate::DocumentId,
    /// The Ex line that asks, where it was entered on the command line:
    /// the register `:` holds it once the questions are over.
    pub entered_line: Option<String>,
    /// The substitutions it asks about, in the order of the text.
    pub asked: Vec<Asked>,
    /// The one it asks about now.
    pub next: usize,
    /// How much longer the text before that one has become.
    pub shift: isize,
    /// Where the substitutions made begin and end, in the text as it is.
    pub made: Vec<(usize, usize)>,
    /// Which of the substitutions asked about were made.
    pub answered: Vec<usize>,
    /// The text as it was when the command began.
    pub text: helix_core::Rope,
    /// The first and the last line of the range, from 0.
    pub range: (usize, usize),
    /// How many lines the buffer had when the command began.
    pub lines: usize,
    /// Where the cursor was when the command began: line and character.
    pub origin: (usize, usize),
    /// The marks as they were when the command began.
    pub marks: crate::marks::Marks,
    /// The substitute string, as it was typed.
    pub string: String,
    /// The history of the buffer was held when it began.
    pub held: bool,
    /// What follows the command on its Ex line: it runs when the last
    /// question is answered.
    pub rest: Option<String>,
}

#[derive(Debug, Default)]
pub struct State {
    /// The `:global` that runs.
    pub global: Option<Global>,
    /// The `:cdo`, or its like, that runs.
    pub list_do: Option<ListDo>,
    /// The buffers a jump to an entry of a list left while scripted input
    /// runs: what that input changed in them so far is an undo step, also
    /// where the next jump comes back before a key is typed elsewhere.
    pub left_buffers: Vec<crate::DocumentId>,
    /// No jump sets the mark `'` or adds to the jumplist: the commands of
    /// a `:cdo` run so after its first entry, as with vim's `:keepjumps`.
    pub keep_jumps: bool,
    /// The `:substitute` that waits for an answer.
    pub confirming: Option<Confirming>,
    /// The argument list: the files named on the command line, or by
    /// `:args {files}`.
    pub args: Vec<std::path::PathBuf>,
    /// The place in the argument list of the file edited last through it.
    pub arg_index: usize,
    /// The question of `confirm` that waits for its answer.
    pub confirm: Option<Confirm>,
    /// The buffer whose changes the answer `n` to that question gives up,
    /// while the command that asked runs again.
    pub confirmed: Option<crate::DocumentId>,
    /// The last substitute pattern, string and flags.
    pub substitute: Substitute,
    /// The range of the Ex command that runs, if it was given one.
    pub range: Option<Range>,
    /// The rest of an Ex line that waits for the answer to "Backwards range
    /// given, OK to swap (y/n)?". Its first command is the one that asked.
    pub question: Option<String>,
    /// The Ex line that asked, where it was entered on the command line:
    /// the register `:` holds it once the question is answered.
    pub asked_line: Option<String>,
    /// The screen column vertical Motions aimed for when the command line
    /// was opened: the column an Ex command keeps the cursor in when it
    /// goes to a line.
    pub want_column: Option<usize>,
    /// The Ex line that runs was entered on the command line and is the
    /// newest entry of its history already: the register `:` is the entry
    /// before it.
    pub entered: bool,
    /// Set by an Ex command that moved the cursor: the column vertical
    /// Motions go on aiming for.
    pub kept_column: Option<usize>,
    /// Set by a substitute command that found no match or was refused: if
    /// another command follows it on its line, the register `:` does not
    /// take the line, as in the Oracle.
    pub forget_line: bool,
    /// The Ex line entered on the command line whose `:normal` types its
    /// keys now. It is the newest entry of the register `:` and not yet
    /// what the register holds: `@:` typed by those keys runs the line
    /// entered before it, which stays in the register.
    pub normal_of: Option<String>,
    /// A command line was entered by the keys of that `:normal`: from then
    /// on the register `:` holds the line of the `:normal` itself.
    pub normal_is_held: bool,
    /// How many `:normal` commands type their keys now, one in the keys of
    /// another.
    pub normal_depth: usize,
    /// An Ex line whose last command is still typing its Normal keys.
    pub normal_step: Option<(crate::DocumentId, crate::marks::Pos)>,
    /// A command runs another one at each of several lines
    /// (`:folddoopen`): the commands it runs leave the mark `'` alone.
    pub each_line: bool,
    /// What was entered after the `!` on the command line a filter Operator
    /// opened, until the dot command takes it as the rest of that Change.
    pub filter_entered: Option<String>,
    /// The shell command run last, which a `!` in the next one stands for.
    pub last_shell: Option<String>,
    /// The Inherited commands the Ex line asked the engine to run, by their
    /// Ex names: they run when the line is over, in this order.
    pub inherited: Vec<&'static str>,
    /// What the `:normal` commands of the Ex line asked for: the engine
    /// types it when the line is over, in this order.
    pub normal: Vec<Normal>,
}
