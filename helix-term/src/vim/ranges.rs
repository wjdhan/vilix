//! The range session: an explicitly opened layer over one document. The document selection remains the Vim
//! cursor/Visual area until Apply. Only the versioned overlay is previewed.
mod format;
mod history;
mod refine;
mod rewrite;
mod shell;
mod transfer;
mod transform;
use refine::Pattern;
use rewrite::Rewrite;
use transform::Plan;

use super::{modifiable, visual_block, Cx};
use crate::compositor::{Component, Context, Event, EventResult};
use futures_util::future::BoxFuture;
use helix_core::{
    syntax::{config::LanguageServerFeature as Feature, OverlayHighlights},
    Assoc, Range, Selection, SmallVec, Transaction,
};
use helix_lsp::{lsp, util::lsp_range_to_range};
use helix_view::{
    document::Mode,
    editor::RangeSource,
    graphics::Rect,
    input::{KeyCode, KeyEvent},
    Document, Editor, View,
};
use tui::buffer::Buffer;

#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    Root,
    Pattern(Pattern),
    Refine,
    Replace,
    Before,
    After,
    Operation,
    Transfer,
    Shell,
}

struct RangeSession {
    source: RangeSource,
    input_source: RecipeInput,
    targets: Selection,
    prompt: Prompt,
    input: String,
    error: Option<String>,
    /// What the key typed last did that the targets do not show.
    note: Option<String>,
    plan: Option<Planned>,
}

/// The edit that Enter makes, as it is previewed.
enum Planned {
    /// One payload for each target.
    Targets(Plan),
    /// A change of the lines the targets are in.
    Lines(Rewrite),
}

// Record only keys from this session, never an expansion of a nested @.
#[derive(Clone, Copy)]
enum RecipeInput {
    Typed,
    Recording { entry_end: usize },
    Replay,
}

impl RecipeInput {
    fn recording(self, editor: &mut Editor) -> Option<(usize, &mut Vec<KeyEvent>)> {
        let Self::Recording { entry_end } = self else {
            return None;
        };
        let (_, keys) = editor.macro_recording.as_mut()?;
        Some((entry_end, keys))
    }
}

pub(super) fn open(cx: &mut Cx) {
    let editor = &cx.helix.editor;
    if editor.range_preview.is_some() {
        return;
    } // :ranges | ranges owns just one layer
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let selection = doc.selection(view.id);
    let targets = match editor.mode {
        Mode::VisualBlock => match visual_block::range_scope(cx) {
            Some(scope) => scope,
            None => {
                cx.helix.editor.set_error("No text in block");
                return;
            }
        },
        Mode::VisualLine => {
            let r = selection.primary();
            let start = text.line_to_char(text.char_to_line(r.from()));
            let end = text.line_to_char(
                (1 + text.char_to_line(r.to().saturating_sub(1))).min(text.len_lines()),
            );
            Selection::from(if r.head < r.anchor {
                Range::new(end, start)
            } else {
                Range::new(start, end)
            })
        }
        Mode::Visual
            if editor.options.selection == "exclusive" && cx.cursor() != cx.state.visual_anchor =>
        {
            Selection::single(cx.state.visual_anchor, cx.cursor())
        }
        Mode::Visual => selection.clone(),
        Mode::Normal => Selection::single(0, text.len_chars()),
        _ => return,
    };
    start(cx, targets);
}

/// Opens the session of `targets` on the current text.
fn start(cx: &mut Cx, targets: Selection) {
    let editor = &cx.helix.editor;
    let (view, doc) = helix_view::current_ref!(editor);
    let session = RangeSession {
        source: RangeSource::of(view, doc),
        input_source: if cx.state.typeahead.executing() {
            RecipeInput::Replay
        } else if let Some((_, keys)) = &editor.macro_recording {
            RecipeInput::Recording {
                entry_end: keys.len(),
            }
        } else {
            RecipeInput::Typed
        },
        targets,
        prompt: Prompt::Root,
        input: String::new(),
        error: None,
        note: None,
        plan: None,
    };
    session.show(cx.helix.editor, session.targets.clone());
    cx.helix.push_layer(Box::new(session));
}

/// Opens a session on a target set that a session saved (`save` at its
/// Refine prompt): the newest of this document, or with a count that many
/// back. The order, the directions and the primary target are those saved.
/// Text that changed since has no saved targets, nor has another document.
pub(super) fn saved(cx: &mut Cx) {
    if cx.helix.editor.range_preview.is_some() {
        return;
    }
    match history::saved(cx.helix.editor, cx.count1()) {
        Ok(targets) => start(cx, targets),
        Err(message) => {
            cx.helix.editor.set_error(message);
            cx.fail();
        }
    }
}

/// Why the current buffer takes no edit of a session, if it takes none.
fn writable(editor: &Editor) -> Result<(), &'static str> {
    if helix_view::doc!(editor).readonly || modifiable::is_off(editor) {
        return Err("Range edit refused: buffer is read-only");
    }
    Ok(())
}

/// The named operation that the language server performs.
const FORMAT: &str = "format";

/// How long an answer of the language server is waited for.
const SERVER_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

/// The places of this document that the language server says refer to the
/// symbol under the cursor become the targets of a session: its document
/// highlights where a server gives those, or else its references that are
/// in this document. The answer is waited for, as the keys typed next are
/// of the session; one that comes too late opens nothing.
pub(super) fn references(cx: &mut Cx) {
    let found = if cx.state.typeahead.executing() {
        // a recipe asks no process outside the editor when it is replayed
        Err("Reference ranges are not replayed: they ask the language server".into())
    } else {
        requested(cx.helix.editor)
    };
    match found {
        Ok(Some(targets)) => start(cx, targets),
        Ok(None) => {}
        Err(message) => {
            cx.helix.editor.set_error(message);
            cx.fail();
        }
    }
}

/// The targets [`references`] opens its session on: none where a session
/// is open already, and why not where there are none to open one on.
fn requested(editor: &Editor) -> Result<Option<Selection>, String> {
    if editor.range_preview.is_some() {
        return Ok(None);
    }
    if editor.mode != Mode::Normal {
        return Err("Reference ranges are of the symbol under the cursor in Normal mode".into());
    }
    let (view, doc) = helix_view::current_ref!(editor);
    let unavailable = || "No language server of this buffer gives references or highlights";
    // a buffer of no file has no server, and no name to ask one about
    let here = doc.url().ok_or_else(unavailable)?;
    let id = lsp::TextDocumentIdentifier::new(here.clone());
    type Found<'a> = BoxFuture<'a, helix_lsp::Result<Vec<lsp::Range>>>;
    let highlights = doc
        .language_servers_with_feature(Feature::DocumentHighlight)
        .find_map(|server| {
            let encoding = server.offset_encoding();
            let pos = doc.position(view.id, encoding);
            let request = server.text_document_document_highlight(id.clone(), pos, None)?;
            let found: Found = Box::pin(async move {
                let found = request.await?.unwrap_or_default();
                Ok(found.into_iter().map(|highlight| highlight.range).collect())
            });
            Some((found, encoding))
        });
    let references = || {
        doc.language_servers_with_feature(Feature::GotoReference)
            .find_map(|server| {
                let encoding = server.offset_encoding();
                let pos = doc.position(view.id, encoding);
                let request = server.goto_reference(id.clone(), pos, true, None)?;
                let here = &here;
                let found: Found = Box::pin(async move {
                    let found = request.await?.unwrap_or_default();
                    Ok(found
                        .into_iter()
                        .filter(|location| location.uri == *here)
                        .map(|location| location.range)
                        .collect())
                });
                Some((found, encoding))
            })
    };
    let (found, encoding) = highlights.or_else(references).ok_or_else(unavailable)?;
    let found = helix_lsp::block_on(tokio::time::timeout(SERVER_PATIENCE, found))
        .map_err(|_| "Reference ranges expired: the language server did not answer")?
        .map_err(|error| format!("Reference ranges failed: {error}"))?;
    let text = doc.text();
    let mut ranges: SmallVec<[Range; 1]> = found
        .into_iter()
        .filter_map(|range| lsp_range_to_range(text, range, encoding))
        .collect();
    if ranges.is_empty() {
        return Err("No references in this document".into());
    }
    // the target the cursor is in is the primary one, or else the first
    ranges.sort_unstable_by_key(|range| range.from());
    let cursor = doc.selection(view.id).primary().cursor(text.slice(..));
    let primary = ranges
        .iter()
        .position(|range| (range.from()..range.to().max(range.from() + 1)).contains(&cursor))
        .unwrap_or(0);
    Ok(Some(Selection::new(ranges, primary)))
}

impl RangeSession {
    fn show(&self, editor: &mut Editor, targets: Selection) {
        editor.range_preview = Some((self.source, targets));
    }

    fn refresh(&mut self, editor: &mut Editor) {
        self.error = None;
        self.plan = None;
        let doc = helix_view::doc!(editor);
        let text = doc.text().slice(..);
        let result = match self.prompt {
            Prompt::Pattern(op) => op.refine(text, &self.targets, &self.input),
            Prompt::Refine => match history::Request::parse(&self.input) {
                Some(Ok(history::Request::Save)) => Ok(self.targets.clone()),
                Some(Ok(history::Request::Saved(number))) => history::saved(editor, number),
                Some(Err(message)) => Err(message),
                None => refine::named(&self.input, doc, &self.targets),
            },
            Prompt::Root => Ok(self.targets.clone()),
            Prompt::Shell => return,
            // the language server is asked on Enter only
            Prompt::Operation if self.asks_server() => return,
            Prompt::Transfer => {
                self.error = transfer::Action::parse(&self.input)
                    .err()
                    .map(str::to_owned);
                return;
            }
            prompt => {
                let lines = (prompt == Prompt::Operation)
                    .then(|| rewrite::Op::parse(&self.input))
                    .flatten();
                let planned = match lines {
                    Some(op) => op
                        .map_err(String::from)
                        .and_then(|op| op.plan(editor, &self.targets))
                        .map(Planned::Lines),
                    None => Plan::build(prompt, &self.input, text, &self.targets, doc.tab_width())
                        .map(Planned::Targets)
                        .map_err(String::from),
                };
                match planned {
                    Ok(plan) => self.plan = Some(plan),
                    Err(message) => self.error = Some(message),
                }
                return;
            }
        };
        let preview = result.unwrap_or_else(|message| {
            self.error = Some(message);
            self.targets.clone()
        });
        self.show(editor, preview);
    }

    /// Whether Enter asks the language server, which no preview does.
    fn asks_server(&self) -> bool {
        self.prompt == Prompt::Operation && self.input == FORMAT
    }

    fn close(editor: &mut Editor) -> EventResult {
        editor.range_preview = None;
        EventResult::Consumed(Some(Box::new(|compositor, _| {
            compositor.pop();
        })))
    }

    fn abort(&self, editor: &mut Editor, message: &'static str) -> EventResult {
        if let Some((end, keys)) = self.input_source.recording(editor) {
            // Record entry + Escape, never an edit that did not happen.
            keys.truncate(end);
            keys.push(super::ESC);
        }
        editor.set_error(message);
        Self::close(editor)
    }

    fn reject(&mut self, editor: &mut Editor, message: String) -> EventResult {
        if matches!(self.input_source, RecipeInput::Replay) {
            // set_error also stops the rest of the register (including counts).
            editor.set_error(message);
            Self::close(editor)
        } else {
            // A rejected Enter left the prompt open. If the register or
            // matches exist next time, it mustn't suddenly become an Apply.
            if let Some((end, keys)) = self.input_source.recording(editor) {
                if keys.len() > end && keys.last().is_some_and(|k| k.code == KeyCode::Enter) {
                    keys.pop();
                }
            }
            self.error = Some(message);
            EventResult::Consumed(None)
        }
    }

    fn apply(&self, editor: &mut Editor, plan: Plan) {
        let doc = helix_view::doc!(editor);
        let (tx, cursor) = plan.transaction(doc.text(), &self.targets);
        Self::commit(editor, &tx, cursor);
    }

    /// Makes `tx` the one change of this session, an undo step of its own,
    /// and leaves the cursor at `cursor` in Normal mode.
    fn commit(editor: &mut Editor, tx: &Transaction, cursor: usize) {
        let (view, doc) = helix_view::current!(editor);
        doc.commit_changes(view);
        doc.apply(tx, view.id);
        editor.mode = Mode::Normal;
        super::set_cursor(editor, cursor);
        let (view, doc) = helix_view::current!(editor);
        doc.append_changes_to_history(view);
        super::undo::step_made(editor);
    }
}

impl Component for RangeSession {
    fn handle_event(&mut self, event: &Event, ctx: &mut Context) -> EventResult {
        let editor = &mut *ctx.editor;
        let (view, doc) = helix_view::current_ref!(editor);
        if RangeSource::of(view, doc) != self.source {
            return self.abort(editor, "Range session expired: document changed");
        }
        if matches!(event, Event::Key(_) | Event::Paste(_)) {
            self.note = None;
        }
        match event {
            Event::Key(k) if k.code == KeyCode::Esc => {
                if self.prompt == Prompt::Root {
                    return Self::close(editor);
                }
                self.prompt = Prompt::Root;
                self.input.clear();
            }
            Event::Key(k) if self.prompt == Prompt::Root => {
                self.prompt = match k.unmodified_char() {
                    Some('m') => Prompt::Pattern(Pattern::Match),
                    Some('s') => Prompt::Pattern(Pattern::Split),
                    Some('k') => Prompt::Pattern(Pattern::Keep),
                    Some('d') => Prompt::Pattern(Pattern::Remove),
                    Some('f') => Prompt::Refine,
                    Some('r') => Prompt::Replace,
                    Some('i') => Prompt::Before,
                    Some('a') => Prompt::After,
                    Some('o') => Prompt::Operation,
                    Some('t') => Prompt::Transfer,
                    Some('x') => Prompt::Shell,
                    _ => return EventResult::Consumed(None),
                };
                // Opening a prompt is O(1). Only evaluate the empty pattern
                // when explicitly submitted, not on entry to Match.
                return EventResult::Consumed(None);
            }
            Event::Key(k) if k.code == KeyCode::Enter => {
                if self.prompt == Prompt::Shell {
                    let outcome =
                        match shell::run(editor, self.input_source, &self.targets, &self.input) {
                            Ok(outcome) => outcome,
                            Err(message) => return self.reject(editor, message),
                        };
                    let (view, doc) = helix_view::current_ref!(editor);
                    if RangeSource::of(view, doc) != self.source {
                        return self.abort(
                            editor,
                            "Range session expired; external effects cannot be undone",
                        );
                    }
                    match outcome {
                        shell::Outcome::Edit(plan) => self.apply(editor, plan),
                        shell::Outcome::Sent => {
                            editor.mode = Mode::Normal;
                            super::set_cursor(editor, self.targets.primary().from());
                        }
                        shell::Outcome::Keep(targets) => {
                            self.targets = targets;
                            self.prompt = Prompt::Root;
                            self.input.clear();
                            self.refresh(editor);
                            return EventResult::Consumed(None);
                        }
                    }
                    return Self::close(editor);
                }
                if self.asks_server() {
                    let primary = self.targets.primary().from();
                    match format::run(editor, self.input_source, &self.targets) {
                        Ok(Some(tx)) => {
                            let cursor = tx.changes().map_pos(primary, Assoc::Before);
                            Self::commit(editor, &tx, cursor);
                        }
                        Ok(None) => {
                            editor.mode = Mode::Normal;
                            super::set_cursor(editor, primary);
                            editor.set_status("Targets are formatted already");
                        }
                        Err(message) => return self.reject(editor, message),
                    }
                    return Self::close(editor);
                }
                if self.prompt == Prompt::Transfer {
                    let result = transfer::Action::parse(&self.input)
                        .map_err(String::from)
                        .and_then(|action| action.apply(editor, &self.targets, self.input_source));
                    match result {
                        Ok(Some(plan)) => self.apply(editor, plan),
                        Ok(None) => {
                            editor.mode = Mode::Normal;
                            super::set_cursor(editor, self.targets.primary().from());
                        }
                        Err(message) => return self.reject(editor, message),
                    }
                    return Self::close(editor);
                }
                if matches!(self.prompt, Prompt::Pattern(_) | Prompt::Refine) {
                    if self.input.is_empty() {
                        self.refresh(editor);
                    }
                    if let Some(message) = self.error.take() {
                        return self.reject(editor, message);
                    }
                    if let Some((_, preview)) = &editor.range_preview {
                        self.targets = preview.clone();
                    } else {
                        return Self::close(editor);
                    }
                    if self.prompt == Prompt::Refine
                        && history::Request::parse(&self.input) == Some(Ok(history::Request::Save))
                    {
                        self.note = Some(history::save(editor, &self.targets));
                    }
                    self.prompt = Prompt::Root;
                    self.input.clear();
                } else {
                    if self.plan.is_none() {
                        self.refresh(editor);
                    }
                    let Some(plan) = self.plan.take() else {
                        let error = self
                            .error
                            .take()
                            .unwrap_or_else(|| "No range operation".into());
                        return self.reject(editor, error);
                    };
                    if let Err(message) = writable(editor) {
                        return self.abort(editor, message);
                    }
                    let rewrite = match plan {
                        Planned::Targets(plan) => {
                            self.apply(editor, plan);
                            return Self::close(editor);
                        }
                        Planned::Lines(rewrite) => rewrite,
                    };
                    // A recorded follow-up belongs to the space targets. If
                    // there are none now, never feed its keys to Normal mode.
                    if matches!(self.input_source, RecipeInput::Replay)
                        && rewrite.goes_on
                        && rewrite.next.is_none()
                    {
                        return self.reject(editor, "No join spaces on replay".into());
                    }
                    Self::commit(editor, &rewrite.tx, rewrite.cursor);
                    let Some(targets) = rewrite.next else {
                        return Self::close(editor);
                    };
                    // The session goes on, with the text as it is now. What
                    // was recorded so far is an edit that happened.
                    let (view, doc) = helix_view::current_ref!(editor);
                    self.source = RangeSource::of(view, doc);
                    if let Some((_, keys)) = self.input_source.recording(editor) {
                        let entry_end = keys.len();
                        self.input_source = RecipeInput::Recording { entry_end };
                    }
                    self.targets = targets;
                    self.prompt = Prompt::Root;
                    self.input.clear();
                }
            }
            Event::Key(k) if *k == crate::ctrl!('j') => self.input.push('\n'),
            Event::Key(k) if k.code == KeyCode::Tab => self.input.push('\t'),
            Event::Key(k) if k.code == KeyCode::Backspace => {
                self.input.pop();
            }
            Event::Key(k) => {
                if let Some(c) = k.unmodified_char() {
                    self.input.push(c);
                } else {
                    return EventResult::Consumed(None);
                }
            }
            Event::Paste(text) if self.prompt != Prompt::Root => {
                // Bracketed paste is a terminal event, not itself a key in a Vim
                // register. Record its literal prompt keys; never turn pasted
                // control bytes into confirmations or commands on replay.
                if let Some((_, keys)) = self.input_source.recording(editor) {
                    if text
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\t' | '\n'))
                    {
                        return self.abort(
                            editor,
                            "Range recording cancelled: unrecordable control character",
                        );
                    }
                    keys.extend(text.chars().map(super::cmdline::key_of));
                }
                self.input.push_str(text);
            }
            Event::Resize(..) | Event::FocusLost | Event::FocusGained => {
                return EventResult::Ignored(None)
            }
            _ => return EventResult::Consumed(None),
        }
        self.refresh(editor);
        EventResult::Consumed(None)
    }
    fn render(&mut self, area: Rect, frame: &mut Buffer, ctx: &mut Context) {
        let Some((_, preview)) = &ctx.editor.range_preview else {
            return;
        };
        let label = match self.prompt {
            Prompt::Root => "m Match  r Replace  i Insert before  Esc Cancel",
            Prompt::Pattern(Pattern::Match) => "Match:",
            Prompt::Pattern(Pattern::Split) => "Split on:",
            Prompt::Pattern(Pattern::Keep) => "Keep matching:",
            Prompt::Pattern(Pattern::Remove) => "Remove matching:",
            Prompt::Refine => "Refine:",
            Prompt::Replace => "Apply replacement:",
            Prompt::Before => "Insert before:",
            Prompt::After => "Append after:",
            Prompt::Operation => "Operation:",
            Prompt::Transfer => "Transfer:",
            Prompt::Shell => "Run shell per target (Enter confirms):",
        };
        let message = format!(
            "Ranges {}/{} {}  {} {label} {}",
            preview.primary_index() + 1,
            preview.len(),
            if preview.primary().head < preview.primary().anchor {
                "backward"
            } else {
                "forward"
            },
            self.error.as_deref().or(self.note.as_deref()).unwrap_or(""),
            self.input.escape_debug()
        );
        let row = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        let style = ctx.editor.theme.get("ui.statusline");
        let output = self.plan.as_ref().map(|plan| match plan {
            Planned::Targets(plan) => plan.preview(),
            Planned::Lines(rewrite) => rewrite.preview().to_owned(),
        });
        let hints: &[&str] = match self.prompt {
            Prompt::Root => &[
                "s Split regex  k Keep matching  d Remove matching  f Named refinement",
                "a Append after  o Named operation  t Transfer  x Shell",
            ],
            Prompt::Refine => &[
                "Primary: prev next first last only drop",
                "Direction: collapse flip forward   Copy: above below",
                "Extent: lines trim extend shrink merge consecutive",
                "History: save  saved [N] (of this text; :saved-ranges opens on them)",
                if helix_view::doc!(ctx.editor).syntax().is_some() {
                    "Syntax: siblings children (named nodes)"
                } else {
                    "Syntax unavailable: no grammar for this buffer"
                },
            ],
            _ if output.is_some() => &[output.as_deref().unwrap_or_default()],
            Prompt::Transfer => &[
                "store [+|*]  main REG  join REG [separator]",
                "REG: a-z, 0-9, + system, * primary   indices: 1, 2, …   targets: their own text",
                "replace|before|after REG|fragments|indices|targets",
            ],
            Prompt::Shell => &["pipe|send|before|after|keep COMMAND   Esc cancels without running"],
            Prompt::Operation => &[
                "format asks the language server to format each target",
                "align  upper  lower  toggle  fill CHAR  surround CHAR",
                "left [N]  right [N]  reverse [N]  sort [desc|fold|fold-desc]",
                "join [select]  comment [line|block]",
            ],
            _ => &[],
        };
        for (offset, choices) in hints.iter().enumerate() {
            if offset + 2 > area.height as usize {
                break;
            }
            let hint = Rect::new(row.x, row.y - offset as u16 - 1, row.width, 1);
            frame.clear_with(hint, style);
            frame.set_stringn(hint.x, hint.y, choices, hint.width as usize, style);
        }
        frame.clear_with(row, style);
        frame.set_stringn(row.x, row.y, &message, row.width as usize, style);
    }
}

pub(crate) fn highlight(
    editor: &Editor,
    view: &View,
    doc: &Document,
    overlays: &mut Vec<OverlayHighlights>,
) -> bool {
    let Some((source, targets)) = &editor.range_preview else {
        return false;
    };
    if *source != RangeSource::of(view, doc) {
        return false;
    }
    for (primary, scope) in [(false, "ui.selection"), (true, "ui.cursor.primary")] {
        if let Some(highlight) = editor.theme.find_highlight(scope) {
            let ranges = targets
                .iter()
                .enumerate()
                .filter(|(i, _)| (*i == targets.primary_index()) == primary)
                .map(|(_, r)| r.from()..r.to().max(r.from() + 1))
                .collect();
            overlays.push(OverlayHighlights::Homogeneous { highlight, ranges });
        }
    }
    true
}
