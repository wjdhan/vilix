use std::{borrow::Cow, collections::HashMap, iter};

use anyhow::Result;
use arc_swap::access::DynAccess;
use helix_core::NATIVE_LINE_ENDING;

use crate::{
    clipboard::{ClipboardError, ClipboardProvider, ClipboardType},
    Editor,
};

/// The type of a Register: how its text was taken and is put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterKind {
    Charwise,
    Linewise,
    /// A rectangle of text, `width` screen columns wide.
    Blockwise {
        width: usize,
    },
}

/// What a Register holds: text and its type.
///
/// Lines are separated by `\n` whatever the line ending of the buffer the
/// text came from. Linewise text ends with `\n`; the lines of blockwise text
/// are the rows of the rectangle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub text: String,
    pub kind: RegisterKind,
}

impl Content {
    pub fn new(text: impl Into<String>, kind: RegisterKind) -> Self {
        Content {
            text: text.into(),
            kind,
        }
    }

    /// Text whose type nobody recorded, such as the system clipboard filled
    /// by another program: linewise if it ends with a line ending.
    pub fn untyped(text: String) -> Self {
        let text = text.replace("\r\n", "\n");
        let kind = if text.ends_with('\n') {
            RegisterKind::Linewise
        } else {
            RegisterKind::Charwise
        };
        Content { text, kind }
    }

    /// The lines of the text, without line endings.
    pub fn lines(&self) -> Vec<&str> {
        let text = match self.kind {
            RegisterKind::Linewise => self.text.strip_suffix('\n').unwrap_or(&self.text),
            _ => &self.text,
        };
        text.split('\n').collect()
    }

    /// This text with `more` appended, as writing to `"A` appends to `"a`:
    /// linewise text makes the whole linewise, and charwise text continues
    /// in its last line.
    fn appended(&self, more: &Content) -> Content {
        let mut lines: Vec<String> = self.lines().into_iter().map(String::from).collect();
        let mut added = more.lines().into_iter();
        let kind = if more.kind == RegisterKind::Linewise {
            RegisterKind::Linewise
        } else {
            self.kind
        };
        if kind == RegisterKind::Charwise {
            if let (Some(last), Some(first)) = (lines.last_mut(), added.next()) {
                last.push_str(first);
            }
        }
        lines.extend(added.map(String::from));
        let mut text = lines.join("\n");
        if kind == RegisterKind::Linewise {
            text.push('\n');
        }
        Content { text, kind }
    }
}

/// The names in the order `:registers` lists them.
pub const NAMES: &str = "\"0123456789abcdefghijklmnopqrstuvwxyz-*+.:%#/";

/// Whether `name` can follow `"` in Normal mode.
pub fn is_name(name: char) -> bool {
    name.is_ascii_alphanumeric() || "\"-_.:%#/*+".contains(name)
}

/// Whether a yank or a delete may name the register: `.`, `:`, `%` and `/`
/// are read-only.
pub fn is_writable(name: char) -> bool {
    is_name(name) && !".:%/".contains(name)
}

/// A key-value store for saving sets of values.
///
/// Each register corresponds to a `char`. Most chars can be used to store any set of
/// values but a few chars are "special registers". Special registers have unique
/// behaviors when read or written to:
///
/// * Black hole (`_`): all values read and written are discarded
/// * Selection indices (`#`): index number of each selection starting at 1
/// * Last inserted text (`.`): written by the vim engine only
/// * Document path (`%`): filename of the current buffer
/// * System clipboard (`*`)
/// * Primary clipboard (`+`)
///
/// The vim engine reads and writes through [`Registers::content`],
/// [`Registers::yank`] and [`Registers::delete`], which know where vim puts
/// text. The methods inherited from Helix (`read`, `write`, `push`, …) keep
/// several values per register; the prompt keeps its history that way in `:`
/// and `/`, whose newest value is what vim sees.
pub struct Registers {
    /// The register the unnamed register `"` shows: the one written last.
    unnamed: Option<char>,
    /// Whether the text of a register was taken charwise or linewise.
    kinds: HashMap<char, RegisterKind>,
    /// The mapping of register to values.
    /// Values are stored in reverse order when inserted with `Registers::write`.
    /// The order is reversed again in `Registers::read`. This allows us to
    /// efficiently prepend new values in `Registers::push`.
    inner: HashMap<char, Vec<String>>,
    /// When each register was written last ([`crate::stamp::now`]).
    times: HashMap<char, u64>,
    clipboard_provider: Box<dyn DynAccess<ClipboardProvider>>,
    pub last_search_register: char,
}

impl Registers {
    pub fn new(clipboard_provider: Box<dyn DynAccess<ClipboardProvider>>) -> Self {
        Self {
            unnamed: None,
            kinds: Default::default(),
            inner: Default::default(),
            times: Default::default(),
            clipboard_provider,
            last_search_register: '/',
        }
    }

    pub fn read<'a>(&'a self, name: char, editor: &'a Editor) -> Option<RegisterValues<'a>> {
        if name == '/' {
            let pattern = editor.search.borrow().last.as_ref()?.pattern.clone();
            return Some(RegisterValues::new(iter::once(Cow::Owned(pattern))));
        }
        if name == ':' {
            let line = self.inner.get(&name)?.last()?;
            return Some(RegisterValues::new(iter::once(Cow::from(line))));
        }
        self.history(name, editor)
    }

    /// All entries of a prompt history, newest first. Reading register `:`
    /// exposes only the most recent Ex line.
    pub fn history<'a>(&'a self, name: char, editor: &'a Editor) -> Option<RegisterValues<'a>> {
        match name {
            '_' => Some(RegisterValues::new(iter::empty())),
            '"' => self
                .inner
                .get(&self.unnamed.unwrap_or('0'))
                .map(|values| RegisterValues::new(values.iter().map(Cow::from).rev())),
            '#' => {
                let (view, doc) = current_ref!(editor);
                let selections = doc.selection(view.id).len();
                // ExactSizeIterator is implemented for Range<usize> but
                // not RangeInclusive<usize>.
                Some(RegisterValues::new(
                    (0..selections).map(|i| (i + 1).to_string().into()),
                ))
            }
            '.' => self
                .inner
                .get(&name)
                .map(|values| RegisterValues::new(values.iter().map(Cow::from).rev())),
            '%' => {
                let path = doc!(editor).display_name();
                Some(RegisterValues::new(iter::once(path)))
            }
            '*' | '+' => Some(read_from_clipboard(
                &self.clipboard_provider.load(),
                self.inner.get(&name),
                match name {
                    '+' => ClipboardType::Clipboard,
                    '*' => ClipboardType::Selection,
                    _ => unreachable!(),
                },
            )),
            _ => self
                .inner
                .get(&name)
                .map(|values| RegisterValues::new(values.iter().map(Cow::from).rev())),
        }
    }

    pub fn write(&mut self, name: char, mut values: Vec<String>) -> Result<()> {
        // what is written this way has no type until the vim engine gives it one
        self.kinds.remove(&name);
        match name {
            '_' => Ok(()),
            '"' => {
                self.unnamed = Some('0');
                self.write('0', values)
            }
            '#' | '.' | '%' => Err(anyhow::anyhow!("Register {name} does not support writing")),
            '*' | '+' => {
                let contents = values.join(NATIVE_LINE_ENDING.as_str());
                // store values first in case clipboard write fails
                values.reverse();
                self.inner.insert(name, values);
                self.clipboard_provider.load().set_contents(
                    &contents,
                    match name {
                        '+' => ClipboardType::Clipboard,
                        '*' => ClipboardType::Selection,
                        _ => unreachable!(),
                    },
                )?;
                Ok(())
            }
            _ => {
                values.reverse();
                self.inner.insert(name, values);
                self.times.insert(name, crate::stamp::now());
                Ok(())
            }
        }
    }

    /// The newest entry of the history `name`.
    pub fn newest(&self, name: char) -> Option<String> {
        self.inner
            .get(&name)
            .and_then(|values| values.last().cloned())
    }

    /// Takes the newest entry of the history `name` away again: the line
    /// that was entered is not the one the register holds.
    pub fn forget_newest(&mut self, name: char) {
        if let Some(values) = self.inner.get_mut(&name) {
            values.pop();
        }
    }

    pub fn push(&mut self, name: char, mut value: String) -> Result<()> {
        match name {
            '_' => Ok(()),
            '"' => {
                let name = *self.unnamed.get_or_insert('0');
                self.push(name, value)
            }
            '#' | '.' | '%' => Err(anyhow::anyhow!("Register {name} does not support pushing")),
            '*' | '+' => {
                let clipboard_type = match name {
                    '+' => ClipboardType::Clipboard,
                    '*' => ClipboardType::Selection,
                    _ => unreachable!(),
                };
                let contents = self
                    .clipboard_provider
                    .load()
                    .get_contents(&clipboard_type)?;
                let saved_values = self.inner.entry(name).or_default();

                if !contents_are_saved(saved_values, &contents) {
                    anyhow::bail!("Failed to push to register {name}: clipboard does not match register contents");
                }

                saved_values.push(value.clone());
                if !contents.is_empty() {
                    value.push_str(NATIVE_LINE_ENDING.as_str());
                }
                value.push_str(&contents);
                self.clipboard_provider
                    .load()
                    .set_contents(&value, clipboard_type)?;

                Ok(())
            }
            _ => {
                self.inner.entry(name).or_default().push(value);
                self.times.insert(name, crate::stamp::now());
                Ok(())
            }
        }
    }

    pub fn first<'a>(&'a self, name: char, editor: &'a Editor) -> Option<Cow<'a, str>> {
        self.read(name, editor).and_then(|mut values| values.next())
    }

    pub fn last<'a>(&'a self, name: char, editor: &'a Editor) -> Option<Cow<'a, str>> {
        self.read(name, editor)
            .and_then(|mut values| values.next_back())
    }

    pub fn iter_preview(&self) -> impl Iterator<Item = (char, &str)> {
        self.inner
            .iter()
            .filter(|(name, _)| !matches!(name, '*' | '+'))
            .map(|(name, values)| {
                let preview = values
                    .last()
                    .and_then(|s| s.lines().next())
                    .unwrap_or("<empty>");

                (*name, preview)
            })
            .chain(
                [
                    ('_', "<empty>"),
                    ('#', "<selection indices>"),
                    ('.', "<selection contents>"),
                    ('%', "<document path>"),
                    ('+', "<system clipboard>"),
                    ('*', "<primary clipboard>"),
                ]
                .iter()
                .copied(),
            )
    }

    /// Stores the text typed in the last Insert-mode session as register `.`,
    /// which [`Registers::write`] refuses as read-only.
    pub fn set_last_inserted(&mut self, text: String) {
        self.inner.insert('.', vec![text]);
        self.kinds.insert('.', RegisterKind::Charwise);
    }

    /// What the register `name` holds, as `"{name}p` puts it; `None` for the
    /// unnamed register. An empty register holds nothing.
    ///
    /// The unnamed register shows the register written last, or the system
    /// clipboard when the `clipboard` option links it. The read-only
    /// registers are `.` (the text inserted last), `:` (the last command
    /// line), `/` (the last search pattern), `%` (the name of the current
    /// file) and `#` (the name of the alternate file).
    pub fn content(&self, name: Option<char>, editor: &Editor) -> Option<Content> {
        let name = match name {
            None | Some('"') => {
                let linked = linked_clipboards(&editor.options.clipboard)
                    .last()
                    .and_then(|&clipboard| self.content(Some(clipboard), editor));
                if linked.is_some() {
                    return linked;
                }
                self.unnamed.unwrap_or('0')
            }
            Some(name) => name.to_ascii_lowercase(),
        };
        let typed = |text: String| match self.kinds.get(&name) {
            Some(&kind) => Content { text, kind },
            None => Content::untyped(text),
        };
        match name {
            '_' => None,
            '%' => {
                let path = doc!(editor).relative_path()?;
                Some(Content::new(path.to_string_lossy(), RegisterKind::Charwise))
            }
            '#' => {
                let view = view!(editor);
                if let Some(path) = &view.alternate_file {
                    let path = helix_stdx::path::get_relative_path(path);
                    return Some(Content::new(path.to_string_lossy(), RegisterKind::Charwise));
                }
                let alternate = view.docs_access_history.last()?;
                let path = editor.documents.get(alternate)?.relative_path()?;
                Some(Content::new(path.to_string_lossy(), RegisterKind::Charwise))
            }
            // the newest line of the history the prompt keeps
            ':' => {
                let text = self.inner.get(&name)?.last()?;
                Some(Content::new(text.as_str(), RegisterKind::Charwise))
            }
            // the last search pattern; the register itself holds the
            // search history
            '/' => {
                let search = editor.search.borrow();
                let last = search.last.as_ref()?;
                Some(Content::new(last.pattern.as_str(), RegisterKind::Charwise))
            }
            '*' | '+' => {
                let saved = self.inner.get(&name).and_then(|values| values.last());
                let text = self.first(name, editor)?.into_owned();
                if saved == Some(&text) {
                    Some(typed(text))
                } else if text.is_empty() {
                    None
                } else {
                    Some(Content::untyped(text))
                }
            }
            _ => {
                let values = self.inner.get(&name)?;
                let text = values
                    .iter()
                    .rev()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
                Some(typed(text))
            }
        }
    }

    /// Gives the register `name` its text and type, as nothing but a yank or
    /// a delete of the vim engine does. `*` and `+` also go to the system
    /// clipboard.
    pub fn set(&mut self, name: char, content: Content) {
        if let Some(endpoint) = Self::endpoint(name) {
            if let Err(error) = self
                .clipboard_provider
                .load()
                .set_contents(&content.text, endpoint)
            {
                log::error!("Failed to write the clipboard register {name}: {error}");
            }
        }
        self.cache(name, content);
    }

    /// Explicit transfers never cache a clipboard write that didn't succeed.
    pub fn set_checked(&mut self, name: char, content: Content) -> Result<()> {
        if let Some(endpoint) = Self::endpoint(name) {
            self.clipboard_provider
                .load()
                .set_checked(&content.text, endpoint)?;
        }
        self.cache(name, content);
        Ok(())
    }

    fn endpoint(name: char) -> Option<ClipboardType> {
        match name {
            '+' => Some(ClipboardType::Clipboard),
            '*' => Some(ClipboardType::Selection),
            _ => None,
        }
    }

    /// Read an explicit transfer source. A missing provider must not be
    /// mistaken for an empty string or a previously cached selection.
    pub fn read_checked(&self, name: char) -> Result<Content> {
        let Some(endpoint) = Self::endpoint(name) else {
            return self
                .stored(name)
                .ok_or_else(|| anyhow::anyhow!("Empty register {name}"));
        };
        let actual = Content::untyped(self.clipboard_provider.load().get_checked(&endpoint)?);
        Ok(self
            .stored(name)
            .filter(|s| s.text == actual.text)
            .unwrap_or(actual))
    }

    fn cache(&mut self, name: char, content: Content) {
        self.kinds.insert(name, content.kind);
        self.inner.insert(name, vec![content.text]);
        self.times.insert(name, crate::stamp::now());
    }

    /// As [`Registers::set`], for what was written at `time`: a register
    /// read back from the state file.
    pub fn set_at(&mut self, name: char, content: Content, time: u64) {
        self.set(name, content);
        self.times.insert(name, time);
    }

    /// When the register `name` was written last.
    pub fn time(&self, name: char) -> u64 {
        self.times.get(&name).copied().unwrap_or_default()
    }

    /// The register the unnamed register `"` shows, if one was written.
    pub fn unnamed(&self) -> Option<char> {
        self.unnamed
    }

    /// Makes the unnamed register `"` show the register `name`.
    pub fn point_unnamed_at(&mut self, name: char) {
        self.unnamed = Some(name);
    }

    /// What the vim engine stored in `name`, without asking the clipboard.
    pub fn stored(&self, name: char) -> Option<Content> {
        let text = self.inner.get(&name)?.last()?.clone();
        Some(match self.kinds.get(&name) {
            Some(&kind) => Content { text, kind },
            None => Content::untyped(text),
        })
    }

    /// Writes to the register a yank or a delete names: an uppercase name
    /// appends, and a name that is no register of its own (`"`, `#`) is `0`.
    /// The unnamed register shows that register from now on.
    fn store(&mut self, name: char, content: &Content) {
        let target = match name.to_ascii_lowercase() {
            '"' | '#' => '0',
            target => target,
        };
        let content = match self.stored(target) {
            Some(old) if name.is_ascii_uppercase() => old.appended(content),
            _ => content.clone(),
        };
        self.set(target, content);
        self.unnamed = Some(target);
    }

    /// Gives the register `name` the text and the type of `content`, as a
    /// command that names both does (`:copy-register`): an uppercase name
    /// appends. Unlike a yank it leaves the unnamed register showing what it
    /// showed, unless `"` is the name; a clipboard that cannot be written is
    /// an error and keeps nothing.
    pub fn assign(&mut self, name: char, content: Content) -> Result<()> {
        if name == '_' {
            return Ok(());
        }
        if !is_writable(name) || name == '#' {
            anyhow::bail!("Register {name} does not support writing");
        }
        if name == '"' {
            self.store(name, &content);
            return Ok(());
        }
        let target = name.to_ascii_lowercase();
        let content = match self.stored(target) {
            Some(old) if name.is_ascii_uppercase() => old.appended(&content),
            _ => content,
        };
        self.set_checked(target, content)
    }

    /// Copies `content` to the clipboards the `clipboard` option links the
    /// unnamed register to.
    fn link(&mut self, clipboard: &str, content: &Content) {
        for &name in linked_clipboards(clipboard) {
            self.set(name, content.clone());
        }
    }

    /// Stores yanked text where vim does: in the register `name`, or in `0`
    /// if none was named. `clipboard` is the value of the option of that
    /// name. False if the register is read-only: nothing is stored then.
    pub fn yank(&mut self, name: Option<char>, content: Content, clipboard: &str) -> bool {
        match name {
            Some('_') => {}
            Some(name) if !is_writable(name) => return false,
            Some(name) => self.store(name, &content),
            None => {
                self.store('0', &content);
                self.link(clipboard, &content);
            }
        }
        true
    }

    /// Stores deleted text where vim does: in the register `name` if one was
    /// named; in `1`, moving `1`…`8` up, if the text is linewise or spans
    /// lines (`spans_lines`) or follows a Motion whose deletes are always
    /// `numbered`; in the small-delete register `-` if it does not span
    /// lines and no register was named. False if the register is read-only:
    /// nothing is stored then.
    pub fn delete(
        &mut self,
        name: Option<char>,
        content: Content,
        spans_lines: bool,
        numbered: bool,
        clipboard: &str,
    ) -> bool {
        match name {
            Some('_') => return true,
            Some(name) if !is_writable(name) => return false,
            Some(name) => self.store(name, &content),
            None => {}
        }
        if spans_lines || numbered {
            for number in (b'1'..b'9').rev() {
                match self.stored(number as char) {
                    Some(older) => self.set((number + 1) as char, older),
                    None => {
                        self.inner.remove(&((number + 1) as char));
                    }
                }
            }
            self.set('1', content.clone());
            // appending keeps the unnamed register on what was appended to
            if !name.is_some_and(|name| name.is_ascii_uppercase()) {
                self.unnamed = Some('1');
            }
        }
        if !spans_lines && name.is_none() {
            self.store('-', &content);
        }
        if name.is_none() {
            self.link(clipboard, &content);
        }
        true
    }

    /// Every register that holds something, in the order of [`NAMES`].
    pub fn listing(&self, editor: &Editor) -> Vec<(char, Content)> {
        NAMES
            .chars()
            .filter_map(|name| Some((name, self.content(Some(name), editor)?)))
            .collect()
    }

    pub fn clear(&mut self) {
        self.clear_clipboard(ClipboardType::Clipboard);
        self.clear_clipboard(ClipboardType::Selection);
        self.inner.clear();
        self.kinds.clear();
        self.unnamed = None;
    }

    pub fn remove(&mut self, name: char) -> bool {
        match name {
            '*' | '+' => {
                self.clear_clipboard(match name {
                    '+' => ClipboardType::Clipboard,
                    '*' => ClipboardType::Selection,
                    _ => unreachable!(),
                });
                self.inner.remove(&name);

                true
            }
            '_' | '#' | '.' | '%' => false,
            _ => self.inner.remove(&name).is_some(),
        }
    }

    fn clear_clipboard(&mut self, clipboard_type: ClipboardType) {
        if let Err(err) = self
            .clipboard_provider
            .load()
            .set_contents("", clipboard_type)
        {
            log::error!(
                "Failed to clear {} clipboard: {err}",
                match clipboard_type {
                    ClipboardType::Clipboard => "system",
                    ClipboardType::Selection => "primary",
                }
            )
        }
    }

    pub fn clipboard_provider_name(&self) -> String {
        self.clipboard_provider.load().name().into_owned()
    }
}

fn read_from_clipboard<'a>(
    provider: &ClipboardProvider,
    saved_values: Option<&'a Vec<String>>,
    clipboard_type: ClipboardType,
) -> RegisterValues<'a> {
    match provider.get_contents(&clipboard_type) {
        Ok(contents) => {
            // If we're pasting the same values that we just yanked, re-use
            // the saved values. This allows pasting multiple selections
            // even when yanked to a clipboard.
            let Some(values) = saved_values else {
                return RegisterValues::new(iter::once(contents.into()));
            };

            if contents_are_saved(values, &contents) {
                RegisterValues::new(values.iter().map(Cow::from).rev())
            } else {
                RegisterValues::new(iter::once(contents.into()))
            }
        }
        Err(ClipboardError::ReadingNotSupported) => match saved_values {
            Some(values) => RegisterValues::new(values.iter().map(Cow::from).rev()),
            None => RegisterValues::new(iter::empty()),
        },
        Err(err) => {
            log::error!(
                "Failed to read {} clipboard: {err}",
                match clipboard_type {
                    ClipboardType::Clipboard => "system",
                    ClipboardType::Selection => "primary",
                }
            );

            match saved_values {
                Some(values) => RegisterValues::new(values.iter().map(Cow::from).rev()),
                None => RegisterValues::new(iter::empty()),
            }
        }
    }
}

fn contents_are_saved(saved_values: &[String], mut contents: &str) -> bool {
    let line_ending = NATIVE_LINE_ENDING.as_str();
    let mut values = saved_values.iter().rev();

    match values.next() {
        Some(first) if contents.starts_with(first) => {
            contents = &contents[first.len()..];
        }
        None if contents.is_empty() => return true,
        _ => return false,
    }

    for value in values {
        if contents.starts_with(line_ending) && contents[line_ending.len()..].starts_with(value) {
            contents = &contents[line_ending.len() + value.len()..];
        } else {
            return false;
        }
    }

    contents.is_empty()
}

/// The clipboard registers the `clipboard` option links the unnamed register
/// to: a yank goes to all of them, a put reads the last.
fn linked_clipboards(option: &str) -> &'static [char] {
    let has = |item| option.split(',').any(|part| part == item);
    match (has("unnamed"), has("unnamedplus")) {
        (true, true) => &['*', '+'],
        (true, false) => &['*'],
        (false, true) => &['+'],
        (false, false) => &[],
    }
}

// This is a wrapper of an iterator that is both double ended and exact size,
// and can return either owned or borrowed values. Regular registers can
// return borrowed values while some special registers need to return owned
// values.
pub struct RegisterValues<'a> {
    iter: Box<dyn DoubleEndedExactSizeIterator<Item = Cow<'a, str>> + 'a>,
}

impl<'a> RegisterValues<'a> {
    fn new(
        iter: impl DoubleEndedIterator<Item = Cow<'a, str>>
            + ExactSizeIterator<Item = Cow<'a, str>>
            + 'a,
    ) -> Self {
        Self {
            iter: Box::new(iter),
        }
    }
}

impl<'a> Iterator for RegisterValues<'a> {
    type Item = Cow<'a, str>;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}

impl DoubleEndedIterator for RegisterValues<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back()
    }
}

impl ExactSizeIterator for RegisterValues<'_> {
    fn len(&self) -> usize {
        self.iter.len()
    }
}

// Each RegisterValues iterator is both double ended and exact size. We can't
// type RegisterValues as `Box<dyn DoubleEndedIterator + ExactSizeIterator>`
// because only one non-auto trait is allowed in trait objects. So we need to
// create a new trait that covers both. `RegisterValues` wraps that type so that
// trait only needs to live in this module and not be imported for all register
// callsites.
trait DoubleEndedExactSizeIterator: DoubleEndedIterator + ExactSizeIterator {}

impl<I: DoubleEndedIterator + ExactSizeIterator> DoubleEndedExactSizeIterator for I {}
