//! The names of the Ex commands: vim's, each with the shortest abbreviation
//! vim accepts for it, and how a typed name finds its command.
//!
//! A typed name is looked for among vim's commands first, by vim's rule: it
//! is the name, or the start of it that is at least the shortest
//! abbreviation. Only then is it the name or the alias of a command
//! inherited from Helix. So where the two collide vim's command wins, also
//! while it is not built yet.

use crate::commands::typed::{TypableCommand, TYPABLE_COMMAND_MAP};

/// What a command does with the addresses before its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addresses {
    /// It takes none: `E481`.
    None,
    /// Lines of the buffer, the current line if none is given.
    Lines,
    /// A count or addresses of something else than lines (windows, tab
    /// pages, tags), which the command reads itself.
    Own,
}

/// One of vim's Ex commands.
#[derive(Debug, Clone, Copy)]
pub struct Name {
    /// The whole name, as `:help` lists it.
    pub full: &'static str,
    /// The shortest abbreviation: `s` of `:s[ubstitute]`.
    pub short: &'static str,
    pub addresses: Addresses,
    /// It sees a `|` as part of its argument (`:help :bar`).
    pub takes_bar: bool,
    /// The name it has in the command table: `None` while it is not built.
    pub runs: Option<&'static str>,
}

const fn name(full: &'static str, short: &'static str) -> Name {
    Name {
        full,
        short,
        addresses: Addresses::None,
        takes_bar: false,
        runs: Some(full),
    }
}

impl Name {
    const fn lines(mut self) -> Self {
        self.addresses = Addresses::Lines;
        self
    }
    const fn own(mut self) -> Self {
        self.addresses = Addresses::Own;
        self
    }
    const fn bar(mut self) -> Self {
        self.takes_bar = true;
        self
    }
    /// The command of another name in the command table that it is.
    const fn runs(mut self, command: &'static str) -> Self {
        self.runs = Some(command);
        self
    }
}

/// vim's commands of the command set of vilix, built or not. One that is
/// not in the command table yet is `E492`, as an unknown name is.
pub const NAMES: &[Name] = &[
    // text
    name("substitute", "s").lines().bar(),
    name("&", "&").lines().bar(),
    name("&&", "&&").lines().bar(),
    name("~", "~").lines().bar(),
    name("global", "g").lines().bar(),
    name("vglobal", "v").lines().bar(),
    name("normal", "norm").lines().bar(),
    name("delete", "d").lines(),
    name("yank", "y").lines(),
    name("put", "pu").lines(),
    name("move", "m").lines().runs("m"),
    name("t", "t").lines(),
    name("copy", "co").lines().runs("t"),
    name("join", "j").lines(),
    name(">", ">").lines(),
    name("<", "<").lines(),
    name("sort", "sor").lines(),
    name("!", "!").lines().bar(),
    name("read", "r").lines(),
    name("retab", "ret").lines(),
    name("=", "=").lines(),
    name("k", "k").lines(),
    name("mark", "ma").lines(),
    name("marks", "marks"),
    name("delmarks", "delm"),
    name("jumps", "ju"),
    name("clearjumps", "cle"),
    name("changes", "changes"),
    name("registers", "reg").bar(),
    name("display", "di").bar(),
    name("undo", "u"),
    name("redo", "red"),
    name("earlier", "ea"),
    name("later", "lat"),
    name("nohlsearch", "noh"),
    name("digraphs", "dig"),
    // files and buffers
    name("write", "w").lines(),
    name("wall", "wa").runs("write-all"),
    name("quit", "q"),
    name("qall", "qa").runs("quit-all"),
    name("quitall", "quita").runs("quit-all"),
    name("wq", "wq").lines(),
    name("wqall", "wqa").runs("write-quit-all"),
    name("xit", "x").lines().runs("exit"),
    name("xall", "xa").runs("write-quit-all"),
    name("exit", "exi").lines(),
    name("update", "up").lines(),
    name("saveas", "sav"),
    name("edit", "e"),
    name("enew", "ene"),
    name("buffer", "b").own(),
    name("sbuffer", "sb").own(),
    name("bnext", "bn").own(),
    name("sbnext", "sbn").own(),
    name("bNext", "bN").own(),
    name("sbNext", "sbN").own(),
    name("bprevious", "bp").own(),
    name("sbprevious", "sbp").own(),
    name("bfirst", "bf").own(),
    name("sbfirst", "sbf").own(),
    name("brewind", "br").own(),
    name("sbrewind", "sbr").own(),
    name("blast", "bl").own(),
    name("sblast", "sbl").own(),
    name("bmodified", "bm").own(),
    name("bdelete", "bd").own(),
    name("bwipeout", "bw").own(),
    name("buffers", "buffers").own(),
    name("files", "files").own(),
    name("ls", "ls").own(),
    name("cd", "cd"),
    name("pwd", "pw"),
    name("args", "ar").own(),
    name("next", "n").own(),
    name("Next", "N").own(),
    name("previous", "prev").own(),
    name("first", "fir").own(),
    name("rewind", "rew").own(),
    name("last", "la").own(),
    // windows and tab pages
    name("split", "sp").own(),
    name("vsplit", "vs").own(),
    name("new", "new").own(),
    name("vnew", "vne").own(),
    name("only", "on").own(),
    name("close", "clo").own(),
    name("hide", "hid").own(),
    name("resize", "res").own(),
    name("vertical", "vert").own(),
    name("tab", "tab").own(),
    name("tabs", "tabs").own(),
    name("tabnew", "tabnew").own(),
    name("tabedit", "tabe").own(),
    name("tabclose", "tabc").own(),
    name("tabonly", "tabo").own(),
    name("tabnext", "tabn").own(),
    name("tabNext", "tabN").own(),
    name("tabprevious", "tabp").own(),
    name("tabfirst", "tabfir").own(),
    name("tabrewind", "tabr").own(),
    name("tablast", "tabl").own(),
    name("tabmove", "tabm").own(),
    name("tabdo", "tabd").own().bar(),
    // options, mappings and abbreviations
    name("set", "se"),
    name("setlocal", "setl"),
    name("setglobal", "setg"),
    name("setfiletype", "setf"),
    name("map", "map"),
    name("nmap", "nm"),
    name("vmap", "vm"),
    name("xmap", "xm"),
    name("omap", "om"),
    name("imap", "im"),
    name("cmap", "cm"),
    name("noremap", "no"),
    name("nnoremap", "nn"),
    name("vnoremap", "vn"),
    name("xnoremap", "xn"),
    name("onoremap", "ono"),
    name("inoremap", "ino"),
    name("cnoremap", "cno"),
    name("unmap", "unm"),
    name("nunmap", "nun"),
    name("vunmap", "vu"),
    name("xunmap", "xu"),
    name("ounmap", "ou"),
    name("iunmap", "iu"),
    name("cunmap", "cu"),
    name("mapclear", "mapc"),
    name("nmapclear", "nmapc"),
    name("vmapclear", "vmapc"),
    name("xmapclear", "xmapc"),
    name("omapclear", "omapc"),
    name("imapclear", "imapc"),
    name("cmapclear", "cmapc"),
    name("abbreviate", "ab"),
    name("iabbrev", "ia"),
    name("cabbrev", "ca"),
    name("noreabbrev", "norea"),
    name("inoreabbrev", "inorea"),
    name("cnoreabbrev", "cnorea"),
    name("unabbreviate", "una"),
    name("iunabbrev", "iuna"),
    name("cunabbrev", "cuna"),
    name("abclear", "abc"),
    name("iabclear", "iabc"),
    name("cabclear", "cabc"),
    // help, folds, tags
    name("help", "h").bar(),
    name("helpclose", "helpc"),
    name("fold", "fo").lines(),
    name("foldopen", "foldo").lines(),
    name("foldclose", "foldc").lines(),
    name("folddoopen", "foldd").lines().bar(),
    name("folddoclosed", "folddoc").lines().bar(),
    name("tag", "ta").own(),
    name("pop", "po").own(),
    name("tags", "tags"),
    name("tselect", "ts").own(),
    name("tjump", "tj").own(),
    // quickfix and location lists
    name("vimgrep", "vim").own().bar(),
    name("vimgrepadd", "vimgrepa").own().bar(),
    name("grep", "gr").own().bar(),
    name("grepadd", "grepa").own().bar(),
    name("copen", "cope").own(),
    name("cclose", "ccl"),
    name("cwindow", "cw").own(),
    name("cc", "cc").own(),
    name("cnext", "cn").own(),
    name("cprevious", "cp").own(),
    name("cNext", "cN").own(),
    name("cfirst", "cfir").own(),
    name("crewind", "cr").own(),
    name("clast", "cla").own(),
    name("cnfile", "cnf").own(),
    name("cpfile", "cpf").own(),
    name("cNfile", "cNf").own(),
    name("colder", "col").own(),
    name("cnewer", "cnew").own(),
    name("chistory", "chi").own(),
    name("cdo", "cdo").own().bar(),
    name("cfdo", "cfd").own().bar(),
    name("lvimgrep", "lv").own().bar(),
    name("lvimgrepadd", "lvimgrepa").own().bar(),
    name("lgrep", "lgr").own().bar(),
    name("lgrepadd", "lgrepa").own().bar(),
    name("lopen", "lop").own(),
    name("lclose", "lcl"),
    name("lwindow", "lw").own(),
    name("ll", "ll").own(),
    name("lnext", "lne").own(),
    name("lprevious", "lp").own(),
    name("lNext", "lN").own(),
    name("lfirst", "lfir").own(),
    name("lrewind", "lr").own(),
    name("llast", "lla").own(),
    name("lnfile", "lnf").own(),
    name("lpfile", "lpf").own(),
    name("lNfile", "lNf").own(),
    name("lolder", "lol").own(),
    name("lnewer", "lnew").own(),
    name("lhistory", "lhi").own(),
    name("ldo", "ld").own().bar(),
    name("lfdo", "lfdo").own().bar(),
];

/// The commands inherited from Helix whose argument is a shell command: a
/// `|` in it is the shell's.
const SHELL: &[&str] = &[
    "run-shell-command",
    "insert-output",
    "append-output",
    "pipe",
    "pipe-to",
];

/// The commands inherited from Helix that work on a range of lines, the
/// line of the cursor without one.
const LINES: &[&str] = &["reflow", "reset-diff-change"];

/// What a typed name is.
#[derive(Clone, Copy)]
pub enum Found {
    /// A command that can run. `vim` is vim's command of that name, if the
    /// name was found there.
    Command {
        command: &'static TypableCommand,
        vim: Option<&'static Name>,
    },
    /// One of vim's commands that is not built yet.
    Unbuilt(&'static Name),
    /// No command.
    Unknown,
}

impl Found {
    /// The command of the table the name stands for.
    pub fn command(&self) -> Option<&'static TypableCommand> {
        match self {
            Found::Command { command, .. } => Some(command),
            _ => None,
        }
    }

    pub fn addresses(&self) -> Addresses {
        match self {
            Found::Command {
                vim: Some(name), ..
            }
            | Found::Unbuilt(name) => name.addresses,
            Found::Command { command, .. } if LINES.contains(&command.name) => Addresses::Lines,
            _ => Addresses::None,
        }
    }

    pub fn takes_bar(&self) -> bool {
        match self {
            Found::Command {
                vim: Some(name), ..
            }
            | Found::Unbuilt(name) => name.takes_bar,
            Found::Command { command, .. } => SHELL.contains(&command.name),
            Found::Unknown => false,
        }
    }
}

/// vim's command `typed` names or abbreviates. Of two, the one with the
/// longer shortest abbreviation is meant.
pub fn vim(typed: &str) -> Option<&'static Name> {
    NAMES
        .iter()
        .filter(|name| {
            !typed.is_empty() && name.full.starts_with(typed) && typed.len() >= name.short.len()
        })
        .max_by_key(|name| name.short.len())
}

/// The command `typed` names, with a `!` after it if `bang`.
pub fn find(typed: &str, bang: bool) -> Found {
    let lookup = |name: &str| {
        if bang {
            TYPABLE_COMMAND_MAP.get(format!("{name}!").as_str())
        } else {
            TYPABLE_COMMAND_MAP.get(name)
        }
        .copied()
    };
    match vim(typed) {
        Some(name) => match name.runs.and_then(lookup) {
            Some(command) => Found::Command {
                command,
                vim: Some(name),
            },
            None => Found::Unbuilt(name),
        },
        None => match lookup(typed) {
            Some(command) => Found::Command { command, vim: None },
            None => Found::Unknown,
        },
    }
}

/// Whether a command `typed` names exists without the `!`.
pub fn exists(typed: &str) -> bool {
    !matches!(find(typed, false), Found::Unknown)
}

/// The names and aliases of the command table that the Ex line reads as
/// something else than that command: the typed name, the command it names
/// in the table, and the command that runs instead (empty if none does).
pub fn collisions() -> Vec<(&'static str, &'static str, &'static str)> {
    crate::commands::typed::TYPABLE_COMMAND_LIST
        .iter()
        .flat_map(|command| {
            std::iter::once(command.name)
                .chain(command.aliases.iter().copied())
                .map(move |typed| (typed, command.name))
        })
        .filter_map(|(typed, name)| {
            let runs = super::line::command_of(typed).map_or("", |command| command.name);
            (runs != name).then_some((typed, name, runs))
        })
        .collect()
}
