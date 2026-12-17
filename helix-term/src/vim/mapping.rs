//! Family `mapping` (ticket 17): mappings, as `:map` and the mapping tables
//! of `config.toml` define them. Abbreviations are in [`super::abbrev`].
//!
//! A mapping is stored in [`helix_view::mappings`] and applied by the
//! [typeahead queue](super::typeahead). Here is what reads one: vim key
//! notation with `<Leader>`, `<Nop>` and `<Cmd>…<CR>`, the map commands of
//! the Ex line, and the tables of the configuration file.

use helix_view::{
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    mappings::{Mapped, Mapping, Mappings, Modes},
    Editor,
};

use super::{keys, Bindings};

/// Registers the bindings of this family: it has none. `CTRL-]` is taken
/// by the typeahead queue.
pub(super) fn register(_bindings: &mut Bindings) {}

/// A map command of vim: the name of its table in `config.toml`, the modes
/// it maps in, and whether its right-hand side is mapped again.
pub struct MapCommand {
    pub name: &'static str,
    pub modes: Modes,
    pub noremap: bool,
}

/// The map commands that have a table in `config.toml`. A later one beats
/// an earlier one for the same keys in the same mode: a command for one
/// mode comes after the commands for several.
pub const TABLES: [MapCommand; 14] = {
    const fn table(name: &'static str, modes: Modes, noremap: bool) -> MapCommand {
        MapCommand {
            name,
            modes,
            noremap,
        }
    }
    [
        table("map", Modes::MAP, false),
        table("noremap", Modes::MAP, true),
        table("vmap", Modes::VISUAL, false),
        table("vnoremap", Modes::VISUAL, true),
        table("nmap", Modes::NORMAL, false),
        table("nnoremap", Modes::NORMAL, true),
        table("xmap", Modes::VISUAL, false),
        table("xnoremap", Modes::VISUAL, true),
        table("omap", Modes::OPERATOR_PENDING, false),
        table("onoremap", Modes::OPERATOR_PENDING, true),
        table("imap", Modes::INSERT, false),
        table("inoremap", Modes::INSERT, true),
        table("cmap", Modes::CMDLINE, false),
        table("cnoremap", Modes::CMDLINE, true),
    ]
};

fn character(c: char) -> KeyEvent {
    KeyEvent {
        code: KeyCode::Char(c),
        modifiers: KeyModifiers::NONE,
    }
}

/// In a mapping, a shifted ASCII letter is the capital letter itself.
/// A terminal can report `Q` as both the capital character and Shift.
/// Keep modified chords (in particular CTRL-SHIFT-Q) distinct.
pub(super) fn mapping_key(key: KeyEvent) -> KeyEvent {
    match key {
        KeyEvent {
            code: KeyCode::Char(c),
            modifiers,
        } if modifiers == KeyModifiers::SHIFT && c.is_ascii_alphabetic() => {
            character(c.to_ascii_uppercase())
        }
        other => other,
    }
}

/// Reads one side of a mapping, written in vim key notation. `<Leader>` is
/// `leader`. In a right-hand side `<Nop>` is no key and `<Cmd>…<CR>` an Ex
/// command line.
fn parse(text: &str, leader: &[KeyEvent], rhs: bool) -> Result<Vec<Mapped>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(end) = (c == '<').then(|| rest.find('>')).flatten() {
            let after = &rest[end + 1..];
            match rest[1..end].to_ascii_lowercase().as_str() {
                "leader" => {
                    out.extend(leader.iter().copied().map(Mapped::Key));
                    rest = after;
                    continue;
                }
                "nop" if rhs => {
                    rest = after;
                    continue;
                }
                "cmd" if rhs => {
                    let lower = after.to_ascii_lowercase();
                    let (end, length) = ["<cr>", "<return>", "<enter>"]
                        .iter()
                        .filter_map(|name| Some((lower.find(name)?, name.len())))
                        .min()
                        .ok_or("E1255: <Cmd> mapping must end with <CR>")?;
                    let line = keys::parse(&after[..end])
                        .iter()
                        .map(|key| match (key.code, key.modifiers) {
                            (KeyCode::Char(c), KeyModifiers::NONE) => Ok(c),
                            (KeyCode::Tab, KeyModifiers::NONE) => Ok('\t'),
                            _ => Err(format!(
                                "E1137: <Cmd> mapping must not include {} key",
                                keys::display(key)
                            )),
                        })
                        .collect::<Result<String, String>>()?;
                    out.push(Mapped::Cmd(line));
                    rest = &after[end + length..];
                    continue;
                }
                _ => {
                    if let [key] = keys::parse(&rest[..=end])[..] {
                        out.push(Mapped::Key(mapping_key(key)));
                        rest = after;
                        continue;
                    }
                }
            }
        }
        out.push(Mapped::Key(character(c)));
        rest = &rest[c.len_utf8()..];
    }
    Ok(out)
}

/// Reads the left-hand side of a mapping.
pub fn parse_lhs(lhs: &str, leader: &[KeyEvent]) -> Result<Vec<KeyEvent>, String> {
    let keys: Vec<KeyEvent> = parse(lhs, leader, false)?
        .into_iter()
        .map(|mapped| match mapped {
            Mapped::Key(key) => key,
            Mapped::Cmd(_) => unreachable!("a left-hand side is read as keys only"),
        })
        .collect();
    if keys.is_empty() {
        return Err("E474: Invalid argument".into());
    }
    Ok(keys)
}

/// Reads the right-hand side of a mapping or an abbreviation.
pub fn parse_rhs(rhs: &str, leader: &[KeyEvent]) -> Result<Vec<Mapped>, String> {
    parse(rhs, leader, true)
}

/// Defines the mapping of `lhs` to `rhs` in `modes`.
pub fn define(
    mappings: &mut Mappings,
    modes: Modes,
    noremap: bool,
    lhs: &str,
    rhs: &str,
) -> Result<(), String> {
    let mapping = Mapping {
        modes,
        lhs: parse_lhs(lhs, &mappings.leader)?,
        rhs: parse_rhs(rhs, &mappings.leader)?,
        noremap,
        lhs_text: lhs.to_string(),
        rhs_text: rhs.to_string(),
    };
    mappings.map(mapping);
    Ok(())
}

// ----- Ex commands -----------------------------------------------------------

fn listed(mapping: &Mapping, modes: Modes) -> String {
    format!(
        "{:<3}{:<12} {}{}",
        Modes::from_bits(mapping.modes.bits() & modes.bits()).letters(),
        mapping.lhs_text,
        if mapping.noremap { "* " } else { "  " },
        mapping.rhs_text
    )
}

/// The arguments of a map command that come before its keys.
const SPECIAL_ARGUMENTS: [&str; 7] = [
    "<silent>",
    "<special>",
    "<nowait>",
    "<unique>",
    "<buffer>",
    "<expr>",
    "<script>",
];

/// `:map`, `:noremap` and their forms for single modes. With no right-hand
/// side the mappings that begin with the argument are listed: the text to
/// show is returned.
pub fn map(
    editor: &mut Editor,
    modes: Modes,
    noremap: bool,
    args: &str,
) -> Result<Option<String>, String> {
    let mut args = args.trim_start();
    let mut unique = false;
    while let Some(special) = SPECIAL_ARGUMENTS.iter().find(|special| {
        args.get(..special.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(special))
    }) {
        match *special {
            // nothing is echoed for a mapping, and no mapping is local to a
            // buffer, which is all that `<nowait>` is about
            "<silent>" | "<special>" | "<nowait>" => {}
            "<unique>" => unique = true,
            other => return Err(format!("{other} mappings are not supported")),
        }
        args = args[special.len()..].trim_start();
    }

    let (lhs, rhs) = match args.split_once([' ', '\t']) {
        Some((lhs, rhs)) => (lhs, rhs.trim_start()),
        None => (args, ""),
    };
    // a bar is a key of a mapping when it is written `\|` or `<Bar>`
    let (lhs, rhs) = (lhs.replace("\\|", "<Bar>"), rhs.replace("\\|", "<Bar>"));
    let mappings = &mut editor.mappings;

    if rhs.is_empty() {
        let begins = if lhs.is_empty() {
            Vec::new()
        } else {
            parse_lhs(&lhs, &mappings.leader)?
        };
        let found: Vec<String> = mappings
            .maps(modes)
            .filter(|mapping| mapping.lhs.starts_with(&begins))
            .map(|mapping| listed(mapping, modes))
            .collect();
        return Ok(Some(if found.is_empty() {
            "No mapping found".to_string()
        } else {
            // one to a line, as vim lists them: the Leader menu alone
            // is more than a line holds
            found.join("\n")
        }));
    }

    if unique && mappings.is_mapped(modes, &parse_lhs(&lhs, &mappings.leader)?) {
        return Err(format!("E227: Mapping already exists for {lhs}"));
    }
    define(mappings, modes, noremap, &lhs, &rhs)?;
    Ok(None)
}

/// `:unmap` and its forms for single modes.
pub fn unmap(editor: &mut Editor, modes: Modes, args: &str) -> Result<(), String> {
    let lhs = args.trim().replace("\\|", "<Bar>");
    let mappings = &mut editor.mappings;
    let keys = parse_lhs(&lhs, &mappings.leader)?;
    let rhs = parse_rhs(&lhs, &mappings.leader)?;
    let fallback = mappings
        .maps(modes)
        .find(|mapping| mapping.rhs == rhs)
        .map(|mapping| mapping.lhs.clone());
    if mappings.unmap(modes, &keys) || fallback.is_some_and(|lhs| mappings.unmap(modes, &lhs)) {
        Ok(())
    } else {
        Err("E31: No such mapping".into())
    }
}

/// `:mapclear` and its forms for single modes.
pub fn clear(editor: &mut Editor, modes: Modes) {
    editor.mappings.clear(modes);
}

/// The map and abbreviation commands as the Ex line calls them.
pub mod ex {
    use helix_core::command_line::Args;
    use helix_view::{mappings::Modes, Editor};

    use crate::{compositor, ui::PromptEvent, vim::abbrev};

    /// What a command shows, or its error, in vim's words.
    type Shown = Result<Option<String>, String>;

    fn run(
        cx: &mut compositor::Context,
        args: Args,
        event: PromptEvent,
        command: fn(&mut Editor, &str) -> Shown,
    ) -> anyhow::Result<()> {
        if event != PromptEvent::Validate {
            return Ok(());
        }
        match command(cx.editor, args.first().unwrap_or_default()) {
            Ok(Some(shown)) => cx.editor.set_status(shown),
            Ok(None) => {}
            // vim's message as it is, without the name of the command before it
            Err(error) => cx.editor.set_error(error),
        }
        Ok(())
    }

    macro_rules! commands {
        ($($name:ident => $command:expr;)*) => {
            /// Mapping arguments are keystrokes, not Helix command expansions.
            pub(crate) fn reads_literal_keys(name: &str) -> bool {
                matches!(name, $(stringify!($name))|*) || matches!(name, "map!" | "noremap!" | "mapclear!" | "unmap!")
            }

            $(
                pub fn $name(
                    cx: &mut compositor::Context,
                    args: Args,
                    event: PromptEvent,
                ) -> anyhow::Result<()> {
                    run(cx, args, event, $command)
                }
            )*
        };
    }

    commands! {
        map => |editor, args| super::map(editor, Modes::MAP, false, args);
        noremap => |editor, args| super::map(editor, Modes::MAP, true, args);
        unmap => |editor, args| super::unmap(editor, Modes::MAP, args).map(|()| None);
        mapclear => |editor, _| {
            super::clear(editor, Modes::MAP);
            Ok(None)
        };
        nmap => |editor, args| super::map(editor, Modes::NORMAL, false, args);
        nnoremap => |editor, args| super::map(editor, Modes::NORMAL, true, args);
        nunmap => |editor, args| super::unmap(editor, Modes::NORMAL, args).map(|()| None);
        nmapclear => |editor, _| {
            super::clear(editor, Modes::NORMAL);
            Ok(None)
        };
        vmap => |editor, args| super::map(editor, Modes::VISUAL, false, args);
        vnoremap => |editor, args| super::map(editor, Modes::VISUAL, true, args);
        vunmap => |editor, args| super::unmap(editor, Modes::VISUAL, args).map(|()| None);
        vmapclear => |editor, _| {
            super::clear(editor, Modes::VISUAL);
            Ok(None)
        };
        xmap => |editor, args| super::map(editor, Modes::VISUAL, false, args);
        xnoremap => |editor, args| super::map(editor, Modes::VISUAL, true, args);
        xunmap => |editor, args| super::unmap(editor, Modes::VISUAL, args).map(|()| None);
        xmapclear => |editor, _| {
            super::clear(editor, Modes::VISUAL);
            Ok(None)
        };
        omap => |editor, args| super::map(editor, Modes::OPERATOR_PENDING, false, args);
        onoremap => |editor, args| super::map(editor, Modes::OPERATOR_PENDING, true, args);
        ounmap => |editor, args| super::unmap(editor, Modes::OPERATOR_PENDING, args).map(|()| None);
        omapclear => |editor, _| {
            super::clear(editor, Modes::OPERATOR_PENDING);
            Ok(None)
        };
        imap => |editor, args| super::map(editor, Modes::INSERT, false, args);
        inoremap => |editor, args| super::map(editor, Modes::INSERT, true, args);
        iunmap => |editor, args| super::unmap(editor, Modes::INSERT, args).map(|()| None);
        imapclear => |editor, _| {
            super::clear(editor, Modes::INSERT);
            Ok(None)
        };
        cmap => |editor, args| super::map(editor, Modes::CMDLINE, false, args);
        cnoremap => |editor, args| super::map(editor, Modes::CMDLINE, true, args);
        cunmap => |editor, args| super::unmap(editor, Modes::CMDLINE, args).map(|()| None);
        cmapclear => |editor, _| {
            super::clear(editor, Modes::CMDLINE);
            Ok(None)
        };
        map_bang => |editor, args| super::map(editor, Modes::INSERT_CMDLINE, false, args);
        noremap_bang => |editor, args| super::map(editor, Modes::INSERT_CMDLINE, true, args);
        unmap_bang => |editor, args| super::unmap(editor, Modes::INSERT_CMDLINE, args).map(|()| None);
        mapclear_bang => |editor, _| {
            super::clear(editor, Modes::INSERT_CMDLINE);
            Ok(None)
        };
        abbreviate => |editor, args| abbrev::abbreviate(editor, Modes::INSERT_CMDLINE, false, args);
        noreabbrev => |editor, args| abbrev::abbreviate(editor, Modes::INSERT_CMDLINE, true, args);
        unabbreviate => |editor, args| abbrev::unabbreviate(editor, Modes::INSERT_CMDLINE, args).map(|()| None);
        abclear => |editor, _| {
            abbrev::clear(editor, Modes::INSERT_CMDLINE);
            Ok(None)
        };
        iabbrev => |editor, args| abbrev::abbreviate(editor, Modes::INSERT, false, args);
        inoreabbrev => |editor, args| abbrev::abbreviate(editor, Modes::INSERT, true, args);
        iunabbrev => |editor, args| abbrev::unabbreviate(editor, Modes::INSERT, args).map(|()| None);
        iabclear => |editor, _| {
            abbrev::clear(editor, Modes::INSERT);
            Ok(None)
        };
        cabbrev => |editor, args| abbrev::abbreviate(editor, Modes::CMDLINE, false, args);
        cnoreabbrev => |editor, args| abbrev::abbreviate(editor, Modes::CMDLINE, true, args);
        cunabbrev => |editor, args| abbrev::unabbreviate(editor, Modes::CMDLINE, args).map(|()| None);
        cabclear => |editor, _| {
            abbrev::clear(editor, Modes::CMDLINE);
            Ok(None)
        };
    }
}
