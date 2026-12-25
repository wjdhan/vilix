//! Family `options` (ticket 06): the options under their vim names and `:set`.
//!
//! The values are kept in `helix_view::options`: the global ones in
//! [`Editor::options`], those local to a buffer or a window in the
//! `Document` and the `View`. This module is everything that reads option
//! text: the arguments of `:set`, `:setlocal` and `:setglobal`, the values a
//! `config.toml` or a Conformance case gives, which values an option
//! accepts, and vim's messages.
//!
//! An option is read with `editor.option(Opt::Shiftwidth)`, or straight from
//! the field when its scope is known: `editor.options.ignorecase`.
//!
//! The family binds no key.

use helix_view::{
    editor::SetScope,
    options::{List, Opt, Options, Value, DEFS},
    Editor,
};

use super::Bindings;

/// Registers the bindings of this family.
pub(super) fn register(_bindings: &mut Bindings) {}

/// Why an option does not accept a value.
#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    /// `E474`
    Argument,
    /// `E487`
    NotPositive,
    /// `E539`
    Character(char),
}

impl Invalid {
    /// vim's message, for the `:set` argument `arg`.
    fn message(&self, arg: &str) -> String {
        match self {
            Invalid::Argument => format!("E474: Invalid argument: {arg}"),
            Invalid::NotPositive => format!("E487: Argument must be positive: {arg}"),
            Invalid::Character(c) => format!("E539: Illegal character <{c}>: {arg}"),
        }
    }
}

/// Whether every item of the comma-separated `list` is one of `allowed`.
fn items_of(list: &str, allowed: &[&str]) -> Result<(), Invalid> {
    if list.is_empty() || list.split(',').all(|item| allowed.contains(&item)) {
        Ok(())
    } else {
        Err(Invalid::Argument)
    }
}

/// Whether `opt` accepts `value`, which has the type of the option.
pub fn validate(opt: Opt, value: &Value) -> Result<(), Invalid> {
    match (opt, value) {
        (Opt::Tabstop, Value::Number(n)) if *n < 1 => Err(Invalid::NotPositive),
        (Opt::Tabstop, Value::Number(n)) if *n > 9999 => Err(Invalid::Argument),
        (
            Opt::Shiftwidth
            | Opt::Textwidth
            | Opt::Timeoutlen
            | Opt::Sidescroll
            | Opt::Winminheight
            | Opt::Winminwidth
            | Opt::Foldlevel
            | Opt::Foldminlines
            | Opt::Scroll,
            Value::Number(n),
        ) if *n < 0 => Err(Invalid::NotPositive),
        (Opt::Maxmapdepth | Opt::Winheight | Opt::Winwidth, Value::Number(n)) if *n < 1 => {
            Err(Invalid::NotPositive)
        }
        (Opt::Scrolloff | Opt::Sidescrolloff, Value::Number(n)) if *n < 0 => Err(Invalid::Argument),
        (Opt::Foldlevelstart, Value::Number(n)) if *n < -1 => Err(Invalid::Argument),

        // `mac` is left out: the editor has no buffers with CR line ends
        (Opt::Fileformat, Value::String(s)) => match s.as_str() {
            "unix" | "dos" => Ok(()),
            _ => Err(Invalid::Argument),
        },
        (Opt::Selection, Value::String(s)) => match s.as_str() {
            "inclusive" | "exclusive" | "old" => Ok(()),
            _ => Err(Invalid::Argument),
        },
        // the fold methods of the spec; the others are Excluded
        (Opt::Foldmethod, Value::String(s)) => match s.as_str() {
            "manual" | "indent" => Ok(()),
            _ => Err(Invalid::Argument),
        },
        (Opt::Nrformats, Value::String(s)) => {
            items_of(s, &["alpha", "octal", "hex", "bin", "unsigned", "blank"])
        }
        (Opt::Backspace, Value::String(s)) => items_of(s, &["indent", "eol", "start", "nostop"]),
        (Opt::Virtualedit, Value::String(s)) => {
            items_of(s, &["block", "insert", "all", "onemore", "none", "NONE"])
        }
        (Opt::Clipboard, Value::String(s)) => items_of(s, &["unnamed", "unnamedplus"]),
        (Opt::Foldopen, Value::String(s)) => items_of(
            s,
            &[
                "all", "block", "hor", "insert", "jump", "mark", "percent", "quickfix", "search",
                "tag", "undo",
            ],
        ),
        (Opt::Foldclose, Value::String(s)) => items_of(s, &["all"]),
        (Opt::Whichwrap, Value::String(s)) => {
            match s.chars().find(|c| !"bshl<>~[],".contains(*c)) {
                Some(c) => Err(Invalid::Character(c)),
                None => Ok(()),
            }
        }
        // the flags of the spec
        (Opt::Formatoptions, Value::String(s)) => {
            match s.chars().find(|c| !"tcqjronl12".contains(*c)) {
                Some(c) => Err(Invalid::Character(c)),
                None => Ok(()),
            }
        }
        (Opt::Matchpairs, Value::String(s)) => {
            let pair = |item: &str| {
                let chars: Vec<char> = item.chars().collect();
                chars.len() == 3 && chars[1] == ':' && chars[0] != chars[2]
            };
            if s.is_empty() || s.split(',').all(pair) {
                Ok(())
            } else {
                Err(Invalid::Argument)
            }
        }
        (Opt::Colorcolumn, Value::String(s)) => {
            let column = |item: &str| {
                let digits = item.strip_prefix(['+', '-']).unwrap_or(item);
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
            };
            if s.is_empty() || s.split(',').all(column) {
                Ok(())
            } else {
                Err(Invalid::Argument)
            }
        }
        (Opt::Filetype, Value::String(s)) => {
            if s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '#'))
            {
                Ok(())
            } else {
                Err(Invalid::Argument)
            }
        }
        _ => Ok(()),
    }
}

/// The option `name` (long or short) with `value`, if the option exists and
/// accepts the value: how a `config.toml` and a Conformance case give an
/// option. The error says what is wrong, without naming where.
pub fn checked(name: &str, value: Value) -> Result<(Opt, Value), String> {
    let opt = Opt::named(name).ok_or_else(|| format!("E518: Unknown option: {name}"))?;
    let default = Options::default().get(opt);
    if std::mem::discriminant(&default) != std::mem::discriminant(&value) {
        let wanted = match default {
            Value::Bool(_) => "true or false",
            Value::Number(_) => "a number",
            Value::String(_) => "a string",
        };
        return Err(format!("the option `{name}` takes {wanted}"));
    }
    validate(opt, &value)
        .map_err(|invalid| invalid.message(&format!("{name}={}", text(&value))))?;
    Ok((opt, value))
}

/// A value as `:set` shows it after the `=`.
fn text(value: &Value) -> String {
    match value {
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
    }
}

/// An option with its value, as `:set {option}?` shows it.
fn shown(opt: Opt, value: &Value) -> String {
    let name = opt.def().name;
    match value {
        Value::Bool(true) => format!("  {name}"),
        Value::Bool(false) => format!("no{name}"),
        value => format!("  {name}={}", text(value)),
    }
}

/// The arguments of a `:set` line: split at blanks; a backslash keeps the
/// character after it, so `\ ` is a space in a value.
fn arguments(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => current.push(chars.next().unwrap_or('\\')),
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// `no{option}` and `inv{option}`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prefix {
    None,
    No,
    Inv,
}

/// The number after `=`: decimal, or hexadecimal after `0x`.
fn number(text: &str) -> Option<i64> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text),
    };
    let value = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None if digits.chars().all(|c| c.is_ascii_digit()) => digits.parse().ok()?,
        None => return None,
    };
    Some(if negative { -value } else { value })
}

/// The value of a string option after `{op}{new}`: `+=` adds, `^=` puts in
/// front, `-=` takes away, with a comma between the items of a comma list
/// and no flag twice in a list of flags.
fn combined(list: List, old: &str, op: &str, new: &str) -> String {
    match (op, list) {
        ("+=" | "^=", List::Comma) => {
            if new.is_empty() || old.split(',').any(|item| item == new) {
                old.to_string()
            } else if old.is_empty() {
                new.to_string()
            } else if op == "+=" {
                format!("{old},{new}")
            } else {
                format!("{new},{old}")
            }
        }
        ("+=" | "^=", List::Flags) => {
            let kept: String = old.chars().filter(|c| !new.contains(*c)).collect();
            if op == "+=" {
                format!("{kept}{new}")
            } else {
                format!("{new}{kept}")
            }
        }
        ("+=", List::No) => format!("{old}{new}"),
        ("^=", List::No) => format!("{new}{old}"),
        ("-=", List::Comma) => {
            // the items of `new` in a row, wherever they are in the list
            let items: Vec<&str> = old.split(',').collect();
            let remove: Vec<&str> = new.split(',').collect();
            match items
                .windows(remove.len())
                .position(|window| window == remove)
            {
                Some(at) if !new.is_empty() => {
                    let mut items = items;
                    items.drain(at..at + remove.len());
                    items.join(",")
                }
                _ => old.to_string(),
            }
        }
        ("-=", _) if !new.is_empty() => old.replacen(new, "", 1),
        ("-=", _) => old.to_string(),
        _ => new.to_string(),
    }
}

/// Gives `opt` the value `value`, which is valid, with what the option does
/// besides holding a value.
fn assign(editor: &mut Editor, opt: Opt, value: Value, scope: SetScope) -> anyhow::Result<()> {
    if opt == Opt::Filetype && scope != SetScope::Global {
        let Value::String(language) = &value else {
            unreachable!("filetype is a string option")
        };
        crate::commands::typed::set_language(editor, language)?;
    }
    editor.set_option(opt, value, scope);
    Ok(())
}

/// What `:set {option}?` shows: the value in effect, the global value for
/// `:setglobal`, and for `:setlocal` -1 when a number option is not
/// overridden here.
fn query(editor: &Editor, opt: Opt, scope: SetScope) -> String {
    let value = match scope {
        SetScope::Global => editor.options.get(opt),
        SetScope::Local if opt.is_global_local() && !is_overridden(editor, opt) => {
            match editor.options.get(opt) {
                Value::Number(_) => Value::Number(-1),
                value => value,
            }
        }
        _ => editor.option(opt),
    };
    shown(opt, &value)
}

/// Whether the current window or buffer overrides the global-local `opt`.
fn is_overridden(editor: &Editor, opt: Opt) -> bool {
    let (view, doc) = helix_view::current_ref!(editor);
    if opt.in_document() {
        doc.options.is_set(opt)
    } else {
        view.options.is_set(opt)
    }
}

/// One argument of `:set`. Returns what it shows, if it shows something.
fn set_one(editor: &mut Editor, arg: &str, scope: SetScope) -> anyhow::Result<Option<String>> {
    let unknown = || anyhow::anyhow!("E518: Unknown option: {arg}");
    let invalid = || anyhow::anyhow!("E474: Invalid argument: {arg}");
    let trailing = || anyhow::anyhow!("E488: Trailing characters: {arg}");

    let name_len = arg
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(arg.len());
    let (name, rest) = arg.split_at(name_len);

    if name == "all" {
        return match rest {
            "" => Ok(Some(
                DEFS.iter()
                    .map(|def| query(editor, def.opt, scope).trim_start().to_string())
                    .collect::<Vec<_>>()
                    .join("  "),
            )),
            "&" => {
                let defaults = editor.option_defaults;
                for def in DEFS.iter().filter(|def| def.opt != Opt::Filetype) {
                    assign(editor, def.opt, defaults.get(def.opt), scope)?;
                }
                Ok(None)
            }
            _ => Err(trailing()),
        };
    }

    let (opt, prefix) = if let Some(opt) = Opt::named(name) {
        (opt, Prefix::None)
    } else if let Some(opt) = name.strip_prefix("no").and_then(Opt::named) {
        (opt, Prefix::No)
    } else if let Some(opt) = name.strip_prefix("inv").and_then(Opt::named) {
        (opt, Prefix::Inv)
    } else {
        return Err(unknown());
    };

    let current = match scope {
        SetScope::Global => editor.options.get(opt),
        _ => editor.option(opt),
    };

    let (op, new) = ["+=", "-=", "^=", "=", ":"]
        .iter()
        .find_map(|op| rest.strip_prefix(op).map(|new| (*op, new)))
        .unwrap_or(("", rest));

    let value = match (op, new, &current) {
        ("", "?", _) => return Ok(Some(query(editor, opt, scope))),
        ("", "&" | "&vim" | "&vi", _) => editor.option_defaults.get(opt),
        ("", "<", _) => {
            if opt.is_global_local() {
                editor.unset_local_option(opt);
                return Ok(None);
            }
            editor.options.get(opt)
        }
        ("", "", Value::Bool(value)) | ("", "!", Value::Bool(value)) => {
            Value::Bool(if new == "!" || prefix == Prefix::Inv {
                !*value
            } else {
                prefix == Prefix::None
            })
        }
        (_, _, Value::Bool(_)) if !op.is_empty() => return Err(invalid()),
        (_, _, _) if prefix != Prefix::None => return Err(invalid()),
        ("", "", _) => return Ok(Some(query(editor, opt, scope))),
        ("", _, _) => return Err(trailing()),
        (_, _, Value::Number(old)) => {
            let new = number(new)
                .ok_or_else(|| anyhow::anyhow!("E521: Number required after =: {arg}"))?;
            Value::Number(match op {
                "+=" => old.saturating_add(new),
                "-=" => old.saturating_sub(new),
                "^=" => old.saturating_mul(new),
                _ => new,
            })
        }
        (_, _, Value::String(old)) => Value::String(combined(opt.def().list, old, op, new)),
        (_, _, Value::Bool(_)) => return Err(invalid()),
    };

    // -1 is how a window says it does not override `scrolloff`
    if scope == SetScope::Local && opt.is_global_local() && value == Value::Number(-1) {
        editor.unset_local_option(opt);
        return Ok(None);
    }
    validate(opt, &value).map_err(|invalid| anyhow::anyhow!(invalid.message(arg)))?;
    if let Some(conflict) = super::windows::size_conflict(&editor.options, opt, &value) {
        anyhow::bail!("{conflict}: {arg}");
    }
    assign(editor, opt, value, scope)?;
    Ok(None)
}

/// Runs `:set {args}` (`:setlocal`, `:setglobal` by `scope`).
///
/// The arguments are taken in order. One that is wrong ends the command with
/// vim's error and changes nothing itself; those before it stay done, as in
/// the Oracle. What the arguments show is returned, or with no argument the
/// options that differ from their default.
pub fn set(editor: &mut Editor, args: &str, scope: SetScope) -> anyhow::Result<Option<String>> {
    let arguments = arguments(args);
    if arguments.is_empty() {
        let defaults = editor.option_defaults;
        let changed: Vec<String> = DEFS
            .iter()
            .filter(|def| match scope {
                SetScope::Global => editor.options.get(def.opt),
                _ => editor.option(def.opt),
            } != defaults.get(def.opt))
            .map(|def| query(editor, def.opt, scope).trim_start().to_string())
            .collect();
        let mut listed = vec!["--- Options ---".to_string()];
        listed.extend(changed);
        return Ok(Some(listed.join("  ")));
    }
    let mut shown = Vec::new();
    for arg in &arguments {
        if let Some(text) = set_one(editor, arg, scope)? {
            shown.push(text);
        }
    }
    Ok((!shown.is_empty()).then(|| shown.join("  ")))
}
