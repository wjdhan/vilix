//! Family `lsp-lists` (ticket 30): language-server requests that fill the
//! quickfix list.
//!
//! `grr` asks the language server for the references to the symbol under
//! the cursor and `gri` for its implementations, and the places it gives
//! become a new quickfix list, shown in the quickfix window. `gO` asks for
//! the symbols of the buffer, which become a new location list of the
//! window, shown in the window of location lists. `:diagnostics` puts the
//! diagnostics of the workspace in the quickfix list.
//!
//! What they do is what the Oracle's `vim.lsp.buf.references()`,
//! `vim.lsp.buf.implementation()`, `vim.lsp.buf.document_symbol()` and
//! `vim.diagnostic.setqflist()` were seen to do:
//!
//! - `grr` makes a list of one place too, but `gri` goes to an only
//!   implementation as `CTRL-]` goes to a definition, and makes no list.
//! - The places of `grr` and `gri` are in the order of their files, lines
//!   and columns. The symbols of `gO` are in the order the server gave.
//! - The cursor goes to the window that shows the list. No entry is gone
//!   to: the first one is the current entry, so `]q` goes to the second.
//! - `:diagnostics` keeps one list, titled `Diagnostics`: it is made anew
//!   in its place among the lists, and the window is opened only if there
//!   are diagnostics and closed if there are none, as by `:cwindow`.
//!
//! The lists and their window are those of [`super::quickfix`].

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use futures_util::{stream::FuturesUnordered, StreamExt};
use helix_core::{syntax::config::LanguageServerFeature as Feature, Rope, Selection};
use helix_lsp::{lsp, util::lsp_pos_to_pos, OffsetEncoding};
use helix_view::{
    editor::Action,
    quickfix::{Entry, Which},
    view::{Jump, LanguageLocation, TagEntry},
    Editor,
};

use super::{
    quickfix::{self, Made},
    tags, Bindings, Command, Cx,
};
use crate::{commands::lsp as requests, compositor, job::Callback, ui::PromptEvent};

/// The title of the list `:diagnostics` makes.
const DIAGNOSTICS: &str = "Diagnostics";

/// Registers the bindings of this family: Neovim's default mappings.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("gO", "List document symbols"),
        ("grr", "List references"),
        ("gri", "List implementations"),
    ]);
    bindings.normal("grr", Command::new(references));
    bindings.normal("gri", Command::new(implementations));
    bindings.normal("gO", Command::new(symbols));
}

/// What the Oracle says when no server of the buffer answers `method`.
fn unsupported(method: &str) -> String {
    format!(
        "method {method} is not supported by any of the servers registered for the current buffer"
    )
}

// ----- places ----------------------------------------------------------------

/// The texts of the files the places are in, each read once.
struct Texts<'a> {
    editor: &'a Editor,
    read: HashMap<PathBuf, Option<Rope>>,
}

impl<'a> Texts<'a> {
    fn new(editor: &'a Editor) -> Self {
        Texts {
            editor,
            read: HashMap::new(),
        }
    }

    fn of(&mut self, path: &Path) -> Option<&Rope> {
        let editor = self.editor;
        self.read
            .entry(path.to_path_buf())
            .or_insert_with(|| quickfix::text_of(editor, path).map(|(text, _)| text))
            .as_ref()
    }

    /// The entry of the place `range` of the file `path`. Its text is
    /// `text`, or the line of the place. A place the text of the file
    /// does not have, or of a file that cannot be read, is where the
    /// server said it is.
    fn entry(
        &mut self,
        path: &Path,
        range: lsp::Range,
        encoding: OffsetEncoding,
        text: Option<String>,
    ) -> Entry {
        let place = |rope: &Rope, position: lsp::Position| {
            let pos = lsp_pos_to_pos(rope, position, encoding)?;
            let slice = rope.slice(..);
            let line = slice.char_to_line(pos);
            Some((line, slice.char_to_byte(pos) - slice.line_to_byte(line)))
        };
        let rope = self.of(path);
        let raw = |position: lsp::Position| (position.line as usize, position.character as usize);
        let start = rope.and_then(|rope| place(rope, range.start));
        let end = rope.and_then(|rope| place(rope, range.end));
        let line_text = match (rope, start) {
            (Some(rope), Some((line, _))) => quickfix::line_text(rope.slice(..), line),
            _ => String::new(),
        };
        let (line, col) = start.unwrap_or_else(|| raw(range.start));
        let end = end.unwrap_or_else(|| raw(range.end));
        Entry::new(
            path.to_path_buf(),
            line,
            col,
            Some(end),
            text.unwrap_or(line_text),
        )
    }
}

/// The entries of `locations`, in the order of their files, lines and
/// columns.
fn entries_of(editor: &Editor, locations: &[LanguageLocation]) -> Vec<Entry> {
    let mut texts = Texts::new(editor);
    let mut entries: Vec<Entry> = locations
        .iter()
        .filter_map(|location| {
            let path = location.uri.as_path()?;
            Some(texts.entry(path, location.range, location.offset_encoding, None))
        })
        .collect();
    entries.sort_by(|a, b| (&a.path, a.line(), a.col).cmp(&(&b.path, b.line(), b.col)));
    entries
}

/// The list `title` of `entries` becomes a new list of `which`, and the
/// window of the lists is opened and gets the cursor.
fn show(editor: &mut Editor, which: Which, title: &str, entries: Vec<Entry>) {
    quickfix::set_list(editor, which, title, entries, Made::New);
    if let Err(message) = quickfix::open(editor, which) {
        editor.set_error(message);
    }
}

// ----- `grr` and `gri` -------------------------------------------------------

/// `grr`: the references to the symbol under the cursor become the
/// quickfix list `References`.
fn references(cx: &mut Cx) {
    let editor = &mut *cx.helix.editor;
    let include_declaration = editor.config().lsp.goto_reference_include_declaration;
    let (view, doc) = helix_view::current_ref!(editor);
    let mut requests: FuturesUnordered<_> = doc
        .language_servers_with_feature(Feature::GotoReference)
        .filter_map(|server| {
            let encoding = server.offset_encoding();
            let pos = doc.position(view.id, encoding);
            let request =
                server.goto_reference(doc.identifier(), pos, include_declaration, None)?;
            Some(async move { anyhow::Ok((request.await?, encoding)) })
        })
        .collect();
    if requests.is_empty() {
        editor.set_error(unsupported("textDocument/references"));
        return;
    }
    cx.helix.jobs.callback(async move {
        let mut locations = Vec::new();
        while let Some(response) = requests.next().await {
            match response {
                Ok((found, encoding)) => {
                    locations.extend(found.into_iter().flatten().filter_map(|location| {
                        requests::lsp_location_to_location(location, encoding)
                    }))
                }
                Err(error) => log::error!("Error requesting references: {error}"),
            }
        }
        Ok(Callback::Editor(Box::new(move |editor: &mut Editor| {
            let entries = entries_of(editor, &locations);
            if entries.is_empty() {
                editor.set_status("No references found");
                return;
            }
            show(editor, Which::Quickfix, "References", entries);
        })))
    });
}

/// `gri`: the implementations of the symbol under the cursor become the
/// quickfix list `LSP locations`; an only one is gone to, and the tag
/// stack of the window gets the place the cursor was at.
fn implementations(cx: &mut Cx) {
    let editor = &mut *cx.helix.editor;
    let cursor = super::cursor(editor);
    let (view, doc) = helix_view::current!(editor);
    if doc
        .language_servers_with_feature(Feature::GotoImplementation)
        .next()
        .is_none()
    {
        editor.set_error(unsupported("textDocument/implementation"));
        return;
    }
    // the tag stack keeps the position through whatever changes later
    doc.commit_changes(view);
    let (name, _) = tags::Source::Cursor.resolve(doc.text().slice(..), cursor);
    let origin = Jump::new(doc, Selection::point(cursor));
    let view_id = view.id;
    let request = requests::locations_at(
        doc,
        cursor,
        Feature::GotoImplementation,
        |server, pos, id| server.goto_implementation(id, pos, None),
    );
    cx.helix.jobs.callback(async move {
        let locations = request.await;
        Ok(Callback::Editor(Box::new(
            move |editor: &mut Editor| match locations.as_slice() {
                [] => editor.set_status("No locations found"),
                [location] => {
                    let here = editor.tree.focus == view_id
                        && helix_view::view!(editor).doc == origin.doc_id;
                    if !here {
                        return;
                    }
                    if name.is_empty() {
                        requests::jump_to_location(editor, location, Action::Replace);
                        return;
                    }
                    let entry = TagEntry {
                        name,
                        origin,
                        selected: 0,
                        matches: locations.clone().into(),
                    };
                    tags::push_tag(editor, &entry, location, Action::Replace, false, None);
                }
                _ => {
                    let entries = entries_of(editor, &locations);
                    show(editor, Which::Quickfix, "LSP locations", entries);
                }
            },
        )))
    });
}

// ----- `gO` ------------------------------------------------------------------

/// The name the Oracle gives a kind of symbol.
fn kind_name(kind: lsp::SymbolKind) -> &'static str {
    match kind {
        lsp::SymbolKind::FILE => "File",
        lsp::SymbolKind::MODULE => "Module",
        lsp::SymbolKind::NAMESPACE => "Namespace",
        lsp::SymbolKind::PACKAGE => "Package",
        lsp::SymbolKind::CLASS => "Class",
        lsp::SymbolKind::METHOD => "Method",
        lsp::SymbolKind::PROPERTY => "Property",
        lsp::SymbolKind::FIELD => "Field",
        lsp::SymbolKind::CONSTRUCTOR => "Constructor",
        lsp::SymbolKind::ENUM => "Enum",
        lsp::SymbolKind::INTERFACE => "Interface",
        lsp::SymbolKind::FUNCTION => "Function",
        lsp::SymbolKind::VARIABLE => "Variable",
        lsp::SymbolKind::CONSTANT => "Constant",
        lsp::SymbolKind::STRING => "String",
        lsp::SymbolKind::NUMBER => "Number",
        lsp::SymbolKind::BOOLEAN => "Boolean",
        lsp::SymbolKind::ARRAY => "Array",
        lsp::SymbolKind::OBJECT => "Object",
        lsp::SymbolKind::KEY => "Key",
        lsp::SymbolKind::NULL => "Null",
        lsp::SymbolKind::ENUM_MEMBER => "EnumMember",
        lsp::SymbolKind::STRUCT => "Struct",
        lsp::SymbolKind::EVENT => "Event",
        lsp::SymbolKind::OPERATOR => "Operator",
        lsp::SymbolKind::TYPE_PARAMETER => "TypeParameter",
        _ => "Unknown",
    }
}

/// A symbol of the buffer: what the list says of it, and where its name
/// is.
type Symbol = (String, lsp::Range, OffsetEncoding);

/// The symbols of an answer in the order the server gave them, each
/// before the symbols it holds.
fn flatten(symbols: Vec<lsp::DocumentSymbol>, encoding: OffsetEncoding, flat: &mut Vec<Symbol>) {
    for symbol in symbols {
        flat.push((
            format!("[{}] {}", kind_name(symbol.kind), symbol.name),
            symbol.selection_range,
            encoding,
        ));
        flatten(symbol.children.unwrap_or_default(), encoding, flat);
    }
}

/// `gO`: the symbols of the buffer become a location list of the window,
/// `Symbols in {file}`.
fn symbols(cx: &mut Cx) {
    let editor = &mut *cx.helix.editor;
    let (view, doc) = helix_view::current_ref!(editor);
    let view_id = view.id;
    let doc_id = doc.id();
    let mut seen = std::collections::HashSet::new();
    let mut requests: FuturesUnordered<_> = doc
        .language_servers_with_feature(Feature::DocumentSymbols)
        .filter(|server| seen.insert(server.id()))
        .filter_map(|server| {
            let encoding = server.offset_encoding();
            let request = server.document_symbols(doc.identifier())?;
            Some(async move { anyhow::Ok((request.await?, encoding)) })
        })
        .collect();
    let Some(path) = doc
        .path()
        .map(Path::to_path_buf)
        .filter(|_| !requests.is_empty())
    else {
        editor.set_error(unsupported("textDocument/documentSymbol"));
        return;
    };
    cx.helix.jobs.callback(async move {
        let mut found: Vec<Symbol> = Vec::new();
        while let Some(response) = requests.next().await {
            match response {
                Ok((Some(lsp::DocumentSymbolResponse::Nested(symbols)), encoding)) => {
                    flatten(symbols, encoding, &mut found)
                }
                Ok((Some(lsp::DocumentSymbolResponse::Flat(symbols)), encoding)) => {
                    found.extend(symbols.into_iter().map(|symbol| {
                        (
                            format!("[{}] {}", kind_name(symbol.kind), symbol.name),
                            symbol.location.range,
                            encoding,
                        )
                    }))
                }
                Ok((None, _)) => {}
                Err(error) => log::error!("Error requesting document symbols: {error}"),
            }
        }
        Ok(Callback::Editor(Box::new(move |editor: &mut Editor| {
            if found.is_empty() {
                editor.set_status("No document symbols found");
                return;
            }
            // the list is of the window the key was typed in
            let here = editor.tree.focus == view_id && helix_view::view!(editor).doc == doc_id;
            if !here {
                return;
            }
            let entries = {
                let mut texts = Texts::new(editor);
                found
                    .into_iter()
                    .map(|(text, range, encoding)| texts.entry(&path, range, encoding, Some(text)))
                    .collect()
            };
            let title = format!("Symbols in {}", super::files::shown(&path));
            let which = editor.location_of(view_id);
            show(editor, which, &title, entries);
        })))
    });
}

// ----- `:diagnostics` --------------------------------------------------------

/// The severity an argument of `:diagnostics` names.
fn severity_of(name: &str) -> Option<lsp::DiagnosticSeverity> {
    match name.to_ascii_lowercase().as_str() {
        "error" => Some(lsp::DiagnosticSeverity::ERROR),
        "warn" | "warning" => Some(lsp::DiagnosticSeverity::WARNING),
        "info" | "information" => Some(lsp::DiagnosticSeverity::INFORMATION),
        "hint" => Some(lsp::DiagnosticSeverity::HINT),
        _ => None,
    }
}

/// `:diagnostics [severity ...]`: the diagnostics of the workspace, or
/// those of the severities named (`error`, `warning`, `info`, `hint`),
/// become the quickfix list `Diagnostics`.
///
/// They are in the order of their buffers, lines and columns, those of
/// files with no buffer after them in the order of the files. A
/// diagnostic the server gave no severity is an error.
pub(crate) fn ex_diagnostics(
    cx: &mut compositor::Context,
    args: helix_core::command_line::Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let mut wanted = Vec::new();
    for name in args.first().unwrap_or_default().split_whitespace() {
        match severity_of(name) {
            Some(severity) => wanted.push(severity),
            None => {
                cx.editor
                    .set_error(format!("E475: Invalid argument: {name}"));
                return Ok(());
            }
        }
    }
    let editor = &mut *cx.editor;
    let mut entries: Vec<(Option<helix_view::DocumentId>, Entry)> = Vec::new();
    {
        let mut texts = Texts::new(editor);
        for (uri, diagnostics) in &editor.diagnostics {
            let Some(path) = uri.as_path() else {
                continue;
            };
            let buffer = editor.document_id_by_path(path);
            for (diagnostic, provider) in diagnostics {
                let severity = diagnostic
                    .severity
                    .unwrap_or(lsp::DiagnosticSeverity::ERROR);
                if !wanted.is_empty() && !wanted.contains(&severity) {
                    continue;
                }
                let encoding = provider
                    .language_server_id()
                    .and_then(|id| editor.language_server_by_id(id))
                    .map_or(OffsetEncoding::Utf16, |server| server.offset_encoding());
                let kind = match severity {
                    lsp::DiagnosticSeverity::WARNING => 'W',
                    lsp::DiagnosticSeverity::INFORMATION => 'I',
                    lsp::DiagnosticSeverity::HINT => 'N',
                    _ => 'E',
                };
                let entry = texts
                    .entry(
                        path,
                        diagnostic.range,
                        encoding,
                        Some(diagnostic.message.clone()),
                    )
                    .with_kind(kind);
                entries.push((buffer, entry));
            }
        }
    }
    entries.sort_by(|(a_buffer, a), (b_buffer, b)| {
        // a file with no buffer comes after the buffers
        (a_buffer.is_none(), a_buffer, &a.path, a.line(), a.col).cmp(&(
            b_buffer.is_none(),
            b_buffer,
            &b.path,
            b.line(),
            b.col,
        ))
    });
    let entries = entries.into_iter().map(|(_, entry)| entry).collect();
    quickfix::set_list(editor, Which::Quickfix, DIAGNOSTICS, entries, Made::Update);
    if let Err(message) = quickfix::open_if_entries(editor, Which::Quickfix, None) {
        editor.set_error(message);
    }
    Ok(())
}
