//! Vim pattern syntax on the Rust regex engine (ADR 0003).
//!
//! [`translate`] turns a Vim pattern into a pattern for the regex engine the
//! editor already uses, or into an error naming the construct that engine
//! cannot express. [`Replacement`] expands a Vim substitute string for a match.
//!
//! Two things a caller has to know about a [`Translation`]:
//!
//! * `\zs` and `\ze` become empty capture groups, and a Vim group `\(` is not
//!   necessarily the capture group with the same number. Read matches through
//!   [`Translation::submatch`], which hides both.
//! * The pattern carries its own flags (`(?i)`, multi-line anchors), so it is
//!   compiled with the engine's default configuration.
//!
//! The translated pattern is searched for in the text of a document as it is
//! stored, line endings included. Vim's buffer has none: a pattern sees a
//! line end as `\n` whatever the file format. [`PatternOptions::crlf`] says
//! that the line endings of the text are carriage return and line feed.
//! A carriage return that is not part of a line ending is a character of
//! its line, as it is in vim: `.`, `\r`, a negated class and a negated
//! collection match it.

mod tagged;
pub(crate) use tagged::Matcher;

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

/// The options that change what a Vim pattern means.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PatternOptions<'a> {
    pub ignorecase: bool,
    /// Only has an effect together with `ignorecase`. The caller passes
    /// `false` for patterns that were not typed (`*`, `#`), as vim does.
    pub smartcase: bool,
    pub magic: bool,
    /// The last substitute string, which `~` matches literally.
    pub last_substitute: Option<&'a str>,
    /// The value of `iskeyword`, which `\k`, `\K` and `[:keyword:]` follow.
    /// `None` is the value of `nvim --clean`.
    pub iskeyword: Option<&'a str>,
    /// The lines of the text end with a carriage return and a line feed.
    pub crlf: bool,
    /// The text may hold characters of more than one code point: a letter
    /// with composing characters, an emoji sequence, a flag. One character
    /// of the pattern (`.`, a class, a collection) then matches the whole of
    /// such a character, and a letter of the pattern does not match a
    /// letter that composing characters follow. A text of ASCII only needs
    /// none of it, and the pattern stays the smaller one.
    pub composing: bool,
}

impl PatternOptions<'_> {
    /// The option values of `nvim --clean`.
    pub fn new() -> Self {
        Self {
            ignorecase: false,
            smartcase: false,
            magic: true,
            last_substitute: None,
            iskeyword: None,
            crlf: false,
            composing: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    /// A construct the regex engine cannot express. Holds the construct in
    /// its `magic` spelling, for example `\@<=`.
    Unsupported(String),
    /// A malformed pattern. Holds vim's message for it.
    Invalid(String),
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatternError::Unsupported(construct) => write!(f, "unsupported pattern: {construct}"),
            PatternError::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PatternError {}

fn unsupported<T>(construct: impl Into<String>) -> Result<T, PatternError> {
    Err(PatternError::Unsupported(construct.into()))
}

/// A carriage return that no line feed follows, in a text whose line
/// endings are carriage return and line feed: after it a line starts for
/// the engine, and between the two characters of a line ending none does.
const LONE_CR: &str = "\\r(?mR:^)";

fn invalid<T>(message: impl Into<String>) -> Result<T, PatternError> {
    Err(PatternError::Invalid(message.into()))
}

/// The Oracle's message for a multi, or another item that needs an atom
/// before it, where there is none.
fn misplaced(item: char) -> String {
    format!("E866: (NFA regexp) Misplaced {item}")
}

/// The Oracle's message for a character it does not know after `\@`, `\%`
/// or `\z`. At the end of the pattern it prints no character and no
/// closing quote; a character that is not ASCII is printed as its bytes.
fn unknown_operator(number: &str, after: char, c: Option<char>) -> String {
    let Some(c) = c else {
        return format!("{number}: (NFA) Unknown operator '\\{after}");
    };
    let shown = if c.is_ascii() {
        c.to_string()
    } else if (c as u32) < 0x100 {
        format!("<{:02x}>", c as u32)
    } else {
        c.to_string()
    };
    format!("{number}: (NFA) Unknown operator '\\{after}{shown}'")
}

/// A Vim pattern translated for the Rust regex engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    regex: String,
    /// Keyword class for the tagged rope, if an ordinary rope cannot express an assertion.
    tagged_keywords: Option<String>,
    /// Capture group index of each Vim group `\1`…`\9`.
    groups: Vec<usize>,
    /// Empty capture groups standing for `\zs`.
    match_starts: Vec<usize>,
    /// Empty capture groups standing for `\ze`.
    match_ends: Vec<usize>,
    /// What the character before a match has to be, and the keyword
    /// characters as the inside of a regex character class.
    start_check: Option<(Before, String)>,
    /// The capture group that is the match of the Vim pattern: 0, or the
    /// group after which the regex matches the character that follows, to
    /// see that it begins one.
    whole: usize,
}

/// The code points that go on a character: composing characters, the
/// joiner of an emoji sequence, and the vowels and finals of a Hangul
/// syllable written as its letters. As the inside of a character class.
const COMPOSING_SET: &str = r"\p{gcb=Extend}\p{gcb=SpacingMark}\x{200D}\p{gcb=V}\p{gcb=T}";
/// One of the two code points of a flag.
const FLAG_HALF: &str = r"\p{gcb=Regional_Indicator}";

/// What a character goes on with after its first code point: the code
/// points of [`COMPOSING_SET`], and an emoji joined to it.
fn composing() -> String {
    format!(r"(?:\x{{200D}}\p{{Extended_Pictographic}}|[{COMPOSING_SET}])*")
}

/// One character of the class `class` (see [`is_one_class`]): a character
/// of the text is its first code point and what composes with it, a flag
/// is two code points, and the class says what the first code point may
/// be. After a letter of the pattern, which is the first code point of a
/// character, it is the code points that compose with that letter.
fn composed(class: &str) -> String {
    let flag = narrowed(class, &format!("[{FLAG_HALF}]"));
    let first = narrowed(class, &format!("[^{COMPOSING_SET}]"));
    let rest = narrowed(class, &format!("[{COMPOSING_SET}]"));
    format!("(?:(?:{flag}{FLAG_HALF}|{first}){}|{rest}+)", composing())
}

/// What a pattern that begins with `\<` or `\>` asks of the character
/// before a match, where `iskeyword` is not the Oracle's own value and the
/// engine's word boundaries do not say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Before {
    /// `\>`: a keyword character.
    Keyword,
    /// `\<`: no keyword character; the start of a line will do.
    NoKeyword,
}

impl Translation {
    /// The pattern in engine syntax. Use `matcher` to compile it for a rope:
    /// custom word assertions may require the tagged view of the input.
    pub fn regex(&self) -> &str {
        &self.regex
    }

    /// Whether a match of [`Self::regex`] is one of the Vim pattern only
    /// if it begins where a character of the text begins
    /// ([`PatternOptions::composing`]). The regex cannot say it: the caller
    /// looks, and searches on if the match begins inside a character.
    pub fn starts_at_characters(&self) -> bool {
        self.whole != 0
    }

    /// What the character before a match of [`Self::regex`] has to be for
    /// the match to be one of the Vim pattern, with a pattern that matches
    /// one keyword character. The regex engine has no way to say it: the
    /// caller looks at the character and searches on if it is not that.
    pub fn start_check(&self) -> Option<(Before, String)> {
        let (before, class) = self.start_check.as_ref()?;
        Some((*before, format!("^[{class}]$")))
    }

    /// The range of Vim submatch `n` for one match of [`Self::regex`]: `0` is
    /// the whole match with `\zs` and `\ze` applied, `1`…`9` are the `\(\)`
    /// groups. `capture` returns the range of a capture group of that match.
    pub fn submatch(
        &self,
        n: usize,
        capture: impl Fn(usize) -> Option<Range<usize>>,
    ) -> Option<Range<usize>> {
        if n > 0 {
            return capture(*self.groups.get(n - 1)?);
        }
        let whole = capture(self.whole)?;
        // With several `\zs` or `\ze` vim uses the last one it passed: the
        // rightmost one, and among those at one place the last in the pattern.
        let last = |markers: &[usize]| {
            let passed = markers.iter().filter_map(|&g| Some((capture(g)?.start, g)));
            passed.max()
        };
        let start = last(&self.match_starts);
        // A `\ze` passed before the start does not end the match.
        let end = last(&self.match_ends).filter(|&end| start.is_none_or(|start| start < end));
        let start = start.map_or(whole.start, |(position, _)| position);
        let end = end.map_or(whole.end, |(position, _)| position);
        Some(start..end.max(start))
    }
}

/// The value of `iskeyword` under `nvim --clean`: with it the word
/// boundaries of the regex engine are those of the pattern.
const DEFAULT_ISKEYWORD: &str = "@,48-57,_,192-255";

/// Translates a Vim pattern into a pattern for the Rust regex engine.
pub fn translate(pattern: &str, options: &PatternOptions) -> Result<Translation, PatternError> {
    // When the left literal is already a prefix of the right literal, its
    // same-position assertion is redundant. Only reduce entire plain words:
    // a quantifier, capture or branch would need a separate proof.
    let pattern = pattern
        .split_once(r"\&")
        .and_then(|(left, right)| {
            let literal =
                |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            (literal(left) && literal(right) && right.starts_with(left)).then_some(right)
        })
        .unwrap_or(pattern);
    match translate_with(pattern, options, true)? {
        Some(translation) => Ok(translation),
        // Re-translate all assertions together, on the tagged rope.
        None => translate_with(pattern, options, false)
            .map(|translation| translation.expect("a translation that asks nothing of the caller")),
    }
}

/// [`translate`]; `start_checks` is whether a `\<` or `\>` that begins the
/// pattern may leave the character before the match to the caller. `None`
/// if any assertion needs the tagged rope or the alternatives disagree.
fn translate_with(
    pattern: &str,
    options: &PatternOptions,
    start_checks: bool,
) -> Result<Option<Translation>, PatternError> {
    let custom = options
        .iskeyword
        .filter(|value| *value != DEFAULT_ISKEYWORD);
    let mut parser = Parser {
        chars: pattern.chars().collect(),
        pos: 0,
        magic: if options.magic {
            Mode::Magic
        } else {
            Mode::NoMagic
        },
        last_substitute: options.last_substitute,
        keyword: options.iskeyword.map(|value| {
            let table = keyword_table(value);
            [true, false].map(|digits| keyword_class(&table, digits))
        }),
        crlf: options.crlf,
        prev: Prev::Start,
        captures: usize::from(options.composing),
        composing: options.composing,
        groups: Vec::new(),
        match_starts: Vec::new(),
        match_ends: Vec::new(),
        ignore_case: false,
        match_case: false,
        last_class: None,
        needs_tags: false,
        boundaries: custom.filter(|_| start_checks).map(|value| {
            (
                keyword_class(&keyword_table(value), true),
                std::cell::OnceCell::new(),
            )
        }),
        // a literal character may match in its other case
        any_case: options.ignorecase || pattern.contains("\\c"),
        depth: 0,
        behind: Behind::Start,
        narrow_next: None,
        start_checks,
        branch_check: None,
        branch_checks: Vec::new(),
    };
    let body = parser.alternation()?;
    if parser.pos < parser.chars.len() {
        // `alternation` only stops early at a closing parenthesis.
        return invalid(format!("E55: Unmatched {}", parser.spelled(")")));
    }
    let first = parser.branch_checks.first().copied().flatten();
    if parser.needs_tags || parser.branch_checks.iter().any(|check| *check != first) {
        return Ok(None);
    }
    let start_check = first.and_then(|before| {
        let (class, _) = parser.boundaries.as_ref()?;
        Some((before, class.clone()))
    });

    // `\c` wins over `\C`, and both win over the options.
    let ignore_case = parser.ignore_case
        || (!parser.match_case
            && options.ignorecase
            && !(options.smartcase && has_uppercase(pattern)));
    // A match ends where a character ends: a letter of the pattern does
    // not match a letter of the text that a composing character follows.
    let case = if ignore_case { "(?i)" } else { "" };
    let regex = if options.composing {
        format!("{case}({body})(?:[^{COMPOSING_SET}]|\\z)")
    } else {
        format!("{case}{body}")
    };
    Ok(Some(Translation {
        tagged_keywords: (!start_checks).then(|| parser.keyword.unwrap()[0].clone()),
        regex,
        groups: parser.groups,
        match_starts: parser.match_starts,
        match_ends: parser.match_ends,
        start_check,
        whole: usize::from(options.composing),
    }))
}

/// Whether `smartcase` sees an uppercase letter. Like vim it skips what
/// follows a backslash, so `\S` does not count.
fn has_uppercase(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if matches!(chars.next(), Some('_' | '%')) {
                chars.next();
            }
        } else if c.is_uppercase() {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// `\V`
    VeryNoMagic,
    /// `\M`
    NoMagic,
    /// `\m`
    Magic,
    /// `\v`
    VeryMagic,
}

/// One pattern item with the magic mode resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    /// The character itself.
    Literal(char),
    /// The meaning that `\c` has under `magic`, except for `. * [ ~ ^ $`,
    /// which stand for their unescaped meaning.
    Special(char),
}

/// What came before the current item, for the items whose meaning depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prev {
    /// Start of the pattern, of a group or of an alternative.
    Start,
    /// A `^` anchor.
    Caret,
    /// `\n`
    Newline,
    Atom,
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    magic: Mode,
    last_substitute: Option<&'a str>,
    /// The keyword characters of a value of `iskeyword`, as text for the
    /// inside of a regex character class: all of them, and those that are
    /// not digits.
    keyword: Option<[String; 2]>,
    crlf: bool,
    prev: Prev,
    /// Capture groups emitted so far.
    captures: usize,
    groups: Vec<usize>,
    match_starts: Vec<usize>,
    match_ends: Vec<usize>,
    /// `\c` was seen.
    ignore_case: bool,
    /// `\C` was seen.
    match_case: bool,
    /// The class of the atom written last, if it is one character of a
    /// class (see [`is_one_class`]).
    last_class: Option<String>,
    /// [`PatternOptions::composing`]: such an atom is written as
    /// [`composed`].
    composing: bool,
    /// With a value of `iskeyword` that is not the Oracle's own: the
    /// keyword characters as the inside of a character class, and a test
    /// for one character. `\<` and `\>` are then written without the
    /// word boundaries of the engine, where the pattern allows it.
    boundaries: Option<(String, std::cell::OnceCell<Option<regex::Regex>>)>,
    /// A letter of the pattern may match in either case.
    any_case: bool,
    /// How many groups the parser is in.
    depth: usize,
    /// What the pattern has before the next item.
    behind: Behind,
    /// The next item is one character of a class, and a `\<` or `\>`
    /// before it wants that character to be a keyword character (`true`)
    /// or to be none.
    narrow_next: Option<bool>,
    /// A `\<` or `\>` that begins an alternative of the pattern may leave
    /// the character before the match to the caller.
    start_checks: bool,
    needs_tags: bool,
    /// What the alternative being read leaves to the caller.
    branch_check: Option<Before>,
    /// The same for each alternative of the pattern that was read.
    branch_checks: Vec<Option<Before>>,
}

/// What a pattern has before an item, as far as a word boundary can use it.
#[derive(Debug, Clone, PartialEq)]
enum Behind {
    /// Nothing: the alternative starts here.
    Start,
    /// The start of a line.
    Caret,
    /// One character, written as itself.
    Literal(char),
    /// Characters of one class, written from byte `from` of the output:
    /// `lead` if a `\<` or `\>` narrowed the first of them, then the class
    /// itself, once or (`many`) any number of times.
    Class {
        from: usize,
        lead: Option<String>,
        class: String,
        many: bool,
    },
    Other,
}

/// The characters of the class `class` (see [`is_one_class`]) that are also
/// in the bracketed class `set`.
fn narrowed(class: &str, set: &str) -> String {
    match class
        .strip_prefix("(?-i:")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(inner) => format!("(?-i:[{inner}&&{set}])"),
        None => format!("[{class}&&{set}]"),
    }
}

/// Whether `written` is one character class in brackets and nothing else,
/// or such a class that keeps its case.
fn is_one_class(written: &str) -> bool {
    let written = written
        .strip_prefix("(?-i:")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(written);
    let mut depth = 0;
    let mut chars = written.char_indices();
    if !written.starts_with('[') {
        return false;
    }
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1 == written.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// A pattern that matches nothing.
const NEVER: &str = r"[^\s\S]";

const MULTIS: [char; 5] = ['*', '+', '=', '?', '{'];

impl Parser<'_> {
    fn is_special_unescaped(&self, c: char) -> bool {
        match self.magic {
            Mode::VeryMagic => c.is_ascii() && !c.is_ascii_alphanumeric() && c != '_',
            Mode::Magic => matches!(c, '.' | '*' | '[' | '~' | '^' | '$'),
            Mode::NoMagic => matches!(c, '^' | '$'),
            Mode::VeryNoMagic => false,
        }
    }

    fn next_token(&mut self) -> Option<Token> {
        let c = self.next_char()?;
        if c != '\\' {
            return Some(if self.is_special_unescaped(c) {
                Token::Special(c)
            } else {
                Token::Literal(c)
            });
        }
        // A backslash swaps the two meanings; at the end of the pattern it
        // matches itself.
        Some(match self.next_char() {
            None => Token::Literal('\\'),
            Some(c) if self.is_special_unescaped(c) => Token::Literal(c),
            Some(c) => Token::Special(c),
        })
    }

    fn peek_token(&mut self) -> Option<Token> {
        let pos = self.pos;
        let token = self.next_token();
        self.pos = pos;
        token
    }

    fn peek_char(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next_char(&mut self) -> Option<char> {
        let c = self.peek_char()?;
        self.pos += 1;
        Some(c)
    }

    /// An item as the pattern spells it: with a backslash, but without
    /// one after `\v`.
    fn spelled(&self, item: &str) -> String {
        if self.magic == Mode::VeryMagic {
            item.to_string()
        } else {
            format!("\\{item}")
        }
    }

    /// Whether the multi `*` is written without a backslash.
    fn star_is_unescaped(&self) -> bool {
        matches!(self.magic, Mode::Magic | Mode::VeryMagic)
    }

    /// Whether the next item, flags aside, ends a line, an alternative, a
    /// group or the pattern.
    fn at_end_of_branch(&mut self) -> bool {
        let saved = (self.pos, self.magic, self.ignore_case, self.match_case);
        self.skip_flag_items();
        let next = self.peek_token();
        (self.pos, self.magic, self.ignore_case, self.match_case) = saved;
        matches!(next, None | Some(Token::Special('|' | '&' | ')' | 'n')))
    }

    /// Consumes the items that match nothing and only change how the rest is
    /// read. After one of them a star no longer follows the `^` before it.
    fn skip_flags(&mut self) {
        let start = self.pos;
        self.skip_flag_items();
        if self.pos > start && self.prev == Prev::Caret {
            self.prev = Prev::Atom;
        }
    }

    fn skip_flag_items(&mut self) {
        while let Some(Token::Special(c)) = self.peek_token() {
            match c {
                'v' => self.magic = Mode::VeryMagic,
                'm' => self.magic = Mode::Magic,
                'M' => self.magic = Mode::NoMagic,
                'V' => self.magic = Mode::VeryNoMagic,
                'c' => self.ignore_case = true,
                'C' => self.match_case = true,
                // `\Z` ignores differences in combining characters; without
                // it the pattern still matches text typed the same way.
                'Z' => {}
                _ => return,
            }
            self.next_token();
        }
    }

    /// Alternatives separated by `\|`, up to the end of the pattern or a
    /// closing parenthesis, which is left unconsumed.
    fn alternation(&mut self) -> Result<String, PatternError> {
        let mut out = String::new();
        loop {
            self.prev = Prev::Start;
            self.behind = Behind::Start;
            self.branch_check = None;
            self.concat(&mut out)?;
            if self.depth == 0 {
                self.branch_checks.push(self.branch_check.take());
            }
            match self.peek_token() {
                Some(Token::Special('|')) => {
                    self.next_token();
                    out.push('|');
                }
                Some(Token::Special('&')) => return unsupported("\\&"),
                _ => return Ok(out),
            }
        }
    }

    fn concat(&mut self, out: &mut String) -> Result<(), PatternError> {
        loop {
            self.skip_flags();
            match self.peek_token() {
                None | Some(Token::Special('|' | '&' | ')')) => return Ok(()),
                Some(token) => {
                    self.next_token();
                    self.piece(token, out)?;
                }
            }
        }
    }

    /// An atom and the multi that may follow it.
    fn piece(&mut self, token: Token, out: &mut String) -> Result<(), PatternError> {
        let from = out.len();
        let boundary = matches!(token, Token::Special('<' | '>'));
        let narrow = if boundary {
            None
        } else {
            self.narrow_next.take()
        };
        if let Some(keyword) = narrow {
            // one character of a class that a word boundary narrows, and
            // any number of the class after it if a `\+` follows
            let mut class = String::new();
            self.atom(token, &mut class)?;
            let keywords = self.boundaries.as_ref().map_or("", |(class, _)| class);
            let not = if keyword { "" } else { "^" };
            let lead = narrowed(&class, &format!("[{not}{keywords}]"));
            out.push_str(&self.one(&lead));
            let many = self.peek_token() == Some(Token::Special('+'));
            if many {
                self.next_token();
                out.push_str(&self.one(&class));
                out.push('*');
                self.end_multi()?;
            }
            self.behind = Behind::Class {
                from,
                lead: Some(lead),
                class,
                many,
            };
            return Ok(());
        }
        self.atom_and_multi(token, out)?;
        if boundary {
            // a word boundary takes up no text
            return Ok(());
        }
        let written = &out[from..];
        self.behind = match token {
            Token::Special('^') if written == "(?m:^)" => Behind::Caret,
            Token::Literal(c) => {
                let mut literal = String::new();
                push_literal(&mut literal, c);
                // one or more of the character end with it too
                if written == literal || written.strip_suffix('+') == Some(literal.as_str()) {
                    Behind::Literal(c)
                } else {
                    Behind::Other
                }
            }
            Token::Special(_) => match self.last_class.take() {
                Some(class) => {
                    let many = match written.strip_prefix(self.one(&class).as_str()) {
                        Some("") => Some(false),
                        Some("+") => Some(true),
                        _ => None,
                    };
                    match many {
                        Some(many) => Behind::Class {
                            from,
                            lead: None,
                            class,
                            many,
                        },
                        None => Behind::Other,
                    }
                }
                None => Behind::Other,
            },
        };
        Ok(())
    }

    /// One character of the class `class`, as the regex has it.
    fn one(&self, class: &str) -> String {
        if self.composing {
            composed(class)
        } else {
            class.to_string()
        }
    }

    fn atom_and_multi(&mut self, token: Token, out: &mut String) -> Result<(), PatternError> {
        let from = out.len();
        self.atom(token, out)?;
        self.last_class = None;
        if matches!(token, Token::Special(_)) && is_one_class(&out[from..]) {
            // one character of a class, with what composes with it
            let class = out.split_off(from);
            out.push_str(&self.one(&class));
            self.last_class = Some(class);
        }
        let Some(Token::Special(c)) = self.peek_token() else {
            return Ok(());
        };
        let is_multi = matches!(c, '*' | '+' | '{');
        if is_multi && token == Token::Special('z') {
            let bound = self.chars[self.pos - 1];
            return invalid(format!("E888: (NFA regexp) cannot repeat \\z{bound}"));
        }
        match c {
            // After `^` an unescaped star matches itself.
            '*' if self.prev == Prev::Caret && self.star_is_unescaped() => return Ok(()),
            '*' => out.push('*'),
            '+' => out.push('+'),
            '=' | '?' => out.push('?'),
            '{' => {
                self.next_token();
                self.counted_multi(out)?;
                return self.end_multi();
            }
            '@' => {
                self.next_token();
                return self.lookaround();
            }
            _ => return Ok(()),
        }
        self.next_token();
        self.end_multi()
    }

    fn end_multi(&mut self) -> Result<(), PatternError> {
        self.prev = Prev::Atom;
        match self.peek_token() {
            Some(Token::Special(c)) if MULTIS.contains(&c) || c == '@' => {
                invalid("E871: (NFA regexp) Can't have a multi follow a multi")
            }
            _ => Ok(()),
        }
    }

    /// The rest of `\{n,m}`, after the opening brace.
    fn counted_multi(&mut self, out: &mut String) -> Result<(), PatternError> {
        let lazy = self.peek_char() == Some('-');
        if lazy {
            self.pos += 1;
        }
        let min = self.digits(10, usize::MAX);
        let comma = self.peek_char() == Some(',');
        if comma {
            self.pos += 1;
        }
        let max = self.digits(10, usize::MAX);
        if self.peek_char() == Some('\\') {
            self.pos += 1;
        }
        if self.next_char() != Some('}') {
            return invalid(format!(
                "E554: Syntax error in {}\nE870: (NFA regexp) Error reading repetition limits",
                self.spelled("{...}")
            ));
        }
        match (min, comma, max) {
            (None, false, _) => out.push('*'),
            (Some(n), false, _) => out.push_str(&format!("{{{n}}}")),
            (min, true, None) => out.push_str(&format!("{{{},}}", min.unwrap_or(0))),
            (min, true, Some(max)) => {
                let min = min.unwrap_or(0);
                // vim accepts the bounds in either order.
                out.push_str(&format!("{{{},{}}}", min.min(max), min.max(max)));
            }
        }
        if lazy {
            out.push('?');
        }
        Ok(())
    }

    /// The rest of `\@=` and its relatives, after the `@`.
    fn lookaround(&mut self) -> Result<(), PatternError> {
        self.digits(10, usize::MAX);
        let construct = match (self.next_char(), self.peek_char()) {
            (Some('='), _) => "\\@=",
            (Some('!'), _) => "\\@!",
            (Some('>'), _) => "\\@>",
            (Some('<'), Some('=')) => "\\@<=",
            (Some('<'), Some('!')) => "\\@<!",
            (c, _) => return invalid(unknown_operator("E869", '@', c)),
        };
        unsupported(construct)
    }

    /// Reads up to `max_len` digits of `radix` as a number.
    fn digits(&mut self, radix: u32, max_len: usize) -> Option<u32> {
        let mut value: Option<u32> = None;
        let mut len = 0;
        while len < max_len {
            let Some(digit) = self.peek_char().and_then(|c| c.to_digit(radix)) else {
                break;
            };
            value = Some(
                value
                    .unwrap_or(0)
                    .saturating_mul(radix)
                    .saturating_add(digit),
            );
            self.pos += 1;
            len += 1;
        }
        value
    }

    /// The character of `\%d123`, `\%x2a`, `\%o40`, `\%u20AC` or `\%U1234abcd`,
    /// after the letter. `None` when no digits follow or the code is not a character.
    fn char_code(&mut self, kind: char) -> Option<char> {
        let (radix, max_len) = match kind {
            'd' => (10, usize::MAX),
            'o' => (8, 4),
            'x' => (16, 2),
            'u' => (16, 4),
            _ => (16, 8),
        };
        let pos = self.pos;
        let c = self.digits(radix, max_len).and_then(char::from_u32);
        if c.is_none() {
            self.pos = pos;
        }
        c
    }

    /// Whether `c` is a keyword character; `None` if its two cases are not
    /// the same and the pattern may match either.
    fn is_keyword(&self, c: char) -> Option<bool> {
        let (class, test) = self.boundaries.as_ref()?;
        let test = test
            .get_or_init(|| regex::Regex::new(&format!("^[{class}]$")).ok())
            .as_ref()?;
        let is = |c: char| test.is_match(c.encode_utf8(&mut [0; 4]));
        let cases = c.to_lowercase().chain(c.to_uppercase());
        if self.any_case && cases.into_iter().any(|other| is(other) != is(c)) {
            return None;
        }
        Some(is(c))
    }

    /// The next item of the alternative, flags aside, and whether a multi
    /// that takes no text may follow it.
    fn item_ahead(&mut self) -> (Option<Token>, bool) {
        let saved = (self.pos, self.magic, self.ignore_case, self.match_case);
        self.skip_flag_items();
        let next = self.next_token();
        let multi = matches!(
            self.peek_token(),
            Some(Token::Special('*' | '=' | '?' | '{' | '@'))
        );
        (self.pos, self.magic, self.ignore_case, self.match_case) = saved;
        (next, multi)
    }

    /// `\<` (`start`) and `\>`: where a keyword character meets one that
    /// is none.
    ///
    /// The word boundaries of the regex engine know one set of word
    /// characters. Under another value of `iskeyword` the two sides of the
    /// boundary are told from the pattern itself where that can be done
    /// exactly: a character written as itself beside the boundary is a
    /// keyword character or not; after the last item of the pattern the
    /// character that follows is matched, and left out of the match as after
    /// `\ze`; before the first item the character that comes before is left
    /// to the caller ([`Translation::start_check`]). Anywhere else the
    /// pattern is retranslated for the tagged rope.
    fn word_boundary(&mut self, start: bool, out: &mut String) {
        let engine = if start { "\\b{start}" } else { "\\b{end}" };
        if self.boundaries.is_none() {
            return out.push_str(engine);
        }
        #[derive(PartialEq)]
        enum Side {
            Holds,
            Never,
            /// The caller looks at the character before the match.
            Caller,
            /// The character after the match is matched too.
            Consume,
            /// The class of the item on that side is narrowed.
            Narrow,
            Unknown,
        }
        // `\<` has no keyword character before it and one after it;
        // `\>` the other way round
        let (keyword_before, keyword_after) = (!start, start);
        let holds = |is: bool| if is { Side::Holds } else { Side::Never };
        let before = match self.behind {
            Behind::Start if self.depth == 0 && self.start_checks => Side::Caller,
            Behind::Caret => holds(!keyword_before),
            Behind::Literal(c) => match self.is_keyword(c) {
                Some(is) => holds(is == keyword_before),
                None => Side::Unknown,
            },
            Behind::Class { .. } => Side::Narrow,
            _ => Side::Unknown,
        };
        let after = match self.item_ahead() {
            (None | Some(Token::Special('|')), _)
                if self.depth == 0 && self.match_ends.is_empty() =>
            {
                Side::Consume
            }
            (Some(Token::Literal(c)), false) => match self.is_keyword(c) {
                Some(is) => holds(is == keyword_after),
                None => Side::Unknown,
            },
            (Some(token @ Token::Special(c)), false)
                if c == '.' || c == '[' || self.char_class(c).is_some() =>
            {
                // what the item is written as says whether it is a class
                let saved = (self.pos, self.magic, self.ignore_case, self.match_case);
                let prev = self.prev;
                self.skip_flag_items();
                self.next_token();
                let mut written = String::new();
                let one_class = self.atom(token, &mut written).is_ok() && is_one_class(&written);
                (self.pos, self.magic, self.ignore_case, self.match_case) = saved;
                self.prev = prev;
                if one_class {
                    Side::Narrow
                } else {
                    Side::Unknown
                }
            }
            _ => Side::Unknown,
        };
        if before == Side::Unknown || after == Side::Unknown {
            self.needs_tags = true;
            return out.push_str(engine);
        }
        if before == Side::Caller {
            self.branch_check = Some(if keyword_before {
                Before::Keyword
            } else {
                Before::NoKeyword
            });
        }
        if before == Side::Never || after == Side::Never {
            return out.push_str(NEVER);
        }
        let keywords = self
            .boundaries
            .as_ref()
            .map_or(String::new(), |(class, _)| class.clone());
        if let (
            Side::Narrow,
            Behind::Class {
                from,
                lead,
                class,
                many,
            },
        ) = (&before, std::mem::replace(&mut self.behind, Behind::Other))
        {
            // the last character of the item before is narrowed
            let not = if keyword_before { "" } else { "^" };
            let last = |of: &str| narrowed(of, &format!("[{not}{keywords}]"));
            out.truncate(from);
            let last = |of: &str| self.one(&last(of));
            out.push_str(&match (lead, many) {
                (None, false) => last(&class),
                (None, true) => format!("{}*{}", self.one(&class), last(&class)),
                (Some(lead), false) => last(&lead),
                (Some(lead), true) => format!(
                    "(?:{}{}*{}|{})",
                    self.one(&lead),
                    self.one(&class),
                    last(&class),
                    last(&lead)
                ),
            });
        }
        if after == Side::Narrow {
            self.narrow_next = Some(keyword_after);
        }
        if after == Side::Consume {
            let class = keywords;
            self.captures += 1;
            self.match_ends.push(self.captures);
            if keyword_after {
                out.push_str(&format!("()[{class}]"));
            } else {
                let line_end = self.line_end();
                out.push_str(&format!("()(?:[^{class}\\r\\n]|{line_end})"));
            }
        }
    }

    fn atom(&mut self, token: Token, out: &mut String) -> Result<(), PatternError> {
        let before = std::mem::replace(&mut self.prev, Prev::Atom);
        let c = match token {
            Token::Literal(c) => {
                push_literal(out, c);
                return Ok(());
            }
            Token::Special(c) => c,
        };
        match c {
            '.' if self.crlf => out.push_str(&format!("(?:[^\\r\\n]|{LONE_CR})")),
            '.' => out.push_str("[^\\n]"),
            '<' => self.word_boundary(true, out),
            '>' => self.word_boundary(false, out),
            '^' => {
                // Unescaped and outside very magic, `^` is an anchor only
                // where a line can start.
                let anywhere = matches!(self.magic, Mode::VeryMagic | Mode::VeryNoMagic);
                if anywhere || matches!(before, Prev::Start | Prev::Newline) {
                    out.push_str("(?m:^)");
                    self.prev = Prev::Caret;
                } else {
                    out.push_str("\\^");
                }
            }
            '$' => {
                // Unescaped and outside very magic, `$` is an anchor only
                // where a line can end.
                let anywhere = matches!(self.magic, Mode::VeryMagic | Mode::VeryNoMagic);
                if anywhere || self.at_end_of_branch() {
                    out.push_str(self.line_end());
                } else {
                    out.push_str("\\$");
                }
            }
            // With nothing to repeat a star matches itself, where an
            // unescaped star is a multi at all.
            '*' if matches!(before, Prev::Start | Prev::Caret) && self.star_is_unescaped() => {
                out.push_str("\\*")
            }
            '*' | '+' | '=' | '?' | '{' | '@' => {
                return invalid(misplaced(c));
            }
            '(' => {
                if self.groups.len() == 9 {
                    return invalid("E872: (NFA regexp) Too many '('");
                }
                self.captures += 1;
                self.groups.push(self.captures);
                out.push('(');
                let unmatched = format!("E54: Unmatched {}", self.spelled("("));
                self.group_body(out, &unmatched)?;
            }
            '%' => return self.percent(out),
            '_' => return self.with_newline(out),
            'z' => match self.next_char() {
                Some('s') => {
                    self.captures += 1;
                    self.match_starts.push(self.captures);
                    out.push_str("()");
                }
                Some('e') => {
                    self.captures += 1;
                    self.match_ends.push(self.captures);
                    out.push_str("()");
                }
                Some('(') => return invalid("E66: \\z( not allowed here"),
                Some('1'..='9') => return invalid("E67: \\z1 - \\z9 not allowed here"),
                c => return invalid(unknown_operator("E867", 'z', c)),
            },
            '[' => {
                if !self.collection(out, false)? {
                    // Without a closing bracket `[` matches itself.
                    out.push_str("\\[");
                }
            }
            '~' => {
                let Some(text) = self.last_substitute else {
                    return invalid("E33: No previous substitute regular expression");
                };
                out.push_str("(?:");
                text.chars().for_each(|c| push_literal(out, c));
                out.push(')');
            }
            'n' => {
                out.push_str(self.line_break());
                self.prev = Prev::Newline;
            }
            'r' if self.crlf => out.push_str(&format!("(?:{LONE_CR})")),
            'r' => out.push_str("\\r"),
            't' => out.push_str("\\t"),
            'e' => out.push_str("\\x1B"),
            'b' => out.push_str("\\x08"),
            '1'..='9' => return unsupported(format!("\\{c}")),
            _ => match self.char_class(c) {
                Some(class) => class.push(out, false, self.crlf),
                // A backslash before anything else is dropped, and so is the
                // special meaning very magic reserves for other punctuation.
                None => push_literal(out, c),
            },
        }
        Ok(())
    }

    /// The alternatives of a group and its closing parenthesis.
    fn group_body(&mut self, out: &mut String, unmatched: &str) -> Result<(), PatternError> {
        let (behind, check) = (self.behind.clone(), self.branch_check);
        self.depth += 1;
        let body = self.alternation();
        self.depth -= 1;
        (self.behind, self.branch_check) = (behind, check);
        let body = body?;
        if self.next_token() != Some(Token::Special(')')) {
            return invalid(unmatched);
        }
        out.push_str(&body);
        out.push(')');
        self.prev = Prev::Atom;
        Ok(())
    }

    /// The rest of a `\%` item.
    fn percent(&mut self, out: &mut String) -> Result<(), PatternError> {
        let start = self.pos;
        let Some(c) = self.next_char() else {
            return invalid(unknown_operator("E867", '%', None));
        };
        match c {
            '(' => {
                out.push_str("(?:");
                let unmatched = format!("E53: Unmatched {}", self.spelled("%("));
                self.group_body(out, &unmatched)
            }
            '[' => self.optional_sequence(out),
            'd' | 'x' | 'o' | 'u' | 'U' => match self.char_code(c) {
                Some(c) => {
                    push_literal(out, c);
                    Ok(())
                }
                None => invalid("E678: Invalid character after \\%[dxouU]"),
            },
            // `\%C` skips combining characters; see `\Z`.
            'C' => {
                out.push_str("(?:)");
                Ok(())
            }
            // `\%#=1` picks one of vim's regex engines.
            '#' if self.peek_char() == Some('=') => {
                self.pos += 1;
                self.digits(10, usize::MAX);
                out.push_str("(?:)");
                Ok(())
            }
            '^' | '$' | 'V' | '#' => unsupported(format!("\\%{c}")),
            '<' | '>' | '.' | '\'' | '0'..='9' => {
                // `\%23l`, `\%<23c`, `\%>.v`, `\%'m`, `\%<'m`
                if matches!(c, '<' | '>') {
                    self.next_char();
                }
                if self.chars.get(self.pos - 1) == Some(&'\'') {
                    self.next_char();
                } else {
                    self.digits(10, usize::MAX);
                    let after = self.next_char();
                    if !matches!(after, Some('l' | 'c' | 'v')) {
                        return invalid(unknown_operator("E867", '%', after));
                    }
                }
                let typed: String = self.chars[start..self.pos].iter().collect();
                unsupported(format!("\\%{typed}"))
            }
            c => invalid(unknown_operator("E867", '%', Some(c))),
        }
    }

    /// `\%[abc]`: as much of a sequence of atoms as matches.
    fn optional_sequence(&mut self, out: &mut String) -> Result<(), PatternError> {
        let mut atoms = 0;
        loop {
            match self.next_token() {
                None => return invalid("E69: Missing ] after \\%["),
                Some(Token::Literal(']') | Token::Special(']')) => break,
                Some(Token::Special(c)) if MULTIS.contains(&c) || "@|&".contains(c) => {
                    return invalid(misplaced(c));
                }
                Some(Token::Special('(' | ')')) => {
                    return invalid("E369: Invalid item in \\%[]");
                }
                Some(token) => {
                    out.push_str(if atoms == 0 { "(?:(?:" } else { "(?:" });
                    self.atom(token, out)?;
                    atoms += 1;
                }
            }
        }
        if atoms == 0 {
            return invalid(format!("E70: Empty {}", self.spelled("%[]")));
        }
        (0..atoms).for_each(|_| out.push_str(")?"));
        out.push(')');
        Ok(())
    }

    /// The end of a line, before its line ending.
    fn line_end(&self) -> &'static str {
        if self.crlf {
            "(?mR:$)"
        } else {
            "(?m:$)"
        }
    }

    /// The line ending of the text.
    fn line_break(&self) -> &'static str {
        if self.crlf {
            "\\r\\n"
        } else {
            "\\n"
        }
    }

    /// The class of `\i`, `\k`, `\s` and the like, by its letter.
    fn char_class(&self, c: char) -> Option<CharClass> {
        let mut class = CharClass::of(c)?;
        if let (Some([all, no_digit]), 'k' | 'K') = (&self.keyword, c) {
            class.body = Cow::Owned(if c == 'k' { all } else { no_digit }.clone());
        }
        Some(class)
    }

    /// The rest of a `\_` item: an anchor that works anywhere, or a class
    /// that also matches the end of a line.
    fn with_newline(&mut self, out: &mut String) -> Result<(), PatternError> {
        let c = self.next_char();
        match c {
            Some('^') => out.push_str("(?m:^)"),
            Some('$') => out.push_str(self.line_end()),
            Some('.') if self.crlf => out.push_str(&format!("(?:[^\\r\\n]|\\r\\n|{LONE_CR})")),
            Some('.') => out.push_str("(?s:.)"),
            Some('[') if self.collection(out, true)? => {}
            _ => match c.and_then(|c| self.char_class(c)) {
                Some(class) => class.push(out, true, self.crlf),
                None => {
                    return invalid(match c {
                        Some(c) => {
                            format!("E877: (NFA regexp) Invalid character class: {}", c as u32)
                        }
                        None => "E865: (NFA) Regexp end encountered prematurely".to_string(),
                    })
                }
            },
        }
        Ok(())
    }

    /// The rest of a `[]` collection. Returns `false`, consuming nothing,
    /// when there is no closing bracket.
    fn collection(
        &mut self,
        out: &mut String,
        mut with_newline: bool,
    ) -> Result<bool, PatternError> {
        let start = self.pos;
        let negated = self.peek_char() == Some('^');
        if negated {
            self.pos += 1;
        }
        // `[:upper:]` and `[:lower:]` keep their case under `ignorecase`,
        // unlike ranges such as `A-Z`.
        let mut items = String::new();
        let mut cased_items = String::new();
        let mut first = true;
        let mut reversed_range = false;
        // the collection names the carriage return, alone or in a range
        let mut has_cr = false;
        loop {
            match self.peek_char() {
                None => {
                    self.pos = start;
                    return Ok(false);
                }
                // A leading `]` matches itself.
                Some(']') if !first => {
                    self.pos += 1;
                    break;
                }
                Some(_) => {}
            }
            first = false;
            match self.collection_item() {
                Item::Class { body, cased: true } => cased_items.push_str(&body),
                Item::Class { body, cased: false } => items.push_str(&body),
                // A line break in a collection is the line ending of the text.
                Item::Char('\n') if self.crlf => with_newline = true,
                Item::Char(low) => {
                    has_cr |= low == '\r';
                    push_class_char(&mut items, low);
                    let is_range = self.peek_char() == Some('-')
                        && !matches!(self.chars.get(self.pos + 1), None | Some(']'));
                    if !is_range {
                        continue;
                    }
                    let dash = self.pos;
                    self.pos += 1;
                    match self.collection_item() {
                        Item::Char(high) if high < low => reversed_range = true,
                        Item::Char(high) => {
                            has_cr |= low < '\r' && '\r' <= high;
                            items.push('-');
                            push_class_char(&mut items, high);
                        }
                        // Not a range after all: the dash matches itself.
                        Item::Class { .. } => self.pos = dash,
                    }
                }
            }
        }

        if reversed_range {
            return invalid("E944: Reverse range in character class");
        }
        if negated {
            // A negated collection matches a line end only as `\_[^…]`.
            let line_break = self.line_break();
            let not_these = if self.crlf {
                format!("[^{items}{cased_items}\\r\\n]")
            } else {
                format!("[^{items}{cased_items}\\n]")
            };
            let lone_cr = self.crlf && !has_cr;
            match (with_newline, lone_cr) {
                (true, true) => out.push_str(&format!("(?:{not_these}|{line_break}|{LONE_CR})")),
                (true, false) => out.push_str(&format!("(?:{not_these}|{line_break})")),
                (false, true) => out.push_str(&format!("(?:{not_these}|{LONE_CR})")),
                (false, false) => out.push_str(&not_these),
            }
            return Ok(true);
        }
        // A line ending of two characters is not an item of a class.
        let line_break = with_newline && self.crlf;
        if with_newline && !self.crlf {
            items.push_str("\\n");
        }
        let mut alternatives = Vec::new();
        if !items.is_empty() || (cased_items.is_empty() && !line_break) {
            alternatives.push(format!("[{items}]"));
        }
        if !cased_items.is_empty() {
            alternatives.push(format!("(?-i:[{cased_items}])"));
        }
        if line_break {
            alternatives.push(self.line_break().to_string());
        }
        match alternatives.as_slice() {
            [one] if !line_break => out.push_str(one),
            _ => out.push_str(&format!("(?:{})", alternatives.join("|"))),
        }
        Ok(true)
    }

    /// One item of a collection; the caller has checked that one is left.
    fn collection_item(&mut self) -> Item {
        let c = self.next_char().unwrap_or('\\');
        let rest = &self.chars[self.pos..];
        match c {
            '[' => {
                // `[:name:]`, `[.a.]`, `[=a=]`
                if let [open @ ('.' | '='), c, close, ']', ..] = *rest {
                    if open == close {
                        self.pos += 4;
                        return Item::Char(c);
                    }
                }
                if rest.first() == Some(&':') {
                    let name: String = rest[1..]
                        .iter()
                        .take_while(|c| c.is_ascii_alphabetic())
                        .collect();
                    if rest[1 + name.len()..].starts_with(&[':', ']']) {
                        if let Some(item) = self.named_class(&name) {
                            self.pos += name.len() + 3;
                            return item;
                        }
                    }
                }
                Item::Char('[')
            }
            '\\' => {
                let escaped = match rest.first() {
                    Some('e') => Some('\x1B'),
                    Some('t') => Some('\t'),
                    Some('r') => Some('\r'),
                    Some('b') => Some('\x08'),
                    Some('n') => Some('\n'),
                    Some(&c @ ('\\' | ']' | '^' | '-')) => Some(c),
                    Some(&kind @ ('d' | 'o' | 'x' | 'u' | 'U')) => {
                        self.pos += 1;
                        match self.char_code(kind) {
                            Some(c) => return Item::Char(c),
                            None => {
                                self.pos -= 1;
                                None
                            }
                        }
                    }
                    _ => None,
                };
                match escaped {
                    Some(c) => {
                        self.pos += 1;
                        Item::Char(c)
                    }
                    // Any other backslash matches itself.
                    None => Item::Char('\\'),
                }
            }
            c => Item::Char(c),
        }
    }
}

enum Item {
    Char(char),
    /// Text for the inside of a regex character class.
    Class {
        body: Cow<'static, str>,
        cased: bool,
    },
}

impl Parser<'_> {
    /// A `[:name:]` item of a collection.
    fn named_class(&self, name: &str) -> Option<Item> {
        if let ("keyword", Some([all, _])) = (name, &self.keyword) {
            return Some(Item::Class {
                body: Cow::Owned(all.clone()),
                cased: false,
            });
        }
        let (body, cased) = named_class(name)?;
        Some(Item::Class {
            body: Cow::Borrowed(body),
            cased,
        })
    }
}

/// The text of a `[:name:]` item for the inside of a regex character class,
/// and whether it keeps its case under `ignorecase`.
fn named_class(name: &str) -> Option<(&'static str, bool)> {
    Some(match name {
        "alnum" => ("[:alnum:]", false),
        "alpha" => ("[:alpha:]", false),
        "blank" => ("[:blank:]", false),
        "cntrl" => ("[:cntrl:]", false),
        "digit" => ("[:digit:]", false),
        "graph" => ("[:graph:]", false),
        "lower" => ("[:lower:]", true),
        "print" => ("[:print:]", false),
        "punct" => ("[:punct:]", false),
        "space" => ("[:space:]", false),
        "upper" => ("[:upper:]", true),
        "xdigit" => ("[:xdigit:]", false),
        "return" => ("\\r", false),
        "tab" => ("\\t", false),
        "escape" => ("\\x1B", false),
        "backspace" => ("\\x08", false),
        "ident" => (IDENT, false),
        "keyword" => (KEYWORD, false),
        "fname" => (FNAME, false),
        _ => return None,
    })
}

/// The characters below U+0100 that a value of `iskeyword` names: parts
/// separated by commas, each a character or a range of two, a character
/// written as itself or as its number; `@` is every letter, `@-@` the
/// character `@`, and a part after `^` is taken out.
pub fn keyword_table(value: &str) -> [bool; 256] {
    /// A character, as itself or as its number, and what follows it.
    fn item(chars: &[char]) -> Option<(u32, &[char])> {
        let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            let number: String = chars[..digits].iter().collect();
            Some((number.parse().ok()?, &chars[digits..]))
        } else {
            Some((*chars.first()? as u32, &chars[1..]))
        }
    }
    // The Latin-1 letters selected by `@` in the Oracle.
    fn is_letter(code: u32) -> bool {
        matches!(code, 65..=90 | 97..=122 | 181 | 192..=214 | 216..=246 | 248..=255)
    }

    let mut table = [false; 256];
    let chars: Vec<char> = value.chars().collect();
    let mut rest = chars.as_slice();
    while !rest.is_empty() {
        let mut include = true;
        if rest[0] == '^' && rest.len() > 1 {
            include = false;
            rest = &rest[1..];
        }
        let Some((first, after)) = item(rest) else {
            break;
        };
        rest = after;
        let mut range = None;
        if rest.first() == Some(&'-') && rest.len() > 1 {
            let Some((last, after)) = item(&rest[1..]) else {
                break;
            };
            range = Some(last);
            rest = after;
        }
        let (first, last, letters) = match range {
            Some(last) => (first, last, false),
            None if first == '@' as u32 => (1, 255, true),
            None => (first, first, false),
        };
        for code in first..=last.min(255) {
            if !letters || is_letter(code) {
                table[code as usize] = include;
            }
        }
        // the comma and the blanks before the next part
        rest = match rest.first() {
            Some(',') => &rest[1..],
            _ => break,
        };
        while rest.first() == Some(&' ') {
            rest = &rest[1..];
        }
    }
    table
}

/// The keyword characters of `table`, and those above Latin-1, as text for
/// the inside of a regex character class; without the digits if `digits` is
/// false. A line break is never one: a class matches it only as `\_k`.
fn keyword_class(table: &[bool; 256], digits: bool) -> String {
    let is_keyword = |code: usize| {
        table[code] && code != '\n' as usize && (digits || !(code as u8).is_ascii_digit())
    };
    let mut body = String::new();
    let mut code = 0;
    while code < 256 {
        if !is_keyword(code) {
            code += 1;
            continue;
        }
        let first = code;
        while code + 1 < 256 && is_keyword(code + 1) {
            code += 1;
        }
        body.push_str(&format!("\\x{{{first:X}}}"));
        if code > first {
            body.push_str(&format!("-\\x{{{code:X}}}"));
        }
        code += 1;
    }
    body.push_str(if digits {
        KEYWORD_ABOVE
    } else {
        KEYWORD_ABOVE_NO_DIGIT
    });
    body
}

// Without a value of `iskeyword` the classes that follow options are those
// of `nvim --clean`: `isident` and `iskeyword` are `@,48-57,_,192-255`.
// Above Latin-1 a keyword character is anything vim does not class as blank
// or punctuation, whatever the option says.
const KEYWORD_ABOVE: &str = r"[[\w\p{Extended_Pictographic}]&&[^\x00-\x{FF}]]";
const KEYWORD_ABOVE_NO_DIGIT: &str = r"[[\w\p{Extended_Pictographic}]&&[^\x00-\x{FF}\d]]";
const IDENT: &str = r"0-9A-Za-z_\x{C0}-\x{FF}";
const IDENT_NO_DIGIT: &str = r"A-Za-z_\x{C0}-\x{FF}";
const KEYWORD: &str = r"0-9A-Za-z_\x{C0}-\x{FF}[[\w\p{Extended_Pictographic}]&&[^\x00-\x{FF}]]";
const KEYWORD_NO_DIGIT: &str =
    r"A-Za-z_\x{C0}-\x{FF}[[\w\p{Extended_Pictographic}]&&[^\x00-\x{FF}\d]]";
const FNAME: &str = r"0-9A-Za-z/.\-_+,\#$%\~=\x{C0}-\x{FF}[^\x00-\x{FF}]";
const FNAME_NO_DIGIT: &str = r"A-Za-z/.\-_+,\#$%\~=\x{C0}-\x{FF}[^\x00-\x{FF}]";
const PRINTABLE: &str = r"[^\x00-\x1F\x7F-\x{9F}]";
const PRINTABLE_NO_DIGIT: &str = r"[^\x00-\x1F\x7F-\x{9F}0-9]";

/// A character class item such as `\s`.
struct CharClass {
    /// Text for the inside of a regex character class.
    body: Cow<'static, str>,
    negated: bool,
    /// Whether to shield the class from `ignorecase`, which vim does not
    /// apply to classes.
    cased: bool,
}

impl CharClass {
    fn of(c: char) -> Option<Self> {
        let (body, cased) = match c {
            'i' => (IDENT, true),
            'I' => (IDENT_NO_DIGIT, true),
            'k' => (KEYWORD, true),
            'K' => (KEYWORD_NO_DIGIT, true),
            'f' => (FNAME, true),
            'F' => (FNAME_NO_DIGIT, true),
            'p' => (PRINTABLE, false),
            'P' => (PRINTABLE_NO_DIGIT, false),
            's' | 'S' => (r" \t", false),
            'd' | 'D' => ("0-9", false),
            'x' | 'X' => ("0-9A-Fa-f", true),
            'o' | 'O' => ("0-7", false),
            'w' | 'W' => ("0-9A-Za-z_", true),
            'h' | 'H' => ("A-Za-z_", true),
            'a' | 'A' => ("A-Za-z", true),
            'l' | 'L' => ("a-z", true),
            'u' | 'U' => ("A-Z", true),
            _ => return None,
        };
        Some(Self {
            body: Cow::Borrowed(body),
            negated: "SDXOWHALU".contains(c),
            cased,
        })
    }

    fn push(&self, out: &mut String, with_newline: bool, crlf: bool) {
        let body = &self.body;
        // A negated class matches a line end only in its `\_` form. A line
        // ending of two characters is not an item of a class.
        let class = match (self.negated, with_newline, crlf) {
            (false, false, _) => format!("[{body}]"),
            (false, true, false) => format!("[{body}\\n]"),
            (false, true, true) => format!("(?:[{body}]|\\r\\n)"),
            (true, false, false) => format!("[^{body}\\n]"),
            (true, false, true) => format!("(?:[^{body}\\r\\n]|{LONE_CR})"),
            (true, true, false) => format!("[^{body}]"),
            (true, true, true) => format!("(?:[^{body}\\r\\n]|\\r\\n|{LONE_CR})"),
        };
        if self.cased {
            out.push_str(&format!("(?-i:{class})"));
        } else {
            out.push_str(&class);
        }
    }
}

/// Appends a regex that matches `c` literally.
fn push_literal(out: &mut String, c: char) {
    if c.is_control() {
        out.push_str(&format!("\\x{{{:X}}}", c as u32));
        return;
    }
    if r"\.+*?()|[]{}^$#&-~".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

/// Appends `c` as a literal inside a regex character class.
fn push_class_char(out: &mut String, c: char) {
    if c.is_alphanumeric() {
        out.push(c);
    } else {
        out.push_str(&format!("\\x{{{:X}}}", c as u32));
    }
}

/// A Vim substitute string, ready to expand for each match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    text: String,
    magic: bool,
}

#[derive(Clone, Copy)]
enum Case {
    Upper,
    Lower,
}

impl Replacement {
    /// Reads a substitute string. `previous` is the last substitute string,
    /// which takes the place of each `~` (`\~` without `magic`).
    pub fn new(text: &str, previous: Option<&str>, magic: bool) -> Result<Self, PatternError> {
        if text.starts_with("\\=") {
            // An expression: Vimscript.
            return unsupported("\\=");
        }
        let previous = previous.unwrap_or("");
        let mut resolved = String::with_capacity(text.len());
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '~' if magic => resolved.push_str(previous),
                '\\' => match chars.next() {
                    Some('~') if !magic => resolved.push_str(previous),
                    Some(c) => resolved.extend(['\\', c]),
                    None => resolved.push('\\'),
                },
                c => resolved.push(c),
            }
        }
        Ok(Self {
            text: resolved,
            magic,
        })
    }

    /// A substitute string that was read before: `text` is what
    /// [`Replacement::as_str`] gave, with nothing left in it to replace, and
    /// `magic` what [`Replacement::magic`] gave.
    pub fn resolved(text: impl Into<String>, magic: bool) -> Self {
        Self {
            text: text.into(),
            magic,
        }
    }

    /// The value of `magic` the string was read under.
    pub fn magic(&self) -> bool {
        self.magic
    }

    /// The substitute string with `~` replaced: what the next `~` stands for.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The text that replaces one match. `submatch` returns the text of Vim
    /// submatch `n` of that match, as located by [`Translation::submatch`].
    pub fn expand<S: AsRef<str>>(&self, submatch: impl Fn(usize) -> Option<S>) -> String {
        let mut out = String::new();
        // `\u` and `\l` change one character, `\U` and `\L` all that follow.
        let mut once: Option<Case> = None;
        let mut lasting: Option<Case> = None;
        let push = |out: &mut String, text: &str, once: &mut Option<Case>, lasting| {
            for c in text.chars() {
                match once.take().or(lasting) {
                    Some(Case::Upper) => out.extend(c.to_uppercase()),
                    Some(Case::Lower) => out.extend(c.to_lowercase()),
                    None => out.push(c),
                }
            }
        };
        let submatch = |n: usize| {
            submatch(n)
                .map(|s| s.as_ref().to_string())
                .unwrap_or_default()
        };

        let mut chars = self.text.chars();
        let mut buf = [0; 4];
        while let Some(c) = chars.next() {
            match c {
                '&' if self.magic => push(&mut out, &submatch(0), &mut once, lasting),
                // A literal carriage return breaks the line, as `\r` does.
                '\r' => out.push('\n'),
                '\\' => match chars.next() {
                    Some('&') if !self.magic => push(&mut out, &submatch(0), &mut once, lasting),
                    Some(c @ '0'..='9') => {
                        let n = c as usize - '0' as usize;
                        push(&mut out, &submatch(n), &mut once, lasting)
                    }
                    Some('u') => once = Some(Case::Upper),
                    Some('l') => once = Some(Case::Lower),
                    Some('U') => lasting = Some(Case::Upper),
                    Some('L') => lasting = Some(Case::Lower),
                    Some('e' | 'E') => {
                        once = None;
                        lasting = None;
                    }
                    Some('r') => out.push('\n'),
                    // vim's `\n` inserts a NUL, not a line break.
                    Some('n') => out.push('\0'),
                    Some('t') => out.push('\t'),
                    Some('b') => out.push('\x08'),
                    Some(c) => push(&mut out, c.encode_utf8(&mut buf), &mut once, lasting),
                    None => out.push('\\'),
                },
                c => push(&mut out, c.encode_utf8(&mut buf), &mut once, lasting),
            }
        }
        out
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use regex::Regex;

    /// A pattern, the text to search, and the first match as (byte offset, text).
    type Row = (&'static str, &'static str, Option<(usize, &'static str)>);

    const MAGIC: PatternOptions = PatternOptions {
        ignorecase: false,
        smartcase: false,
        magic: true,
        last_substitute: None,
        iskeyword: None,
        crlf: false,
        composing: false,
    };
    const COMPOSING_TEXT: PatternOptions = PatternOptions {
        composing: true,
        ..MAGIC
    };
    const NOMAGIC: PatternOptions = PatternOptions {
        magic: false,
        ..MAGIC
    };
    const IGNORECASE: PatternOptions = PatternOptions {
        ignorecase: true,
        ..MAGIC
    };
    const SMARTCASE: PatternOptions = PatternOptions {
        ignorecase: true,
        smartcase: true,
        ..MAGIC
    };
    const SMARTCASE_ONLY: PatternOptions = PatternOptions {
        smartcase: true,
        ..MAGIC
    };
    const AFTER_SUBSTITUTE: PatternOptions = PatternOptions {
        last_substitute: Some("a.c"),
        ..MAGIC
    };
    const CRLF: PatternOptions = PatternOptions {
        crlf: true,
        ..MAGIC
    };

    fn iskeyword(value: &str) -> PatternOptions<'_> {
        PatternOptions {
            iskeyword: Some(value),
            ..MAGIC
        }
    }

    /// The Vim submatches 0 to 9 of the first match, as (byte offset, text).
    fn submatches(
        pattern: &str,
        options: &PatternOptions,
        text: &str,
    ) -> Option<Vec<Option<(usize, String)>>> {
        let translation = translate(pattern, options)
            .unwrap_or_else(|err| panic!("{pattern:?} does not translate: {err}"));
        if translation.tagged_keywords.is_some() {
            let rope = crate::Rope::from(text);
            let captures = translation
                .matcher(options.crlf)
                .unwrap()
                .captures_at(rope.slice(..), 0)?;
            return Some(
                (0..10)
                    .map(|n| {
                        translation
                            .submatch(n, |g| captures.get_group(g).map(|s| s.range()))
                            .map(|r| (r.start, text[r].to_string()))
                    })
                    .collect(),
            );
        }
        let regex = Regex::new(translation.regex()).unwrap_or_else(|err| {
            panic!("{pattern:?} gave {:?}: {err}", translation.regex());
        });
        // The engine the editor searches documents with takes the same syntax.
        assert!(
            helix_stdx::rope::Regex::new(translation.regex()).is_ok(),
            "{pattern:?} gave {:?}",
            translation.regex()
        );
        // What a pattern that begins with `\<` or `\>` asks of the character
        // before a match is the caller's to look at.
        let check = translation
            .start_check()
            .map(|(before, class)| (before, Regex::new(&class).unwrap()));
        let mut from = 0;
        let captures = loop {
            let captures = regex.captures_at(text, from)?;
            let began = captures.get(0).unwrap().start();
            let before = text[..began].chars().next_back().filter(|c| *c != '\n');
            let right = check.as_ref().is_none_or(|(asked, keyword)| {
                let is = before.is_some_and(|c| keyword.is_match(c.encode_utf8(&mut [0; 4])));
                is == (*asked == Before::Keyword)
            });
            let rope = crate::Rope::from(text);
            let char = rope.byte_to_char(began);
            let right = right
                && (!translation.starts_at_characters()
                    || crate::graphemes::ensure_grapheme_boundary_next(rope.slice(..), char)
                        == char);
            if right {
                break captures;
            }
            from = began + text[began..].chars().next()?.len_utf8();
        };
        let submatch = |n| {
            let range = translation.submatch(n, |g| captures.get(g).map(|m| m.range()))?;
            Some((range.start, text[range].to_string()))
        };
        Some((0..10).map(submatch).collect())
    }

    fn check(options: &PatternOptions, rows: &[Row]) {
        for &(pattern, text, expected) in rows {
            let found = submatches(pattern, options, text).map(|subs| subs[0].clone().unwrap());
            let found = found.as_ref().map(|(start, text)| (*start, text.as_str()));
            assert_eq!(found, expected, "{pattern:?} on {text:?}");
        }
    }

    #[test]
    fn default_magic() {
        check(
            &MAGIC,
            &[
                ("a.c", "a.c abc", Some((0, "a.c"))),
                ("a.c", "a\nc abc", Some((4, "abc"))),
                (r"a\.c", "abc a.c", Some((4, "a.c"))),
                ("ab*", "xabbb", Some((1, "abbb"))),
                (r"ab\*", "abb ab*", Some((4, "ab*"))),
                ("[ab]c", "[ab]c bc", Some((6, "bc"))),
                (r"\[ab]c", "bc [ab]c", Some((3, "[ab]c"))),
                // These need a backslash to be special.
                ("a+", "aa a+", Some((3, "a+"))),
                ("a=", "a a=", Some((2, "a="))),
                ("a?", "a a?", Some((2, "a?"))),
                ("(a|b)", "a (a|b)", Some((2, "(a|b)"))),
                ("a{2}", "aa a{2}", Some((3, "a{2}"))),
                ("<a>", "a <a>", Some((2, "<a>"))),
                ("a&b", "a&b", Some((0, "a&b"))),
                ("50%", "50%", Some((0, "50%"))),
                // A backslash before a character with no special meaning is dropped.
                (r"a\/b\q", "a/bq", Some((0, "a/bq"))),
                (r"a\\b", r"a\b", Some((0, r"a\b"))),
                (r"a\", r"a\", Some((0, r"a\"))),
                // Characters special to the regex engine but not to vim.
                ("a#b-c d", "a#b-c d", Some((0, "a#b-c d"))),
            ],
        );
    }

    #[test]
    fn very_magic() {
        check(
            &MAGIC,
            &[
                (r"\va+", "xaa", Some((1, "aa"))),
                (r"\v(a|b){2,3}", "ababab", Some((0, "aba"))),
                (r"\v<\w+>", "..ab..", Some((2, "ab"))),
                (r"\va=b", "b", Some((0, "b"))),
                (r"\va?b", "xab", Some((1, "ab"))),
                (r"\va%(b|c)", "ac", Some((0, "ac"))),
                (r"\v%[ab]c", "xac", Some((1, "ac"))),
                (r"\v[a-c]+", "xabcd", Some((1, "abc"))),
                // A backslash makes them literal.
                (r"\va\+", "aa a+", Some((3, "a+"))),
                (r"\v\(a\|b\)", "a (a|b)", Some((2, "(a|b)"))),
                (r"\v\{a\}", "{a}", Some((0, "{a}"))),
                (r"\va\=", "a a=", Some((2, "a="))),
                (r"\v\<a\>", "a <a>", Some((2, "<a>"))),
                (r"\va\.", "ab a.", Some((3, "a."))),
                // Letters, digits and `_` are never special.
                (r"\va_1", "a_1", Some((0, "a_1"))),
                // Other punctuation matches itself.
                (r"\v#!/", "a#!/", Some((1, "#!/"))),
                // The anchors work anywhere.
                (r"\va$b", "a$b", None),
                (r"\va^b", "a^b", None),
            ],
        );
    }

    #[test]
    fn nomagic() {
        check(
            &MAGIC,
            &[
                (r"\Ma.*", "abc a.*", Some((4, "a.*"))),
                (r"\Ma\.\*", "abb", Some((0, "abb"))),
                (r"\M[ab]", "b [ab]", Some((2, "[ab]"))),
                (r"\M\[ab]", "[ab]", Some((1, "a"))),
                (r"\M^a$", "xa\na", Some((3, "a"))),
                (r"\Ma^b$c", "a^b$c", Some((0, "a^b$c"))),
                // Escaped, a star after `^` is a multi.
                (r"\M^\*a", "*a", Some((1, "a"))),
                (r"\Ma\+\(b\|c\)", "aac", Some((0, "aac"))),
            ],
        );
        // The 'nomagic' option starts the pattern in the same mode.
        check(
            &NOMAGIC,
            &[
                ("a.*", "abc a.*", Some((4, "a.*"))),
                (r"a\.\*", "a.* abc", Some((0, "a.* abc"))),
                ("^a$", "xa\na", Some((3, "a"))),
                (r"\ma.*", "a.* abc", Some((0, "a.* abc"))),
                (r"\va+", "a+ aa", Some((0, "a"))),
            ],
        );
    }

    #[test]
    fn very_nomagic() {
        check(
            &MAGIC,
            &[
                (r"\Va.*[b]~^$", "a.*[b]~^$", Some((0, "a.*[b]~^$"))),
                (r"\V^a", "a ^a", Some((2, "^a"))),
                (r"\Va$", "a$ a", Some((0, "a$"))),
                (r"\V\^a", "xa\na", Some((3, "a"))),
                (r"\Va\$", "a$ a", Some((3, "a"))),
                // Escaped, the anchors work anywhere.
                (r"\Va\$\nb", "a\nb", Some((0, "a\nb"))),
                (r"\Va\$b", "a$b", None),
                (r"\Va\n\^b", "a\nb", Some((0, "a\nb"))),
                (r"\Va\^b", "a^b", None),
                (r"\Va\.\*", "abc", Some((0, "abc"))),
                (r"\V\[ab]\*c", "xabac", Some((1, "abac"))),
                (r"\V\<a\+\(b\|c\)\=\>", "xa aac", Some((3, "aac"))),
                (r"\Va\\b", r"a\b", Some((0, r"a\b"))),
                // The mode lasts until the next switch.
                (r"\Va.\mb.", "a.bc", Some((0, "a.bc"))),
                (r"a.\Vb.", "acb. acbc", Some((0, "acb."))),
            ],
        );
    }

    #[test]
    fn keyword_boundaries_in_groups_repeats_and_alternatives() {
        check(
            &iskeyword("@,-"),
            &[
                (r"\(\<foo\>\)", "foo-bar foo", Some((8, "foo"))),
                (r"\<\(foo\|bar\)\>", "foo-bar foo", Some((8, "foo"))),
                (r"\<a*b", "-b ab", Some((3, "ab"))),
                (r"\<\%(b\)", "-b b", Some((3, "b"))),
                (r"\<\k\{0,2}\>", "abc x", Some((4, "x"))),
                (r"\(o\>\|x\)", "o-x x", Some((2, "x"))),
                // Shorten a greedy match; try the second branch at the same offset.
                (r"\(.*\)\>", "x- !!!", Some((0, "x-"))),
                (r"\<b\|b-", "a-b-", Some((2, "b-"))),
                (r"\(b\=\)\>", "w!", Some((1, ""))),
                // The tags are also legitimate payload. Anchors and case folding
                // concern the payload, and capture offsets are original bytes.
                (r"\c^\(\<W!\)$", "!w!\nw!\n", Some((4, "w!"))),
                ("\\(\\<w\0!\\)", "!w\0!", Some((1, "w\0!"))),
            ],
        );
        check(
            &iskeyword("48-57"),
            &[(r"\<\(1\|2\)\>", "a12 b2x", Some((5, "2")))],
        );
        check(
            &iskeyword("@,^a-c,@-@"),
            &[(r"\<\%(d\|e\)", "@d cd", Some((4, "d")))],
        );
        let matches = submatches(r"\(\<w!\)\zs\(猫\)\ze!", &iskeyword("@,-"), " w!猫!").unwrap();
        assert_eq!(
            matches[..3],
            [
                Some((3, "猫".into())),
                Some((1, "w!".into())),
                Some((3, "猫".into()))
            ]
        );
        // The start, captured word and end lie in different rope chunks.
        let word = "猫".repeat(900);
        let text = format!("猫!{word}!");
        let found = submatches(r"\<\(猫\{900}\)\>", &iskeyword("@,-"), &text).unwrap();
        assert_eq!(found[..2], [Some((4, word.clone())), Some((4, word))]);
        check(
            &PatternOptions {
                crlf: true,
                ..iskeyword("@,13")
            },
            &[
                (r"\(\<\r\)\>", "x\r\n \r!", Some((4, "\r"))),
                (r"\(\<\r\+\)\>", "x\r\n \r\r!", Some((4, "\r\r"))),
                (r"^\(\<w\)$", "ww\r\nw\r\n", Some((4, "w"))),
            ],
        );
    }

    #[test]
    fn word_boundaries() {
        check(
            &MAGIC,
            &[
                (r"\<foo", "afoo foo", Some((5, "foo"))),
                (r"foo\>", "foob foo", Some((5, "foo"))),
                (r"\<foo\>", "foob afoo foo", Some((10, "foo"))),
                (r"\<foo\>", "foob", None),
                (r"\<한글\>", "x 한글 y", Some((2, "한글"))),
            ],
        );
    }

    /// Under a value of `iskeyword` that is not the Oracle's own, `\<` and
    /// `\>` are where its keyword characters begin and end. The Oracle's
    /// answers are in `conformance/cases/search/keyword-boundaries.toml`.
    #[test]
    fn word_boundaries_follow_iskeyword() {
        check(
            &iskeyword("@,-"),
            &[
                (r"\<a-b\>", "a-b-c a-b", Some((6, "a-b"))),
                (r"\<a-b\>", "xa-b a-b", Some((5, "a-b"))),
                (r"b\>", "a-b-c b", Some((6, "b"))),
                (r"\<b", "a-b b", Some((4, "b"))),
                (r"\<foo\>", "foo-bar foo", Some((8, "foo"))),
                (r"\<-", "a- -a", Some((3, "-"))),
                (r"-\>", "-a a-", Some((4, "-"))),
                (r"\<.", "x-a b", Some((0, "x"))),
                (r"\<.", " -a b", Some((1, "-"))),
                (r"\<\k\+\>", " -a b- a-b", Some((1, "-a"))),
                (r"\<\k\+\>", "-a b- a-b", Some((0, "-a"))),
                (r"\k\+\>", "a-b c", Some((0, "a-b"))),
                (r"\<[a-z]\+\>", "a-b cd", Some((4, "cd"))),
                (r"\<", "  a-b", Some((2, ""))),
                (r"\>", "ab- c", Some((3, ""))),
                (r"\v<a-b>", "a-b-c a-b", Some((6, "a-b"))),
                (r"^\<a", "-a\na", Some((3, "a"))),
                (r" \<-a", "x -a", Some((1, " -a"))),
                (r"a\> -", "a-a -", Some((2, "a -"))),
                (r"\<a\|\<b", "-a -b b", Some((6, "b"))),
                // a dash before the word is a keyword character before it
                (r"\<a", "-a", None),
                (r"a\>", "a-", None),
                (r"\<x-\>y", "x-y", None),
            ],
        );
        check(
            &iskeyword("48-57"),
            &[
                (r"\<12\>", "a12 123 12", Some((1, "12"))),
                (r"\<1", "21 a1", Some((4, "1"))),
                (r"2\>", "123 a12b", Some((6, "2"))),
                (r"\<a", "a1", None),
                (r"\<", "ab 1", Some((3, ""))),
            ],
        );
        check(
            &iskeyword("@,^a-c,@-@"),
            &[
                (r"\<de\>", "xde cde", Some((5, "de"))),
                (r"\<de\>", "ade", Some((1, "de"))),
                (r"\<d", "ed cd", Some((4, "d"))),
                (r"c\>", "cd c", None),
                (r"\<a", "a", None),
            ],
        );
        // what it is written as: the character after the pattern is matched
        // and left out, the one before it is the caller's
        let translation = translate(r"\<a-b\>", &iskeyword("@,-")).unwrap();
        assert!(
            translation.regex().starts_with("a\\-b()(?:[^"),
            "{:?}",
            translation.regex()
        );
        assert!(matches!(
            translation.start_check(),
            Some((Before::NoKeyword, _))
        ));
        // the Oracle's own value, and no value, leave it to the engine
        let own = iskeyword("@,48-57,_,192-255");
        assert_eq!(
            translate(r"\<a\+\>", &own).unwrap().regex(),
            r"\b{start}a+\b{end}"
        );
        assert_eq!(translate(r"\<a", &own).unwrap().start_check(), None);
    }

    /// A text with characters of more than one code point. The Oracle's
    /// answers are in `conformance/cases/search/composing.toml`.
    #[test]
    fn characters_of_more_than_one_code_point() {
        check(
            &COMPOSING_TEXT,
            &[
                // one character of the pattern is one character of the text
                (".", "e\u{301}x", Some((0, "e\u{301}"))),
                (".x", "e\u{301}x", Some((0, "e\u{301}x"))),
                ("[a-z]x", "e\u{301}x", Some((0, "e\u{301}x"))),
                ("[^x]x", "ya\u{300}\u{301}x", Some((1, "a\u{300}\u{301}x"))),
                (r"\a\+", "ae\u{301}b c", Some((0, "ae\u{301}b"))),
                (
                    r"\w\{2}",
                    "e\u{301}e\u{301}e",
                    Some((0, "e\u{301}e\u{301}")),
                ),
                (
                    ".",
                    "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x",
                    Some((0, "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}")),
                ),
                (".", "\u{1F44D}\u{1F3FD}z", Some((0, "\u{1F44D}\u{1F3FD}"))),
                (
                    "[^x]",
                    "\u{1F1F0}\u{1F1F7}y",
                    Some((0, "\u{1F1F0}\u{1F1F7}")),
                ),
                (
                    r"\S\S",
                    "\u{1F1F0}\u{1F1F7}y",
                    Some((0, "\u{1F1F0}\u{1F1F7}y")),
                ),
                // a letter is not that letter with a composing character
                ("e", "e\u{301} e", Some((4, "e"))),
                ("e", "cafe\u{301}", None),
                // … and what composes with it is what comes after it
                ("e.", "e\u{301}x ey", Some((0, "e\u{301}"))),
                ("a.b", "a\u{300}\u{301}b", Some((0, "a\u{300}\u{301}b"))),
                ("[^e]", "e\u{301}x", Some((3, "x"))),
                (
                    ".v",
                    "\u{1112}\u{1161}\u{11AB}v",
                    Some((0, "\u{1112}\u{1161}\u{11AB}v")),
                ),
                ("x*", "\u{1F1F0}\u{1F1F7}x", Some((0, ""))),
                ("e*x", "e\u{301}x", Some((3, "x"))),
                (r"e\>", "e\u{301} e", Some((4, "e"))),
                (r"e\|x", "e\u{301}x", Some((3, "x"))),
                // unless the pattern has the composing character too
                (r"e\%u301", "e e\u{301}", Some((2, "e\u{301}"))),
                // a match of nothing is not inside a character
                ("x*", "e\u{301}", Some((0, ""))),
                // nothing changes for other text
                ("a.c", "abc", Some((0, "abc"))),
                (r"\(a\)\(b\)", "ab", Some((0, "ab"))),
                (r"a\zsb\zec", "abc", Some((1, "b"))),
            ],
        );
        let subs = submatches(r"\(.\)\(.\)", &COMPOSING_TEXT, "e\u{301}x").unwrap();
        assert_eq!(subs[1], Some((0, "e\u{301}".to_string())));
        assert_eq!(subs[2], Some((3, "x".to_string())));
        // a text of ASCII only asks for none of it
        assert_eq!(translate("a.c", &MAGIC).unwrap().regex(), "a[^\\n]c");
    }

    #[test]
    fn groups_and_alternation() {
        check(
            &MAGIC,
            &[
                (r"\(ab\)*c", "xababc", Some((1, "ababc"))),
                (r"\%(ab\)\+", "xabab", Some((1, "abab"))),
                (r"foo\|bar", "a bar foo", Some((2, "bar"))),
                (r"foo\|foobar", "foobar", Some((0, "foo"))),
                (r"a\(b\|c\)d", "abd acd", Some((0, "abd"))),
                (r"a\|", "b", Some((0, ""))),
                (r"\(\)", "b", Some((0, ""))),
            ],
        );

        // Submatches keep vim's numbering whatever else the pattern holds.
        let pattern = r"\(a\)\%(b\)\zs\(c\)\(x\)\=\ze\(d\)";
        let subs = submatches(pattern, &MAGIC, "-abcd-").unwrap();
        let text = |n: usize| subs[n].as_ref().map(|(_, text)| text.as_str());
        assert_eq!(text(0), Some("c"));
        assert_eq!(text(1), Some("a"));
        assert_eq!(text(2), Some("c"));
        assert_eq!(text(3), None);
        assert_eq!(text(4), Some("d"));
        assert_eq!(text(5), None);
    }

    #[test]
    fn multis() {
        check(
            &MAGIC,
            &[
                (r"a\+", "baaa", Some((1, "aaa"))),
                (r"ba\=", "baa", Some((0, "ba"))),
                (r"ba\?c", "bc", Some((0, "bc"))),
                (r"a\{2}", "aaa", Some((0, "aa"))),
                (r"a\{2,}", "a aaa", Some((2, "aaa"))),
                (r"a\{,2}", "aaa", Some((0, "aa"))),
                (r"a\{1,2}", "aaa", Some((0, "aa"))),
                (r"a\{2,1}", "aaa", Some((0, "aa"))),
                (r"a\{1,2\}", "aaa", Some((0, "aa"))),
                (r"a\{}", "aaa", Some((0, "aaa"))),
                (r"ba\{-}", "baa", Some((0, "b"))),
                (r"a\{-1,}", "aaa", Some((0, "a"))),
                (r"a\{-2,3}", "aaaa", Some((0, "aa"))),
                (r"a\{-,2}b", "aab", Some((0, "aab"))),
                (r"\va{2}b{-1,}", "aabb", Some((0, "aab"))),
                // A star with nothing to repeat matches itself.
                ("*a", "b*a", Some((1, "*a"))),
                ("^*a", "*a", Some((0, "*a"))),
                (r"\(*a\)", "b*a", Some((1, "*a"))),
                (r"x\|*a", "b*a", Some((1, "*a"))),
                (r"\v*a", "b*a", Some((1, "*a"))),
                (r"x\n*a", "x\n\na", Some((0, "x\n\na"))),
            ],
        );
    }

    #[test]
    fn match_start_and_end() {
        check(
            &MAGIC,
            &[
                (r"foo\zsbar", "bar foobar", Some((7, "bar"))),
                (r"foo\zebar", "foo foobar", Some((4, "foo"))),
                (r"a\zsb\zec", "abc", Some((1, "b"))),
                (r"a\zsb\|c\zsd", "cd", Some((1, "d"))),
                (r"x\zs", "xy", Some((1, ""))),
                (r"\zex", "ax", Some((1, ""))),
                (r"\(\zsa\)*", "aaa", Some((2, "a"))),
                (r"\vfoo\zs\d+", "foo123", Some((3, "123"))),
                (r"a\zs\=b", "ab", Some((1, "b"))),
                // A `\ze` passed before the start is ignored.
                (r"a\zeb\zsc", "abc", Some((2, "c"))),
                (r"\ze\zsa", "ba", Some((1, "a"))),
                (r"\zs\zea", "ba", Some((1, ""))),
            ],
        );
    }

    #[test]
    fn anchors_and_any_character() {
        check(
            &MAGIC,
            &[
                ("^b", "ab\nb", Some((3, "b"))),
                ("a$", "ab\na\nb", Some((3, "a"))),
                ("^$", "a\n\nb", Some((2, ""))),
                // Only at the start or end of a pattern, group or alternative.
                ("a^b", "a^b", Some((0, "a^b"))),
                ("a$b", "a$b", Some((0, "a$b"))),
                (r"\(^a\)", "ba\na", Some((3, "a"))),
                (r"\%(^a\)", "ba\na", Some((3, "a"))),
                (r"x\|^a", "ba\na", Some((3, "a"))),
                (r"\(a$\)", "ab\na", Some((3, "a"))),
                (r"a$\|x", "ab\na", Some((3, "a"))),
                (r"a$\nb", "a\nb", Some((0, "a\nb"))),
                (r"a$\c", "A$\nA", Some((3, "A"))),
                (r"a$\v|b", "a$\na", Some((3, "a"))),
                (r"a\n^b", "a\nb", Some((0, "a\nb"))),
                (r"\c^a", "ba\nA", Some((3, "A"))),
                // An escaped anchor is literal, and `\_` makes one work anywhere.
                (r"\^a", "a ^a", Some((2, "^a"))),
                (r"a\$", "a a$", Some((2, "a$"))),
                (r"a\n\_^b", "a\nb", Some((0, "a\nb"))),
                (r"a\_$\nb", "a\nb", Some((0, "a\nb"))),
                (r"a\_^b", "a^b", None),
                // `.` stops at a line end, `\_.` does not.
                ("a.*", "ab\nc", Some((0, "ab"))),
                (r"a\_.*", "ab\nc\n", Some((0, "ab\nc\n"))),
                (r"a\nc", "a\nc", Some((0, "a\nc"))),
                (r"\t\e\r\b", "\t\x1b\r\x08", Some((0, "\t\x1b\r\x08"))),
                (r"\%d65\%x42\%u0043\%o104", "ABCD", Some((0, "ABCD"))),
                (r"\%u20AC\%U0001F600", "€😀", Some((0, "€😀"))),
                (r"\%d46", "a.", Some((1, "."))),
                (r"fu\%[nction]", "func", Some((0, "func"))),
                (r"fu\%[nction]", "function", Some((0, "function"))),
                (r"\%[[ab]c]d", "acd", Some((0, "acd"))),
                (r"x\%[ab]\=", "xab", Some((0, "xab"))),
                // Accepted and without effect: engine choice, combining characters.
                (r"\%#=1ab", "ab", Some((0, "ab"))),
                (r"\Zab\%Cc", "abc", Some((0, "abc"))),
            ],
        );
    }

    #[test]
    fn last_substitute_string() {
        check(
            &AFTER_SUBSTITUTE,
            &[
                // It matches as text, not as a pattern.
                ("x~", "xabc xa.c", Some((5, "xa.c"))),
                (r"x\~", "xa.c x~", Some((5, "x~"))),
                (r"\vx~+", "xa.ca.c", Some((0, "xa.ca.c"))),
                (r"\Vx~", "xa.c x~", Some((5, "x~"))),
                (r"\Vx\~", "x~ xa.c", Some((3, "xa.c"))),
            ],
        );
        assert_eq!(
            translate("~", &MAGIC),
            Err(PatternError::Invalid(
                "E33: No previous substitute regular expression".into()
            ))
        );
    }

    #[test]
    fn bracket_expressions() {
        check(
            &MAGIC,
            &[
                ("[abc]\\+", "xcabd", Some((1, "cab"))),
                ("[a-c]\\+", "xcabd", Some((1, "cab"))),
                ("[^a-c]\\+", "abxyc", Some((2, "xy"))),
                // Where `]`, `^` and `-` are literal.
                ("[]a]\\+", "x]a]", Some((1, "]a]"))),
                ("[^]a]\\+", "]axy]", Some((2, "xy"))),
                ("[a^]\\+", "xa^", Some((1, "a^"))),
                ("[a-]\\+", "xa-a", Some((1, "a-a"))),
                ("[-a]\\+", "xa-a", Some((1, "a-a"))),
                ("[a-c-e]\\+", "xabc-ed", Some((1, "abc-e"))),
                // Without a closing bracket it is no collection.
                ("[a", "x[a", Some((1, "[a"))),
                ("[b-a", "x[b-a", Some((1, "[b-a"))),
                // Escapes.
                (r"[a\]b]\+", "xa]b", Some((1, "a]b"))),
                (r"[\^a]\+", "x^a", Some((1, "^a"))),
                (r"[a\-z]\+", "m-az", Some((1, "-az"))),
                (r"[\\a]\+", r"x\a", Some((1, r"\a"))),
                (
                    r"[\t\e\r\b\n]\+",
                    "x\t\x1b\r\x08\ny",
                    Some((1, "\t\x1b\r\x08\n")),
                ),
                (
                    r"[\d65\x42\o103\u20AC\U0001F600]\+",
                    "xABC€😀",
                    Some((1, "ABC€😀")),
                ),
                // Any other backslash is literal.
                (r"[\xyz]\+", r"a\xyz", Some((1, r"\xyz"))),
                (r"[\w]\+", r"a\w", Some((1, r"\w"))),
                // Characters special inside a regex class.
                ("[a&&b]\\+", "x&ab", Some((1, "&ab"))),
                ("[a~~b]\\+", "x~ab", Some((1, "~ab"))),
                ("[[a]\\+", "x[a", Some((1, "[a"))),
                ("[.]", "a.", Some((1, "."))),
                // Named classes.
                ("[[:alpha:]]\\+", "1ab2", Some((1, "ab"))),
                ("[[:alpha:][:digit:]_]\\+", "-ab1_ ", Some((1, "ab1_"))),
                ("[^[:space:]]\\+", " ab ", Some((1, "ab"))),
                ("[[:upper:]][[:lower:]]\\+", "aBcd", Some((1, "Bcd"))),
                ("[[:xdigit:]]\\+[[:punct:]]", "xfF0;", Some((1, "fF0;"))),
                ("a[[:blank:]]b", "a\tb", Some((0, "a\tb"))),
                (
                    "[[:return:][:tab:][:escape:][:backspace:]]\\+",
                    "a\r\t\x1b\x08",
                    Some((1, "\r\t\x1b\x08")),
                ),
                ("[[:ident:]]\\+", "-a1_é-", Some((1, "a1_é"))),
                ("[[:keyword:]]\\+", "-a1_한-", Some((1, "a1_한"))),
                ("[[:fname:]]\\+", " a/b.c ", Some((1, "a/b.c"))),
                ("[[:nope:]]\\+", "x:]ope[n:]]", Some((1, ":]"))),
                ("[[.a.][=b=]]\\+", "xab.", Some((1, "ab"))),
                // A negated collection stops at a line end; `\_[]` adds it.
                ("a[^x]c", "a\nc abc", Some((4, "abc"))),
                (r"a\_[^x]c", "a\nc abc", Some((0, "a\nc"))),
                (r"\_[ab]\+", "xa\nb1", Some((1, "a\nb"))),
                (r"a[\n]c", "a\nc", Some((0, "a\nc"))),
                (r"\v[a]{2}", "a aa", Some((2, "aa"))),
            ],
        );
    }

    #[test]
    fn character_classes() {
        check(
            &MAGIC,
            &[
                (r"\s\+", "a \t b", Some((1, " \t "))),
                (r"\S\+", " ab ", Some((1, "ab"))),
                (r"\w\+", "-ab_1é", Some((1, "ab_1"))),
                (r"\W\+", "a-é b", Some((1, "-é "))),
                (r"\d\+", "a123b", Some((1, "123"))),
                (r"\D\+", "12ab3", Some((2, "ab"))),
                (r"\a\+", "1abZ_", Some((1, "abZ"))),
                (r"\A\+", "ab1_c", Some((2, "1_"))),
                (r"\l\+", "ABcdE", Some((2, "cd"))),
                (r"\L\+", "abCD1e", Some((2, "CD1"))),
                (r"\u\+", "abCDe", Some((2, "CD"))),
                (r"\U\+", "ABcd1E", Some((2, "cd1"))),
                (r"\x\+", "g1aFh", Some((1, "1aF"))),
                (r"\X\+", "1gh-2", Some((1, "gh-"))),
                (r"\o\+", "9178", Some((1, "17"))),
                (r"\O\+", "1892", Some((1, "89"))),
                (r"\h\+", "1a_B2", Some((1, "a_B"))),
                (r"\H\+", "a12-b", Some((1, "12-"))),
                (r"\i\+", "-a1_é한", Some((1, "a1_é"))),
                (r"\I\+", "1a_é2", Some((1, "a_é"))),
                (r"\k\+", "-é×÷한😀_1 x", Some((1, "é×÷한😀_1"))),
                (r"\K\+", "1a한2", Some((1, "a한"))),
                (r"\f\+", " a/b.c-d ", Some((1, "a/b.c-d"))),
                (r"\F\+", "1/a2", Some((1, "/a"))),
                (r"\p\+", "\ta é\n", Some((1, "a é"))),
                (r"\P\+", "1a b2", Some((1, "a b"))),
                // Negated classes stop at a line end.
                (r"a\Sc", "a\nc abc", Some((4, "abc"))),
                (r"a\Dc", "a\nc abc", Some((4, "abc"))),
                (r"a\Wc", "a\nc a-c", Some((4, "a-c"))),
                // The `\_` forms also match a line end.
                (r"\_s\+", "a \n b", Some((1, " \n "))),
                (r"\_S\+", " a\nb ", Some((1, "a\nb"))),
                (r"\_w\+", "-a\nb-", Some((1, "a\nb"))),
                (r"\_W\+", "a-\n-b", Some((1, "-\n-"))),
                (r"\_d\+", "a1\n2b", Some((1, "1\n2"))),
                (r"\_D\+", "1a\nb2", Some((1, "a\nb"))),
                (r"\_a\+", "1a\nb1", Some((1, "a\nb"))),
                (r"\_A\+", "a1\n2b", Some((1, "1\n2"))),
                (r"\_l\+", "Aa\nbB", Some((1, "a\nb"))),
                (r"\_L\+", "aA\nBb", Some((1, "A\nB"))),
                (r"\_u\+", "aA\nBb", Some((1, "A\nB"))),
                (r"\_U\+", "Aa\nbB", Some((1, "a\nb"))),
                (r"\_x\+", "gf\n1g", Some((1, "f\n1"))),
                (r"\_X\+", "1g\nh2", Some((1, "g\nh"))),
                (r"\_k\+", "-a\n한-", Some((1, "a\n한"))),
                (r"\_i\+", "-a\né-", Some((1, "a\né"))),
                (r"\_h\+", "1a\n_1", Some((1, "a\n_"))),
            ],
        );
    }

    #[test]
    fn keyword_classes_follow_iskeyword() {
        // The Oracle's own value gives what no value gives.
        check(
            &iskeyword("@,48-57,_,192-255"),
            &[
                (r"\k\+", "-a1_한-", Some((1, "a1_한"))),
                (r"\K\+", "1a_2", Some((1, "a_"))),
                ("[[:keyword:]]\\+", "-a1_한-", Some((1, "a1_한"))),
                (r"\k\+", "a-b", Some((0, "a"))),
            ],
        );
        check(
            &iskeyword("@,48-57,_,192-255,-"),
            &[
                (r"\k\+", "µa-b c", Some((0, "µa-b"))),
                (r"\k\+", " x-한 ", Some((1, "x-한"))),
                (r"\K\+", "1-a2", Some((1, "-a"))),
                (r"\_k\+", "a-\nb c", Some((0, "a-\nb"))),
            ],
        );
        check(
            &iskeyword("a-c"),
            &[
                (r"\K\k", "ab1 c2d", Some((0, "ab"))),
                (r"\k\+", "dcbad", Some((1, "cba"))),
                // `ignorecase` does not reach a class.
                (r"\c\k\+", "ABab", Some((2, "ab"))),
            ],
        );
        check(
            &iskeyword("48-57"),
            &[
                ("[[:keyword:]]\\+ ", "ab1 c2d", Some((2, "1 "))),
                (r"\K", "12", None),
                (r"\k\+", "a12b", Some((1, "12"))),
            ],
        );
        // a part after `^` is taken out, and `@-@` is the character `@`
        check(
            &iskeyword("@,^a-c,@-@"),
            &[(r"\k\+", "abcd@e f", Some((3, "d@e")))],
        );
    }

    #[test]
    fn carriage_return_line_feed() {
        // The text of a document with CRLF line endings: the carriage return
        // is part of the line ending, as it is in the Oracle's buffer.
        check(
            &CRLF,
            &[
                ("a.", "a\r\nab", Some((3, "ab"))),
                ("a$", "ab\r\na\r\n", Some((4, "a"))),
                (r"a\_$", "ab\r\na\r\n", Some((4, "a"))),
                ("^$", "a\r\n\r\nb", Some((3, ""))),
                ("^b", "a\r\nb", Some((3, "b"))),
                (r"a\nb", "a\r\nb", Some((0, "a\r\nb"))),
                (r"a\S", "a\r\nab", Some((3, "ab"))),
                ("a[^x]", "a\r\nab", Some((3, "ab"))),
                ("a.*", "ab\r\nc", Some((0, "ab"))),
                (r"a\_.b", "a\r\nb", Some((0, "a\r\nb"))),
                (r"a\_sb", "a\r\nb", Some((0, "a\r\nb"))),
                (r"a\_s*b", "a \r\n b", Some((0, "a \r\n b"))),
                (r"a\_Sb", "a\r\nb", Some((0, "a\r\nb"))),
                (r"a\_[x]b", "a\r\nb", Some((0, "a\r\nb"))),
                (r"a\_[^x]b", "a\r\nb", Some((0, "a\r\nb"))),
                ("a[x\\n]b", "a\r\nb", Some((0, "a\r\nb"))),
                (r"a\_.*", "ab\r\nc\r\n", Some((0, "ab\r\nc\r\n"))),
                // A carriage return with no line feed after it is a
                // character of its line.
                ("a.b", "a\rb\r\n", Some((0, "a\rb"))),
                ("x.", "ab\r\nx\r\r\n", Some((4, "x\r"))),
                ("x..", "x\r\r\n", None),
                (r"\r", "ab\r\na\rb\r\n", Some((5, "\r"))),
                (r"a\rb", "a\rb\r\n", Some((0, "a\rb"))),
                (r"b\r", "ab\r\n", None),
                ("[^a]b", "a\rb\r\n", Some((1, "\rb"))),
                ("[^\\r]b", "a\rb\r\n", None),
                ("[^\\r]c", "\rc bc\r\n", Some((3, "bc"))),
                (r"a\Sb", "a\rb\r\n", Some((0, "a\rb"))),
                (r"x\_.y", "x\r\r\ny", None),
                (r"a\_.b", "a\rb", Some((0, "a\rb"))),
                (r"a\_[^x]b", "a\rb", Some((0, "a\rb"))),
                (".*", "a\rb\r\nc", Some((0, "a\rb"))),
            ],
        );
        // In any other document a carriage return is a character of its line.
        check(
            &MAGIC,
            &[
                ("a.", "a\r\nab", Some((0, "a\r"))),
                ("a$", "a\r\na\n", Some((3, "a"))),
            ],
        );
    }

    #[test]
    fn case_sensitivity() {
        check(
            &MAGIC,
            &[
                ("foo", "FOO foo", Some((4, "foo"))),
                (r"\cfoo", "FOO foo", Some((0, "FOO"))),
                (r"foo\c", "FOO foo", Some((0, "FOO"))),
            ],
        );
        check(
            &IGNORECASE,
            &[
                ("foo", "FOO foo", Some((0, "FOO"))),
                ("Foo", "FOO foo", Some((0, "FOO"))),
                (r"\Cfoo", "FOO foo", Some((4, "foo"))),
                (r"foo\C", "FOO foo", Some((4, "foo"))),
                // `\c` wins over `\C`.
                (r"\ca\C", "A", Some((0, "A"))),
                // Ranges follow the case setting, classes do not.
                ("[a-z]\\+", "ABcd", Some((0, "ABcd"))),
                (r"\u\+", "abCD", Some((2, "CD"))),
                (r"\l\+", "ABcd", Some((2, "cd"))),
                (r"\a\+", "éABcd", Some((2, "ABcd"))),
                ("[[:upper:]]\\+", "abCD", Some((2, "CD"))),
                ("[[:lower:]x]\\+", "ABXcd", Some((2, "Xcd"))),
            ],
        );
        check(
            &SMARTCASE,
            &[
                ("foo", "FOO Foo", Some((0, "FOO"))),
                ("Foo", "foo Foo", Some((4, "Foo"))),
                // An escaped letter is not an uppercase letter.
                (r"\Sfoo", "xFOO", Some((0, "xFOO"))),
                (r"\_Sfoo", "xFOO", Some((0, "xFOO"))),
                (r"foo\C", "FOO foo", Some((4, "foo"))),
                (r"Foo\c", "foo", Some((0, "foo"))),
            ],
        );
        // 'smartcase' does nothing without 'ignorecase'.
        check(
            &SMARTCASE_ONLY,
            &[
                ("foo", "FOO foo", Some((4, "foo"))),
                (r"Foo\c", "foo", Some((0, "foo"))),
            ],
        );
    }

    #[test]
    fn literal_prefix_conjunction_matches_the_whole_right_operand() {
        check(
            &MAGIC,
            &[(r"foo\&foobar", "foo foobar", Some((4, "foobar")))],
        );
    }

    #[test]
    fn translated_text() {
        let regex = |pattern, options| translate(pattern, options).unwrap().regex().to_string();
        assert_eq!(regex("foo", &MAGIC), "foo");
        assert_eq!(regex("foo", &IGNORECASE), "(?i)foo");
        assert_eq!(regex(r"\<a\+\>", &MAGIC), r"\b{start}a+\b{end}");
        assert_eq!(regex(r"^\(a\|b\)\{2,3}$", &MAGIC), "(?m:^)(a|b){2,3}(?m:$)");
        assert_eq!(regex(r"\va.b", &MAGIC), r"a[^\n]b");
        assert_eq!(regex(r"\Va.b", &MAGIC), r"a\.b");
        assert_eq!(regex(r"\d\S", &MAGIC), r"[0-9][^ \t\n]");
    }

    #[test]
    fn unsupported_constructs() {
        let rows = [
            (r"foo\(bar\)\@=", r"\@="),
            (r"foo\(bar\)\@!", r"\@!"),
            (r"\(foo\)\@<=bar", r"\@<="),
            (r"\(foo\)\@<!bar", r"\@<!"),
            (r"\(foo\)\@3<=bar", r"\@<="),
            (r"\(foo\)\@>bar", r"\@>"),
            (r"\vfoo(bar)@=", r"\@="),
            (r"\vfoo(bar)@!", r"\@!"),
            (r"\v(foo)@<=bar", r"\@<="),
            (r"\v(foo)@<!bar", r"\@<!"),
            (r"\v(foo)@>bar", r"\@>"),
            (r"\(a\)\1", r"\1"),
            (r"\(a\)\9", r"\9"),
            (r"\v(a)\1", r"\1"),
            (r"\V\(a\)\2", r"\2"),
            (r"a\%Vb", r"\%V"),
            (r"a\%#", r"\%#"),
            (r"\%23la", r"\%23l"),
            (r"\%<23la", r"\%<23l"),
            (r"\%>23la", r"\%>23l"),
            (r"\%.la", r"\%.l"),
            (r"\%5ca", r"\%5c"),
            (r"\%>5ca", r"\%>5c"),
            (r"\%5va", r"\%5v"),
            (r"\%<.va", r"\%<.v"),
            (r"\%^a", r"\%^"),
            (r"a\%$", r"\%$"),
            (r"\%'ma", r"\%'m"),
            (r"\%<'ma", r"\%<'m"),
            (r"\%>'ma", r"\%>'m"),
            (r"\v%Va", r"\%V"),
            (r"\v%23la", r"\%23l"),
            (r".*b\&a", r"\&"),
            (r"\vfoo&bar", r"\&"),
        ];
        for (pattern, construct) in rows {
            let err = translate(pattern, &MAGIC).unwrap_err();
            assert_eq!(
                err,
                PatternError::Unsupported(construct.into()),
                "{pattern:?}"
            );
            assert_eq!(err.to_string(), format!("unsupported pattern: {construct}"));
        }
    }

    #[test]
    fn invalid_patterns() {
        // the messages are the Oracle's, word for word
        let limits = "E870: (NFA regexp) Error reading repetition limits";
        let rows = [
            (r"\(a", r"E54: Unmatched \(".to_string()),
            (r"\v(a", r"E54: Unmatched (".to_string()),
            (r"\%(a", r"E53: Unmatched \%(".to_string()),
            (r"\v%(a", r"E53: Unmatched %(".to_string()),
            (r"a\)", r"E55: Unmatched \)".to_string()),
            (r"\va)", r"E55: Unmatched )".to_string()),
            (
                r"a**",
                "E871: (NFA regexp) Can't have a multi follow a multi".to_string(),
            ),
            (
                r"a\+\?",
                "E871: (NFA regexp) Can't have a multi follow a multi".to_string(),
            ),
            (
                r"a*\{2}",
                "E871: (NFA regexp) Can't have a multi follow a multi".to_string(),
            ),
            (
                r"\va++",
                "E871: (NFA regexp) Can't have a multi follow a multi".to_string(),
            ),
            (r"\+a", r"E866: (NFA regexp) Misplaced +".to_string()),
            (r"a\c*", r"E866: (NFA regexp) Misplaced *".to_string()),
            // After `^` a star matches itself, but not past a flag.
            (r"^\c*", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"^\C*", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"^\m*", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"x\|^\c*", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"\(^\c*\)", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"\M^\c\*", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"\n\c*", r"E866: (NFA regexp) Misplaced *".to_string()),
            (r"\M\*a", r"E866: (NFA regexp) Misplaced *".to_string()),
            (
                r"a\zs*",
                r"E888: (NFA regexp) cannot repeat \zs".to_string(),
            ),
            (
                r"a\ze\{2}",
                r"E888: (NFA regexp) cannot repeat \ze".to_string(),
            ),
            (r"\{2}", r"E866: (NFA regexp) Misplaced {".to_string()),
            (r"\v{x}", r"E866: (NFA regexp) Misplaced {".to_string()),
            (r"a\|\=", r"E866: (NFA regexp) Misplaced =".to_string()),
            (r"\?", r"E866: (NFA regexp) Misplaced ?".to_string()),
            (r"\@=", r"E866: (NFA regexp) Misplaced @".to_string()),
            (
                r"a\{2",
                format!("E554: Syntax error in \\{{...}}\n{limits}"),
            ),
            (
                r"a\{x}",
                format!("E554: Syntax error in \\{{...}}\n{limits}"),
            ),
            (r"\va{2", format!("E554: Syntax error in {{...}}\n{limits}")),
            (r"a\@x", r"E869: (NFA) Unknown operator '\@x'".to_string()),
            (r"a\@1x", r"E869: (NFA) Unknown operator '\@x'".to_string()),
            (r"a\@", r"E869: (NFA) Unknown operator '\@".to_string()),
            (
                r"[c-a]",
                "E944: Reverse range in character class".to_string(),
            ),
            (
                r"\%d",
                r"E678: Invalid character after \%[dxouU]".to_string(),
            ),
            (
                r"\%xg",
                r"E678: Invalid character after \%[dxouU]".to_string(),
            ),
            (r"\%q", r"E867: (NFA) Unknown operator '\%q'".to_string()),
            (r"\v%q", r"E867: (NFA) Unknown operator '\%q'".to_string()),
            (r"\%", r"E867: (NFA) Unknown operator '\%".to_string()),
            (r"\%23", r"E867: (NFA) Unknown operator '\%".to_string()),
            (r"\%23x", r"E867: (NFA) Unknown operator '\%x'".to_string()),
            (r"\%é", r"E867: (NFA) Unknown operator '\%<e9>'".to_string()),
            (
                r"\_q",
                "E877: (NFA regexp) Invalid character class: 113".to_string(),
            ),
            (
                r"\_é",
                "E877: (NFA regexp) Invalid character class: 233".to_string(),
            ),
            (
                r"\_",
                "E865: (NFA) Regexp end encountered prematurely".to_string(),
            ),
            (r"\z(a\)", r"E66: \z( not allowed here".to_string()),
            (r"\z1", r"E67: \z1 - \z9 not allowed here".to_string()),
            (r"\zq", r"E867: (NFA) Unknown operator '\zq'".to_string()),
            (r"\z", r"E867: (NFA) Unknown operator '\z".to_string()),
            (r"\%[", r"E69: Missing ] after \%[".to_string()),
            (r"\%[]x", r"E70: Empty \%[]".to_string()),
            (r"\v%[]", r"E70: Empty %[]".to_string()),
            (r"\%[a\|b]", r"E866: (NFA regexp) Misplaced |".to_string()),
            (r"\%[a\&]", r"E866: (NFA regexp) Misplaced &".to_string()),
            (r"a\%[b*]", r"E866: (NFA regexp) Misplaced *".to_string()),
            (
                r"\(a\)\(b\)\(c\)\(d\)\(e\)\(f\)\(g\)\(h\)\(i\)\(j\)",
                r"E872: (NFA regexp) Too many '('".to_string(),
            ),
        ];
        for (pattern, message) in rows {
            let err = translate(pattern, &MAGIC).unwrap_err();
            assert_eq!(err, PatternError::Invalid(message.clone()), "{pattern:?}");
            assert_eq!(err.to_string(), message);
        }
    }

    /// Nothing panics, and whatever translates is a pattern the engine accepts.
    fn translates_to_valid_regex(pattern: &str) -> bool {
        let with_dash = iskeyword("@,48-57,_,192-255,-");
        [MAGIC, NOMAGIC, AFTER_SUBSTITUTE, CRLF, with_dash]
            .iter()
            .all(|options| {
                match translate(pattern, options) {
                    // A repeat count can be beyond what the engine compiles.
                    Ok(translation) => {
                        pattern.contains(|c: char| c.is_ascii_digit())
                            || Regex::new(translation.regex()).is_ok()
                    }
                    Err(_) => true,
                }
            })
    }

    #[test]
    fn every_short_pattern_translates_to_a_valid_regex() {
        let pieces = [
            "\\", "v", "V", "(", ")", "|", "[", "]", "^", "$", "*", "{", "}", "@", "%", "_", "z",
            "~", "a", "=", "M", "m", "c", "&", ".", "+", "?", "-", ",", "<", ">", "!", "s", "e",
            "n", "d", "u", "x", ":", "#", "'", "\n", "é", "k", "K", "\r",
        ];
        // Every pair, and every triple of the pieces that carry the syntax.
        let core = &pieces[..20];
        for a in pieces {
            assert!(translates_to_valid_regex(a), "{a:?}");
            for b in pieces {
                let pattern = format!("{a}{b}");
                assert!(translates_to_valid_regex(&pattern), "{pattern:?}");
            }
        }
        for a in core {
            for b in core {
                for c in core {
                    let pattern = format!("{a}{b}{c}");
                    assert!(translates_to_valid_regex(&pattern), "{pattern:?}");
                }
            }
        }
    }

    quickcheck::quickcheck! {
        fn any_pattern_translates_to_a_valid_regex(pattern: String) -> bool {
            translates_to_valid_regex(&pattern)
        }

        fn any_replacement_expands(text: String, previous: Option<String>, magic: bool) -> bool {
            if let Ok(replacement) = Replacement::new(&text, previous.as_deref(), magic) {
                replacement.expand(|n| (n < 3).then_some("Match"));
            }
            true
        }
    }

    /// Expands `replacement` for the match "foo bar" with the submatches
    /// "foo" and "bar".
    fn expand(replacement: &str, previous: Option<&str>, magic: bool) -> String {
        let submatches = ["foo bar", "foo", "bar"];
        Replacement::new(replacement, previous, magic)
            .unwrap()
            .expand(|n| submatches.get(n).copied())
    }

    #[test]
    fn replacement_expansion() {
        let rows = [
            ("x", "x"),
            ("[&]", "[foo bar]"),
            (r"[\0]", "[foo bar]"),
            (r"\2 \1", "bar foo"),
            // A submatch that did not take part is empty.
            (r"[\3\9]", "[]"),
            (r"\&", "&"),
            (r"a\\b", r"a\b"),
            (r"a\tb", "a\tb"),
            (r"a\bb", "a\x08b"),
            // `\r` breaks the line and so does a literal carriage return;
            // `\n` is a NUL.
            (r"a\rb", "a\nb"),
            ("a\rb", "a\nb"),
            ("a\\\rb", "a\rb"),
            (r"a\nb", "a\0b"),
            // A backslash before any other character is dropped.
            (r"\q\/", "q/"),
            (r"a\", r"a\"),
            // Case.
            (r"\u&", "Foo bar"),
            (r"\U&", "FOO BAR"),
            (r"\U&\E &", "FOO BAR foo bar"),
            (r"\U\1\e \2", "FOO bar"),
            (r"\L\u&", "Foo bar"),
            (r"\U\l&", "fOO BAR"),
            (r"\Uab\ucd\LEF\uGH", "ABCDefGh"),
            (r"\ux\uy \u\lz \l\uq", "XY z Q"),
            (r"\u\Lxyz \Uab\lCD", "Xyz ABcD"),
            (r"\lABC \LABC", "aBC abc"),
            (r"\U\u\E\1", "foo"),
            // Without a previous substitute string `~` is empty.
            ("[~]", "[]"),
            (r"\~", "~"),
        ];
        for (replacement, expected) in rows {
            assert_eq!(expand(replacement, None, true), expected, "{replacement:?}");
        }
    }

    #[test]
    fn replacement_without_magic() {
        let rows = [
            ("&", "&"),
            (r"\&", "foo bar"),
            ("~", "~"),
            (r"\~", "prev"),
            (r"\1\u\2", "fooBar"),
        ];
        for (replacement, expected) in rows {
            assert_eq!(
                expand(replacement, Some("prev"), false),
                expected,
                "{replacement:?}"
            );
        }
    }

    #[test]
    fn previous_replacement() {
        // The previous string is inserted before expansion, so its `&` and
        // `\1` refer to the current match.
        assert_eq!(
            expand("~~", Some(r"<\1&>"), true),
            "<foofoo bar><foofoo bar>"
        );
        assert_eq!(expand(r"\~&", Some("q"), true), "~foo bar");

        // What the next `~` stands for.
        let replacement = Replacement::new(r"a~\~", Some("b&"), true).unwrap();
        assert_eq!(replacement.as_str(), r"ab&\~");
        let replacement = Replacement::new(r"a~\~", Some("b&"), false).unwrap();
        assert_eq!(replacement.as_str(), "a~b&");
    }

    #[test]
    fn expression_replacement_is_unsupported() {
        assert_eq!(
            Replacement::new(r"\=submatch(0)", None, true),
            Err(PatternError::Unsupported(r"\=".into()))
        );
    }
}
