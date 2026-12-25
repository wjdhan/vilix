//! The values of the vim options.
//!
//! This is the data of the options store: which options exist, the scope of
//! each, its default, and the values an editor, a buffer and a window hold.
//! Reading `:set` arguments, checking values and vim's error messages are in
//! `helix-term/src/vim/options.rs`.
//!
//! Scopes are vim's. A global option has one value, in [`Editor::options`].
//! A buffer or window option has a value in every buffer or window (a
//! [`Local`]), and a global value that a new buffer starts from. A
//! global-local option has a global value that a buffer or window may
//! override.
//!
//! [`Editor::options`]: crate::Editor::options

use std::sync::LazyLock;

/// The built-ins used by `:set`, independent of startup configuration.
pub static PRODUCT_DEFAULTS: LazyLock<Options> = LazyLock::new(Options::default);

/// The baseline for Conformance replay and matrix gate 4. Pin the options
/// allowed to differ from the Product defaults (ADR 0009).
pub static ORACLE_DEFAULTS: LazyLock<Options> = LazyLock::new(|| Options {
    number: false,
    relativenumber: false,
    expandtab: false,
    shiftwidth: 8,
    tabstop: 8,
    scrolloff: 0,
    ..Options::default()
});

/// The value of an option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Number(i64),
    String(String),
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Number(value)
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(value)
    }
}

impl TryFrom<Value> for bool {
    type Error = ();
    fn try_from(value: Value) -> Result<Self, ()> {
        match value {
            Value::Bool(value) => Ok(value),
            _ => Err(()),
        }
    }
}

impl TryFrom<Value> for i64 {
    type Error = ();
    fn try_from(value: Value) -> Result<Self, ()> {
        match value {
            Value::Number(value) => Ok(value),
            _ => Err(()),
        }
    }
}

impl TryFrom<Value> for String {
    type Error = ();
    fn try_from(value: Value) -> Result<Self, ()> {
        match value {
            Value::String(value) => Ok(value),
            _ => Err(()),
        }
    }
}

/// Where the value of an option lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Buffer,
    Window,
    /// A global value that a buffer may override.
    GlobalBuffer,
    /// A global value that a window may override.
    GlobalWindow,
}

/// How `+=`, `-=` and `^=` treat the value of a string option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// Plain text.
    No,
    /// Items separated by commas.
    Comma,
    /// One character per flag.
    Flags,
}

/// What is fixed about an option.
#[derive(Debug)]
pub struct Def {
    pub opt: Opt,
    pub name: &'static str,
    /// The short name; empty when the option has none.
    pub short: &'static str,
    pub scope: Scope,
    pub list: List,
}

macro_rules! options {
    ($($variant:ident $name:ident $short:literal : $ty:ty = $default:expr, $scope:ident, $list:ident;)*) => {
        /// A value for every option.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Options {
            $(pub $name: $ty,)*
        }

        /// Vilix's Product defaults.
        impl Default for Options {
            fn default() -> Self {
                Self {
                    $($name: <$ty>::from($default),)*
                }
            }
        }

        /// An option.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum Opt {
            $($variant,)*
        }

        /// Every option, in the order of [`Opt`].
        pub const DEFS: &[Def] = &[
            $(Def {
                opt: Opt::$variant,
                name: stringify!($name),
                short: $short,
                scope: Scope::$scope,
                list: List::$list,
            },)*
        ];

        impl Options {
            pub fn get(&self, opt: Opt) -> Value {
                match opt {
                    $(Opt::$variant => Value::from(self.$name.clone()),)*
                }
            }

            /// Sets `opt`; a value of another type than the option's is refused.
            pub fn set(&mut self, opt: Opt, value: Value) -> bool {
                match opt {
                    $(Opt::$variant => match <$ty>::try_from(value) {
                        Ok(value) => {
                            self.$name = value;
                            true
                        }
                        Err(()) => false,
                    },)*
                }
            }
        }
    };
}

// Scopes follow Neovim 0.11 (`nvim_get_option_info2`). See ADR 0009 for
// the Product defaults that differ from the Oracle.
options! {
    // search
    Ignorecase ignorecase "ic": bool = false, Global, No;
    Smartcase smartcase "scs": bool = false, Global, No;
    Hlsearch hlsearch "hls": bool = true, Global, No;
    Incsearch incsearch "is": bool = true, Global, No;
    Wrapscan wrapscan "ws": bool = true, Global, No;
    Magic magic "": bool = true, Global, No;
    // indent and tabs
    Tabstop tabstop "ts": i64 = 4, Buffer, No;
    Shiftwidth shiftwidth "sw": i64 = 4, Buffer, No;
    Softtabstop softtabstop "sts": i64 = 0, Buffer, No;
    Expandtab expandtab "et": bool = true, Buffer, No;
    Autoindent autoindent "ai": bool = true, Buffer, No;
    Shiftround shiftround "sr": bool = false, Global, No;
    Smarttab smarttab "sta": bool = true, Global, No;
    // editing
    Textwidth textwidth "tw": i64 = 0, Buffer, No;
    Formatoptions formatoptions "fo": String = "tcqj", Buffer, Flags;
    Joinspaces joinspaces "js": bool = false, Global, No;
    Nrformats nrformats "nf": String = "bin,hex", Buffer, Comma;
    Iskeyword iskeyword "isk": String = "@,48-57,_,192-255", Buffer, Comma;
    Matchpairs matchpairs "mps": String = "(:),{:},[:]", Buffer, Comma;
    Backspace backspace "bs": String = "indent,eol,start", Global, Comma;
    Whichwrap whichwrap "ww": String = "b,s", Global, Comma;
    Virtualedit virtualedit "ve": String = "", GlobalWindow, Comma;
    Selection selection "sel": String = "inclusive", Global, No;
    Startofline startofline "sol": bool = false, Global, No;
    Tildeop tildeop "top": bool = false, Global, No;
    Clipboard clipboard "cb": String = "", Global, Comma;
    Undolevels undolevels "ul": i64 = 1000, GlobalBuffer, No;
    Modifiable modifiable "ma": bool = true, Buffer, No;
    Readonly readonly "ro": bool = false, Buffer, No;
    Fileformat fileformat "ff": String = "unix", Buffer, No;
    Fixendofline fixendofline "fixeol": bool = true, Buffer, No;
    Filetype filetype "ft": String = "", Buffer, No;
    // keys and timing
    Timeout timeout "to": bool = true, Global, No;
    Timeoutlen timeoutlen "tm": i64 = 1000, Global, No;
    Maxmapdepth maxmapdepth "mmd": i64 = 1000, Global, No;
    // display
    Number number "nu": bool = true, Window, No;
    Relativenumber relativenumber "rnu": bool = true, Window, No;
    Wrap wrap "": bool = true, Window, No;
    Linebreak linebreak "lbr": bool = false, Window, No;
    Scrolloff scrolloff "so": i64 = 3, GlobalWindow, No;
    Sidescrolloff sidescrolloff "siso": i64 = 0, GlobalWindow, No;
    Sidescroll sidescroll "ss": i64 = 1, Global, No;
    Cursorline cursorline "cul": bool = false, Window, No;
    List list "": bool = false, Window, No;
    Colorcolumn colorcolumn "cc": String = "", Window, Comma;
    Showtabline showtabline "stal": i64 = 1, Global, No;
    Laststatus laststatus "ls": i64 = 2, Global, No;
    Scroll scroll "scr": i64 = 0, Window, No;
    // windows and buffers
    Splitbelow splitbelow "sb": bool = false, Global, No;
    Splitright splitright "spr": bool = false, Global, No;
    Equalalways equalalways "ea": bool = true, Global, No;
    Winheight winheight "wh": i64 = 1, Global, No;
    Winwidth winwidth "wiw": i64 = 20, Global, No;
    Winminheight winminheight "wmh": i64 = 1, Global, No;
    Winminwidth winminwidth "wmw": i64 = 1, Global, No;
    Hidden hidden "hid": bool = true, Global, No;
    Autowrite autowrite "aw": bool = false, Global, No;
    Autoread autoread "ar": bool = true, GlobalBuffer, No;
    Confirm confirm "cf": bool = false, Global, No;
    // folding
    Foldmethod foldmethod "fdm": String = "manual", Window, No;
    Foldlevel foldlevel "fdl": i64 = 0, Window, No;
    Foldlevelstart foldlevelstart "fdls": i64 = -1, Global, No;
    Foldenable foldenable "fen": bool = true, Window, No;
    Foldminlines foldminlines "fml": i64 = 1, Window, No;
    Foldopen foldopen "fdo": String = "block,hor,mark,percent,quickfix,search,tag,undo", Global, Comma;
    Foldclose foldclose "fcl": String = "", Global, Comma;
}

impl Opt {
    pub fn def(self) -> &'static Def {
        &DEFS[self as usize]
    }

    /// The option with this long or short name.
    pub fn named(name: &str) -> Option<Opt> {
        DEFS.iter()
            .find(|def| def.name == name || (!def.short.is_empty() && def.short == name))
            .map(|def| def.opt)
    }

    /// Whether a [`Document`](crate::Document) holds the local value.
    ///
    /// Besides the buffer options these are `wrap`, `linebreak` and `list`:
    /// the code that lays out and draws text knows the buffer only, so for
    /// now two windows on one buffer share them.
    pub fn in_document(self) -> bool {
        matches!(self.def().scope, Scope::Buffer | Scope::GlobalBuffer)
            || matches!(self, Opt::Wrap | Opt::Linebreak | Opt::List)
    }

    /// Whether the option has a global value only.
    pub fn is_global(self) -> bool {
        self.def().scope == Scope::Global
    }

    /// Whether a buffer or window only overrides the global value.
    pub fn is_global_local(self) -> bool {
        matches!(self.def().scope, Scope::GlobalBuffer | Scope::GlobalWindow)
    }
}

impl Options {
    /// The lines `scrolloff` keeps between the cursor and the edge of a
    /// window that does not override it.
    pub fn scrolloff(&self) -> usize {
        self.scrolloff.max(0) as usize
    }

    /// Sets the `foldlevel` of a window that starts to show another
    /// buffer, as `foldlevelstart` says. A negative value says nothing.
    pub fn start_foldlevel(&self, window: &mut Local) {
        if self.foldlevelstart >= 0 {
            window.set(Opt::Foldlevel, Value::Number(self.foldlevelstart));
        }
    }

    /// Whether a search for `pattern` ignores case, by `ignorecase` and
    /// `smartcase`.
    pub fn ignores_case(&self, pattern: &str) -> bool {
        self.ignorecase && !(self.smartcase && pattern.chars().any(char::is_uppercase))
    }

    /// The columns `colorcolumn` names, from 1. An item `+N` or `-N` counts
    /// from `textwidth` and names nothing while that is 0. As in vim, an
    /// item that comes to a column before 0 names nothing, and one that
    /// comes to column 0 switches all of them off.
    pub fn colorcolumns(colorcolumn: &str, textwidth: usize) -> Vec<u16> {
        let mut columns = Vec::new();
        for item in colorcolumn.split(',') {
            let column = if item.starts_with(['+', '-']) {
                if textwidth == 0 {
                    continue;
                }
                item.parse::<i64>().ok().map(|by| textwidth as i64 + by)
            } else {
                item.parse::<i64>().ok()
            };
            match column {
                Some(0) => return Vec::new(),
                Some(column) => columns.extend(u16::try_from(column).ok()),
                None => {}
            }
        }
        columns
    }
}

/// The option values of one buffer or one window.
///
/// `values` starts as a copy of the global values. An option counts as *set*
/// once `:set` or `:setlocal` gave it a value here: a set value wins over what
/// the language of the buffer says, and for a global-local option only a set
/// value overrides the global one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub values: Options,
    set: u128,
}

impl Local {
    pub fn new(globals: &Options) -> Self {
        Self {
            values: globals.clone(),
            set: 0,
        }
    }

    pub fn is_set(&self, opt: Opt) -> bool {
        self.set & (1 << opt as u8) != 0
    }

    /// The value given here, if one was.
    pub fn get_set(&self, opt: Opt) -> Option<Value> {
        self.is_set(opt).then(|| self.values.get(opt))
    }

    /// Gives `opt` a value here.
    pub fn set(&mut self, opt: Opt, value: Value) -> bool {
        let done = self.values.set(opt, value);
        if done {
            self.set |= 1 << opt as u8;
        }
        done
    }

    /// Takes back the value given here: the option is `value` again, the
    /// global one.
    pub fn unset(&mut self, opt: Opt, value: Value) {
        self.values.set(opt, value);
        self.set &= !(1 << opt as u8);
    }

    /// Follows a change of the global value, unless a value was given here.
    pub fn follow(&mut self, opt: Opt, value: Value) {
        if !self.is_set(opt) {
            self.values.set(opt, value);
        }
    }
}
