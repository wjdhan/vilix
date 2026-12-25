//! Digraphs and literal input, of family `replace` (ticket 13): a character
//! typed specially, after `CTRL-K` as the two characters of a digraph, or
//! after `CTRL-V` as it is or by its value.
//!
//! The [`Reader`] is the one mechanism for both. It reads keys until it has
//! the character and knows nothing of where the character goes: Insert mode
//! types it, `r`, `f` and `t` take it as their argument, and the command
//! line can read it in the same way.

use helix_view::{
    digraphs::Digraphs,
    editor::InfoLanguage,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
};

use super::{keys, Bindings, Command, Cx};
use crate::guidance::{self, Label};

/// Registers the bindings of this module.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.insert("<C-k>", Command::new(|cx| start(cx, Reader::digraph())));
    for keys in ["<C-v>", "<C-q>"] {
        bindings.insert(keys, Command::new(|cx| start(cx, Reader::literal(true))));
    }
    for keys in ["<C-S-v>", "<C-S-q>"] {
        bindings.insert(keys, Command::new(|cx| start(cx, Reader::literal(false))));
    }
}

/// A key of Insert mode starts `reader`. The key is no part of what was
/// typed: what the reader reads will be.
fn start(cx: &mut Cx, reader: Reader) {
    super::insert::unrecord(cx);
    cx.state.pending.special = Some(reader);
}

/// `CTRL-SHIFT-V` and `CTRL-SHIFT-Q` as the keys they are outside Insert
/// mode: `CTRL-V` and `CTRL-Q`. Any other key is itself.
pub(super) fn without_shift(mut key: KeyEvent) -> KeyEvent {
    if key.modifiers == KeyModifiers::CONTROL | KeyModifiers::SHIFT
        && matches!(key.code, KeyCode::Char('v' | 'q'))
    {
        key.modifiers = KeyModifiers::CONTROL;
    }
    key
}

/// What a [`Reader`] made of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// The character is not complete: the next key is the reader's too.
    More,
    /// The character that was typed. A line feed stands for the character
    /// NUL, as it does in the text of a Register.
    Char {
        c: char,
        /// The key that ended a number and is no part of it: it is still to
        /// be handled, as if it were typed now.
        unread: Option<KeyEvent>,
    },
    /// A key with no character form was typed: its name in key notation,
    /// which is inserted as text.
    Name {
        name: String,
        /// Whether the name stands where a character would: `false` for
        /// the key typed right after `CTRL-K`, which is no digraph at all.
        verbatim: bool,
    },
    /// `<Esc>` gave the digraph up.
    Cancelled,
}

/// The number typed after `CTRL-V`.
#[derive(Debug, Clone, Copy, Default)]
struct Number {
    value: u32,
    /// How many digits were typed.
    digits: u8,
    /// `x` was typed: two hexadecimal digits.
    hex: bool,
    /// `o` was typed: three octal digits.
    octal: bool,
    /// `u` or `U` was typed: this many hexadecimal digits.
    unicode: Option<u8>,
}

impl Number {
    /// Whether `c` begins or continues a number.
    fn takes(&self, c: char) -> bool {
        matches!(c, 'x' | 'X' | 'o' | 'O' | 'u' | 'U') || c.is_digit(self.radix())
    }

    fn radix(&self) -> u32 {
        if self.hex || self.unicode.is_some() {
            16
        } else if self.octal {
            8
        } else {
            10
        }
    }

    /// Takes `c` into the number. The letters choose how the digits are
    /// read from then on, wherever they are typed.
    fn push(&mut self, c: char) {
        match c {
            'x' | 'X' => self.hex = true,
            'o' | 'O' => self.octal = true,
            'u' => self.unicode = Some(4),
            'U' => self.unicode = Some(8),
            _ => {
                let digit = c.to_digit(self.radix()).unwrap_or(0);
                self.value = self
                    .value
                    .saturating_mul(self.radix())
                    .saturating_add(digit);
                self.digits += 1;
                if self.unicode.is_none() {
                    self.value = self.value.min(255);
                }
            }
        }
    }

    fn is_complete(&self) -> bool {
        let most = match self.unicode {
            _ if self.hex => 2,
            Some(most) => most,
            None => 3,
        };
        self.digits >= most
    }

    /// The character of the value. There is none for a value that is no
    /// Unicode scalar value: the replacement character stands for it.
    fn char(&self) -> char {
        match self.value {
            0 | 10 => '\n',
            value => char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    /// After `CTRL-V`. With `ctrl`, CTRL with a key is its control
    /// character; without (`CTRL-SHIFT-V`) it is a key with a name.
    Literal { ctrl: bool, number: Number },
    /// After `CTRL-K`, with the first character of the digraph once typed.
    Digraph { first: Option<char> },
}

/// Reads one character typed specially: give it every key until it returns
/// something else than [`Read::More`].
#[derive(Debug, Clone, Copy)]
pub struct Reader {
    kind: Kind,
}

impl Reader {
    /// The reader of what follows `CTRL-V` (`ctrl`) or `CTRL-SHIFT-V`.
    pub fn literal(ctrl: bool) -> Self {
        Reader {
            kind: Kind::Literal {
                ctrl,
                number: Number::default(),
            },
        }
    }

    /// The reader of what follows `CTRL-K`.
    pub fn digraph() -> Self {
        Reader {
            kind: Kind::Digraph { first: None },
        }
    }

    /// The reader `key` starts: `CTRL-K`, and with `literal` also `CTRL-V`,
    /// `CTRL-Q` and the two with SHIFT.
    pub fn started_by(key: KeyEvent, literal: bool) -> Option<Self> {
        let KeyCode::Char(c) = key.code else {
            return None;
        };
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if !key.modifiers.contains(KeyModifiers::CONTROL)
            || !(key.modifiers - KeyModifiers::SHIFT - KeyModifiers::CONTROL).is_empty()
        {
            return None;
        }
        match c.to_ascii_lowercase() {
            'k' if !shift => Some(Self::digraph()),
            'v' | 'q' if literal => Some(Self::literal(!shift)),
            _ => None,
        }
    }

    /// Project only an unfinished raw argument, on a private reader. A
    /// completed character belongs to its command, which discovery never runs.
    pub(crate) fn pending_hint(
        keys: &[KeyEvent],
        literal: bool,
        editor: &helix_view::Editor,
    ) -> Option<(&'static str, &'static str)> {
        let (first, rest) = keys.split_first()?;
        let mut reader = Self::started_by(*first, literal)?;
        for &key in rest {
            if !matches!(reader.feed(key, &editor.digraphs), Read::More) {
                return None;
            }
        }
        Some(reader.hint_row(editor.config().info_language))
    }

    /// The next input accepted at this point, without echoing typed characters.
    pub(crate) fn hint(&self, language: InfoLanguage) -> helix_view::info::Info {
        helix_view::info::Info::new(
            guidance::CHARACTER_INPUT.get(language),
            &[self.hint_row(language)],
        )
    }

    fn hint_row(&self, language: InfoLanguage) -> (&'static str, &'static str) {
        let (key, doc) = match self.kind {
            Kind::Digraph { first } => (
                guidance::CHARACTER.get(language),
                if first.is_none() {
                    Label::new("First digraph character", "다이그래프 첫 번째 글자")
                } else {
                    Label::new("Second digraph character", "다이그래프 두 번째 글자")
                },
            ),
            Kind::Literal { number, .. } => match number.radix() {
                16 => (
                    "0-9 a-f A-F",
                    Label::new("Hexadecimal digit", "16진수 한 자리"),
                ),
                8 => ("0-7", Label::new("Octal digit", "8진수 한 자리")),
                _ if number.digits != 0 => ("0-9", Label::new("Decimal digit", "10진수 한 자리")),
                _ => (
                    Label::new("key or number", "키 또는 숫자").get(language),
                    Label::new(
                        "Literal character (decimal, x/o/u/U)",
                        "글자 그대로 입력(10진수, x/o/u/U)",
                    ),
                ),
            },
        };
        (key, doc.get(language))
    }

    /// Whether the reader was started by `CTRL-K`.
    pub fn is_digraph(&self) -> bool {
        matches!(self.kind, Kind::Digraph { .. })
    }

    /// Takes the next key.
    pub fn feed(&mut self, key: KeyEvent, digraphs: &Digraphs) -> Read {
        match &mut self.kind {
            Kind::Literal { ctrl, number } => {
                let plain = match (key.code, key.modifiers) {
                    (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) => Some(c),
                    _ => None,
                };
                if let Some(c) = plain.filter(|&c| number.takes(c)) {
                    number.push(c);
                    return if number.is_complete() {
                        Read::Char {
                            c: number.char(),
                            unread: None,
                        }
                    } else {
                        Read::More
                    };
                }
                if number.digits > 0 {
                    return Read::Char {
                        c: number.char(),
                        unread: Some(key),
                    };
                }
                match char_of(key, *ctrl) {
                    Some(c) => Read::Char { c, unread: None },
                    None => Read::Name {
                        name: keys::name(&key),
                        verbatim: true,
                    },
                }
            }
            Kind::Digraph { first } => match (char_of(key, true), *first) {
                (Some('\x1b'), _) => Read::Cancelled,
                (None, typed) => Read::Name {
                    name: keys::name(&key),
                    verbatim: typed.is_some(),
                },
                (Some(c), None) => {
                    *first = Some(c);
                    Read::More
                }
                (Some(c), Some(first)) => Read::Char {
                    c: digraphs.get(first, c),
                    unread: None,
                },
            },
        }
    }
}

/// The character a key is when it is typed literally, if it has one. With
/// `ctrl`, CTRL with a key is its control character.
fn char_of(key: KeyEvent, ctrl: bool) -> Option<char> {
    match (key.code, key.modifiers) {
        (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) => Some(c),
        (KeyCode::Enter, KeyModifiers::NONE) => Some('\r'),
        (KeyCode::Tab, KeyModifiers::NONE) => Some('\t'),
        (KeyCode::Esc, KeyModifiers::NONE) => Some('\x1b'),
        (KeyCode::Char(c), KeyModifiers::CONTROL) if ctrl => match c.to_ascii_uppercase() {
            // the line feed, which stands for NUL
            'J' | '@' => Some('\n'),
            '?' => Some('\x7f'),
            c @ ('A'..='Z' | '[' | '\\' | ']' | '^' | '_') => Some(char::from(c as u8 & 0x1f)),
            _ => None,
        },
        _ => None,
    }
}

/// What Insert mode does with what a reader read, as a `digraph` or not.
pub(super) fn typed(cx: &mut Cx, read: &Read, digraph: bool) {
    use super::insert::{special, Special};
    match read {
        Read::More | Read::Cancelled => {}
        Read::Char { c, .. } if digraph => special(cx, &c.to_string(), Special::Verbatim),
        Read::Char { c, .. } => special(cx, &c.to_string(), Special::Literal),
        Read::Name {
            name,
            verbatim: true,
        } => special(cx, name, Special::Verbatim),
        Read::Name { name, .. } => special(cx, name, Special::Text),
    }
}

/// The Ex command `:digraphs`.
pub mod ex {
    use helix_core::{
        command_line::Args,
        unicode::width::{UnicodeWidthChar, UnicodeWidthStr},
    };
    use helix_view::{digraphs::Digraphs, editor::InfoLanguage, info::Info};

    use crate::{compositor, guidance::Label, ui::PromptEvent};

    /// How wide the listing of one digraph is.
    const COLUMN: usize = 13;

    /// A character as the listing shows it, and how wide that is.
    fn shown(c: char) -> (String, usize) {
        match c as u32 {
            // the line feed stands for NUL
            10 => ("^@".into(), 2),
            code @ 0..=31 => (format!("^{}", char::from(code as u8 + 0x40)), 2),
            127 => ("^?".into(), 2),
            code @ 128..=159 => (format!("<{code:02x}>"), 4),
            _ => (c.to_string(), c.width().unwrap_or(0).max(1)),
        }
    }

    /// Where `:digraphs!` puts its headers: before the first digraph of a
    /// character from this one on.
    const HEADERS: [(u32, Label); 26] = [
        (0xa1, Label::new("Latin supplement", "라틴 문자 보충")),
        (
            0x386,
            Label::new("Greek and Coptic", "그리스 문자와 콥트 문자"),
        ),
        (0x401, Label::new("Cyrillic", "키릴 문자")),
        (0x5d0, Label::new("Hebrew", "히브리 문자")),
        (0x60c, Label::new("Arabic", "아랍 문자")),
        (0x1e02, Label::new("Latin extended", "라틴 문자 확장")),
        (0x1f00, Label::new("Greek extended", "그리스 문자 확장")),
        (0x2002, Label::new("Punctuation", "문장 부호")),
        (
            0x2070,
            Label::new("Super- and subscripts", "위 첨자와 아래 첨자"),
        ),
        (0x20a4, Label::new("Currency", "통화 기호")),
        (0x2103, Label::new("Other", "기타")),
        (0x2160, Label::new("Roman numbers", "로마 숫자")),
        (0x2190, Label::new("Arrows", "화살표")),
        (0x2200, Label::new("Mathematical operators", "수학 연산자")),
        (0x2302, Label::new("Technical", "기술 기호")),
        (0x2423, Label::new("Other", "기타")),
        (0x2500, Label::new("Box drawing", "괘선 문자")),
        (0x2580, Label::new("Block elements", "블록 요소")),
        (0x25a0, Label::new("Geometric shapes", "기하 도형")),
        (0x2605, Label::new("Symbols", "기호")),
        (0x2713, Label::new("Dingbats", "장식 기호")),
        (
            0x3000,
            Label::new("CJK symbols and punctuation", "한중일 기호와 문장 부호"),
        ),
        (0x3041, Label::new("Hiragana", "히라가나")),
        (0x30a1, Label::new("Katakana", "가타카나")),
        (0x3105, Label::new("Bopomofo", "주음부호")),
        (0x3220, Label::new("Other", "기타")),
    ];

    /// The listing of `:digraphs` in lines `width` wide: for each digraph
    /// its two characters, the character it types and the value of that in
    /// decimal. With `headers`, a line that names the kind of characters
    /// goes before each group of them.
    fn listing(digraphs: &Digraphs, width: usize, headers: bool, language: InfoLanguage) -> String {
        let mut out = String::new();
        let mut line_width = 0;
        let mut header = 0;
        for (first, second, c) in digraphs.iter() {
            let mut title = None;
            while headers
                && HEADERS
                    .get(header)
                    .is_some_and(|(from, _)| c as u32 >= *from)
            {
                title = Some(HEADERS[header].1);
                header += 1;
            }
            if let Some(title) = title {
                if line_width > 0 {
                    out.push('\n');
                }
                out.push_str(title.get(language));
                out.push('\n');
                line_width = 0;
            }
            let (shown, shown_width) = shown(c);
            let pad = 2usize.saturating_sub(shown_width);
            let entry = format!("{first}{second} {shown}{:pad$} {:>3}", "", c as u32);
            let entry_width = entry.width();
            if line_width > 0 {
                // Leave at least one space, even when wide keys fill a column.
                let gap = COLUMN - line_width % COLUMN;
                if line_width + gap + COLUMN.max(entry_width) > width {
                    out.push('\n');
                    line_width = 0;
                } else {
                    out.extend(std::iter::repeat_n(' ', gap));
                    line_width += gap;
                }
            }
            out.push_str(&entry);
            line_width += entry_width;
        }
        out
    }

    /// Defines the digraphs of `args`: `{char1}{char2} {number}` any number
    /// of times.
    fn define(digraphs: &mut Digraphs, args: &str) -> Result<(), String> {
        let mut rest = args.trim_start();
        while !rest.is_empty() {
            let mut chars = rest.chars();
            let (Some(first), Some(second)) = (chars.next(), chars.next()) else {
                return Err(format!(
                    "E1214: Digraph must be just two characters: {rest}"
                ));
            };
            if first == '\x1b' || second == '\x1b' {
                return Err("E104: Escape not allowed in digraph".into());
            }
            let number = chars.as_str().trim_start();
            let end = number
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(number.len());
            if end == 0 {
                return Err("E39: Number expected".into());
            }
            let c = number[..end]
                .parse()
                .ok()
                .and_then(char::from_u32)
                .unwrap_or(char::REPLACEMENT_CHARACTER);
            digraphs.define(first, second, if c == '\0' { '\n' } else { c });
            rest = number[end..].trim_start();
        }
        Ok(())
    }

    fn run(cx: &mut compositor::Context, args: Args, event: PromptEvent, headers: bool) {
        if event != PromptEvent::Validate {
            return;
        }
        let args = args.first().unwrap_or_default();
        if !args.trim().is_empty() {
            if let Err(error) = define(&mut cx.editor.digraphs, args) {
                cx.editor.set_error(error);
            }
            return;
        }
        let width = usize::from(cx.editor.tree.area().width.saturating_sub(4));
        let language = cx.editor.config().info_language;
        let listing = listing(&cx.editor.digraphs, width, headers, language);
        let lines: Vec<(&str, &str)> = listing.lines().map(|line| (line, "")).collect();
        let title = Label::new("Digraphs", "다이그래프").get(language);
        cx.editor.show_output(Info::new(title, &lines));
    }

    /// `:digraphs`: lists the digraphs, or with arguments defines some.
    pub fn digraphs(
        cx: &mut compositor::Context,
        args: Args,
        event: PromptEvent,
    ) -> anyhow::Result<()> {
        run(cx, args, event, false);
        Ok(())
    }

    /// `:digraphs!`: as `:digraphs`, the listing with headers.
    pub fn digraphs_bang(
        cx: &mut compositor::Context,
        args: Args,
        event: PromptEvent,
    ) -> anyhow::Result<()> {
        run(cx, args, event, true);
        Ok(())
    }
}
