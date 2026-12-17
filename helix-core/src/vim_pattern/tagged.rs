//! A view of the rope on which the engine's directional word assertions see
//! `iskeyword`. Each scalar is bracketed by two tags of the same word class.
//! The payload remains the original scalar (so classes and case folding keep
//! their meaning). NUL padding makes every original byte offset `b` map to
//! `3*b`, without an offset table. Only the cursor's current chunk is copied.

use super::Translation;
use crate::RopeSlice;
use helix_stdx::rope::{Regex, RopeSliceExt};
use regex_cursor::regex_automata::util::{captures::Captures, primitives::NonMaxUsize};
use regex_cursor::{Cursor, Input, RopeyCursor};
use regex_syntax::ast::{self, Ast};

/// Bracket *one scalar* at a time, before the engine folds literals or
/// simplifies repetitions. Leave the groups, flags, alternatives and
/// quantifiers where they were; every inserted group is noncapturing.
fn regex(pattern: &str) -> Option<Regex> {
    const TAG: &str = r"[w!c?\r\n]";
    let ast = ast::parse::Parser::new().parse(pattern).ok()?;
    let mut pending = vec![&ast];
    let mut out = String::new();
    let mut from = 0;
    while let Some(node) = pending.pop() {
        let span = node.span();
        let start = span.start.offset;
        let end = span.end.offset;
        if start < from {
            continue;
        }
        match node {
            Ast::Concat(c) => pending.extend(c.asts.iter().rev()),
            Ast::Alternation(a) => pending.extend(a.asts.iter().rev()),
            Ast::Group(g) => pending.push(&g.ast),
            Ast::Repetition(r) => pending.push(&r.ast),
            Ast::Literal(_)
            | Ast::Dot(_)
            | Ast::ClassUnicode(_)
            | Ast::ClassPerl(_)
            | Ast::ClassBracketed(_) => {
                out.push_str(&pattern[from..start]);
                if pattern[start..].starts_with(super::LONE_CR) {
                    // CR in CRLF has a different tag from a lone CR. The
                    // latter is a regular payload, even if it is a keyword.
                    out.push_str(r"(?:[c?]\r[c?])");
                    from = start + super::LONE_CR.len();
                } else {
                    out.push_str("(?:");
                    out.push_str(TAG);
                    out.push_str(&pattern[start..end]);
                    out.push_str(r"\x00{0,6}");
                    out.push_str(TAG);
                    out.push(')');
                    from = end;
                }
            }
            Ast::Assertion(a)
                if matches!(
                    a.kind,
                    ast::AssertionKind::WordBoundaryStart | ast::AssertionKind::WordBoundaryEnd
                ) =>
            {
                out.push_str(&pattern[from..start]);
                out.push_str("(?-u:");
                out.push_str(&pattern[start..end]);
                out.push(')');
                from = end;
            }
            _ => {}
        }
    }
    out.push_str(&pattern[from..]);
    Regex::new(&out).ok()
}

/// The engine always returns captures in bytes of the original rope.
#[derive(Clone, Debug)]
pub(crate) enum Matcher {
    Rope(Regex),
    Tagged {
        regex: Regex,
        keywords: regex::Regex,
        crlf: bool,
    },
}

impl Translation {
    pub(crate) fn matcher(&self, crlf: bool) -> Option<Matcher> {
        match &self.tagged_keywords {
            None => Some(Matcher::Rope(Regex::new(self.regex()).ok()?)),
            Some(class) => Some(Matcher::Tagged {
                regex: regex(self.regex())?,
                keywords: regex::Regex::new(&format!("^[{class}]$")).ok()?,
                crlf,
            }),
        }
    }
}

impl Matcher {
    pub(crate) fn captures_at(&self, text: RopeSlice, mut from: usize) -> Option<Captures> {
        let (regex, keywords, crlf) = match self {
            Self::Rope(regex) => {
                let mut captures = regex.create_captures();
                regex.search_captures(text.regex_input_at_bytes(from..), &mut captures);
                captures.get_group(0)?;
                return Some(captures);
            }
            Self::Tagged {
                regex,
                keywords,
                crlf,
            } => (regex, keywords, *crlf),
        };
        let mut captures = regex.create_captures();
        loop {
            regex.search_captures(
                TaggedCursor::input(text, from, keywords, crlf),
                &mut captures,
            );
            let at = captures.get_group(0)?.start;
            let i = text.byte_to_char(at / 3);
            if 3 * text.char_to_byte(i) == at {
                for slot in captures.slots_mut().iter_mut().flatten() {
                    *slot = NonMaxUsize::new(slot.get() / 3).unwrap();
                }
                return Some(captures);
            }
            // An unanchored regex may start inside a frame (even its
            // payload can look like a tag). Retry at the next real scalar.
            from = text.char_to_byte(i + 1);
        }
    }
}

struct TaggedCursor<'a> {
    source: RopeyCursor<'a>,
    text: RopeSlice<'a>,
    keywords: &'a regex::Regex,
    crlf: bool,
    chunk: Vec<u8>,
}

impl<'a> TaggedCursor<'a> {
    fn input(
        text: RopeSlice<'a>,
        from: usize,
        keywords: &'a regex::Regex,
        crlf: bool,
    ) -> Input<Self> {
        let mut cursor = Self {
            source: RopeyCursor::at(text, from),
            text,
            keywords,
            crlf,
            chunk: Vec::new(),
        };
        cursor.encode();
        Input::new(cursor).range(3 * from..)
    }
    fn encode(&mut self) {
        self.chunk.clear();
        for (offset, c) in std::str::from_utf8(self.source.chunk())
            .unwrap()
            .char_indices()
        {
            let mut bytes = [0; 4];
            let scalar = c.encode_utf8(&mut bytes);
            let tag = match c {
                '\n' => b'\n',
                '\r' if self.crlf => {
                    let next = self.source.offset() + offset + 1;
                    if self.text.get_byte(next) == Some(b'\n') {
                        b'\r'
                    } else if self.keywords.is_match(scalar) {
                        b'c'
                    } else {
                        b'?'
                    }
                }
                _ if self.keywords.is_match(scalar) => b'w',
                _ => b'!',
            };
            self.chunk.push(tag);
            self.chunk.extend_from_slice(scalar.as_bytes());
            self.chunk
                .extend(std::iter::repeat_n(0, 2 * (scalar.len() - 1)));
            self.chunk.push(tag);
        }
    }
}

impl Cursor for TaggedCursor<'_> {
    fn chunk(&self) -> &[u8] {
        &self.chunk
    }
    fn advance(&mut self) -> bool {
        if !self.source.advance() {
            return false;
        }
        self.encode();
        true
    }
    fn backtrack(&mut self) -> bool {
        if !self.source.backtrack() {
            return false;
        }
        self.encode();
        true
    }
    fn total_bytes(&self) -> Option<usize> {
        self.source.total_bytes().map(|n| 3 * n)
    }
    fn offset(&self) -> usize {
        3 * self.source.offset()
    }
}
