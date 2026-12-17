//! Abbreviations, of family `mapping` (ticket 17): `:ab` and its relatives,
//! and where a typed key expands one.
//!
//! An abbreviation is expanded in the [typeahead queue](super::typeahead),
//! when a key that can end one is handed out in Insert or Command-line mode:
//! a character that is no keyword character, `<CR>`, in Insert mode also
//! `<Esc>` and `<Tab>`, or `CTRL-]`, which only expands. The key after
//! `CTRL-V` is read by the [reader](super::digraphs::Reader) that waits for it
//! and expands nothing.

use helix_view::{
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    mappings::{Abbreviation, MapMode, Mappings, Modes},
    Editor,
};

use super::{mapping, text, typeahead::CTRL_RSB, Bindings, Command};

/// Registers the bindings of this module.
pub(super) fn register(bindings: &mut Bindings) {
    // When CTRL-] finds nothing to expand it still interrupts a run of
    // inserted characters. There is no text to insert for the key itself.
    // It is not part of what was typed either.
    bindings.insert("<C-]>", Command::new(super::insert::unrecord));
}

/// The current buffer's keyword characters, used both when defining an
/// abbreviation and when deciding whether the character after it expands it.
pub(crate) fn keyword_option(editor: &Editor) -> String {
    match editor.option(helix_view::options::Opt::Iskeyword) {
        helix_view::options::Value::String(value) => value,
        _ => unreachable!("iskeyword is a string option"),
    }
}

pub(super) fn is_keyword(c: char, option: &str) -> bool {
    if c as u32 > 255 {
        return !c.is_whitespace() && !helix_core::chars::char_is_punctuation(c);
    }
    let value = |s: &str| {
        s.parse::<u32>().ok().or_else(|| {
            let mut chars = s.chars();
            let c = chars.next()?;
            chars.next().is_none().then_some(c as u32)
        })
    };
    let mut included = false;
    let mut parts = option.split(',').peekable();
    while let Some(part) = parts.next() {
        let (exclude, part) = if part != "^" {
            (
                part.starts_with('^'),
                part.strip_prefix('^').unwrap_or(part),
            )
        } else {
            (false, part)
        };
        let matches = if part == "@" {
            c.is_alphabetic()
        } else if part.is_empty() {
            // A literal comma is followed by the comma separating entries.
            if parts.peek() == Some(&"") {
                parts.next();
            }
            c == ','
        } else if let Some((lo, hi)) = part
            .split_once('-')
            .filter(|(lo, hi)| !lo.is_empty() && !hi.is_empty())
        {
            value(lo)
                .zip(value(hi))
                .is_some_and(|(lo, hi)| (lo..=hi).contains(&(c as u32)))
        } else {
            value(part) == Some(c as u32)
        };
        if matches {
            included = !exclude;
        }
    }
    included
}

/// An abbreviation that the key being handed out ends.
pub(super) struct Expansion<'a> {
    pub abbreviation: &'a Abbreviation,
    /// How many characters before the cursor are the abbreviation.
    pub delete: usize,
}

/// Whether `key` ends an abbreviation in `mode`.
fn ends_abbreviation(mode: MapMode, key: KeyEvent, option: &str) -> bool {
    if key == CTRL_RSB {
        return true;
    }
    let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
    match key.code {
        KeyCode::Char(c) => plain && !is_keyword(c, option),
        KeyCode::Enter => plain,
        KeyCode::Esc | KeyCode::Tab => plain && mode == MapMode::Insert,
        _ => false,
    }
}

/// The end of `before` that can be an abbreviation, by vim's three types
/// (`:help abbreviations`): keyword characters only (full-id), characters
/// that are none and then one that is (end-id), or anything that is not
/// white space and ends in a character that is no keyword character
/// (non-id).
fn candidate<'a>(before: &'a str, option: &str) -> &'a str {
    let mut chars = before.char_indices().rev();
    let Some((mut start, last)) = chars.next() else {
        return "";
    };
    let non_id = !is_keyword(last, option);
    let mut same_as: Option<bool> = None;
    for (index, c) in chars {
        if c == ' ' || c == '\t' {
            break;
        }
        // the characters before the last one are all of the same kind
        if !non_id && is_keyword(c, option) != *same_as.get_or_insert(is_keyword(c, option)) {
            break;
        }
        start = index;
    }
    &before[start..]
}

/// The abbreviation of `mode` that `key` expands when `before` is the text
/// in front of the cursor.
pub(super) fn expansion<'a>(
    mappings: &'a Mappings,
    mode: MapMode,
    key: KeyEvent,
    before: &str,
    option: &str,
) -> Option<Expansion<'a>> {
    if !ends_abbreviation(mode, key, option) {
        return None;
    }
    let candidate = candidate(before, option);
    let abbreviation = mappings
        .abbreviations(Modes::of(mode))
        .find(|abbreviation| abbreviation.lhs == candidate)?;
    Some(Expansion {
        abbreviation,
        delete: candidate.chars().count(),
    })
}

/// The text before the Insert-mode cursor that an abbreviation can end in:
/// what is in front of it in its line, from where the insert started if
/// that is in the same line.
pub(super) fn before_cursor(editor: &Editor, insert_start: Option<usize>) -> Option<String> {
    editor
        .mappings
        .abbreviations(Modes::INSERT)
        .next()
        .is_some()
        .then(|| {
            let (view, doc) = helix_view::current_ref!(editor);
            let text = doc.text().slice(..);
            let cursor = doc.selection(view.id).primary().cursor(text);
            let from = text::line_start(text, text::line_of(text, cursor))
                .max(insert_start.unwrap_or(0))
                .min(cursor);
            text.slice(from..cursor).to_string()
        })
}

/// The text before the cursor of a command line that an abbreviation can
/// end in. `line` is the command line and `cursor` the byte the cursor is
/// before. A range of two marks in front, as `'<,'>`, is not part of it.
pub fn before_cmdline_cursor(editor: &Editor, line: &str, cursor: usize) -> Option<String> {
    editor
        .mappings
        .abbreviations(Modes::CMDLINE)
        .next()
        .is_some()
        .then(|| {
            let before = &line[..cursor];
            let command = before.trim_start_matches([' ', '\t']);
            let bytes = command.as_bytes();
            let marks =
                bytes.len() > 5 && bytes[0] == b'\'' && bytes[2] == b',' && bytes[3] == b'\'';
            match command.get(5..).filter(|_| marks) {
                Some(after_marks) => after_marks.to_string(),
                None => before.to_string(),
            }
        })
}

// ----- Ex commands -----------------------------------------------------------

/// Checks the left-hand side of an abbreviation: it is one of vim's three
/// types.
fn check_lhs(lhs: &str, option: &str) -> Result<(), String> {
    let invalid = || "E474: Invalid argument".to_string();
    let mut chars = lhs.chars().rev();
    let last = chars.next().ok_or_else(invalid)?;
    if is_keyword(last, option) {
        // full-id or end-id: what is before the last character is all
        // keyword characters or all others
        let mut kinds = chars.map(|c| is_keyword(c, option));
        if let Some(first) = kinds.next() {
            if kinds.any(|kind| kind != first) {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

fn listed(abbreviation: &Abbreviation) -> String {
    format!(
        "{:<3}{:<12} {}{}",
        abbreviation.modes.letters(),
        abbreviation.lhs,
        if abbreviation.noremap { "* " } else { "  " },
        abbreviation.rhs_text
    )
}

/// `:ab`, `:iab`, `:cab` and their `norea` forms. With no right-hand side
/// the abbreviations that begin with the argument are listed: the text to
/// show is returned.
pub fn abbreviate(
    editor: &mut Editor,
    modes: Modes,
    noremap: bool,
    args: &str,
) -> Result<Option<String>, String> {
    let args = args.trim_start();
    let (lhs, rhs) = match args.split_once([' ', '\t']) {
        Some((lhs, rhs)) => (lhs, rhs.trim_start()),
        None => (args, ""),
    };
    if rhs.is_empty() {
        let found: Vec<String> = editor
            .mappings
            .abbreviations(modes)
            .filter(|abbreviation| abbreviation.lhs.starts_with(lhs))
            .map(listed)
            .collect();
        return Ok(Some(if found.is_empty() {
            "No abbreviation found".to_string()
        } else {
            found.join("  ")
        }));
    }
    check_lhs(lhs, &keyword_option(editor))?;
    let rhs_keys = mapping::parse_rhs(rhs, &editor.mappings.leader)?;
    editor.mappings.abbreviate(Abbreviation {
        modes,
        lhs: lhs.to_string(),
        rhs: rhs_keys,
        noremap,
        rhs_text: rhs.to_string(),
    });
    Ok(None)
}

/// `:una`, `:iuna` and `:cuna`: removes the abbreviation `args` names, or,
/// if there is none, the ones that expand to it.
pub fn unabbreviate(editor: &mut Editor, modes: Modes, args: &str) -> Result<(), String> {
    let name = args.trim();
    if name.is_empty() {
        return Err("E474: Invalid argument".into());
    }
    let mappings = &mut editor.mappings;
    if mappings.unabbreviate(modes, |abbreviation| abbreviation.lhs == name)
        || mappings.unabbreviate(modes, |abbreviation| abbreviation.rhs_text == name)
    {
        Ok(())
    } else {
        Err("E24: No such abbreviation".into())
    }
}

/// `:abc`, `:iabc` and `:cabc`.
pub fn clear(editor: &mut Editor, modes: Modes) {
    editor.mappings.unabbreviate(modes, |_| true);
}
