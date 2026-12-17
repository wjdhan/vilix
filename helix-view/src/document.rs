use anyhow::{anyhow, bail, Error};
use arc_swap::access::DynAccess;
use arc_swap::ArcSwap;
use futures_util::future::BoxFuture;
use futures_util::FutureExt;
use helix_core::auto_pairs::AutoPairs;
use helix_core::chars::char_is_word;
use helix_core::command_line::Token;
use helix_core::diagnostic::DiagnosticProvider;
use helix_core::doc_formatter::TextFormat;
use helix_core::encoding::Encoding;
use helix_core::snippets::{ActiveSnippet, SnippetRenderCtx};
use helix_core::syntax::config::LanguageServerFeature;
use helix_core::text_annotations::{InlineAnnotation, Overlay};
use helix_event::TaskController;
use helix_lsp::util::lsp_pos_to_pos;
use helix_stdx::faccess::{copy_metadata, readonly};
use helix_vcs::{DiffHandle, DiffProviderRegistry};
use std::sync::OnceLock;
use thiserror;

use ::parking_lot::Mutex;
use serde::de::{self, Deserialize, Deserializer};
use serde::Serialize;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Weak};
use std::time::SystemTime;

use helix_core::{
    editor_config::EditorConfig,
    encoding,
    history::{History, State, UndoKind},
    indent::{auto_detect_indent_style, IndentStyle},
    line_ending::auto_detect_line_ending,
    syntax::{self, config::LanguageConfiguration},
    ChangeSet, Diagnostic, LineEnding, Range, Rope, RopeBuilder, Selection, Syntax, Transaction,
};

use crate::{
    editor::Config,
    events::{DocumentDidChange, SelectionDidChange},
    expansion,
    view::ViewPosition,
    DocumentId, Editor, Theme, View, ViewId,
};

/// 8kB of buffer space for encoding and decoding `Rope`s.
const BUF_SIZE: usize = 8192;

pub const DEFAULT_LANGUAGE_NAME: &str = "text";

pub const SCRATCH_BUFFER_NAME: &str = "[scratch]";

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Mode {
    Normal = 0,
    /// An Operator has been typed and waits for its Motion or Text object.
    OperatorPending = 1,
    Insert = 2,
    Visual,
    VisualLine,
    VisualBlock,
}

impl Mode {
    pub fn is_visual(self) -> bool {
        matches!(self, Self::Visual | Self::VisualLine | Self::VisualBlock)
    }
}

impl Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Mode::Normal => f.write_str("normal"),
            Mode::OperatorPending => f.write_str("operator-pending"),
            Mode::Insert => f.write_str("insert"),
            Mode::Visual => f.write_str("visual"),
            Mode::VisualLine => f.write_str("visual-line"),
            Mode::VisualBlock => f.write_str("visual-block"),
        }
    }
}

impl FromStr for Mode {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "normal" => Ok(Mode::Normal),
            "operator-pending" => Ok(Mode::OperatorPending),
            "insert" => Ok(Mode::Insert),
            "visual" => Ok(Mode::Visual),
            "visual-line" => Ok(Mode::VisualLine),
            "visual-block" => Ok(Mode::VisualBlock),
            _ => bail!("Invalid mode '{}'", s),
        }
    }
}

// toml deserializer doesn't seem to recognize string as enum
impl<'de> Deserialize<'de> for Mode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(de::Error::custom)
    }
}

impl Serialize for Mode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}
/// A snapshot of the text of a document that we want to write out to disk
#[derive(Debug, Clone)]
pub struct DocumentSavedEvent {
    pub revision: usize,
    pub save_time: SystemTime,
    pub doc_id: DocumentId,
    pub path: PathBuf,
    pub text: Rope,
}

pub type DocumentSavedEventResult = Result<DocumentSavedEvent, anyhow::Error>;
pub type DocumentSavedEventFuture = BoxFuture<'static, DocumentSavedEventResult>;

#[derive(Debug)]
pub struct SavePoint {
    /// The view this savepoint is associated with
    pub view: ViewId,
    revert: Mutex<Transaction>,
}

#[derive(Debug, thiserror::Error)]
pub enum DocumentOpenError {
    #[error("path must be a regular file, symlink, or directory")]
    IrregularFile,
    #[error(transparent)]
    IoError(#[from] io::Error),
}

/// What the commands of an undo step save while it is made.
#[derive(Debug, Default)]
struct Saving {
    cursor: Option<crate::marks::Pos>,
    commands: Vec<crate::marks::SavedLines>,
    /// Whether an earlier move already shifted folds in this batch.
    moved_lines: bool,
    /// The command that runs: the text before it, and the lines it touched
    /// so far.
    open: Option<(Rope, TouchedLines)>,
}

impl Saving {
    /// The command that runs is over: `text` is what it left.
    fn close(&mut self, text: &Rope) {
        let Some((before, touched)) = self.open.take() else {
            return;
        };
        let line = |text: &Rope, line: usize| text.get_line(line).map(|line| line.to_string());
        let same = (0..touched.before.min(touched.after))
            .take_while(|i| line(&before, touched.first + i) == line(text, touched.first + i))
            .count();
        self.commands.push(crate::marks::SavedLines {
            first: touched.first,
            before: touched.before,
            after: touched.after,
            same,
        });
    }
}

/// The lines a change of the text touches: the first one, and how many
/// lines there are of them before the change and after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchedLines {
    pub first: usize,
    pub before: usize,
    pub after: usize,
}

/// The lines `changes` touch in the text `before`. They are read off the
/// changes themselves and not off the text before and after, so lines that
/// look alike do not move them.
pub fn touched_lines(
    changes: &ChangeSet,
    before: helix_core::DocumentText,
) -> Option<TouchedLines> {
    let line_of = |pos: usize| before.char_to_line(pos.min(before.len_chars()));
    let at_start = |pos: usize| pos == before.line_to_char(line_of(pos));
    let at_end = |pos: usize| pos == before.line_end(line_of(pos));
    let mut all: Option<TouchedLines> = None;
    for (from, to, inserted) in changes.changes_iter() {
        let inserted = inserted.as_deref().unwrap_or("");
        let (first, last) = (line_of(from), line_of(to));
        let new_lines = inserted.matches('\n').count();
        let next = if at_start(from)
            && at_start(to)
            && (inserted.is_empty() || inserted.ends_with('\n'))
        {
            // whole lines go and come in front of a line that stays
            TouchedLines {
                first,
                before: last - first,
                after: new_lines,
            }
        } else if at_end(from)
            && at_end(to)
            && !at_start(from)
            && (inserted.is_empty() || before.starts_with_break(inserted))
        {
            // whole lines go and come after a line that stays
            TouchedLines {
                first: first + 1,
                before: last - first,
                after: new_lines,
            }
        } else {
            TouchedLines {
                first,
                before: last - first + 1,
                // the lines of the change become one, and the breaks put
                // in make more of it
                after: 1 + new_lines,
            }
        };
        all = Some(match all {
            None => next,
            Some(all) => {
                // the lines between the two runs are in both texts, and a
                // line both runs touch is one line
                let end = all.first + all.before;
                let gap = next.first.saturating_sub(end);
                let shared = end.saturating_sub(next.first).min(next.before);
                TouchedLines {
                    first: all.first,
                    before: all.before + gap + next.before - shared,
                    after: all.after + gap + next.after - shared.min(next.after),
                }
            }
        });
    }
    all
}

/// What a `:substitute` saves for an undo of `changes`, each the characters
/// of `before` that go and the text that comes, in the order of the text:
/// a line break in the text is a line put before the rest of its line, the
/// lines a match goes on in are deleted, and the line itself is exchanged
/// last. `None` if no line is made and none goes.
pub fn substituted_lines<'a>(
    before: helix_core::RopeSlice,
    changes: impl Iterator<Item = (usize, usize, &'a str)>,
) -> Option<Vec<crate::marks::SavedLines>> {
    let line = |first, before, after| crate::marks::SavedLines {
        first,
        before,
        after,
        same: 0,
    };
    let mut commands = Vec::new();
    // how many lines more there are before the line being changed, the
    // line as it is numbered now, and the last line of `before` in it
    let mut shift: isize = 0;
    let mut open: Option<(usize, usize)> = None;
    let mut counts = false;
    for (from, to, new) in changes {
        let first = before.char_to_line(from.min(before.len_chars()));
        let last = before.char_to_line(to.min(before.len_chars()));
        let (mut now, end) = match open {
            Some((now, end)) if first <= end => (now, end),
            _ => {
                if let Some((now, _)) = open {
                    commands.push(line(now, 1, 1));
                }
                ((first as isize + shift) as usize, first)
            }
        };
        for _ in 0..new.matches('\n').count() {
            commands.push(line(now, 0, 1));
            now += 1;
            shift += 1;
            counts = true;
        }
        let joined = last.saturating_sub(end);
        if joined > 0 {
            commands.push(line(now + 1, joined, 0));
            shift -= joined as isize;
            counts = true;
        }
        open = Some((now, last.max(end)));
    }
    if let Some((now, _)) = open {
        commands.push(line(now, 1, 1));
    }
    counts.then_some(commands)
}

/// A line as `U` puts it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineUndo {
    /// The line, from 0. It stays what it is when lines are added or
    /// taken away above it, as in vim.
    pub line: usize,
    /// Its text, without the line ending.
    pub text: String,
    /// The byte column the cursor had in it.
    pub column: usize,
}

/// What a change means for the line `U` puts back.
enum LineChange {
    /// It is in this one line.
    Within(usize),
    /// It takes whole lines away or opens a new one: no line is left to
    /// put back.
    Lines,
    Other,
}

pub struct Document {
    pub(crate) id: DocumentId,
    text: Rope,
    selections: HashMap<ViewId, Selection>,
    /// The folds each window has on this buffer.
    folds: HashMap<ViewId, crate::folds::Folds>,
    /// Whether the change being applied is one of undo or redo: the folds
    /// follow it in their own way.
    undoing: bool,
    /// The lines the step of undo or redo being applied exchanges for
    /// others, where the step says so itself: the first and the last.
    undo_block: Option<(usize, usize)>,
    /// Whether the change being applied breaks a line in two, as `<CR>`
    /// does in Insert mode: a fold grows with its last line then.
    pub breaks_line: bool,
    /// An Ex command that runs other commands holds the history: what they
    /// change becomes one undo step when it lets go.
    pub history_held: bool,
    view_data: HashMap<ViewId, ViewData>,
    pub active_snippet: Option<ActiveSnippet>,

    /// Inlay hints annotations for the document, by view.
    ///
    /// To know if they're up-to-date, check the `id` field in `DocumentInlayHints`.
    pub(crate) inlay_hints: HashMap<ViewId, DocumentInlayHints>,
    /// Jump label overlays for each view.
    pub(crate) jump_labels: HashMap<ViewId, Vec<Overlay>>,
    /// LSP document highlights for each view, stored as char ranges.
    pub(crate) document_highlights: HashMap<ViewId, DocumentHighlights>,
    /// LSP code action hints for each view.
    pub(crate) code_action_hints: HashSet<ViewId>,
    /// Set to `true` when the document is updated, reset to `false` on the next inlay hints
    /// update from the LSP
    pub inlay_hints_oudated: bool,

    path: Option<PathBuf>,
    relative_path: OnceLock<Option<PathBuf>>,
    /// Lazily-computed workspace root for this document (the ancestor that contains a `.git` /
    /// `.svn` / `.jj` / `.vilix`). Avoids per-call `find_workspace_in` ancestor walks for hot
    /// consumers like the statusline trust indicator, LSP launch, and DAP launch. Taken in
    /// `set_path` so save-as recomputes.
    workspace_root: OnceLock<PathBuf>,
    encoding: &'static encoding::Encoding,
    has_bom: bool,
    lossy_decode: bool,

    pub restore_cursor: bool,

    /// Current indent style.
    pub indent_style: IndentStyle,
    /// The values this buffer has for the vim options that are local to a
    /// buffer. Read them through [`Document::option`], which knows what the
    /// language of the buffer says.
    pub options: crate::options::Local,
    /// The marks `[` and `]`: where the text changed, yanked or put last
    /// starts and ends, each as line from 0 and byte column, kept as vim
    /// sets them (a column may be past the end of its line).
    pub change_marks: [Option<(usize, usize)>; 2],
    /// The other marks of the buffer and its changelist. They follow the
    /// text as it changes.
    pub marks: crate::marks::Marks,
    /// Where the cursor was, as line and byte column, when a window showed
    /// another buffer in place of this one or closed: a window that shows
    /// the buffer for the first time starts there.
    left_at: Option<(usize, usize)>,
    /// The lines of the quickfix entries in this buffer, which follow the
    /// text as it changes.
    pub quickfix_lines: crate::quickfix::Tracked,
    /// Line operations that undo needs to reproduce the command's marks.
    pub undo_lines: HashMap<usize, crate::marks::UndoLines>,
    /// The undo steps that several commands made, by history revision, with
    /// what each command saved.
    pub saved_steps: HashMap<usize, crate::marks::SavedStep>,
    /// What the commands of the undo step being made save, while a command
    /// that runs others asks for it ([`Document::save_lines`]).
    saving: Option<Saving>,
    /// The line `U` puts back, as it was before the latest changes in it.
    pub line_undo: Option<LineUndo>,
    /// Insert mode is on and has saved the line it changes: what is typed
    /// there saves no line for `U`.
    pub line_undo_held: bool,
    /// Whether text was changed since the last undo step, also where the
    /// changes add up to none: text typed and deleted again.
    touched: bool,
    /// The revisions the buffer had when it was written, oldest first.
    written_revisions: Vec<usize>,
    editor_config: EditorConfig,

    /// The document's default line ending.
    pub line_ending: LineEnding,
    /// Requested file format, independent of the terminators already in the rope.
    write_ending: Option<LineEnding>,

    pub syntax: Option<Syntax>,
    /// Corresponding language scope name. Usually `source.<lang>`.
    pub language: Option<Arc<LanguageConfiguration>>,

    /// Pending changes since last history commit.
    changes: ChangeSet,
    /// State at last commit. Used for calculating reverts.
    old_state: Option<State>,
    /// Undo tree.
    // It can be used as a cell where we will take it out to get some parts of the history and put
    // it back as it separated from the edits. We could split out the parts manually but that will
    // be more troublesome.
    pub history: Cell<History>,
    pub config: Arc<dyn DynAccess<Config>>,

    savepoints: Vec<Weak<SavePoint>>,

    // Last time we wrote to the file. This will carry the time the file was last opened if there
    // were no saves.
    last_saved_time: SystemTime,

    last_saved_revision: usize,
    version: i32, // should be usize?
    pub(crate) modified_since_accessed: bool,

    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) language_servers: HashMap<LanguageServerName, Arc<Client>>,

    diff_handle: Option<DiffHandle>,
    version_control_head: Option<Arc<ArcSwap<Box<str>>>>,

    // when document was used for most-recent-used buffer picker
    pub focused_at: std::time::Instant,

    pub readonly: bool,

    /// The revisions at which the buffer holds no line at all, which is
    /// not a buffer of one empty line: it is written as no bytes.
    no_lines_revisions: HashSet<usize>,
    /// Whether the changes that are not in the history yet left the buffer
    /// with no line.
    no_lines_pending: bool,

    pub previous_diagnostic_ids: HashMap<LanguageServerId, String>,

    /// Annotations for LSP document color swatches
    pub color_swatches: Option<DocumentColorSwatches>,
    /// Cached LSP document links for navigation (e.g. goto_file).
    pub document_links: Vec<DocumentLink>,
    // NOTE: ideally this would live on the handler for color swatches. This is blocked on a
    // large refactor that would make `&mut Editor` available on the `DocumentDidChange` event.
    pub color_swatch_controller: TaskController,
    /// Per-view task controllers for canceling in-flight document highlight requests.
    pub document_highlight_controllers: HashMap<ViewId, TaskController>,
    /// Per-view task controllers for canceling in-flight code action requests.
    pub code_action_controllers: HashMap<ViewId, TaskController>,
    pub pull_diagnostic_controller: TaskController,
    pub document_link_controller: TaskController,

    // NOTE: this field should eventually go away - we should use the Editor's syn_loader instead
    // of storing a copy on every doc. Then we can remove the surrounding `Arc` and use the
    // `ArcSwap` directly.
    syn_loader: Arc<ArcSwap<syntax::Loader>>,
}

#[derive(Debug, Clone, Default)]
pub struct DocumentColorSwatches {
    pub color_swatches: Vec<InlineAnnotation>,
    pub colors: Vec<syntax::Highlight>,
    pub color_swatches_padding: Vec<InlineAnnotation>,
}

/// Highlight ranges returned by LSP `textDocument/documentHighlight` for a view.
#[derive(Debug, Clone, Default)]
pub struct DocumentHighlights {
    pub ranges: Vec<std::ops::Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct DocumentLink {
    /// Character offsets in the document for the link range.
    pub start: usize,
    pub end: usize,
    pub link: lsp::DocumentLink,
    pub language_server_id: LanguageServerId,
}

/// Inlay hints for a single `(Document, View)` combo.
///
/// There are `*_inlay_hints` field for each kind of hints an LSP can send since we offer the
/// option to style theme differently in the theme according to the (currently supported) kinds
/// (`type`, `parameter` and the rest).
///
/// Inlay hints are always `InlineAnnotation`s, not overlays or line-ones: LSP may choose to place
/// them anywhere in the text and will sometime offer config options to move them where the user
/// wants them but it shouldn't be Helix who decides that so we use the most precise positioning.
///
/// The padding for inlay hints needs to be stored separately for before and after (the LSP spec
/// uses 'left' and 'right' but not all text is left to right so let's be correct) padding because
/// the 'before' padding must be added to a layer *before* the regular inlay hints and the 'after'
/// padding comes ... after.
#[derive(Debug, Clone)]
pub struct DocumentInlayHints {
    /// Identifier for the inlay hints stored in this structure. To be checked to know if they have
    /// to be recomputed on idle or not.
    pub id: DocumentInlayHintsId,

    /// Inlay hints of `TYPE` kind, if any.
    pub type_inlay_hints: Vec<InlineAnnotation>,

    /// Inlay hints of `PARAMETER` kind, if any.
    pub parameter_inlay_hints: Vec<InlineAnnotation>,

    /// Inlay hints that are neither `TYPE` nor `PARAMETER`.
    ///
    /// LSPs are not required to associate a kind to their inlay hints, for example Rust-Analyzer
    /// currently never does (February 2023) and the LSP spec may add new kinds in the future that
    /// we want to display even if we don't have some special highlighting for them.
    pub other_inlay_hints: Vec<InlineAnnotation>,

    /// Inlay hint padding. When creating the final `TextAnnotations`, the `before` padding must be
    /// added first, then the regular inlay hints, then the `after` padding.
    pub padding_before_inlay_hints: Vec<InlineAnnotation>,
    pub padding_after_inlay_hints: Vec<InlineAnnotation>,
}

impl DocumentInlayHints {
    /// Generate an empty list of inlay hints with the given ID.
    pub fn empty_with_id(id: DocumentInlayHintsId) -> Self {
        Self {
            id,
            type_inlay_hints: Vec::new(),
            parameter_inlay_hints: Vec::new(),
            other_inlay_hints: Vec::new(),
            padding_before_inlay_hints: Vec::new(),
            padding_after_inlay_hints: Vec::new(),
        }
    }
}

/// Associated with a [`Document`] and [`ViewId`], uniquely identifies the state of inlay hints for
/// for that document and view: if this changed since the last save, the inlay hints for the view
/// should be recomputed.
///
/// We can't store the `ViewOffset` instead of the first and last asked-for lines because if
/// softwrapping changes, the `ViewOffset` may not change while the displayed lines will.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct DocumentInlayHintsId {
    /// First line for which the inlay hints were requested.
    pub first_line: usize,
    /// Last line for which the inlay hints were requested.
    pub last_line: usize,
}

use std::{fmt, mem};
impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("id", &self.id)
            .field("text", &self.text)
            .field("selections", &self.selections)
            .field("inlay_hints_oudated", &self.inlay_hints_oudated)
            .field("text_annotations", &self.inlay_hints)
            .field("view_data", &self.view_data)
            .field("path", &self.path)
            .field("encoding", &self.encoding)
            .field("restore_cursor", &self.restore_cursor)
            .field("syntax", &self.syntax)
            .field("language", &self.language)
            .field("changes", &self.changes)
            .field("old_state", &self.old_state)
            // .field("history", &self.history)
            .field("last_saved_time", &self.last_saved_time)
            .field("last_saved_revision", &self.last_saved_revision)
            .field("version", &self.version)
            .field("modified_since_accessed", &self.modified_since_accessed)
            .field("diagnostics", &self.diagnostics)
            // .field("language_server", &self.language_server)
            .finish()
    }
}

impl fmt::Debug for DocumentInlayHintsId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Much more agreable to read when debugging
        f.debug_struct("DocumentInlayHintsId")
            .field("lines", &(self.first_line..self.last_line))
            .finish()
    }
}

impl Editor {
    pub(crate) fn clear_doc_relative_paths(&mut self) {
        for doc in self.documents_mut() {
            doc.relative_path.take();
        }
    }
}

enum Encoder {
    Utf16Be,
    Utf16Le,
    EncodingRs(encoding::Encoder),
}

impl Encoder {
    fn from_encoding(encoding: &'static encoding::Encoding) -> Self {
        if encoding == encoding::UTF_16BE {
            Self::Utf16Be
        } else if encoding == encoding::UTF_16LE {
            Self::Utf16Le
        } else {
            Self::EncodingRs(encoding.new_encoder())
        }
    }

    fn encode_from_utf8(
        &mut self,
        src: &str,
        dst: &mut [u8],
        is_empty: bool,
    ) -> (encoding::EncoderResult, usize, usize) {
        if src.is_empty() {
            return (encoding::EncoderResult::InputEmpty, 0, 0);
        }
        let mut write_to_buf = |convert: fn(u16) -> [u8; 2]| {
            let to_write = src.char_indices().map(|(indice, char)| {
                let mut encoded: [u16; 2] = [0, 0];
                (
                    indice,
                    char.encode_utf16(&mut encoded)
                        .iter_mut()
                        .flat_map(|char| convert(*char))
                        .collect::<Vec<u8>>(),
                )
            });

            let mut total_written = 0usize;

            for (indice, utf16_bytes) in to_write {
                let character_size = utf16_bytes.len();

                if dst.len() <= (total_written + character_size) {
                    return (encoding::EncoderResult::OutputFull, indice, total_written);
                }

                for character in utf16_bytes {
                    dst[total_written] = character;
                    total_written += 1;
                }
            }

            (
                encoding::EncoderResult::InputEmpty,
                src.len(),
                total_written,
            )
        };

        match self {
            Self::Utf16Be => write_to_buf(u16::to_be_bytes),
            Self::Utf16Le => write_to_buf(u16::to_le_bytes),
            Self::EncodingRs(encoder) => {
                encoder.encode_from_utf8_without_replacement(src, dst, is_empty)
            }
        }
    }
}

// Apply BOM if encoding permit it, return the number of bytes written at the start of buf
fn apply_bom(encoding: &'static encoding::Encoding, buf: &mut [u8; BUF_SIZE]) -> usize {
    if encoding == encoding::UTF_8 {
        buf[0] = 0xef;
        buf[1] = 0xbb;
        buf[2] = 0xbf;
        3
    } else if encoding == encoding::UTF_16BE {
        buf[0] = 0xfe;
        buf[1] = 0xff;
        2
    } else if encoding == encoding::UTF_16LE {
        buf[0] = 0xff;
        buf[1] = 0xfe;
        2
    } else {
        0
    }
}

// The documentation and implementation of this function should be up-to-date with
// its sibling function, `to_writer()`.
//
/// `text` with `ending` as the line ending of every line that has one.
pub fn with_line_ending(
    text: helix_core::RopeSlice,
    source: LineEnding,
    ending: LineEnding,
) -> Rope {
    use helix_core::line_ending::get_line_ending;
    if source == ending {
        return text.into();
    }
    let mut builder = RopeBuilder::new();
    for line in text.lines() {
        let found =
            get_line_ending(&line).map_or(0, |found| found.len_chars().min(source.len_chars()));
        for chunk in line.slice(..line.len_chars() - found).chunks() {
            builder.append(chunk);
        }
        if found > 0 {
            builder.append(ending.as_str());
        }
    }
    builder.finish()
}

/// Decodes a stream of bytes into UTF-8, returning a `Rope` and the
/// encoding it was decoded as with BOM information, and whether any bytes were invalid (and
/// replaced with U+FFFD). The optional `encoding` parameter can be used to override encoding
/// auto-detection.
pub fn from_reader<R: std::io::Read + ?Sized>(
    reader: &mut R,
    encoding: Option<&'static Encoding>,
) -> Result<(Rope, &'static Encoding, bool, bool), io::Error> {
    if encoding.is_none() {
        // Detect from the whole file, not just the first chunk.
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        let encoding = detect_encoding(&bytes, true);
        return from_reader(&mut bytes.as_slice(), Some(encoding));
    }

    // These two buffers are 8192 bytes in size each and are used as
    // intermediaries during the decoding process. Text read into `buf`
    // from `reader` is decoded into `buf_out` as UTF-8. Once either
    // `buf_out` is full or the end of the reader was reached, the
    // contents are appended to `builder`.
    let mut buf = [0u8; BUF_SIZE];
    let mut buf_out = [0u8; BUF_SIZE];
    let mut builder = RopeBuilder::new();

    let (encoding, has_bom, mut decoder, read) =
        read_and_detect_encoding(reader, encoding, &mut buf)?;

    let mut slice = &buf[..read];
    let mut is_empty = read == 0;

    // `RopeBuilder::append()` expects a `&str`, so this is the "real"
    // output buffer. When decoding, the number of bytes in the output
    // buffer will often exceed the number of bytes in the input buffer.
    // The `result` returned by `decode_to_str()` will state whether or
    // not that happened. The contents of `buf_str` is appended to
    // `builder` and it is reused for the next iteration of the decoding
    // loop.
    //
    // As it is possible to read less than the buffer's maximum from `read()`
    // even when the end of the reader has yet to be reached, the end of
    // the reader is determined only when a `read()` call returns `0`.
    //
    // SAFETY: `buf_out` is a zero-initialized array, thus it will always
    // contain valid UTF-8.
    let buf_str = unsafe { std::str::from_utf8_unchecked_mut(&mut buf_out[..]) };
    let mut total_written = 0usize;
    let mut lossy = false;
    loop {
        let mut total_read = 0usize;

        // An inner loop is necessary as it is possible that the input buffer
        // may not be completely decoded on the first `decode_to_str()` call
        // which would happen in cases where the output buffer is filled to
        // capacity.
        loop {
            let (result, read, written, replaced) = decoder.decode_to_str(
                &slice[total_read..],
                &mut buf_str[total_written..],
                is_empty,
            );

            // These variables act as the read and write cursors of `buf` and `buf_str` respectively.
            // They are necessary in case the output buffer fills before decoding of the entire input
            // loop is complete. Otherwise, the loop would endlessly iterate over the same `buf` and
            // the data inside the output buffer would be overwritten.
            total_read += read;
            total_written += written;
            lossy |= replaced;
            match result {
                encoding::CoderResult::InputEmpty => {
                    debug_assert_eq!(slice.len(), total_read);
                    break;
                }
                encoding::CoderResult::OutputFull => {
                    debug_assert!(slice.len() > total_read);
                    builder.append(&buf_str[..total_written]);
                    total_written = 0;
                }
            }
        }
        // Once the end of the stream is reached, the output buffer is
        // flushed and the loop terminates.
        if is_empty {
            debug_assert_eq!(reader.read(&mut buf)?, 0);
            builder.append(&buf_str[..total_written]);
            break;
        }

        // Once the previous input has been processed and decoded, the next set of
        // data is fetched from the reader. The end of the reader is determined to
        // be when exactly `0` bytes were read from the reader, as per the invariants
        // of the `Read` trait.
        let read = reader.read(&mut buf)?;
        slice = &buf[..read];
        is_empty = read == 0;
    }
    let rope = builder.finish();
    Ok((rope, encoding, has_bom, lossy))
}

pub fn read_to_string<R: std::io::Read + ?Sized>(
    reader: &mut R,
    encoding: Option<&'static Encoding>,
) -> Result<(String, &'static Encoding, bool), Error> {
    let mut buf = [0u8; BUF_SIZE];

    let (encoding, has_bom, mut decoder, read) =
        read_and_detect_encoding(reader, encoding, &mut buf)?;

    let mut slice = &buf[..read];
    let mut is_empty = read == 0;
    let mut buf_string = String::with_capacity(buf.len());

    loop {
        let mut total_read = 0usize;

        loop {
            let (result, read, ..) =
                decoder.decode_to_string(&slice[total_read..], &mut buf_string, is_empty);

            total_read += read;

            match result {
                encoding::CoderResult::InputEmpty => {
                    debug_assert_eq!(slice.len(), total_read);
                    break;
                }
                encoding::CoderResult::OutputFull => {
                    debug_assert!(slice.len() > total_read);
                    buf_string.reserve(buf.len())
                }
            }
        }

        if is_empty {
            debug_assert_eq!(reader.read(&mut buf)?, 0);
            break;
        }

        let read = reader.read(&mut buf)?;
        slice = &buf[..read];
        is_empty = read == 0;
    }
    Ok((buf_string, encoding, has_bom))
}

/// Reads the first chunk from a Reader into the given buffer
/// and detects the encoding.
///
/// By default, the encoding of the text is auto-detected by
/// `encoding_rs` for_bom, and if it fails, from `chardetng`
/// crate which requires sample data from the reader.
/// As a manual override to this auto-detection is possible, the
/// same data is read into `buf` to ensure symmetry in the upcoming
/// loop.
fn read_and_detect_encoding<R: std::io::Read + ?Sized>(
    reader: &mut R,
    encoding: Option<&'static Encoding>,
    buf: &mut [u8],
) -> Result<(&'static Encoding, bool, encoding::Decoder, usize), io::Error> {
    let read = reader.read(buf)?;
    let buf = &buf[..read];
    let encoding = encoding.unwrap_or_else(|| detect_encoding(buf, read == 0));
    // Only strip a BOM that matches the encoding.
    let has_bom = Encoding::for_bom(buf).is_some_and(|(bom, _)| bom == encoding);
    let decoder = if has_bom {
        encoding.new_decoder_with_bom_removal()
    } else {
        encoding.new_decoder_without_bom_handling()
    };

    Ok((encoding, has_bom, decoder, read))
}

fn detect_encoding(buf: &[u8], last: bool) -> &'static Encoding {
    Encoding::for_bom(buf).map_or_else(
        || {
            let mut encoding_detector =
                chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
            encoding_detector.feed(buf, last);
            encoding_detector.guess(None, chardetng::Utf8Detection::Allow)
        },
        |(encoding, _bom_size)| encoding,
    )
}

// The documentation and implementation of this function should be up-to-date with
// its sibling function, `from_reader()`.
//
/// Encodes the text inside `rope` into the given `encoding` and writes the
/// encoded output into `writer.` Fails on a character the encoding can't represent,
/// possibly after writing part of the output.
pub async fn to_writer<'a, W: tokio::io::AsyncWriteExt + Unpin + ?Sized>(
    writer: &'a mut W,
    encoding_with_bom_info: (&'static Encoding, bool),
    rope: &'a Rope,
) -> Result<(), Error> {
    // Text inside a `Rope` is stored as non-contiguous blocks of data called
    // chunks. The absolute size of each chunk is unknown, thus it is impossible
    // to predict the end of the chunk iterator ahead of time. Instead, it is
    // determined by filtering the iterator to remove all empty chunks and then
    // appending an empty chunk to it. This is valuable for detecting when all
    // chunks in the `Rope` have been iterated over in the subsequent loop.
    let (encoding, has_bom) = encoding_with_bom_info;

    let iter = rope
        .chunks()
        .filter(|c| !c.is_empty())
        .chain(std::iter::once(""));
    let mut buf = [0u8; BUF_SIZE];

    let mut total_written = if has_bom {
        apply_bom(encoding, &mut buf)
    } else {
        0
    };

    let mut encoder = Encoder::from_encoding(encoding);

    for chunk in iter {
        let is_empty = chunk.is_empty();
        let mut total_read = 0usize;

        // An inner loop is necessary as it is possible that the input buffer
        // may not be completely encoded on the first `encode_from_utf8()` call
        // which would happen in cases where the output buffer is filled to
        // capacity.
        loop {
            let (result, read, written, ..) =
                encoder.encode_from_utf8(&chunk[total_read..], &mut buf[total_written..], is_empty);

            // These variables act as the read and write cursors of `chunk` and `buf` respectively.
            // They are necessary in case the output buffer fills before encoding of the entire input
            // loop is complete. Otherwise, the loop would endlessly iterate over the same `chunk` and
            // the data inside the output buffer would be overwritten.
            total_read += read;
            total_written += written;
            match result {
                encoding::EncoderResult::InputEmpty => {
                    debug_assert_eq!(chunk.len(), total_read);
                    debug_assert!(buf.len() >= total_written);
                    break;
                }
                encoding::EncoderResult::OutputFull => {
                    debug_assert!(chunk.len() > total_read);
                    writer.write_all(&buf[..total_written]).await?;
                    total_written = 0;
                }
                encoding::EncoderResult::Unmappable(c) => {
                    bail!(
                        "{c:?} (U+{:04X}) can't be encoded as {}",
                        c as u32,
                        encoding.name()
                    );
                }
            }
        }

        // Once the end of the iterator is reached, the output buffer is
        // flushed and the outer loop terminates.
        if is_empty {
            writer.write_all(&buf[..total_written]).await?;
            writer.flush().await?;
            break;
        }
    }

    Ok(())
}

fn take_with<T, F>(mut_ref: &mut T, f: F)
where
    T: Default,
    F: FnOnce(T) -> T,
{
    *mut_ref = f(mem::take(mut_ref));
}

use helix_lsp::{lsp, Client, LanguageServerId, LanguageServerName};
use helix_stdx::Url;

/// How a buffer is indented when only the options `expandtab`, `shiftwidth`
/// and `tabstop` say so.
fn indent_style_of(options: &crate::options::Options) -> IndentStyle {
    if options.expandtab {
        let width = match options.shiftwidth {
            0 => options.tabstop,
            width => width,
        };
        IndentStyle::Spaces(width.clamp(1, i64::from(helix_core::indent::MAX_INDENT)) as u8)
    } else {
        IndentStyle::Tabs
    }
}

impl Document {
    pub fn from(
        text: Rope,
        encoding_with_bom_info: Option<(&'static Encoding, bool)>,
        config: Arc<dyn DynAccess<Config>>,
        syn_loader: Arc<ArcSwap<syntax::Loader>>,
    ) -> Self {
        let (encoding, has_bom) = encoding_with_bom_info.unwrap_or((encoding::UTF_8, false));
        let line_ending = config.load().default_line_ending.into();
        let changes = ChangeSet::new(text.slice(..));
        let old_state = None;
        let options = crate::options::Local::new(&config.load().options);
        // a text of no bytes has no line
        let no_lines_revisions = HashSet::from_iter((text.len_bytes() == 0).then_some(0));

        Self {
            id: DocumentId::default(),
            active_snippet: None,
            path: None,
            relative_path: OnceLock::new(),
            workspace_root: OnceLock::new(),
            encoding,
            has_bom,
            lossy_decode: false,
            text,
            selections: HashMap::default(),
            folds: HashMap::default(),
            undoing: false,
            undo_block: None,
            breaks_line: false,
            history_held: false,
            inlay_hints: HashMap::default(),
            inlay_hints_oudated: false,
            view_data: Default::default(),
            indent_style: indent_style_of(&options.values),
            options,
            change_marks: [None; 2],
            marks: Default::default(),
            left_at: None,
            quickfix_lines: Default::default(),
            undo_lines: HashMap::new(),
            saved_steps: HashMap::new(),
            saving: None,
            line_undo: None,
            line_undo_held: false,
            touched: false,
            written_revisions: Vec::new(),
            editor_config: EditorConfig::default(),
            line_ending,
            write_ending: None,
            restore_cursor: false,
            syntax: None,
            language: None,
            changes,
            old_state,
            diagnostics: Vec::new(),
            version: 0,
            history: Cell::new(History::default()),
            savepoints: Vec::new(),
            last_saved_time: SystemTime::now(),
            last_saved_revision: 0,
            modified_since_accessed: false,
            language_servers: HashMap::new(),
            diff_handle: None,
            config,
            version_control_head: None,
            focused_at: std::time::Instant::now(),
            readonly: false,
            no_lines_revisions,
            no_lines_pending: false,
            jump_labels: HashMap::new(),
            document_highlights: HashMap::new(),
            code_action_hints: HashSet::new(),
            color_swatches: None,
            document_links: Vec::new(),
            color_swatch_controller: TaskController::new(),
            document_highlight_controllers: HashMap::new(),
            code_action_controllers: HashMap::new(),
            syn_loader,
            previous_diagnostic_ids: HashMap::new(),
            pull_diagnostic_controller: TaskController::new(),
            document_link_controller: TaskController::new(),
        }
    }

    pub fn default(
        config: Arc<dyn DynAccess<Config>>,
        syn_loader: Arc<ArcSwap<syntax::Loader>>,
    ) -> Self {
        let line_ending: LineEnding = config.load().default_line_ending.into();
        let text = Rope::from(line_ending.as_str());
        let mut doc = Self::from(text, None, config, syn_loader);
        doc.no_lines_revisions.insert(0);
        doc
    }

    // TODO: async fn?
    /// Create a new document from `path`. Encoding is auto-detected, but it can be manually
    /// overwritten with the `encoding` parameter.
    pub fn open(
        path: &Path,
        mut encoding: Option<&'static Encoding>,
        detect_language: bool,
        config: Arc<dyn DynAccess<Config>>,
        syn_loader: Arc<ArcSwap<syntax::Loader>>,
    ) -> Result<Self, DocumentOpenError> {
        // If the path is not a regular file (e.g.: /dev/random) it should not be opened.
        if path.metadata().is_ok_and(|metadata| !metadata.is_file()) {
            return Err(DocumentOpenError::IrregularFile);
        }

        let editor_config = if config.load().editor_config {
            EditorConfig::find(path)
        } else {
            EditorConfig::default()
        };
        encoding = encoding.or(editor_config.encoding);

        // Open the file if it exists, otherwise assume it is a new file (and thus empty).
        let is_new = !path.exists();
        let (rope, encoding, has_bom, lossy_decode) = if !is_new {
            let mut file = std::fs::File::open(path)?;
            from_reader(&mut file, encoding)?
        } else {
            let line_ending = editor_config
                .line_ending
                .unwrap_or_else(|| config.load().default_line_ending.into());
            let encoding = encoding.unwrap_or(encoding::UTF_8);
            (Rope::from(line_ending.as_str()), encoding, false, false)
        };

        let loader = syn_loader.load();
        let mut doc = Self::from(rope, Some((encoding, has_bom)), config, syn_loader);
        doc.lossy_decode = lossy_decode;
        if is_new {
            doc.no_lines_revisions.insert(0);
        }

        // set the path and try detecting the language
        doc.set_path(Some(path));
        if detect_language {
            doc.detect_language(&loader);
        }

        doc.editor_config = editor_config;
        doc.detect_indent_style();
        doc.detect_file_ending();

        Ok(doc)
    }

    /// The same as [`format`], but only returns formatting changes if auto-formatting
    /// is configured.
    pub fn auto_format(
        &self,
        editor: &Editor,
    ) -> Option<BoxFuture<'static, Result<Transaction, FormatterError>>> {
        if self.language_config()?.auto_format {
            self.format_with(editor, false)
        } else {
            None
        }
    }

    /// If supported, returns the changes that should be applied to this document in order
    /// to format it nicely.
    // We can't use anyhow::Result here since the output of the future has to be
    // clonable to be used as shared future. So use a custom error type.
    pub fn format(
        &self,
        editor: &Editor,
    ) -> Option<BoxFuture<'static, Result<Transaction, FormatterError>>> {
        self.format_with(editor, true)
    }

    /// Like [`Document::format`], but without a formatter the document is only re-indented if
    /// `reindent` is set. Formatting on save doesn't re-indent.
    fn format_with(
        &self,
        editor: &Editor,
        reindent: bool,
    ) -> Option<BoxFuture<'static, Result<Transaction, FormatterError>>> {
        if let Some((fmt_cmd, fmt_args)) = self
            .language_config()
            .and_then(|c| c.formatter.as_ref())
            .and_then(|formatter| {
                Some((
                    helix_stdx::env::which(&formatter.command).ok()?,
                    &formatter.args,
                ))
            })
        {
            log::debug!(
                "formatting '{}' with command '{}', args {fmt_args:?}",
                self.display_name(),
                fmt_cmd.display(),
            );
            use std::process::Stdio;
            let text = self.text().clone();

            let mut process = tokio::process::Command::new(&fmt_cmd);

            if let Some(doc_dir) = self.path.as_ref().and_then(|path| path.parent()) {
                process.current_dir(doc_dir);
            }

            let args = match fmt_args
                .iter()
                .map(|content| expansion::expand(editor, Token::expand(content)))
                .collect::<Result<Vec<_>, _>>()
            {
                Ok(args) => args,
                Err(err) => {
                    log::error!("Failed to expand formatter arguments: {err}");
                    return None;
                }
            };

            process
                .args(args.iter().map(AsRef::as_ref))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            let formatting_future = async move {
                let mut process = process
                    .spawn()
                    .map_err(|e| FormatterError::SpawningFailed {
                        command: fmt_cmd.to_string_lossy().into(),
                        error: e.kind(),
                    })?;

                let mut stdin = process.stdin.take().ok_or(FormatterError::BrokenStdin)?;
                let input_text = text.clone();
                let input_task = tokio::spawn(async move {
                    to_writer(&mut stdin, (encoding::UTF_8, false), &input_text).await
                    // Note that `stdin` is dropped here, causing the pipe to close. This can
                    // avoid a deadlock with `wait_with_output` below if the process is waiting on
                    // stdin to close before exiting.
                });
                let (input_result, output_result) = tokio::join! {
                    input_task,
                    process.wait_with_output(),
                };
                let _ = input_result.map_err(|_| FormatterError::BrokenStdin)?;
                let output = output_result.map_err(|_| FormatterError::WaitForOutputFailed)?;

                if !output.status.success() {
                    if !output.stderr.is_empty() {
                        let err = String::from_utf8_lossy(&output.stderr).to_string();
                        log::error!("Formatter error: {}", err);
                        return Err(FormatterError::NonZeroExitStatus(Some(err)));
                    }

                    return Err(FormatterError::NonZeroExitStatus(None));
                } else if !output.stderr.is_empty() {
                    log::debug!(
                        "Formatter printed to stderr: {}",
                        String::from_utf8_lossy(&output.stderr)
                    );
                }

                let str = std::str::from_utf8(&output.stdout)
                    .map_err(|_| FormatterError::InvalidUtf8Output)?;

                Ok(helix_core::diff::compare_ropes(&text, &Rope::from(str)))
            };
            return Some(formatting_future.boxed());
        };

        let text = self.text.clone();
        if let Some(language_server) = self
            .language_servers_with_feature(LanguageServerFeature::Format)
            .next()
        {
            let offset_encoding = language_server.offset_encoding();
            if let Some(request) = language_server.text_document_formatting(
                self.identifier(),
                lsp::FormattingOptions {
                    tab_size: self.tab_width() as u32,
                    insert_spaces: matches!(self.indent_style, IndentStyle::Spaces(_)),
                    ..Default::default()
                },
                None,
            ) {
                let fut = async move {
                    let edits = request
                        .await
                        .unwrap_or_else(|e| {
                            log::warn!("LSP formatting failed: {}", e);
                            Default::default()
                        })
                        .unwrap_or_default();
                    Ok(helix_lsp::util::generate_transaction_from_edits(
                        &text,
                        edits,
                        offset_encoding,
                    ))
                };
                return Some(fut.boxed());
            }
        }

        if !reindent {
            return None;
        }
        // Without a formatter, fix the indentation using the indent query.
        let syntax = self.syntax.as_ref()?;
        let loader = self.syn_loader.load_full();
        let query = loader.indent_query(syntax.root_language())?;
        let changes = helix_core::indent::treesitter_format_changes(
            query,
            syntax,
            &loader,
            &self.indent_style,
            self.tab_width(),
            text.slice(..),
        );
        let transaction = helix_core::Transaction::change(&text, changes.into_iter());
        Some(async move { Ok(transaction) }.boxed())
    }

    pub fn save<P: Into<PathBuf>>(
        &mut self,
        path: Option<P>,
        force: bool,
    ) -> Result<
        impl Future<Output = Result<DocumentSavedEvent, anyhow::Error>> + 'static + Send,
        anyhow::Error,
    > {
        let path = path.map(|path| path.into());
        self.save_impl(path, force)

        // futures_util::future::Ready<_>,
    }

    /// The `Document`'s text is encoded according to its encoding and written to the file located
    /// at its `path()`.
    fn save_impl(
        &mut self,
        path: Option<PathBuf>,
        force: bool,
    ) -> Result<
        impl Future<Output = Result<DocumentSavedEvent, anyhow::Error>> + 'static + Send,
        anyhow::Error,
    > {
        log::debug!(
            "submitting save of doc '{:?}'",
            self.path().map(|path| path.to_string_lossy())
        );

        // we clone and move text + path into the future so that we asynchronously save the current
        // state without blocking any further edits.
        let text = self.text().clone();
        let written = self.text_to_write();

        if self.lossy_decode && !force {
            bail!(
                "invalid {} bytes were replaced with U+FFFD; use :w! to save anyway",
                self.encoding.name()
            );
        }

        let path = match path {
            Some(path) => helix_stdx::path::canonicalize(path),
            None => {
                if self.path.is_none() {
                    bail!("Can't save with no path set!");
                }
                self.path.as_ref().unwrap().clone()
            }
        };

        let identifier = self.path().map(|_| self.identifier());
        let language_servers: Vec<_> = self.language_servers.values().cloned().collect();

        // mark changes up to now as saved
        let current_rev = self.get_current_revision();
        let doc_id = self.id();
        let atomic_save = self.config.load().atomic_save;

        let encoding_with_bom_info = (self.encoding, self.has_bom);
        let check_mtime = !force && self.path.as_ref() == Some(&path);
        let last_saved_time = self.last_saved_time;

        // We encode the file according to the `Document`'s encoding.
        let future = async move {
            use tokio::fs;
            // Find unmappable characters before the file is truncated. UTF-8 and UTF-16 can
            // encode any character.
            if encoding_with_bom_info.0.output_encoding() != encoding::UTF_8 {
                to_writer(&mut tokio::io::sink(), encoding_with_bom_info, &written).await?;
            }
            if let Some(parent) = path.parent() {
                // TODO: display a prompt asking the user if the directories should be created
                if !parent.exists() {
                    if force {
                        std::fs::DirBuilder::new().recursive(true).create(parent)?;
                    } else {
                        bail!("can't save file, parent directory does not exist (use :w! to create it)");
                    }
                }
            }

            // Protect against overwriting changes made externally
            if check_mtime {
                if let Ok(metadata) = fs::metadata(&path).await {
                    if let Ok(mtime) = metadata.modified() {
                        if last_saved_time < mtime {
                            bail!("file modified by an external process, use :w! to overwrite");
                        }
                    }
                }
            }
            let write_path = tokio::fs::read_link(&path)
                .await
                .ok()
                .and_then(|p| {
                    if p.is_relative() {
                        path.parent().map(|parent| parent.join(p))
                    } else {
                        Some(p)
                    }
                })
                .unwrap_or_else(|| path.clone());

            if readonly(&write_path) {
                bail!(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Path is read only"
                ));
            }

            // Assume it is a hardlink to prevent data loss if the metadata cant be read (e.g. on certain Windows configurations)
            let is_hardlink = helix_stdx::faccess::hardlink_count(&write_path).unwrap_or(2) > 1;
            let is_symlink = match tokio::fs::symlink_metadata(&write_path).await {
                Ok(meta) => meta.is_symlink(),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                Err(err) => return Err(err.into()),
            };
            let must_copy = is_hardlink || is_symlink;
            let backup = if path.exists() && atomic_save {
                let path_ = write_path.clone();
                // hacks: we use tempfile to handle the complex task of creating
                // non clobbered temporary path for us we don't want
                // the whole automatically delete path on drop thing
                // since the path doesn't exist yet, we just want
                // the path
                tokio::task::spawn_blocking(move || -> Option<PathBuf> {
                    let mut builder = tempfile::Builder::new();
                    builder.prefix(path_.file_name()?).suffix(".bck");

                    let backup_path = if must_copy {
                        builder
                            .make_in(path_.parent()?, |backup| std::fs::copy(&path_, backup))
                            .ok()?
                            .into_temp_path()
                    } else {
                        builder
                            .make_in(path_.parent()?, |backup| std::fs::rename(&path_, backup))
                            .ok()?
                            .into_temp_path()
                    };

                    backup_path.keep().ok()
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };

            let write_result: anyhow::Result<_> = async {
                let mut dst = tokio::fs::File::create(&write_path).await?;
                to_writer(&mut dst, encoding_with_bom_info, &written).await?;
                // Ignore ENOTSUP/EOPNOTSUPP (Operation not supported) errors from sync_all()
                // This is known to occur on SMB filesystems on macOS where fsync is not supported
                match dst.sync_all().await {
                    Ok(_) => (),
                    Err(err) if err.kind() == io::ErrorKind::Unsupported => (),
                    // Some extra OS errors are thrown on macOS for example if fsync is not
                    // available for this filesystem. NOTE: on macOS, ENOTSUP and EOPNOTSUPP are
                    // not the same code, so we need to suppress the unreachable_patterns lint on
                    // Unix generally.
                    #[allow(unreachable_patterns)]
                    #[cfg(unix)]
                    Err(err)
                        if matches!(err.raw_os_error(), Some(libc::ENOTSUP | libc::EOPNOTSUPP)) => {
                    }
                    Err(err) => return Err(err.into()),
                }
                Ok(())
            }
            .await;

            let save_time = match fs::metadata(&write_path).await {
                Ok(metadata) => metadata.modified().map_or(SystemTime::now(), |mtime| mtime),
                Err(_) => SystemTime::now(),
            };

            if let Some(backup) = backup {
                if must_copy {
                    let mut delete = true;
                    if write_result.is_err() {
                        // Restore backup
                        let _ = tokio::fs::copy(&backup, &write_path).await.map_err(|e| {
                            delete = false;
                            log::error!("Failed to restore backup on write failure: {e}")
                        });
                    }

                    if delete {
                        // Delete backup
                        let _ = tokio::fs::remove_file(backup)
                            .await
                            .map_err(|e| log::error!("Failed to remove backup file on write: {e}"));
                    }
                } else if write_result.is_err() {
                    // restore backup
                    let _ = tokio::fs::rename(&backup, &write_path)
                        .await
                        .map_err(|e| log::error!("Failed to restore backup on write failure: {e}"));
                } else {
                    // copy metadata and delete backup
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = copy_metadata(&backup, &write_path)
                            .map_err(|e| log::error!("Failed to copy metadata on write: {e}"));
                        let _ = std::fs::remove_file(backup)
                            .map_err(|e| log::error!("Failed to remove backup file on write: {e}"));
                    })
                    .await;
                }
            }

            write_result?;

            let event = DocumentSavedEvent {
                revision: current_rev,
                save_time,
                doc_id,
                path,
                text: text.clone(),
            };

            for language_server in language_servers {
                if !language_server.is_initialized() {
                    continue;
                }
                if let Some(id) = identifier.clone() {
                    language_server.text_document_did_save(id, &text);
                }
            }

            Ok(event)
        };

        Ok(future)
    }

    /// Detect the programming language based on the file type.
    pub fn detect_language(&mut self, loader: &syntax::Loader) {
        self.set_language(self.detect_language_config(loader), loader);
    }

    /// Detect the programming language based on the file type.
    pub fn detect_language_config(
        &self,
        loader: &syntax::Loader,
    ) -> Option<Arc<syntax::config::LanguageConfiguration>> {
        let language = loader
            .language_for_filename(self.path.as_ref()?)
            .or_else(|| loader.language_for_shebang(self.text().slice(..)))?;

        Some(loader.language(language).config().clone())
    }

    /// Detect the indentation used in the file, or otherwise defaults to the language indentation
    /// configured in `languages.toml`. A file with no language is indented as the options
    /// `expandtab`, `shiftwidth` and `tabstop` say, whatever its text looks like, and so is a
    /// buffer in which one of them was set.
    pub fn detect_indent_style(&mut self) {
        use crate::options::Opt;
        let set = [Opt::Expandtab, Opt::Shiftwidth, Opt::Tabstop]
            .into_iter()
            .any(|opt| self.options.is_set(opt));
        self.indent_style = if set {
            indent_style_of(&self.options.values)
        } else if let Some(indent_style) = self.editor_config.indent_style {
            indent_style
        } else if self.language.is_some() {
            auto_detect_indent_style(&self.text).unwrap_or_else(|| {
                self.language_config()
                    .and_then(|config| config.indent.as_ref())
                    .map_or_else(
                        || indent_style_of(&self.options.values),
                        |config| IndentStyle::from_str(&config.unit),
                    )
            })
        } else {
            indent_style_of(&self.options.values)
        };
    }

    fn detect_file_ending(&mut self) {
        if let Some(detected) = auto_detect_line_ending(&self.text) {
            // DOS files have CRLF on every terminated line. A bare LF later
            // in the file means those earlier CR bytes belong to the text.
            let ending = if detected == LineEnding::Crlf
                && self.text.lines().any(|line| {
                    helix_core::line_ending::get_line_ending(&line) == Some(LineEnding::LF)
                }) {
                LineEnding::LF
            } else {
                detected
            };
            if self.line_ending != ending {
                self.line_ending = ending;
                let text = helix_core::DocumentText::new(self.text.slice(..), ending);
                for selection in self.selections.values_mut() {
                    *selection = selection.clone().ensure_invariants(text);
                }
            }
        }
        self.write_ending = self.editor_config.line_ending;
    }

    pub fn detect_editor_config(&mut self) {
        if self.config.load().editor_config {
            if let Some(path) = self.path.as_ref() {
                self.editor_config = EditorConfig::find(path);
            }
        }
    }

    /// Whether the file of the buffer was written by something else since
    /// the buffer read or wrote it.
    pub fn changed_on_disk(&self) -> bool {
        self.path()
            .and_then(|path| path.metadata().ok())
            .and_then(|metadata| metadata.modified().ok())
            .is_some_and(|mtime| self.last_saved_time < mtime)
    }

    /// Whether the buffer holds no text: no line, or one empty line.
    pub fn is_blank(&self) -> bool {
        let text = self.text();
        text.len_chars() <= 2 && text.chars().all(|c| matches!(c, '\n' | '\r'))
    }

    pub fn pickup_last_saved_time(&mut self) {
        self.last_saved_time = match self.path() {
            Some(path) => match path.metadata() {
                Ok(metadata) => match metadata.modified() {
                    Ok(mtime) => mtime,
                    Err(err) => {
                        log::debug!("Could not fetch file system's mtime, falling back to current system time: {}", err);
                        SystemTime::now()
                    }
                },
                Err(err) => {
                    log::debug!("Could not fetch file system's mtime, falling back to current system time: {}", err);
                    SystemTime::now()
                }
            },
            None => SystemTime::now(),
        };
    }

    // Detect if the file is readonly and change the readonly field if necessary (unix only)
    pub fn detect_readonly(&mut self) {
        // Allows setting the flag for files the user cannot modify, like root files
        self.readonly = match &self.path {
            None => false,
            Some(p) => readonly(p),
        };
    }

    /// Reload the document from its path.
    pub fn reload(
        &mut self,
        view: &mut View,
        provider_registry: &DiffProviderRegistry,
        trust_full: bool,
    ) -> Result<(), Error> {
        let encoding = self.encoding;
        let path = match self.path() {
            None => return Ok(()),
            Some(path) => match path.exists() {
                true => path.to_owned(),
                false => bail!("can't find file to reload from {:?}", self.display_name()),
            },
        };

        // Once we have a valid path we check if its readonly status has changed
        self.detect_readonly();

        let mut file = std::fs::File::open(&path)?;
        let (rope, _, has_bom, lossy_decode) = from_reader(&mut file, Some(encoding))?;
        self.has_bom = has_bom;
        self.lossy_decode = lossy_decode;

        // Calculate the difference between the buffer and source text, and apply it.
        // This is not considered a modification of the contents of the file regardless
        // of the encoding.
        let transaction = helix_core::diff::compare_ropes(self.text(), &rope);
        self.apply(&transaction, view.id);
        self.append_changes_to_history(view);
        if rope.len_bytes() == 0 {
            // an empty file has no lines
            self.set_no_lines();
        }
        self.reset_modified();
        self.pickup_last_saved_time();
        self.detect_indent_style();
        self.detect_file_ending();

        match provider_registry.get_diff_base(&path, trust_full) {
            Some(diff_base) => self.set_diff_base(diff_base),
            None => self.diff_handle = None,
        }

        self.version_control_head = provider_registry.get_current_head_name(&path, trust_full);

        Ok(())
    }

    /// Sets the [`Document`]'s encoding with the encoding correspondent to `label`.
    pub fn set_encoding(&mut self, label: &str) -> Result<(), Error> {
        let encoding =
            Encoding::for_label(label.as_bytes()).ok_or_else(|| anyhow!("unknown encoding"))?;

        self.encoding = encoding;

        Ok(())
    }

    /// Returns the [`Document`]'s current encoding.
    pub fn encoding(&self) -> &'static Encoding {
        self.encoding
    }

    /// sets the document path without sending events to various
    /// observers (like LSP), in most cases `Editor::set_doc_path`
    /// should be used instead
    pub fn set_path(&mut self, path: Option<&Path>) {
        let path = path.map(helix_stdx::path::canonicalize);

        // `take` to remove any prior relative path that may have existed.
        // This will get set in `relative_path()`.
        self.relative_path.take();
        // Same story: invalidate so the next workspace_root() recomputes against the new path.
        self.workspace_root.take();

        // if parent doesn't exist we still want to open the document
        // and error out when document is saved
        self.path = path;

        self.detect_readonly();
        self.pickup_last_saved_time();
    }

    /// Set the programming language for the file and load associated data (e.g. highlighting)
    /// if it exists.
    pub fn set_language(
        &mut self,
        language_config: Option<Arc<syntax::config::LanguageConfiguration>>,
        loader: &syntax::Loader,
    ) {
        self.language = language_config;
        self.syntax = self.language.as_ref().and_then(|config| {
            Syntax::new(self.text.slice(..), config.language(), loader)
                .map_err(|err| {
                    // `NoRootConfig` means that there was an issue loading the language/syntax
                    // config for the root language of the document. An error must have already
                    // been logged by `LanguageData::syntax_config`.
                    if err != syntax::HighlighterError::NoRootConfig {
                        log::warn!("Error building syntax for '{}': {err}", self.display_name());
                    }
                })
                .ok()
        });
    }

    /// Set the programming language for the file if you know the language but don't have the
    /// [`syntax::config::LanguageConfiguration`] for it.
    pub fn set_language_by_language_id(
        &mut self,
        language_id: &str,
        loader: &syntax::Loader,
    ) -> anyhow::Result<()> {
        let language = loader
            .language_for_name(language_id)
            .ok_or_else(|| anyhow!("invalid language id: {}", language_id))?;
        let config = loader.language(language).config().clone();
        self.set_language(Some(config), loader);
        Ok(())
    }

    /// Select text within the [`Document`].
    pub fn set_selection(&mut self, view_id: ViewId, selection: Selection) {
        // TODO: use a transaction?
        self.selections
            .insert(view_id, selection.ensure_invariants(self.buffer_text()));
        helix_event::dispatch(SelectionDidChange {
            doc: self,
            view: view_id,
        })
    }

    /// Find the origin selection of the text in a document, i.e. where
    /// a single cursor would go if it were on the first grapheme. If
    /// the text is empty, returns (0, 0).
    pub fn origin(&self) -> Range {
        if self.text().len_chars() == 0 {
            return Range::new(0, 0);
        }

        Range::new(0, 1).grapheme_aligned(self.text().slice(..))
    }

    /// Reset the view's selection on this document to the
    /// [origin](Document::origin) cursor.
    pub fn reset_selection(&mut self, view_id: ViewId) {
        let origin = self.origin();
        self.set_selection(view_id, Selection::single(origin.anchor, origin.head));
    }

    /// Initializes a new selection and view_data for the given view
    /// if it does not already have them.
    pub fn ensure_view_init(&mut self, view_id: ViewId) {
        if !self.selections.contains_key(&view_id) {
            self.reset_selection(view_id);
            // a window that shows the buffer for the first time has the
            // cursor where the window that showed it last left it
            if let Some((line, column)) = self.left_at {
                let text = self.text.slice(..);
                let line = line.min(text.len_lines().saturating_sub(1));
                let start = text.line_to_byte(line);
                let end = text.char_to_byte(self.buffer_text().line_end(line));
                let last = text
                    .byte_to_char(end)
                    .saturating_sub(1)
                    .max(text.line_to_char(line));
                let cursor = text.byte_to_char((start + column).min(end)).min(last);
                self.set_selection(view_id, Selection::point(cursor));
            }
        }

        self.view_data_mut(view_id);
    }

    /// Mark document as recent used for MRU sorting
    pub fn mark_as_focused(&mut self) {
        self.focused_at = std::time::Instant::now();
    }

    /// Remove a view's selection and inlay hints from this document.
    /// The folds the window `view_id` has on this buffer, if it has any.
    pub fn folds(&self, view_id: ViewId) -> Option<&crate::folds::Folds> {
        self.folds.get(&view_id).filter(|folds| !folds.is_empty())
    }

    /// The folds the window `view_id` has on this buffer, to change them.
    pub fn folds_mut(&mut self, view_id: ViewId) -> &mut crate::folds::Folds {
        self.folds.entry(view_id).or_default()
    }

    /// Makes the folds of the window `view_id` those of its `foldmethod`:
    /// with `by_indent` they are computed from the indent of the lines, if
    /// the text or the width of an indent changed since they were.
    /// Otherwise they are the ones made by hand, and those there are stay.
    pub fn sync_folds(&mut self, view_id: ViewId, by_indent: bool) {
        if !by_indent {
            if let Some(folds) = self.folds.get_mut(&view_id) {
                folds.set_manual();
            }
            return;
        }
        let width = match self.option(crate::options::Opt::Shiftwidth) {
            crate::options::Value::Number(width) if width > 0 => width as usize,
            _ => self.tab_width(),
        };
        let indent = crate::folds::Indent {
            version: self.version,
            width,
            tab_width: self.tab_width(),
        };
        let folds = self.folds.entry(view_id).or_default();
        if folds.indent() != Some(indent) {
            folds.set_indent(self.text.slice(..), indent);
        }
    }

    /// Makes the folds made by hand follow `changes` to the text `before`:
    /// they move with the lines below lines that come and go, grow and
    /// shrink with the lines that come and go inside them, and go with all
    /// their lines. The folds of `foldmethod=indent` are computed again.
    ///
    /// Whole lines go and come where a change says so; a change inside a
    /// line that takes line breaks takes the lines after its first one,
    /// and one that brings line breaks brings lines after its line. Undo
    /// and redo exchange whole lines, as the Oracle does: its folds take
    /// the lines exchanged as gone and the lines below as moved.
    fn folds_follow(
        &mut self,
        before: helix_core::RopeSlice,
        changes: &ChangeSet,
        characters: bool,
    ) {
        if self.folds.values().all(|folds| folds.is_empty()) {
            return;
        }
        let line_of = |pos: usize| before.char_to_line(pos.min(before.len_chars()));
        let at_start = |pos: usize| pos == before.line_to_char(line_of(pos));
        let boundaries = helix_core::DocumentText::new(before, self.line_ending);
        let at_end = |pos: usize| pos == boundaries.line_end(line_of(pos));
        let undoing = self.undoing;
        // a step that exchanges lines for others says which
        if let Some((first, last)) = self.undo_block {
            let delta = self.text.len_lines() as isize - before.len_lines() as isize;
            let by_hand = self.folds.values_mut().filter(|f| f.indent().is_none());
            for folds in by_hand {
                if delta < 0 && first < last {
                    // the lines typed go again, below the line they
                    // were typed in
                    folds.lines_exchanged(first + 1, last, delta);
                } else if delta > 0 {
                    folds.lines_exchanged(first, last, delta);
                }
            }
            return;
        }
        let breaks_line = self.breaks_line;
        // text that goes and text that comes in its place are one change
        let mut hunks: Vec<helix_core::Change> = Vec::new();
        for change in changes.changes_iter() {
            match hunks.last_mut() {
                Some((_, to, inserted @ None)) if *to == change.0 && change.0 == change.1 => {
                    *inserted = change.2;
                }
                _ => hunks.push(change),
            }
        }
        // from the last change on, so that the lines above keep their
        // numbers
        for (from, to, inserted) in hunks.into_iter().rev() {
            let inserted = inserted.as_deref().unwrap_or("");
            let (first, last) = (line_of(from), line_of(to));
            let (gone, come) = (last - first, inserted.matches('\n').count());
            let lines_before =
                at_start(from) && at_start(to) && (inserted.is_empty() || inserted.ends_with('\n'));
            let lines_after = at_end(from)
                && at_end(to)
                && !at_start(from)
                && (inserted.is_empty() || boundaries.starts_with_break(inserted));
            let by_hand = self
                .folds
                .values_mut()
                .filter(|folds| folds.indent().is_none());
            for folds in by_hand {
                if undoing {
                    let (line, gone, come) = if lines_before {
                        (first, gone, come)
                    } else if lines_after {
                        (first + 1, gone, come)
                    } else {
                        (first, gone + 1, come + 1)
                    };
                    if gone != come {
                        let end = line + gone.max(1) - 1;
                        folds.lines_exchanged(line, end, come as isize - gone as isize);
                    }
                    continue;
                }
                // as many lines as there were: none comes or goes
                if gone == come {
                    continue;
                }
                if gone > 0 {
                    let (start, end) = if !characters && at_start(from) && at_start(to) {
                        (first, last - 1)
                    } else {
                        (first + 1, last)
                    };
                    folds.lines_replaced(start, end, -(gone as isize));
                }
                if come > 0 {
                    let whole = at_start(from) && inserted.ends_with('\n');
                    if breaks_line && come == 1 {
                        folds.line_broken(first);
                    } else {
                        folds.lines_added(if whole { first } else { first + 1 }, come);
                    }
                }
            }
        }
    }

    /// Gives the window `to` the folds the window `from` has on this
    /// buffer, as a split does.
    pub fn copy_folds(&mut self, from: ViewId, to: ViewId) {
        if let Some(folds) = self.folds.get(&from).cloned() {
            self.folds.insert(to, folds);
        }
    }

    pub fn remove_view(&mut self, view_id: ViewId) {
        self.selections.remove(&view_id);
        self.folds.remove(&view_id);
        self.marks.remove_view(view_id);
        self.view_data.remove(&view_id);
        self.inlay_hints.remove(&view_id);
        self.jump_labels.remove(&view_id);
        self.document_highlights.remove(&view_id);
        self.document_highlight_controllers.remove(&view_id);
        self.code_action_hints.remove(&view_id);
        self.code_action_controllers.remove(&view_id);
    }

    /// Apply a [`Transaction`] to the [`Document`] to change its text.
    fn apply_impl(
        &mut self,
        transaction: &Transaction,
        view_id: ViewId,
        emit_lsp_notification: bool,
        mark_edit: crate::marks::MarkEdit,
    ) -> bool {
        use helix_core::Assoc;

        let old_doc = self.text().clone();
        let changes = transaction.changes();
        if !changes.apply(&mut self.text) {
            return false;
        }

        if changes.is_empty() {
            if let Some(selection) = transaction.selection() {
                self.selections.insert(
                    view_id,
                    selection
                        .clone()
                        .ensure_invariants(helix_core::DocumentText::new(
                            self.text.slice(..),
                            self.line_ending,
                        )),
                );
                helix_event::dispatch(SelectionDidChange {
                    doc: self,
                    view: view_id,
                });
            }
            return true;
        }

        self.modified_since_accessed = true;
        self.version += 1;
        self.no_lines_pending = false;
        if self.undoing && self.folds.values().any(|f| f.indent().is_some()) {
            if let Some(block) = touched_lines(
                changes,
                helix_core::DocumentText::new(old_doc.slice(..), self.line_ending),
            )
            .filter(|b| b.before != b.after)
            {
                for folds in self.folds.values_mut() {
                    folds.indent_exchanged(
                        self.text.slice(..),
                        self.version,
                        block.first,
                        block.before,
                        block.after,
                    );
                }
            }
        }
        if let crate::marks::MarkEdit::Format(paragraphs) = mark_edit {
            for folds in self.folds.values_mut().filter(|f| f.indent().is_none()) {
                // Start at the bottom: `first` is in the original text.
                for p in paragraphs.iter().rev() {
                    if p.joined > 0 {
                        folds.lines_replaced(p.first + 1, p.first + p.joined, -(p.joined as isize));
                    }
                    for line in p.first..p.first + p.breaks {
                        folds.line_broken(line);
                    }
                }
            }
        } else if let crate::marks::MarkEdit::Move { first, last, dest } = mark_edit {
            let continuing = self
                .saving
                .as_mut()
                .is_some_and(|saving| std::mem::replace(&mut saving.moved_lines, true));
            for folds in self.folds.values_mut().filter(|f| f.indent().is_none()) {
                folds.lines_moved(first, last, dest, continuing);
            }
        } else if let crate::marks::MarkEdit::MoveAgain {
            first,
            last,
            dest,
            undo,
        } = mark_edit
        {
            // A move saves the insertion of the copy and the deletion of
            // the original. Undo exchanges these blocks in reverse order;
            // redo exchanges them in forward order, not as a fresh move.
            let count = last - first + 1;
            let from = if dest > last { first } else { first + count };
            for folds in self.folds.values_mut().filter(|f| f.indent().is_none()) {
                folds.moved_again();
                let (insert, remove) = if undo { (from, dest) } else { (dest, from) };
                folds.lines_exchanged(insert, insert, count as isize);
                folds.lines_exchanged(remove, remove + count - 1, -(count as isize));
            }
        } else if !matches!(mark_edit, crate::marks::MarkEdit::Same) {
            self.folds_follow(
                old_doc.slice(..),
                changes,
                matches!(mark_edit, crate::marks::MarkEdit::Characters),
            );
        }
        match mark_edit {
            crate::marks::MarkEdit::Move { first, last, dest }
            | crate::marks::MarkEdit::MoveAgain {
                first, last, dest, ..
            } => self.quickfix_lines.moved(first, last, dest),
            _ => self.quickfix_lines.follow(old_doc.slice(..), changes),
        }

        let mark_position = match mark_edit {
            crate::marks::MarkEdit::InsertedLines(first, count) => {
                self.marks.saved_lines_exchanged(first, 0, count);
                Some((first, 0))
            }
            crate::marks::MarkEdit::SavedLines(first, last) => {
                let delta = self.text.len_lines() as isize - old_doc.len_lines() as isize;
                self.marks.replace_saved_lines(first, last, delta);
                Some((first, 0))
            }
            crate::marks::MarkEdit::Exchanged(first, last) => {
                let delta = self.text.len_lines() as isize - old_doc.len_lines() as isize;
                self.marks.exchange_lines(first, last, delta);
                Some((first, 0))
            }
            crate::marks::MarkEdit::ExchangedBack(first, gone, come) => {
                self.marks.exchanged_back(first, gone, come);
                Some((first, 0))
            }
            crate::marks::MarkEdit::Join(first, parts) => {
                self.marks.join(first, parts);
                Some((first + 1, 0))
            }
            crate::marks::MarkEdit::Move { first, last, dest } => {
                self.marks.moved(first, last, dest);
                Some((first.min(dest), 0))
            }
            crate::marks::MarkEdit::MoveAgain {
                first,
                last,
                dest,
                undo,
            } => {
                self.marks.moved_again(first, last, dest, undo);
                Some((first.min(dest), 0))
            }
            crate::marks::MarkEdit::Same => None,
            crate::marks::MarkEdit::Text | crate::marks::MarkEdit::Format(_) => {
                self.marks.adjust(old_doc.slice(..), changes)
            }
            crate::marks::MarkEdit::Characters => {
                self.marks.characters_deleted(old_doc.slice(..), changes)
            }
            crate::marks::MarkEdit::Substituted => {
                self.marks.substituted(old_doc.slice(..), changes)
            }
        };
        if let Some(pos) = mark_position {
            let textwidth = self.text_width();
            self.marks.changed(view_id, pos, textwidth);
        }

        for (&id, selection) in &mut self.selections {
            if id != view_id && self.view_data.get(&id).is_some_and(|v| v.parked) {
                *selection = parked_cursor(
                    helix_core::DocumentText::new(old_doc.slice(..), self.line_ending),
                    helix_core::DocumentText::new(self.text.slice(..), self.line_ending),
                    selection,
                    changes,
                );
                continue;
            }
            *selection = selection
                .clone()
                // Map through changes
                .map(transaction.changes())
                // Ensure all selections across all views still adhere to invariants.
                .ensure_invariants(helix_core::DocumentText::new(
                    self.text.slice(..),
                    self.line_ending,
                ));
        }

        for view_data in self.view_data.values_mut() {
            view_data.view_position.anchor = transaction
                .changes()
                .map_pos(view_data.view_position.anchor, Assoc::Before);
        }

        // generate revert to savepoint
        if !self.savepoints.is_empty() {
            let revert = transaction.invert(&old_doc);
            self.savepoints
                .retain_mut(|save_point| match save_point.upgrade() {
                    Some(savepoint) => {
                        let mut revert_to_savepoint = savepoint.revert.lock();
                        *revert_to_savepoint =
                            revert.clone().compose(mem::take(&mut revert_to_savepoint));
                        true
                    }
                    None => false,
                })
        }

        // update tree-sitter syntax tree
        if let Some(syntax) = &mut self.syntax {
            let loader = self.syn_loader.load();
            if let Err(err) = syntax.update(
                old_doc.slice(..),
                self.text.slice(..),
                transaction.changes(),
                &loader,
            ) {
                log::error!("TS parser failed, disabling TS for the current buffer: {err}");
                self.syntax = None;
            }
        }

        // TODO: all of that should likely just be hooks
        // start computing the diff in parallel
        if let Some(diff_handle) = &self.diff_handle {
            diff_handle.update_document(self.text.clone(), false);
        }

        // map diagnostics over changes too
        changes.update_positions(self.diagnostics.iter_mut().map(|diagnostic| {
            let assoc = if diagnostic.starts_at_word {
                Assoc::BeforeWord
            } else {
                Assoc::After
            };
            (&mut diagnostic.range.start, assoc)
        }));
        changes.update_positions(self.diagnostics.iter_mut().filter_map(|diagnostic| {
            if diagnostic.zero_width {
                // for zero width diagnostics treat the diagnostic as a point
                // rather than a range
                return None;
            }
            let assoc = if diagnostic.ends_at_word {
                Assoc::AfterWord
            } else {
                Assoc::Before
            };
            Some((&mut diagnostic.range.end, assoc))
        }));
        self.diagnostics.retain_mut(|diagnostic| {
            if diagnostic.zero_width {
                diagnostic.range.end = diagnostic.range.start
            } else if diagnostic.range.start >= diagnostic.range.end {
                return false;
            }
            diagnostic.line = self.text.char_to_line(diagnostic.range.start);
            true
        });

        self.diagnostics.sort_by_key(|diagnostic| {
            (
                diagnostic.range,
                diagnostic.severity,
                diagnostic.provider.clone(),
            )
        });

        // Update the inlay hint annotations' positions, helping ensure they are displayed in the proper place
        let apply_inlay_hint_changes = |annotations: &mut Vec<InlineAnnotation>| {
            changes.update_positions(
                annotations
                    .iter_mut()
                    .map(|annotation| (&mut annotation.char_idx, Assoc::After)),
            );
        };

        self.inlay_hints_oudated = true;
        for text_annotation in self.inlay_hints.values_mut() {
            let DocumentInlayHints {
                id: _,
                type_inlay_hints,
                parameter_inlay_hints,
                other_inlay_hints,
                padding_before_inlay_hints,
                padding_after_inlay_hints,
            } = text_annotation;

            apply_inlay_hint_changes(padding_before_inlay_hints);
            apply_inlay_hint_changes(type_inlay_hints);
            apply_inlay_hint_changes(parameter_inlay_hints);
            apply_inlay_hint_changes(other_inlay_hints);
            apply_inlay_hint_changes(padding_after_inlay_hints);
        }

        for highlights in self.document_highlights.values_mut() {
            let text_len = self.text.len_chars();
            let mut updated = Vec::with_capacity(highlights.ranges.len());
            for mut range in highlights.ranges.drain(..) {
                changes.update_positions(
                    [
                        (&mut range.start, Assoc::After),
                        (&mut range.end, Assoc::After),
                    ]
                    .into_iter(),
                );
                if range.start >= text_len {
                    continue;
                }
                let end = range.end.min(text_len);
                if range.start < end {
                    updated.push(range.start..end);
                }
            }
            highlights.ranges = updated;
        }

        helix_event::dispatch(DocumentDidChange {
            doc: self,
            view: view_id,
            old_text: &old_doc,
            changes,
            ghost_transaction: !emit_lsp_notification,
        });

        // if specified, the current selection should instead be replaced by transaction.selection
        if let Some(selection) = transaction.selection() {
            self.selections.insert(
                view_id,
                selection
                    .clone()
                    .ensure_invariants(helix_core::DocumentText::new(
                        self.text.slice(..),
                        self.line_ending,
                    )),
            );
            helix_event::dispatch(SelectionDidChange {
                doc: self,
                view: view_id,
            });
        }

        true
    }

    fn apply_inner(
        &mut self,
        transaction: &Transaction,
        view_id: ViewId,
        emit_lsp_notification: bool,
        mark_edit: crate::marks::MarkEdit,
    ) -> bool {
        // store the state just before any changes are made. This allows us to undo to the
        // state just before a transaction was applied.
        if self.changes.is_empty() && !transaction.changes().is_empty() {
            self.marks.change_begins();
            self.old_state = Some(State {
                doc: self.text.clone(),
                selection: self.selection(view_id).clone(),
            });
        }

        if emit_lsp_notification {
            match self.line_change(transaction) {
                Some(LineChange::Within(line)) if !self.line_undo_held => {
                    self.save_line_undo(view_id, line)
                }
                Some(LineChange::Lines) => self.line_undo = None,
                _ => {}
            }
        }

        let moved = match mark_edit {
            crate::marks::MarkEdit::Move { first, last, dest } => Some((first, last, dest)),
            _ => None,
        };
        let before = self.saving.is_some().then(|| {
            let text = self.text.clone();
            let cursor = self.selection(view_id).primary().cursor(text.slice(..));
            let line = text.char_to_line(cursor);
            let column = text.char_to_byte(cursor) - text.line_to_byte(line);
            (text, (line, column))
        });
        let success = self.apply_impl(transaction, view_id, emit_lsp_notification, mark_edit);
        if let Some((before, cursor)) = before.filter(|_| success) {
            self.lines_saved(transaction.changes(), before, cursor, moved);
        }

        if !transaction.changes().is_empty() {
            self.touched = true;
            // Compose this transaction with the previous one
            take_with(&mut self.changes, |changes| {
                changes.compose(transaction.changes().clone())
            });
        }
        success
    }

    /// From now on the lines each command changes are kept as vim saves
    /// them for an undo, until [`Document::take_saved_lines`]: the undo step
    /// that is made of them is undone and redone command by command.
    pub fn save_lines(&mut self) {
        self.saving = Some(Saving::default());
    }

    /// The command that changed lines last is over: the next change is that
    /// of another command.
    pub fn next_saved_lines(&mut self) {
        if let Some(saving) = self.saving.as_mut() {
            saving.close(&self.text);
        }
    }

    /// Use the command's individual undo entries in place of the net
    /// change to the text, while composing a multi-command undo step.
    pub fn describe_saved_lines(
        &mut self,
        entries: impl IntoIterator<Item = crate::marks::SavedLines>,
    ) {
        if let Some(saving) = self.saving.as_mut() {
            saving.open = None;
            saving.commands.extend(entries);
        }
    }

    /// The command that changes lines next has the cursor at `cursor` as
    /// vim sees it, wherever it is shown.
    pub fn saved_lines_from(&mut self, cursor: crate::marks::Pos) {
        if let Some(saving) = self.saving.as_mut() {
            saving.cursor.get_or_insert(cursor);
        }
    }

    /// What the commands saved since [`Document::save_lines`], if they
    /// changed the text.
    pub fn take_saved_lines(&mut self) -> Option<crate::marks::SavedStep> {
        let mut saving = self.saving.take()?;
        saving.close(&self.text);
        Some(crate::marks::SavedStep {
            cursor: saving.cursor?,
            commands: saving.commands,
        })
    }

    /// A command changed the text `before` by `changes`, the cursor at
    /// `cursor`; with `moved` it moved the lines `first..=last` to before
    /// line `dest`.
    fn lines_saved(
        &mut self,
        changes: &ChangeSet,
        before: Rope,
        cursor: crate::marks::Pos,
        moved: Option<(usize, usize, usize)>,
    ) {
        let Some(saving) = self.saving.as_mut() else {
            return;
        };
        if changes.is_empty() {
            return;
        }
        saving.cursor.get_or_insert(cursor);
        if let Some((first, last, dest)) = moved {
            // vim copies the lines to where they go, and then deletes them
            // where they were
            saving.close(&before);
            let count = last - first + 1;
            let from = if dest > last { first } else { first + count };
            let copied = crate::marks::SavedLines {
                first: dest,
                before: 0,
                after: count,
                same: 0,
            };
            let deleted = crate::marks::SavedLines {
                first: from,
                before: count,
                after: 0,
                same: 0,
            };
            saving.commands.extend([copied, deleted]);
            return;
        }
        let Some(next) = touched_lines(
            changes,
            helix_core::DocumentText::new(before.slice(..), self.line_ending),
        ) else {
            return;
        };
        saving.open = Some(match saving.open.take() {
            None => (before, next),
            // the lines of both changes, as they were before the first one
            // and as they are after this one
            Some((text, touched)) => {
                let first = touched.first.min(next.first);
                let end = (touched.first + touched.after).max(next.first + next.before);
                let lines = end - first;
                let touched = TouchedLines {
                    first,
                    before: lines + touched.before - touched.after,
                    after: lines + next.after - next.before,
                };
                (text, touched)
            }
        });
    }

    /// Remembers `line` for `U` as it is now, unless it is the line
    /// remembered already.
    pub fn save_line_undo(&mut self, view_id: ViewId, line: usize) {
        if self
            .line_undo
            .as_ref()
            .is_some_and(|saved| saved.line == line)
        {
            return;
        }
        let text = self.text.slice(..);
        if line >= text.len_lines() {
            return;
        }
        let start = text.line_to_char(line);
        let end = self.buffer_text().line_end(line);
        let cursor = self
            .selections
            .get(&view_id)
            .map(|selection| selection.primary().cursor(text));
        let column = match cursor {
            Some(cursor) if text.char_to_line(cursor) == line => {
                text.char_to_byte(cursor) - text.char_to_byte(start)
            }
            _ => 0,
        };
        self.line_undo = Some(LineUndo {
            line,
            text: text.slice(start..end).to_string(),
            column,
        });
    }

    /// What `transaction` means for the line `U` puts back.
    fn line_change(&self, transaction: &Transaction) -> Option<LineChange> {
        let text = self.text.slice(..);
        let mut within: Option<usize> = None;
        let mut other = false;
        for (from, to, inserted) in transaction.changes_iter() {
            let inserted = inserted.as_deref().unwrap_or("");
            let (first, last) = (text.char_to_line(from), text.char_to_line(to));
            let breaks = inserted.contains(self.line_ending.as_str());
            if first == last && !breaks {
                other |= within.is_some_and(|line| line != first);
                within = Some(first);
                continue;
            }
            other = true;
            let line_start = |pos: usize| pos == text.line_to_char(text.char_to_line(pos));
            let line_end = |pos: usize| pos == self.buffer_text().line_end(text.char_to_line(pos));
            // whole lines go: from the start of a line to the start of a
            // later one, or to the end of a later one with fewer lines
            // put in their place, or from the end of a line to the end of
            // a later one
            let fewer = inserted.matches('\n').count() < last - first;
            let lines_go = first != last
                && fewer
                && ((line_start(from) && (line_start(to) || line_end(to)))
                    || (line_end(from) && line_end(to) && inserted.is_empty()));
            // a line is opened: a line break with nothing but blanks
            let opened = breaks && first == last && inserted.chars().all(char::is_whitespace);
            if lines_go || opened {
                return Some(LineChange::Lines);
            }
        }
        match within {
            Some(line) if !other => Some(LineChange::Within(line)),
            Some(_) => Some(LineChange::Other),
            None if other => Some(LineChange::Other),
            None => None,
        }
    }

    /// The changes that undo the revision `revision` of the history, or
    /// that redo it.
    pub fn revision_changes(&mut self, revision: usize, undo: bool) -> Option<ChangeSet> {
        self.history.get_mut().changes_of(revision, undo).cloned()
    }

    /// Insert complete lines at an explicit boundary; their text may be
    /// indistinguishable from the empty line beside them.
    pub fn apply_inserted_lines(
        &mut self,
        transaction: &Transaction,
        view: ViewId,
        first: usize,
        count: usize,
    ) -> bool {
        self.apply_inner(
            transaction,
            view,
            true,
            crate::marks::MarkEdit::InsertedLines(first, count),
        )
    }

    /// Keeps no more undo steps than the option `undolevels` allows.
    pub fn limit_undo(&mut self, levels: i64) {
        self.history.get_mut().limit(levels);
    }

    /// The revisions the buffer had when it was written, oldest first.
    pub fn written_revisions(&self) -> &[usize] {
        &self.written_revisions
    }

    /// Apply a [`Transaction`] to the [`Document`] to change its text.
    pub fn apply(&mut self, transaction: &Transaction, view_id: ViewId) -> bool {
        self.apply_inner(transaction, view_id, true, crate::marks::MarkEdit::Text)
    }

    /// Apply the substitutions of a `:substitute`: the marks follow them as
    /// vim makes them, line by line.
    pub fn apply_substitution(&mut self, transaction: &Transaction, view_id: ViewId) -> bool {
        self.apply_inner(
            transaction,
            view_id,
            true,
            crate::marks::MarkEdit::Substituted,
        )
    }

    /// Apply a delete of characters: over several lines it joins the rest
    /// of the last line to the first, whatever the columns are.
    pub fn apply_characters_delete(&mut self, transaction: &Transaction, view_id: ViewId) -> bool {
        self.apply_inner(
            transaction,
            view_id,
            true,
            crate::marks::MarkEdit::Characters,
        )
    }

    /// Exchange whole lines: the marks in `first..=last` are gone,
    /// whatever text the transaction puts there (including none).
    pub fn apply_lines_exchange(
        &mut self,
        transaction: &Transaction,
        view_id: ViewId,
        first: usize,
        last: usize,
    ) -> bool {
        self.apply_inner(
            transaction,
            view_id,
            true,
            crate::marks::MarkEdit::Exchanged(first, last),
        )
    }

    /// Apply a change that puts the same text where it was: an undo step
    /// that moves no mark and is no change as the marks see it.
    pub fn apply_same_text(&mut self, transaction: &Transaction, view_id: ViewId) -> bool {
        self.apply_inner(transaction, view_id, true, crate::marks::MarkEdit::Same)
    }

    /// Apply a reflow: folds follow the joins and breaks, including pairs
    /// that cancel in the transaction.
    pub fn apply_format(
        &mut self,
        tx: &Transaction,
        view_id: ViewId,
        paragraphs: &[crate::marks::Reflow],
    ) -> bool {
        self.apply_inner(
            tx,
            view_id,
            true,
            crate::marks::MarkEdit::Format(paragraphs),
        )
    }

    /// Apply a line join: the caller knows where each line's text landed.
    pub fn apply_join(
        &mut self,
        transaction: &Transaction,
        view_id: ViewId,
        first: usize,
        parts: &[crate::marks::JoinedLine],
    ) -> bool {
        self.apply_inner(
            transaction,
            view_id,
            true,
            crate::marks::MarkEdit::Join(first, parts),
        )
    }

    /// Apply a move of the lines `first..=last` to before what was line
    /// `dest`: the marks in them go with them.
    pub fn apply_move(
        &mut self,
        transaction: &Transaction,
        view_id: ViewId,
        first: usize,
        last: usize,
        dest: usize,
    ) -> bool {
        self.apply_inner(
            transaction,
            view_id,
            true,
            crate::marks::MarkEdit::Move { first, last, dest },
        )
    }

    /// Apply a [`Transaction`] to the [`Document`] to change its text
    /// without notifying the language servers. This is useful for temporary transactions
    /// that must not influence the server.
    pub fn apply_temporary(&mut self, transaction: &Transaction, view_id: ViewId) -> bool {
        self.apply_inner(transaction, view_id, false, crate::marks::MarkEdit::Text)
    }

    fn undo_redo_impl(&mut self, view: &mut View, undo: bool) -> bool {
        if undo {
            self.commit_changes(view);
        } else if !self.changes.is_empty() {
            return false;
        }
        let mut history = self.history.take();
        let marks = self.marks.snapshot();
        let undone = history.current_revision();
        let txn = if undo { history.undo() } else { history.redo() }.cloned();
        let revision = if undo {
            undone
        } else {
            history.current_revision()
        };
        let saved_step = self.saved_steps.get(&revision).cloned();
        let saved_lines = match self.undo_lines.get(&revision) {
            // the marks follow what each command of the step saved
            _ if saved_step.is_some() => crate::marks::MarkEdit::Same,
            Some(crate::marks::UndoLines::Put {
                first,
                at_empty_end: Some((line, count)),
                ..
            }) => {
                // Restoring a single empty line replaces the buffer's
                // placeholder, rather than leaving any old line in place.
                if *line == 0 {
                    crate::marks::MarkEdit::SavedLines(0, if undo { *count } else { 0 })
                } else if undo {
                    crate::marks::MarkEdit::SavedLines(*first, first + count - 1)
                } else {
                    crate::marks::MarkEdit::InsertedLines(*first, *count)
                }
            }
            Some(crate::marks::UndoLines::Put {
                first,
                redo_end,
                characterwise: true,
                ..
            }) => crate::marks::MarkEdit::SavedLines(
                *first,
                if undo {
                    redo_end.saturating_sub(1)
                } else {
                    *first
                },
            ),
            // the lines typed in are exchanged: when their number changes,
            // the marks in them are gone
            Some(crate::marks::UndoLines::Typed {
                first,
                undo_end,
                redo_end,
            }) if undo_end != redo_end => {
                let last = if undo { *redo_end } else { *undo_end };
                self.undo_block = Some((*first, last));
                crate::marks::MarkEdit::SavedLines(*first, last)
            }
            Some(crate::marks::UndoLines::Format {
                first,
                undo_end,
                redo_end,
            }) => {
                crate::marks::MarkEdit::SavedLines(*first, if undo { *redo_end } else { *undo_end })
            }
            // the line Insert mode ran in is saved on its own and stays
            Some(crate::marks::UndoLines::Change { first, last, .. }) => {
                // Undo inserts the removed lines *after* the surviving
                // line, even when all those lines were empty.
                crate::marks::MarkEdit::Exchanged(first + 1, if undo { *first } else { *last })
            }
            // added lines go again: the marks below move up
            Some(crate::marks::UndoLines::Added { .. }) => crate::marks::MarkEdit::Text,
            Some(crate::marks::UndoLines::Ex {
                block: crate::marks::ExBlock::Exchanged(first, before, after),
                ..
            }) => {
                let lines = if undo { *after } else { *before };
                crate::marks::MarkEdit::Exchanged(*first, (first + lines).saturating_sub(1))
            }
            Some(crate::marks::UndoLines::Ex {
                block: crate::marks::ExBlock::Filtered(first, before, after),
                ..
            }) => {
                if undo {
                    crate::marks::MarkEdit::ExchangedBack(*first, *after, *before)
                } else {
                    crate::marks::MarkEdit::Exchanged(*first, (first + before).saturating_sub(1))
                }
            }
            Some(crate::marks::UndoLines::Ex {
                block: crate::marks::ExBlock::Moved(first, last, dest),
                ..
            }) => crate::marks::MarkEdit::MoveAgain {
                first: *first,
                last: *last,
                dest: *dest,
                undo,
            },
            // Vim exchanges whole lines. When their number changes, the
            // marks in the lines that go are gone with them.
            _ => match txn.as_ref().and_then(|txn| self.replaced_lines(txn)) {
                Some((first, last)) => crate::marks::MarkEdit::SavedLines(first, last),
                None => crate::marks::MarkEdit::Text,
            },
        };
        self.undoing = true;
        let success = txn.is_some_and(|txn| self.apply_impl(&txn, view.id, true, saved_lines));
        self.undoing = false;
        self.undo_block = None;
        self.history.set(history);

        if let Some(step) = saved_step.filter(|_| success) {
            let textwidth = self.text_width();
            let mut exchange = |command: &crate::marks::SavedLines| {
                let (gone, come) = if undo {
                    (command.after, command.before)
                } else {
                    (command.before, command.after)
                };
                if gone != come {
                    // Folds follow each exchange, not the net text edit:
                    // a later command can put text back without its fold.
                    for folds in self.folds.values_mut().filter(|f| f.indent().is_none()) {
                        folds.exchange_block(command.first, gone, come);
                    }
                }
                self.marks.saved_lines_exchanged(command.first, gone, come);
                if gone != 0 || come != 0 {
                    self.marks.changed(view.id, (command.first, 0), textwidth);
                }
            };
            if undo {
                step.commands.iter().rev().for_each(&mut exchange);
            } else {
                step.commands.iter().for_each(&mut exchange);
            }
        }
        if success {
            self.touched = false;
            self.marks.revision_toggled(revision, marks);
            // reset changeset to fix len
            self.changes = ChangeSet::new(self.text().slice(..));
        }
        success
    }

    /// The lines `transaction` replaces by a different number of lines, if
    /// it does not only add lines: the first and the last of them.
    fn replaced_lines(&self, transaction: &Transaction) -> Option<(usize, usize)> {
        let touched = touched_lines(transaction.changes(), self.buffer_text())?;
        (touched.before != touched.after && touched.before > 0)
            .then(|| (touched.first, touched.first + touched.before - 1))
    }

    /// Undo the last modification to the [`Document`]. Returns whether the undo was successful.
    pub fn undo(&mut self, view: &mut View) -> bool {
        self.undo_redo_impl(view, true)
    }

    /// Redo the last modification to the [`Document`]. Returns whether the redo was successful.
    pub fn redo(&mut self, view: &mut View) -> bool {
        self.undo_redo_impl(view, false)
    }

    /// Creates a reference counted snapshot (called savpepoint) of the document.
    ///
    /// The snapshot will remain valid (and updated) idenfinitly as long as ereferences to it exist.
    /// Restoring the snapshot will restore the selection and the contents of the document to
    /// the state it had when this function was called.
    pub fn savepoint(&mut self, view: &View) -> Arc<SavePoint> {
        let revert = Transaction::new(self.text()).with_selection(self.selection(view.id).clone());
        // check if there is already an existing (identical) savepoint around
        if let Some(savepoint) = self
            .savepoints
            .iter()
            .rev()
            .find_map(|savepoint| savepoint.upgrade())
        {
            let transaction = savepoint.revert.lock();
            if savepoint.view == view.id
                && transaction.changes().is_empty()
                && transaction.selection() == revert.selection()
            {
                drop(transaction);
                return savepoint;
            }
        }
        let savepoint = Arc::new(SavePoint {
            view: view.id,
            revert: Mutex::new(revert),
        });
        self.savepoints.push(Arc::downgrade(&savepoint));
        savepoint
    }

    pub fn restore(&mut self, view: &mut View, savepoint: &SavePoint, emit_lsp_notification: bool) {
        assert_eq!(
            savepoint.view, view.id,
            "Savepoint must not be used with a different view!"
        );
        // search and remove savepoint using a ptr comparison
        // this avoids a deadlock as we need to lock the mutex
        let savepoint_idx = self
            .savepoints
            .iter()
            .position(|savepoint_ref| std::ptr::eq(savepoint_ref.as_ptr(), savepoint))
            .expect("Savepoint must belong to this document");

        let savepoint_ref = self.savepoints.remove(savepoint_idx);
        let mut revert = savepoint.revert.lock();
        self.apply_inner(
            &revert,
            view.id,
            emit_lsp_notification,
            crate::marks::MarkEdit::Text,
        );
        *revert = Transaction::new(self.text()).with_selection(self.selection(view.id).clone());
        if self.changes.is_empty() {
            // what was tried and taken back is no change
            self.touched = false;
        }
        self.savepoints.push(savepoint_ref)
    }

    fn earlier_later_impl(&mut self, view: &mut View, uk: UndoKind, earlier: bool) -> bool {
        if earlier {
            self.commit_changes(view);
        } else if !self.changes.is_empty() {
            return false;
        }
        let txns = if earlier {
            self.history.get_mut().earlier(uk)
        } else {
            self.history.get_mut().later(uk)
        };
        let mut success = false;
        self.undoing = true;
        for txn in txns {
            if self.apply_impl(&txn, view.id, true, crate::marks::MarkEdit::Text) {
                success = true;
            }
        }
        self.undoing = false;
        if success {
            // reset changeset to fix len
            self.changes = ChangeSet::new(self.text().slice(..));
        }
        success
    }

    /// Undo modifications to the [`Document`] according to `uk`.
    pub fn earlier(&mut self, view: &mut View, uk: UndoKind) -> bool {
        self.earlier_later_impl(view, uk, true)
    }

    /// Redo modifications to the [`Document`] according to `uk`.
    pub fn later(&mut self, view: &mut View, uk: UndoKind) -> bool {
        self.earlier_later_impl(view, uk, false)
    }

    /// Commit pending changes to history
    pub fn append_changes_to_history(&mut self, view: &mut View) {
        if self.history_held {
            return;
        }
        self.commit_changes(view);
    }

    /// Makes the changes since the last undo step an undo step, whoever
    /// holds the history: a walk through the history starts from a step,
    /// and so does a position that is kept through later changes.
    pub fn commit_changes(&mut self, view: &mut View) {
        self.touched = false;
        if self.changes.is_empty() {
            return;
        }

        let new_changeset = ChangeSet::new(self.text().slice(..));
        let changes = std::mem::replace(&mut self.changes, new_changeset);
        // Instead of doing this messy merge we could always commit, and based on transaction
        // annotations either add a new layer or compose into the previous one.
        let transaction =
            Transaction::from(changes).with_selection(self.selection(view.id).clone());

        // HAXX: we need to reconstruct the state as it was before the changes..
        let old_state = self.old_state.take().expect("no old_state available");

        let mut history = self.history.take();
        history.commit_revision(&transaction, &old_state);
        self.marks.change_committed(history.current_revision());
        if std::mem::take(&mut self.no_lines_pending) {
            self.no_lines_revisions.insert(history.current_revision());
        }
        self.history.set(history);
    }

    /// An undo inside a command commits what the command has changed so far.
    /// Redo starts at the original cursor too, clipped to the new buffer.
    pub fn commit_held_changes(&mut self, view: &mut View) {
        let Some(old) = &self.old_state else { return };
        let text = helix_core::DocumentText::new(old.doc.slice(..), self.line_ending);
        let pos = old.selection.primary().cursor(text);
        let row = text.char_to_line(pos);
        let column = text.char_to_byte(pos) - text.line_to_byte(row);
        let text = self.buffer_text();
        let row = row.min(text.char_to_line(text.len_chars().saturating_sub(1)));
        let byte = (text.line_to_byte(row) + column).min(text.char_to_byte(text.line_end(row)));
        let pos = text.byte_to_char(byte);
        let selection = self.selection(view.id).clone();
        self.set_selection(view.id, Selection::point(pos));
        self.commit_changes(view);
        self.set_selection(view.id, selection);
    }

    /// The lines the pending revision exchanges in its original text.
    pub fn pending_lines(&self) -> Option<TouchedLines> {
        let before = self.old_state.as_ref()?.doc.slice(..);
        touched_lines(
            &self.changes,
            helix_core::DocumentText::new(before, self.line_ending),
        )
    }

    /// Whether text was changed since the last undo step.
    pub fn has_pending_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    /// Whether the text was changed since the last undo step and is what it
    /// was all the same: vim has saved a line for an undo by then, so that
    /// is an undo step.
    pub fn changed_to_nothing(&self) -> bool {
        self.touched && self.changes.is_empty()
    }

    /// Whether the buffer holds no line at all: a new buffer, an empty file,
    /// or one whose last line was deleted. It shows as one empty line, as a
    /// buffer of one empty line does, and is written as no bytes.
    pub fn has_no_lines(&self) -> bool {
        self.is_one_empty_line()
            && if self.changes.is_empty() {
                self.no_lines_revisions.contains(&self.current_revision())
            } else {
                self.no_lines_pending
            }
    }

    /// Whether the buffer holds no line because its last line was deleted,
    /// and not because it never had one.
    pub fn lost_its_lines(&self) -> bool {
        self.has_no_lines() && !(self.changes.is_empty() && self.current_revision() == 0)
    }

    /// Whether the text is one line with nothing in it.
    pub fn is_one_empty_line(&self) -> bool {
        let text = self.text.slice(..);
        text.len_chars() == 0 || text == self.line_ending.as_str()
    }

    /// The one empty line the buffer shows is a line: it was put there, as
    /// the text of a buffer is set from outside.
    pub fn set_has_lines(&mut self) {
        let revision = self.current_revision();
        self.no_lines_revisions.remove(&revision);
        self.no_lines_pending = false;
    }

    /// The last line of the buffer was deleted: the one empty line it shows
    /// is no line.
    pub fn set_no_lines(&mut self) {
        if self.changes.is_empty() {
            let revision = self.current_revision();
            self.no_lines_revisions.insert(revision);
        } else {
            self.no_lines_pending = true;
        }
    }

    /// The text as a file holds it: no bytes for a buffer with no lines,
    /// and every line with the line ending of `fileformat`.
    pub fn text_to_write(&self) -> Rope {
        if self.has_no_lines() {
            return Rope::new();
        }
        if self.text.len_bytes() == 0 {
            // the one line of the buffer, which is empty
            return Rope::from(self.write_ending().as_str());
        }
        with_line_ending(self.text.slice(..), self.line_ending, self.write_ending())
    }

    /// Whether the file of the buffer begins with a byte order mark.
    pub fn has_bom(&self) -> bool {
        self.has_bom
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }

    /// The window `view` stops showing this buffer: where its cursor is
    /// becomes the mark `"`.
    pub fn leave_view(&mut self, view: &View) {
        let Some(selection) = self.selections.get(&view.id) else {
            return;
        };
        let text = self.text.slice(..);
        let cursor = selection.primary().cursor(text);
        let line = text.char_to_line(cursor);
        let column = text.char_to_byte(cursor) - text.line_to_byte(line);
        self.marks.set('"', (line, column));
        self.left_at = Some((line, column));
    }

    /// If there are unsaved modifications.
    pub fn is_modified(&self) -> bool {
        let history = self.history.take();
        let current_revision = history.current_revision();
        self.history.set(history);
        log::debug!(
            "id {} modified - last saved: {}, current: {}",
            self.id,
            self.last_saved_revision,
            current_revision
        );
        current_revision != self.last_saved_revision || !self.changes.is_empty()
    }

    /// Save modifications to history, and so [`Self::is_modified`] will return false.
    pub fn reset_modified(&mut self) {
        let history = self.history.take();
        let current_revision = history.current_revision();
        self.history.set(history);
        self.last_saved_revision = current_revision;
    }

    /// Set the document's latest saved revision to the given one.
    pub fn set_last_saved_revision(&mut self, rev: usize, save_time: SystemTime) {
        log::debug!(
            "doc {} revision updated {} -> {}",
            self.id,
            self.last_saved_revision,
            rev
        );
        self.last_saved_revision = rev;
        self.written_revisions.push(rev);
        self.last_saved_time = save_time;
        self.lossy_decode = false;
    }

    /// Get the current revision number
    pub fn get_current_revision(&mut self) -> usize {
        self.current_revision()
    }

    pub(crate) fn current_revision(&self) -> usize {
        let history = self.history.take();
        let current_revision = history.current_revision();
        self.history.set(history);
        current_revision
    }

    /// Maps a selection of the text at history revision `revision` to the current text.
    pub(crate) fn map_selection_from_revision(
        &self,
        selection: &Selection,
        revision: usize,
    ) -> Selection {
        let history = self.history.take();
        let committed = (history.current_revision() != revision)
            .then(|| history.changes_since(revision))
            .flatten();
        self.history.set(history);
        let mut selection = selection.clone();
        if let Some(committed) = committed {
            selection = selection.map(committed.changes());
        }
        selection
            .map(&self.changes)
            .ensure_invariants(helix_core::DocumentText::new(
                self.text.slice(..),
                self.line_ending,
            ))
    }

    /// Language name for the document. Corresponds to the `name` key in
    /// `languages.toml` configuration.
    pub fn language_name(&self) -> Option<&str> {
        self.language
            .as_ref()
            .map(|language| language.language_id.as_str())
    }

    /// Language ID for the document. Either the `language-id`,
    /// or the document language name if no `language-id` has been specified.
    pub fn language_id(&self) -> Option<&str> {
        self.language_config()?
            .language_server_language_id
            .as_deref()
            .or_else(|| self.language_name())
    }

    /// Corresponding [`LanguageConfiguration`].
    pub fn language_config(&self) -> Option<&LanguageConfiguration> {
        self.language.as_deref()
    }

    /// Current document version, incremented at each change.
    pub fn version(&self) -> i32 {
        self.version
    }

    pub fn word_completion_enabled(&self) -> bool {
        self.language_config()
            .and_then(|lang_config| lang_config.word_completion.and_then(|c| c.enable))
            .unwrap_or_else(|| self.config.load().word_completion.enable)
    }

    pub fn path_completion_enabled(&self) -> bool {
        self.language_config()
            .and_then(|lang_config| lang_config.path_completion)
            .unwrap_or_else(|| self.config.load().path_completion)
    }

    /// maintains the order as configured in the language_servers TOML array
    pub fn language_servers(&self) -> impl Iterator<Item = &helix_lsp::Client> {
        self.language_config().into_iter().flat_map(move |config| {
            config.language_servers.iter().filter_map(move |features| {
                let ls = &**self.language_servers.get(&features.name)?;
                if ls.is_initialized() {
                    Some(ls)
                } else {
                    None
                }
            })
        })
    }

    pub fn remove_language_server_by_name(&mut self, name: &str) -> Option<Arc<Client>> {
        self.language_servers.remove(name)
    }

    pub fn language_servers_with_feature(
        &self,
        feature: LanguageServerFeature,
    ) -> impl Iterator<Item = &helix_lsp::Client> {
        self.language_config().into_iter().flat_map(move |config| {
            config.language_servers.iter().filter_map(move |features| {
                let ls = &**self.language_servers.get(&features.name)?;
                if ls.is_initialized()
                    && ls.supports_feature(feature)
                    && features.has_feature(feature)
                {
                    Some(ls)
                } else {
                    None
                }
            })
        })
    }

    pub fn supports_language_server(&self, id: LanguageServerId) -> bool {
        self.language_servers().any(|l| l.id() == id)
    }

    pub fn servers_to_load(&self) -> bool {
        self.language_config()
            .map(|lang| !lang.language_servers.is_empty() || lang.debugger.is_some())
            .unwrap_or(false)
    }

    pub fn diff_handle(&self) -> Option<&DiffHandle> {
        self.diff_handle.as_ref()
    }

    /// Intialize/updates the differ for this document with a new base.
    pub fn set_diff_base(&mut self, diff_base: Vec<u8>) {
        if let Ok((diff_base, ..)) = from_reader(&mut diff_base.as_slice(), Some(self.encoding)) {
            if let Some(differ) = &self.diff_handle {
                differ.update_diff_base(diff_base);
                return;
            }
            self.diff_handle = Some(DiffHandle::new(diff_base, self.text.clone()))
        } else {
            self.diff_handle = None;
        }
    }

    pub fn version_control_head(&self) -> Option<Arc<Box<str>>> {
        self.version_control_head.as_ref().map(|a| a.load_full())
    }

    pub fn set_version_control_head(
        &mut self,
        version_control_head: Option<Arc<ArcSwap<Box<str>>>>,
    ) {
        self.version_control_head = version_control_head;
    }

    #[inline]
    /// Tree-sitter AST tree
    pub fn syntax(&self) -> Option<&Syntax> {
        self.syntax.as_ref()
    }

    /// The width that the tab character is rendered at: the option `tabstop`.
    pub fn tab_width(&self) -> usize {
        let tabstop = |options: &crate::options::Local| options.values.tabstop.max(1) as usize;
        if self.options.is_set(crate::options::Opt::Tabstop) {
            return tabstop(&self.options);
        }
        self.editor_config
            .tab_width
            .map(|n| n.get() as usize)
            .unwrap_or_else(|| {
                self.language_config()
                    .and_then(|config| config.indent.as_ref())
                    .map_or_else(|| tabstop(&self.options), |config| config.tab_width)
            })
    }

    /// The value the vim option `opt` has in this buffer. `opt` is an option
    /// a buffer holds ([`Opt::in_document`](crate::options::Opt::in_document)).
    ///
    /// A value set in this buffer wins. Without one, indentation, `textwidth`
    /// and `wrap` are what EditorConfig and the language of the buffer say,
    /// and only then the value the buffer started with.
    pub fn option(&self, opt: crate::options::Opt) -> crate::options::Value {
        use crate::options::{Opt, Value};
        if let Some(value) = self.options.get_set(opt) {
            return value;
        }
        match opt {
            Opt::Tabstop => Value::Number(self.tab_width() as i64),
            Opt::Expandtab => Value::Bool(matches!(self.indent_style, IndentStyle::Spaces(_))),
            Opt::Shiftwidth => Value::Number(match self.indent_style {
                IndentStyle::Spaces(width) => i64::from(width),
                IndentStyle::Tabs if self.indent_is_configured() => self.tab_width() as i64,
                IndentStyle::Tabs => self.options.values.shiftwidth,
            }),
            Opt::Textwidth => Value::Number(self.text_width() as i64),
            Opt::Fixendofline => Value::Bool(self.insert_final_newline()),
            Opt::Wrap => Value::Bool(self.wrap()),
            Opt::Readonly => Value::Bool(self.readonly),
            Opt::Fileformat => Value::String(
                match self.write_ending() {
                    LineEnding::Crlf => "dos",
                    #[cfg(feature = "unicode-lines")]
                    LineEnding::CR => "mac",
                    _ => "unix",
                }
                .into(),
            ),
            Opt::Filetype => Value::String(self.language_name().unwrap_or_default().into()),
            _ => self.options.values.get(opt),
        }
    }

    /// Gives the vim option `opt` a value in this buffer, as `:setlocal`
    /// does. `filetype` is only recorded: the caller sets the language.
    pub fn set_option(&mut self, opt: crate::options::Opt, value: crate::options::Value) -> bool {
        use crate::options::{Opt, Value};
        match (opt, &value) {
            (Opt::Tabstop | Opt::Shiftwidth | Opt::Expandtab, _) => {
                // what the language said about the other two stays as it is
                for other in [Opt::Tabstop, Opt::Shiftwidth, Opt::Expandtab] {
                    let current = self.option(other);
                    self.options.set(other, current);
                }
                let done = self.options.set(opt, value);
                self.indent_style = indent_style_of(&self.options.values);
                return done;
            }
            (Opt::Readonly, Value::Bool(readonly)) => self.readonly = *readonly,
            (Opt::Fileformat, Value::String(format)) => {
                self.write_ending = Some(match format.as_str() {
                    "dos" => LineEnding::Crlf,
                    #[cfg(feature = "unicode-lines")]
                    "mac" => LineEnding::CR,
                    _ => LineEnding::LF,
                });
            }
            _ => {}
        }
        self.options.set(opt, value)
    }

    /// Makes this buffer start from `globals`, the global values of the
    /// options: what a buffer does when the editor takes it in.
    pub fn inherit_options(&mut self, globals: &crate::options::Options) {
        self.options = crate::options::Local::new(globals);
        // as in `detect_indent_style`: only a buffer with no
        // language is indented as the options say
        if self.editor_config.indent_style.is_none() && self.language.is_none() {
            self.indent_style = indent_style_of(globals);
        }
    }

    /// Whether the language of the buffer says how to indent.
    fn indent_is_configured(&self) -> bool {
        self.editor_config.tab_width.is_some()
            || self
                .language_config()
                .is_some_and(|config| config.indent.is_some())
    }

    /// Whether long lines are wrapped: the option `wrap`, which a language
    /// may set with `soft-wrap.enable`.
    pub fn wrap(&self) -> bool {
        self.options
            .get_set(crate::options::Opt::Wrap)
            .map(|_| self.options.values.wrap)
            .or_else(|| {
                self.language_config()
                    .and_then(|config| config.soft_wrap.as_ref())
                    .and_then(|soft_wrap| soft_wrap.enable)
            })
            .unwrap_or(self.options.values.wrap)
    }

    // The width (in spaces) of a level of indentation.
    pub fn indent_width(&self) -> usize {
        self.indent_style.indent_width(self.tab_width())
    }

    /// Whether the document should have a trailing line ending appended on save.
    /// The option `fixendofline`.
    pub fn insert_final_newline(&self) -> bool {
        if self.options.is_set(crate::options::Opt::Fixendofline) {
            return self.options.values.fixendofline;
        }
        self.editor_config
            .insert_final_newline
            .unwrap_or(self.options.values.fixendofline)
    }

    /// Whether the document should trim whitespace preceding line endings on save.
    pub fn trim_trailing_whitespace(&self) -> bool {
        self.editor_config
            .trim_trailing_whitespace
            .unwrap_or_else(|| self.config.load().trim_trailing_whitespace)
    }

    pub fn changes(&self) -> &ChangeSet {
        &self.changes
    }

    #[inline]
    /// File path on disk.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// File path as a URL.
    pub fn url(&self) -> Option<Url> {
        Url::from_file_path(self.path()?).ok()
    }

    pub fn uri(&self) -> Option<helix_core::Uri> {
        Some(self.path()?.into())
    }

    #[inline]
    pub fn buffer_text(&self) -> helix_core::DocumentText<'_> {
        helix_core::DocumentText::new(self.text.slice(..), self.line_ending)
    }

    pub fn write_ending(&self) -> LineEnding {
        self.write_ending.unwrap_or(self.line_ending)
    }

    pub fn text(&self) -> &Rope {
        &self.text
    }

    #[inline]
    pub fn selection(&self, view_id: ViewId) -> &Selection {
        &self.selections[&view_id]
    }

    #[inline]
    pub fn selections(&self) -> &HashMap<ViewId, Selection> {
        &self.selections
    }

    fn view_data(&self, view_id: ViewId) -> &ViewData {
        self.view_data
            .get(&view_id)
            .expect("This should only be called after ensure_view_init")
    }

    pub(crate) fn park_view(&mut self, id: ViewId, parked: bool) {
        self.view_data_mut(id).parked = parked;
    }

    fn view_data_mut(&mut self, view_id: ViewId) -> &mut ViewData {
        self.view_data.entry(view_id).or_default()
    }

    pub(crate) fn get_view_offset(&self, view_id: ViewId) -> Option<ViewPosition> {
        Some(self.view_data.get(&view_id)?.view_position)
    }

    pub fn view_offset(&self, view_id: ViewId) -> ViewPosition {
        self.view_data(view_id).view_position
    }

    pub fn set_view_offset(&mut self, view_id: ViewId, new_offset: ViewPosition) {
        self.view_data_mut(view_id).view_position = new_offset;
    }

    /// The file of the buffer is named `name` from the current directory,
    /// as a command named it: with a `./` or a `..` in it that the shortest
    /// name would not have. It is its name until the directory changes.
    pub fn set_typed_name(&mut self, name: PathBuf) {
        self.relative_path = OnceLock::from(Some(name));
    }

    pub fn relative_path(&self) -> Option<&Path> {
        self.relative_path
            .get_or_init(|| {
                self.path
                    .as_ref()
                    .map(|path| helix_stdx::path::get_relative_path(path).to_path_buf())
            })
            .as_deref()
    }

    /// The workspace root for this document — the nearest ancestor that contains a `.git`, `.svn`,
    /// `.jj`, or `.vilix`. Falls back to the current working directory's workspace when the
    /// document has no path (scratch buffers). Lazily memoised on first call.
    pub fn workspace_root(&self) -> &Path {
        self.workspace_root
            .get_or_init(|| match self.path.as_deref() {
                Some(p) => p
                    .parent()
                    .map(|dir| helix_loader::find_workspace_in(dir).0)
                    .unwrap_or_else(|| helix_loader::find_workspace().0),
                None => helix_loader::find_workspace().0,
            })
    }

    pub fn display_name(&self) -> Cow<'_, str> {
        self.relative_path()
            .map_or_else(|| SCRATCH_BUFFER_NAME.into(), |path| path.to_string_lossy())
    }

    // transact(Fn) ?

    // -- LSP methods

    #[inline]
    pub fn identifier(&self) -> lsp::TextDocumentIdentifier {
        lsp::TextDocumentIdentifier::new(self.url().unwrap())
    }

    pub fn versioned_identifier(&self) -> lsp::VersionedTextDocumentIdentifier {
        lsp::VersionedTextDocumentIdentifier::new(self.url().unwrap(), self.version)
    }

    pub fn position(
        &self,
        view_id: ViewId,
        offset_encoding: helix_lsp::OffsetEncoding,
    ) -> lsp::Position {
        let text = self.text();

        helix_lsp::util::pos_to_lsp_pos(
            text,
            self.selection(view_id).primary().cursor(text.slice(..)),
            offset_encoding,
        )
    }

    pub fn lsp_diagnostic_to_diagnostic(
        text: &Rope,
        language_config: Option<&LanguageConfiguration>,
        diagnostic: &helix_lsp::lsp::Diagnostic,
        provider: DiagnosticProvider,
        offset_encoding: helix_lsp::OffsetEncoding,
    ) -> Option<Diagnostic> {
        use helix_core::diagnostic::{Range, Severity::*};

        // TODO: convert inside server
        let start =
            if let Some(start) = lsp_pos_to_pos(text, diagnostic.range.start, offset_encoding) {
                start
            } else {
                log::warn!("lsp position out of bounds - {:?}", diagnostic);
                return None;
            };

        let end = if let Some(end) = lsp_pos_to_pos(text, diagnostic.range.end, offset_encoding) {
            end
        } else {
            log::warn!("lsp position out of bounds - {:?}", diagnostic);
            return None;
        };

        let severity = diagnostic.severity.and_then(|severity| match severity {
            lsp::DiagnosticSeverity::ERROR => Some(Error),
            lsp::DiagnosticSeverity::WARNING => Some(Warning),
            lsp::DiagnosticSeverity::INFORMATION => Some(Info),
            lsp::DiagnosticSeverity::HINT => Some(Hint),
            severity => {
                log::error!("unrecognized diagnostic severity: {:?}", severity);
                None
            }
        });

        if let Some(lang_conf) = language_config {
            if let Some(severity) = severity {
                if severity < lang_conf.diagnostic_severity {
                    return None;
                }
            }
        };
        use helix_core::diagnostic::{DiagnosticTag, NumberOrString};

        let code = match diagnostic.code.clone() {
            Some(x) => match x {
                lsp::NumberOrString::Number(x) => Some(NumberOrString::Number(x)),
                lsp::NumberOrString::String(x) => Some(NumberOrString::String(x)),
            },
            None => None,
        };

        let tags = if let Some(tags) = &diagnostic.tags {
            let new_tags = tags
                .iter()
                .filter_map(|tag| match *tag {
                    lsp::DiagnosticTag::DEPRECATED => Some(DiagnosticTag::Deprecated),
                    lsp::DiagnosticTag::UNNECESSARY => Some(DiagnosticTag::Unnecessary),
                    _ => None,
                })
                .collect();

            new_tags
        } else {
            Vec::new()
        };

        let ends_at_word =
            start != end && end != 0 && text.get_char(end - 1).is_some_and(char_is_word);
        let starts_at_word = start != end && text.get_char(start).is_some_and(char_is_word);

        Some(Diagnostic {
            range: Range { start, end },
            ends_at_word,
            starts_at_word,
            zero_width: start == end,
            line: diagnostic.range.start.line as usize,
            message: diagnostic.message.clone(),
            severity,
            code,
            tags,
            source: diagnostic.source.clone(),
            data: diagnostic.data.clone(),
            provider,
        })
    }

    #[inline]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn replace_diagnostics(
        &mut self,
        diagnostics: impl IntoIterator<Item = Diagnostic>,
        unchanged_sources: &[String],
        provider: Option<&DiagnosticProvider>,
    ) {
        if unchanged_sources.is_empty() {
            if let Some(provider) = provider {
                self.diagnostics
                    .retain(|diagnostic| &diagnostic.provider != provider);
            } else {
                self.diagnostics.clear();
            }
        } else {
            self.diagnostics.retain(|d| {
                if provider.is_some_and(|provider| provider != &d.provider) {
                    return true;
                }

                if let Some(source) = &d.source {
                    unchanged_sources.contains(source)
                } else {
                    false
                }
            });
        }
        self.diagnostics.extend(diagnostics);
        self.diagnostics.sort_by_key(|diagnostic| {
            (
                diagnostic.range,
                diagnostic.severity,
                diagnostic.provider.clone(),
            )
        });
    }

    /// clears diagnostics for a given language server id if set, otherwise all diagnostics are cleared
    pub fn clear_diagnostics_for_language_server(&mut self, id: LanguageServerId) {
        self.diagnostics
            .retain(|d| d.provider.language_server_id() != Some(id));
    }

    /// Get the document's auto pairs. If the document has a recognized
    /// language config with auto pairs configured, returns that;
    /// otherwise, falls back to the global auto pairs config. If the global
    /// config is false, then ignore language settings.
    ///
    /// With a syntax tree the language is the one of the layer the cursor
    /// is in; with none, as for a language that has no grammar, it is the
    /// one of the document.
    pub fn auto_pairs<'a>(
        &'a self,
        editor: &'a Editor,
        loader: &'a syntax::Loader,
        view: &View,
    ) -> Option<&'a AutoPairs> {
        let global_config = (editor.auto_pairs).as_ref();

        // NOTE: If the user specifies the global auto pairs config as false, then
        //       we want to disable it globally regardless of language settings
        #[allow(clippy::question_mark)]
        {
            if global_config.is_none() {
                return None;
            }
        }

        let of_language = match self.syntax.as_ref() {
            Some(syntax) => {
                let selection = self.selection(view.id).primary();
                let (start, end) = selection.into_byte_range(self.text().slice(..));
                let layer = syntax.layer_for_byte_range(start as u32, end as u32);

                let lang_config = loader.language(syntax.layer(layer).language).config();
                lang_config.auto_pairs.as_ref()
            }
            None => self
                .language_config()
                .and_then(|config| config.auto_pairs.as_ref()),
        };
        of_language.or(global_config)
    }

    pub fn snippet_ctx(&self) -> SnippetRenderCtx {
        SnippetRenderCtx {
            // TODO snippet variable resolution
            resolve_var: Box::new(|_| None),
            tab_width: self.tab_width(),
            indent_style: self.indent_style,
            line_ending: self.line_ending.as_str(),
        }
    }

    /// The option `textwidth`; 0 when lines have no maximum width.
    pub fn text_width(&self) -> usize {
        let textwidth = self.options.values.textwidth.max(0) as usize;
        if self.options.is_set(crate::options::Opt::Textwidth) {
            return textwidth;
        }
        self.editor_config
            .max_line_length
            .map(|n| n.get() as usize)
            .or_else(|| self.language_config().and_then(|config| config.text_width))
            .unwrap_or(textwidth)
    }

    pub fn text_format(&self, mut viewport_width: u16, theme: Option<&Theme>) -> TextFormat {
        let config = self.config.load();
        let text_width = self.text_width();
        let mut soft_wrap_at_text_width = self
            .language_config()
            .and_then(|config| {
                config
                    .soft_wrap
                    .as_ref()
                    .and_then(|soft_wrap| soft_wrap.wrap_at_text_width)
            })
            .or(config.soft_wrap.wrap_at_text_width)
            .unwrap_or(false);
        if soft_wrap_at_text_width {
            // if the viewport is smaller than the specified
            // width then this setting has no effcet
            if text_width == 0 || text_width >= viewport_width as usize {
                soft_wrap_at_text_width = false;
            } else {
                viewport_width = text_width as u16;
            }
        }
        let config = self.config.load();
        let editor_soft_wrap = &config.soft_wrap;
        let language_soft_wrap = self
            .language
            .as_ref()
            .and_then(|config| config.soft_wrap.as_ref());
        let enable_soft_wrap = self.wrap();
        // without `linebreak` a line is broken at the edge of the window,
        // inside a word too
        let max_wrap = if self.options.values.linebreak {
            language_soft_wrap
                .and_then(|soft_wrap| soft_wrap.max_wrap)
                .or(config.soft_wrap.max_wrap)
                .unwrap_or(20)
        } else {
            0
        };
        let max_indent_retain = language_soft_wrap
            .and_then(|soft_wrap| soft_wrap.max_indent_retain)
            .or(editor_soft_wrap.max_indent_retain)
            .unwrap_or(40);
        let wrap_indicator = language_soft_wrap
            .and_then(|soft_wrap| soft_wrap.wrap_indicator.clone())
            .or_else(|| config.soft_wrap.wrap_indicator.clone())
            .unwrap_or_else(|| "↪ ".into());
        let tab_width = self.tab_width() as u16;
        TextFormat {
            literal_cr: self.line_ending == LineEnding::LF,
            soft_wrap: enable_soft_wrap && viewport_width > 10,
            tab_width,
            max_wrap: max_wrap.min(viewport_width / 4),
            max_indent_retain: max_indent_retain.min(viewport_width * 2 / 5),
            // avoid spinning forever when the window manager
            // sets the size to something tiny
            viewport_width,
            wrap_indicator: wrap_indicator.into_boxed_str(),
            wrap_indicator_highlight: theme
                .and_then(|theme| theme.find_highlight("ui.virtual.wrap")),
            soft_wrap_at_text_width,
        }
    }

    /// Set the inlay hints for this document and `view_id`.
    pub fn set_inlay_hints(&mut self, view_id: ViewId, inlay_hints: DocumentInlayHints) {
        self.inlay_hints.insert(view_id, inlay_hints);
    }

    pub fn set_jump_labels(&mut self, view_id: ViewId, labels: Vec<Overlay>) {
        self.jump_labels.insert(view_id, labels);
    }

    pub fn remove_jump_labels(&mut self, view_id: ViewId) {
        self.jump_labels.remove(&view_id);
    }

    pub fn set_document_highlights(
        &mut self,
        view_id: ViewId,
        ranges: Vec<std::ops::Range<usize>>,
    ) {
        if ranges.is_empty() {
            self.document_highlights.remove(&view_id);
        } else {
            self.document_highlights
                .insert(view_id, DocumentHighlights { ranges });
        }
    }

    pub fn clear_document_highlights(&mut self, view_id: ViewId) {
        self.document_highlights.remove(&view_id);
    }

    pub fn clear_all_document_highlights(&mut self) {
        self.document_highlights.clear();
        self.document_highlight_controllers.clear();
    }

    pub fn document_highlights(&self, view_id: ViewId) -> Option<&[std::ops::Range<usize>]> {
        self.document_highlights
            .get(&view_id)
            .map(|highlights| highlights.ranges.as_slice())
    }

    pub fn document_highlight_controller(&mut self, view_id: ViewId) -> &mut TaskController {
        self.document_highlight_controllers
            .entry(view_id)
            .or_default()
    }

    pub fn set_code_action_hints(&mut self, view_id: ViewId) {
        self.code_action_hints.insert(view_id);
    }

    pub fn clear_code_action_hints(&mut self, view_id: ViewId) {
        self.code_action_hints.remove(&view_id);
    }

    pub fn clear_all_code_action_hints(&mut self) {
        self.code_action_hints.clear();
        self.code_action_controllers.clear();
    }

    pub fn code_action_hints(&self, view_id: ViewId) -> bool {
        self.code_action_hints.contains(&view_id)
    }

    pub fn code_action_controller(&mut self, view_id: ViewId) -> &mut TaskController {
        self.code_action_controllers.entry(view_id).or_default()
    }

    /// Get the inlay hints for this document and `view_id`.
    pub fn inlay_hints(&self, view_id: ViewId) -> Option<&DocumentInlayHints> {
        self.inlay_hints.get(&view_id)
    }

    /// Completely removes all the inlay hints saved for the document, dropping them to free memory
    /// (since it often means inlay hints have been fully deactivated).
    pub fn reset_all_inlay_hints(&mut self) {
        self.inlay_hints = Default::default();
    }

    pub fn has_language_server_with_feature(&self, feature: LanguageServerFeature) -> bool {
        self.language_servers_with_feature(feature).next().is_some()
    }
}

#[derive(Debug, Default)]
pub struct ViewData {
    view_position: ViewPosition,
    /// This window belongs to a tab page that isn't displayed.
    parked: bool,
}

/// A parked window follows inserted/deleted lines, but edits to its cursor
/// line do not push its cursor sideways. Columns in Vim are byte offsets.
fn parked_cursor(
    old: helix_core::DocumentText,
    text: helix_core::DocumentText,
    selection: &Selection,
    changes: &ChangeSet,
) -> Selection {
    use helix_core::Assoc;
    let cursor = selection.primary().cursor(old);
    let row = old.char_to_line(cursor);
    let column = old.char_to_byte(cursor) - old.line_to_byte(row);
    let row = text.char_to_line(changes.map_pos(old.line_to_char(row), Assoc::Before));
    let start = text.line_to_char(row);
    let end = text.line_end(row);
    let last = if start == end { start } else { text.prev(end) };
    let byte = (text.line_to_byte(row) + column).min(text.char_to_byte(last));
    let pos = text.byte_to_char(byte);
    Selection::single(pos, text.next(pos)).ensure_invariants(text)
}

#[derive(Clone, Debug)]
pub enum FormatterError {
    SpawningFailed {
        command: String,
        error: std::io::ErrorKind,
    },
    BrokenStdin,
    WaitForOutputFailed,
    InvalidUtf8Output,
    NonZeroExitStatus(Option<String>),
}

impl std::error::Error for FormatterError {}

impl Display for FormatterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SpawningFailed { command, error } => {
                write!(f, "Failed to spawn formatter {}: {:?}", command, error)
            }
            Self::BrokenStdin => write!(f, "Could not write to formatter stdin"),
            Self::WaitForOutputFailed => write!(f, "Waiting for formatter output failed"),
            Self::InvalidUtf8Output => write!(f, "Invalid UTF-8 formatter output"),
            Self::NonZeroExitStatus(Some(output)) => write!(f, "Formatter error: {}", output),
            Self::NonZeroExitStatus(None) => {
                write!(f, "Formatter exited with non zero exit status")
            }
        }
    }
}

#[cfg(test)]
mod test {
    use arc_swap::ArcSwap;

    use super::*;

    #[test]
    fn changeset_to_changes_ignore_line_endings() {
        use helix_lsp::{lsp, Client, OffsetEncoding};
        let text = Rope::from("hello\r\nworld");
        let mut doc = Document::from(
            text,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        let view = ViewId::default();
        doc.set_selection(view, Selection::single(0, 0));

        let transaction =
            Transaction::change(doc.text(), vec![(5, 7, Some("\n".into()))].into_iter());
        let old_doc = doc.text().clone();
        doc.apply(&transaction, view);
        let changes = Client::changeset_to_changes(
            &old_doc,
            doc.text(),
            transaction.changes(),
            OffsetEncoding::Utf8,
        );

        assert_eq!(doc.text(), "hello\nworld");

        assert_eq!(
            changes,
            &[lsp::TextDocumentContentChangeEvent {
                range: Some(lsp::Range::new(
                    lsp::Position::new(0, 5),
                    lsp::Position::new(1, 0)
                )),
                text: "\n".into(),
                range_length: None,
            }]
        );
    }

    #[test]
    fn changeset_to_changes() {
        use helix_lsp::{lsp, Client, OffsetEncoding};
        let text = Rope::from("hello");
        let mut doc = Document::from(
            text,
            None,
            Arc::new(ArcSwap::new(Arc::new(Config::default()))),
            Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
        );
        let view = ViewId::default();
        doc.set_selection(view, Selection::single(5, 5));

        // insert

        let transaction = Transaction::insert(doc.text(), doc.selection(view), " world".into());
        let old_doc = doc.text().clone();
        doc.apply(&transaction, view);
        let changes = Client::changeset_to_changes(
            &old_doc,
            doc.text(),
            transaction.changes(),
            OffsetEncoding::Utf8,
        );

        assert_eq!(
            changes,
            &[lsp::TextDocumentContentChangeEvent {
                range: Some(lsp::Range::new(
                    lsp::Position::new(0, 5),
                    lsp::Position::new(0, 5)
                )),
                text: " world".into(),
                range_length: None,
            }]
        );

        // delete

        let transaction = transaction.invert(&old_doc);
        let old_doc = doc.text().clone();
        doc.apply(&transaction, view);
        let changes = Client::changeset_to_changes(
            &old_doc,
            doc.text(),
            transaction.changes(),
            OffsetEncoding::Utf8,
        );

        // line: 0-based.
        // col: 0-based, gaps between chars.
        // 0 1 2 3 4 5 6 7 8 9 0 1
        // |h|e|l|l|o| |w|o|r|l|d|
        //           -------------
        // (0, 5)-(0, 11)
        assert_eq!(
            changes,
            &[lsp::TextDocumentContentChangeEvent {
                range: Some(lsp::Range::new(
                    lsp::Position::new(0, 5),
                    lsp::Position::new(0, 11)
                )),
                text: "".into(),
                range_length: None,
            }]
        );

        // replace

        // also tests that changes are layered, positions depend on previous changes.

        doc.set_selection(view, Selection::single(0, 5));
        let transaction = Transaction::change(
            doc.text(),
            vec![(0, 2, Some("aei".into())), (3, 5, Some("ou".into()))].into_iter(),
        );
        // aeilou
        let old_doc = doc.text().clone();
        doc.apply(&transaction, view);
        let changes = Client::changeset_to_changes(
            &old_doc,
            doc.text(),
            transaction.changes(),
            OffsetEncoding::Utf8,
        );

        assert_eq!(
            changes,
            &[
                // 0 1 2 3 4 5
                // |h|e|l|l|o|
                // ----
                //
                // aeillo
                lsp::TextDocumentContentChangeEvent {
                    range: Some(lsp::Range::new(
                        lsp::Position::new(0, 0),
                        lsp::Position::new(0, 2)
                    )),
                    text: "aei".into(),
                    range_length: None,
                },
                // 0 1 2 3 4 5 6
                // |a|e|i|l|l|o|
                //         -----
                //
                // aeilou
                lsp::TextDocumentContentChangeEvent {
                    range: Some(lsp::Range::new(
                        lsp::Position::new(0, 4),
                        lsp::Position::new(0, 6)
                    )),
                    text: "ou".into(),
                    range_length: None,
                }
            ]
        );
    }

    #[test]
    fn test_line_ending() {
        assert_eq!(
            Document::default(
                Arc::new(ArcSwap::new(Arc::new(Config::default()))),
                Arc::new(ArcSwap::from_pointee(syntax::Loader::default()))
            )
            .text()
            .to_string(),
            helix_core::NATIVE_LINE_ENDING.as_str()
        );
    }

    #[test]
    fn detect_encoding_past_first_read() {
        let mut bytes = b"a\n".repeat(BUF_SIZE);
        bytes.extend(b"caf\xe9\n");
        let (rope, encoding, ..) = from_reader(&mut bytes.as_slice(), None).unwrap();
        assert_eq!(encoding, encoding::WINDOWS_1252);
        assert!(rope.to_string().ends_with("café\n"));
    }

    #[test]
    fn forced_encoding_keeps_foreign_bom_as_text() {
        let utf8_bom = "\u{feff}é".as_bytes();
        let (rope, _, has_bom, _) =
            from_reader(&mut &utf8_bom[..], Some(encoding::WINDOWS_1252)).unwrap();
        assert_eq!(rope, "ï»¿Ã©");
        assert!(!has_bom);
    }

    macro_rules! decode {
        ($name:ident, $label:expr, $label_override:expr) => {
            #[test]
            fn $name() {
                let encoding = encoding::Encoding::for_label($label_override.as_bytes()).unwrap();
                let base_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/encoding");
                let path = base_path.join(format!("{}_in.txt", $label));
                let ref_path = base_path.join(format!("{}_in_ref.txt", $label));
                assert!(path.exists());
                assert!(ref_path.exists());

                let mut file = std::fs::File::open(path).unwrap();
                let text = from_reader(&mut file, Some(encoding.into()))
                    .unwrap()
                    .0
                    .to_string();
                let expectation = std::fs::read_to_string(ref_path).unwrap();
                assert_eq!(text[..], expectation[..]);
            }
        };
        ($name:ident, $label:expr) => {
            decode!($name, $label, $label);
        };
    }

    macro_rules! encode {
        ($name:ident, $label:expr, $label_override:expr) => {
            #[test]
            fn $name() {
                let encoding = encoding::Encoding::for_label($label_override.as_bytes()).unwrap();
                let base_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/encoding");
                let path = base_path.join(format!("{}_out.txt", $label));
                let ref_path = base_path.join(format!("{}_out_ref.txt", $label));
                assert!(path.exists());
                assert!(ref_path.exists());

                let text = Rope::from_str(&std::fs::read_to_string(path).unwrap());
                let mut buf: Vec<u8> = Vec::new();
                helix_lsp::block_on(to_writer(&mut buf, (encoding, false), &text)).unwrap();

                let expectation = std::fs::read(ref_path).unwrap();
                assert_eq!(buf, expectation);
            }
        };
        ($name:ident, $label:expr) => {
            encode!($name, $label, $label);
        };
    }

    decode!(big5_decode, "big5");
    encode!(big5_encode, "big5");
    decode!(euc_kr_decode, "euc_kr", "EUC-KR");
    encode!(euc_kr_encode, "euc_kr", "EUC-KR");
    decode!(gb18030_decode, "gb18030");
    encode!(gb18030_encode, "gb18030");
    decode!(iso_2022_jp_decode, "iso_2022_jp", "ISO-2022-JP");
    encode!(iso_2022_jp_encode, "iso_2022_jp", "ISO-2022-JP");
    decode!(jis0208_decode, "jis0208", "EUC-JP");
    encode!(jis0208_encode, "jis0208", "EUC-JP");
    decode!(jis0212_decode, "jis0212", "EUC-JP");
    decode!(shift_jis_decode, "shift_jis");
    encode!(shift_jis_encode, "shift_jis");
}
