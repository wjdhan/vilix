//! Keys in vim key notation: `<Esc>`, `<CR>`, `<C-r>`, `<lt>` for `<`.

use helix_view::{
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
};

/// Canonical form of a terminal event handed to the editor's raw key reader.
pub(crate) fn canonicalize(key: &mut KeyEvent) {
    if let KeyEvent {
        code: KeyCode::Char(c),
        modifiers,
    } = key
    {
        // CTRL-SHIFT-V and CTRL-SHIFT-Q are keys of their own: Insert mode
        // tells them from CTRL-V and CTRL-Q.
        if *modifiers == KeyModifiers::CONTROL | KeyModifiers::SHIFT
            && matches!(c.to_ascii_lowercase(), 'v' | 'q')
        {
            *c = c.to_ascii_lowercase();
            return;
        }
        // Enhanced keyboards can distinguish shifted +/- (page commands)
        // from literal +/- (line motions).
        if !matches!(key.code, KeyCode::Char('+' | '-' | '\n')) {
            key.modifiers.remove(KeyModifiers::SHIFT)
        }
    }
}

/// The key a name inside `<…>` stands for, in vim key notation.
fn named_key(name: &str) -> Option<KeyCode> {
    let code = match name.to_ascii_lowercase().as_str() {
        "esc" => KeyCode::Esc,
        "nl" => KeyCode::Char('\n'),
        "cr" | "return" | "enter" => KeyCode::Enter,
        "bs" => KeyCode::Backspace,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        "lt" => KeyCode::Char('<'),
        "gt" => KeyCode::Char('>'),
        "bar" => KeyCode::Char('|'),
        "bslash" => KeyCode::Char('\\'),
        "del" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "undo" => KeyCode::Undo,
        "help" => KeyCode::Help,
        function => {
            let number: u8 = function.strip_prefix('f')?.parse().ok()?;
            (1..=12).contains(&number).then_some(KeyCode::F(number))?
        }
    };
    Some(code)
}

/// The key `<…>` stands for, if `inner` is key notation: a key name or a
/// single character, after any of the modifiers `C-`, `S-`, `M-` and `A-`.
fn special_key(inner: &str) -> Option<KeyEvent> {
    if inner.eq_ignore_ascii_case("nl") {
        return Some(KeyEvent {
            code: KeyCode::Char('j'),
            modifiers: KeyModifiers::CONTROL,
        });
    }
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = inner;
    loop {
        let mut chars = rest.chars();
        let (modifier, dash) = (chars.next()?, chars.next());
        // `<C-->` is CTRL with `-`: a modifier needs a key after its dash
        if dash != Some('-') || chars.as_str().is_empty() {
            break;
        }
        modifiers |= match modifier.to_ascii_lowercase() {
            'c' => KeyModifiers::CONTROL,
            's' => KeyModifiers::SHIFT,
            'm' | 'a' => KeyModifiers::ALT,
            _ => return None,
        };
        rest = chars.as_str();
    }

    let mut chars = rest.chars();
    let code = match (chars.next()?, chars.next()) {
        // a single character needs a modifier: `<x>` is three keys
        (single, None) if !modifiers.is_empty() => {
            // CTRL does not tell `v` from `V`
            if modifiers.contains(KeyModifiers::CONTROL) {
                KeyCode::Char(single.to_ascii_lowercase())
            } else {
                KeyCode::Char(single)
            }
        }
        (_, None) => return None,
        _ => named_key(rest)?,
    };
    Some(KeyEvent { code, modifiers })
}

/// Reads keys written in vim key notation. A `<` that does not start a key
/// name is itself a key, as in `<<`.
pub fn parse(keys: &str) -> Vec<KeyEvent> {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let special = rest[1..]
                .find('>')
                .and_then(|end| Some((special_key(&rest[1..=end])?, end)));
            if let Some((key, end)) = special {
                out.push(key);
                rest = &rest[end + 2..];
                continue;
            }
        }
        out.push(KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::NONE,
        });
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Writes a key as the pending-key display shows it: a character as itself,
/// a control character as `^R`, any other key by its name.
pub fn display(key: &KeyEvent) -> String {
    match (key.code, key.modifiers) {
        (KeyCode::Char(c), KeyModifiers::NONE) => c.to_string(),
        (KeyCode::Char(c), KeyModifiers::CONTROL) => format!("^{}", c.to_ascii_uppercase()),
        _ => format!("<{key}>"),
    }
}

/// The name of a key in vim key notation, as `<C-Left>`: what is inserted
/// for a key with no character form that is typed literally.
pub fn name(key: &KeyEvent) -> String {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let name = match key.code {
        KeyCode::Backspace => "BS".into(),
        KeyCode::Enter => "CR".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::Delete => "Del".into(),
        KeyCode::Insert => "Insert".into(),
        KeyCode::Up => "Up".into(),
        KeyCode::Down => "Down".into(),
        KeyCode::Left => "Left".into(),
        KeyCode::Right => "Right".into(),
        KeyCode::Home => "Home".into(),
        KeyCode::End => "End".into(),
        KeyCode::PageUp => "PageUp".into(),
        KeyCode::PageDown => "PageDown".into(),
        KeyCode::Undo => "Undo".into(),
        KeyCode::Help => "Help".into(),
        KeyCode::F(number) => format!("F{number}"),
        KeyCode::Char(' ') => "Space".into(),
        KeyCode::Char('<') => "lt".into(),
        // CTRL does not tell `a` from `A`
        KeyCode::Char(c) if control => c.to_ascii_uppercase().to_string(),
        KeyCode::Char(c) => c.to_string(),
        code => format!("{code:?}"),
    };
    let mut out = String::from("<");
    for (modifier, prefix) in [
        (KeyModifiers::ALT, "M-"),
        (KeyModifiers::CONTROL, "C-"),
        (KeyModifiers::SHIFT, "S-"),
    ] {
        if key.modifiers.contains(modifier) {
            out.push_str(prefix);
        }
    }
    out + name.as_str() + ">"
}
