use crate::{
    commands::{self, OnKeyCallback, OnKeyCallbackKind},
    compositor::{Component, Context, Event, EventResult},
    handlers::completion::CompletionItem,
    key, shift,
    ui::{
        document::{render_document, LinePos, TextRenderer},
        statusline,
        text_decorations::{self, Decoration, DecorationManager, InlineDiagnostics},
        Completion, ProgressSpinners,
    },
    vim::{self, Input},
};

use helix_core::{
    diagnostic::NumberOrString,
    graphemes::{next_grapheme_boundary, prev_grapheme_boundary},
    syntax::{self, OverlayHighlights},
    text_annotations::TextAnnotations,
    unicode::width::UnicodeWidthStr,
    visual_offset_from_block, Position, Selection,
};
use helix_view::{
    annotations::diagnostics::DiagnosticFilter,
    document::Mode,
    editor::{CompleteAction, CursorShapeConfig},
    graphics::{Color, CursorKind, Modifier, Rect, Style},
    input::{KeyEvent, MouseButton, MouseEvent, MouseEventKind},
    keyboard::{KeyCode, KeyModifiers},
    Document, Editor, Theme, View, ViewId,
};
use std::{mem::take, ops, rc::Rc};

use tui::{buffer::Buffer as Surface, text::Span};

pub struct EditorView {
    /// The vim engine: every key that reaches the editor goes through it.
    vim: vim::Engine,
    on_next_key: Option<(OnKeyCallback, OnKeyCallbackKind)>,
    pseudo_pending: Vec<KeyEvent>,
    pub(crate) completion: Option<Completion>,
    /// The line of the cursor, its number first, and the cursor in it, as
    /// they were typed when `CTRL-N` or `CTRL-P` first went to a completion
    /// of the automatic popup.
    completion_typed: Option<(usize, String, usize)>,
    spinners: ProgressSpinners,
    /// Tracks if the terminal window is focused by reaction to terminal focus events
    terminal_focused: bool,
    /// The mouse button that went down as a chord: it does nothing more
    /// when it comes up.
    chord_button: Option<MouseButton>,
}

/// What a mouse event is of a chord.
enum Click {
    /// The button went down: `chord` after `typed`, on the position `pos`
    /// of the text in `window`.
    Chord {
        chord: vim::misc::Chord,
        typed: vim::misc::Typed,
        pos: usize,
        window: ViewId,
    },
    /// The button comes up again.
    Release,
}

impl Default for EditorView {
    fn default() -> Self {
        Self {
            vim: vim::Engine::default(),
            on_next_key: None,
            pseudo_pending: Vec::new(),
            completion: None,
            completion_typed: None,
            spinners: ProgressSpinners::default(),
            terminal_focused: true,
            chord_button: None,
        }
    }
}

impl EditorView {
    pub(crate) fn render_next_input_hint(
        &self,
        prompt: Option<&super::Prompt>,
        area: Rect,
        surface: &mut Surface,
        cx: &mut Context,
    ) {
        if self.terminal_focused
            && self.completion.is_none()
            && self.on_next_key.is_none()
            && cx.editor.autoinfo.is_none()
            && !cx
                .editor
                .get_status()
                .is_some_and(|(message, _)| message.contains('\n'))
            && cx.editor.ex.confirm.is_none()
            && cx.editor.ex.confirming.is_none()
            && cx.editor.ex.question.is_none()
            && cx.editor.config().auto_info
        {
            let hint = match prompt {
                Some(prompt) => prompt.next_input_hint(&self.vim, cx.editor),
                None => self.vim.next_input_hint(cx.editor),
            };
            if let Some(hint) = hint {
                super::info::render_hint(hint, area, surface, cx);
            }
        }
    }

    pub fn spinners_mut(&mut self) -> &mut ProgressSpinners {
        &mut self.spinners
    }

    pub fn render_view(
        &self,
        editor: &Editor,
        doc: &Document,
        view: &View,
        viewport: Rect,
        surface: &mut Surface,
        is_focused: bool,
    ) {
        let inner = view.inner_area(doc);
        let theme = &editor.theme;
        let config = editor.config();
        let loader = editor.syn_loader.load();

        // a window made so small that it has no room for text
        // (`winminheight` and `winminwidth` can be 0) is its border and its
        // status line
        if inner.width == 0 || inner.height == 0 {
            return self.render_view_frame(editor, doc, view, viewport, surface, is_focused);
        }

        let view_offset = doc.view_offset(view.id);

        let text_annotations = view.text_annotations(doc, Some(theme));
        let mut decorations = DecorationManager::default();

        // as in vim, in every window that has the option on, and with the
        // colour columns painted over the cursor line
        if view.options.values.cursorline {
            decorations.add_decoration(Self::cursorline(doc, view, theme));
        }
        decorations.add_decoration(Self::colorcolumn(doc, view, theme, &text_annotations));

        if is_focused && config.cursorcolumn {
            Self::highlight_cursorcolumn(doc, view, surface, theme, inner, &text_annotations);
        }

        // Set DAP highlights, if needed.
        if let Some(frame) = editor.current_stack_frame() {
            let dap_line = frame.line.saturating_sub(1);
            let style = theme.get("ui.highlight.frameline");
            let line_decoration = move |renderer: &mut TextRenderer, pos: LinePos| {
                if pos.doc_line != dap_line {
                    return;
                }
                renderer.set_style(Rect::new(inner.x, pos.visual_line, inner.width, 1), style);
            };

            decorations.add_decoration(line_decoration);
        }

        let syntax_highlighter =
            Self::doc_syntax_highlighter(doc, view_offset.anchor, inner.height, &loader);
        let mut overlays = Vec::new();

        overlays.push(Self::overlay_syntax_highlights(
            doc,
            view_offset.anchor,
            inner.height,
            &text_annotations,
        ));

        if doc
            .language_config()
            .and_then(|config| config.rainbow_brackets)
            .unwrap_or(config.rainbow_brackets)
        {
            if let Some(overlay) =
                Self::doc_rainbow_highlights(doc, view_offset.anchor, inner.height, theme, &loader)
            {
                overlays.push(overlay);
            }
        }

        if let Some(overlay) = Self::doc_document_link_highlights(doc, theme) {
            overlays.push(overlay);
        }

        Self::doc_diagnostics_highlights_into(doc, theme, &mut overlays);
        vim::search::highlights(editor, view, doc, &mut overlays);

        if is_focused {
            if config.lsp.auto_document_highlight {
                if let Some(overlay) = Self::doc_document_highlights(doc, view, theme) {
                    overlays.push(overlay);
                }
            }
            if let Some(tabstops) = Self::tabstop_highlights(doc, theme) {
                overlays.push(tabstops);
            }
            let composing = vim::ranges::highlight(editor, view, doc, &mut overlays);
            if !composing && editor.mode() == Mode::VisualLine {
                let range = doc.selection(view.id).primary();
                let text = doc.text().slice(..);
                let start = text.line_to_char(text.char_to_line(range.from()));
                let last = text.char_to_line(range.to().saturating_sub(1));
                let end = text.line_to_char((last + 1).min(text.len_lines()));
                if let Some(highlight) = theme.find_highlight("ui.selection.primary") {
                    overlays.push(OverlayHighlights::Homogeneous {
                        highlight,
                        ranges: std::iter::once(start..end).collect(),
                    });
                }
            }
            if !composing {
                overlays.push(Self::doc_selection_highlights(
                    editor.mode(),
                    doc,
                    view,
                    theme,
                    &config.cursor_shape,
                    self.terminal_focused,
                ));
            }
            if let Some(overlay) = Self::highlight_focused_view_elements(view, doc, theme) {
                overlays.push(overlay);
            }
        }

        let gutter_overflow = view.gutter_offset(doc) == 0;
        if !gutter_overflow {
            Self::render_gutter(
                editor,
                doc,
                view,
                view.area,
                theme,
                is_focused & self.terminal_focused,
                &mut decorations,
            );
        }

        let primary_cursor = doc
            .selection(view.id)
            .primary()
            .cursor(doc.text().slice(..));
        if is_focused {
            decorations.add_decoration(text_decorations::Cursor {
                cache: &editor.cursor_cache,
                primary_cursor,
            });
        }
        let width = view.inner_width(doc);
        let config = doc.config.load();
        let enable_cursor_line = view
            .diagnostics_handler
            .show_cursorline_diagnostics(doc, view.id);
        let inline_diagnostic_config = config.inline_diagnostics.prepare(width, enable_cursor_line);
        decorations.add_decoration(InlineDiagnostics::new(
            doc,
            theme,
            primary_cursor,
            inline_diagnostic_config,
            config.end_of_line_diagnostics,
        ));
        render_document(
            surface,
            inner,
            doc,
            view_offset,
            &text_annotations,
            syntax_highlighter,
            overlays,
            theme,
            decorations,
        );

        if config.inline_diagnostics.disabled()
            && config.end_of_line_diagnostics == DiagnosticFilter::Disable
        {
            Self::render_diagnostics(doc, view, inner, surface, theme);
        }

        self.render_view_frame(editor, doc, view, viewport, surface, is_focused);
    }

    /// The one status line of `laststatus=3`: that of the current window,
    /// below all windows and as wide as the screen.
    fn render_global_status_line(&self, editor: &Editor, surface: &mut Surface) {
        let Some((view, _)) = editor.tree.views().find(|(_, is_focused)| *is_focused) else {
            return;
        };
        let Some(doc) = editor.document(view.doc) else {
            return;
        };
        let area = editor.tree.area();
        let Some(row) = editor.tree.bottom().checked_sub(1) else {
            return;
        };
        let line = Rect::new(area.x, row, area.width, 1);
        // the windows drew their borders down to this line
        for x in line.left()..line.right() {
            surface[(x, line.y)].set_symbol(" ");
        }
        let mut context = statusline::RenderContext::new(editor, doc, view, true, &self.spinners);
        statusline::render(&mut context, line, surface);
    }

    /// What a window shows around its text: the border to its right and its
    /// status line.
    fn render_view_frame(
        &self,
        editor: &Editor,
        doc: &Document,
        view: &View,
        viewport: Rect,
        surface: &mut Surface,
        is_focused: bool,
    ) {
        let area = view.area;
        // if we're not at the edge of the screen, draw a right border
        if viewport.right() != area.right() {
            let x = area.right();
            let border_style = editor.theme.get("ui.window");
            for y in area.top()..area.bottom() {
                surface[(x, y)]
                    .set_symbol(tui::symbols::line::VERTICAL)
                    //.set_symbol(" ")
                    .set_style(border_style);
            }
        }
        if area.width == 0 || area.height == 0 || !view.status_line {
            return;
        }
        if editor.global_status_line() {
            // the one status line is drawn after the windows; the line of
            // a window that is not at the bottom separates it from the next
            if area.bottom() < editor.tree.bottom() {
                let style = editor.theme.get("ui.window");
                for x in area.left()..area.right() {
                    surface[(x, area.bottom() - 1)]
                        .set_symbol(tui::symbols::line::HORIZONTAL)
                        .set_style(style);
                }
            }
            return;
        }

        let statusline_area = view
            .area
            .clip_top(view.area.height.saturating_sub(1))
            .clip_bottom(1); // -1 from bottom to remove commandline

        let mut context =
            statusline::RenderContext::new(editor, doc, view, is_focused, &self.spinners);

        statusline::render(&mut context, statusline_area, surface);
    }

    /// Paints the columns of the option `colorcolumn` on the lines of the
    /// text, as vim does: also where a line has ended, and not below the
    /// last line. A column counts on through the screen rows of a wrapped
    /// line, and moves with the text of a window scrolled sideways.
    pub fn colorcolumn(
        doc: &Document,
        view: &View,
        theme: &Theme,
        text_annotations: &TextAnnotations,
    ) -> impl Decoration {
        // the option `colorcolumn`, which a language may give with `rulers`
        // while the window has not set it
        let colorcolumn = helix_view::options::Options::colorcolumns(
            &view.options.values.colorcolumn,
            doc.text_width(),
        );
        let columns = doc
            .language_config()
            .and_then(|config| config.rulers.clone())
            .filter(|_| !view.options.is_set(helix_view::options::Opt::Colorcolumn))
            .unwrap_or(colorcolumn);
        let style = theme
            .try_get("ui.virtual.ruler")
            .unwrap_or_else(|| Style::default().bg(Color::Red));

        let text = doc.text().slice(..);
        let inner = view.inner_area(doc);
        let offset = doc.view_offset(view.id);
        let text_format = doc.text_format(inner.width, None);
        let wraps = text_format.soft_wrap;
        // the screen rows of the first line that are above the window
        let top_line = text.char_to_line(offset.anchor.min(text.len_chars()));
        let mut rows_above = None;
        if wraps && !columns.is_empty() {
            let start = text.line_to_char(top_line);
            let anchor_row = visual_offset_from_block(
                text,
                start,
                offset.anchor,
                &text_format,
                text_annotations,
            )
            .0
            .row;
            rows_above = Some(anchor_row + offset.vertical_offset);
        }
        // the line after the last line break is no line of the text
        let lines =
            text.len_lines() - usize::from(text.line(text.len_lines() - 1).len_chars() == 0);
        // the line the last row was of, and which of its rows that was
        let mut last: Option<(usize, usize)> = None;

        move |renderer: &mut TextRenderer, pos: LinePos| {
            let row = match last {
                Some((line, row)) if line == pos.doc_line => row + 1,
                None if pos.doc_line == top_line => rows_above.unwrap_or(0),
                _ => 0,
            };
            last = Some((pos.doc_line, row));
            if pos.doc_line >= lines || inner.width == 0 {
                return;
            }
            let width = usize::from(inner.width);
            for column in &columns {
                let Some(column) = usize::from(*column).checked_sub(1) else {
                    continue;
                };
                let x = if wraps {
                    (column / width == row).then_some(column % width)
                } else {
                    column
                        .checked_sub(offset.horizontal_offset)
                        .filter(|x| *x < width)
                };
                if let Some(x) = x {
                    let cell = Rect::new(inner.x + x as u16, pos.visual_line, 1, 1);
                    renderer.set_style(cell, style);
                }
            }
        }
    }

    fn viewport_byte_range(
        text: helix_core::RopeSlice,
        row: usize,
        height: u16,
    ) -> std::ops::Range<usize> {
        // Calculate viewport byte ranges:
        // Saturating subs to make it inclusive zero indexing.
        let last_line = text.len_lines().saturating_sub(1);
        let last_visible_line = (row + height as usize).saturating_sub(1).min(last_line);
        let start = text.line_to_byte(row.min(last_line));
        let end = text.line_to_byte(last_visible_line + 1);

        start..end
    }

    /// Get the syntax highlighter for a document in a view represented by the first line
    /// and column (`offset`) and the last line. This is done instead of using a view
    /// directly to enable rendering syntax highlighted docs anywhere (eg. picker preview)
    pub fn doc_syntax_highlighter<'editor>(
        doc: &'editor Document,
        anchor: usize,
        height: u16,
        loader: &'editor syntax::Loader,
    ) -> Option<syntax::Highlighter<'editor>> {
        let syntax = doc.syntax()?;
        let text = doc.text().slice(..);
        let row = text.char_to_line(anchor.min(text.len_chars()));
        let range = Self::viewport_byte_range(text, row, height);
        let range = range.start as u32..range.end as u32;

        let highlighter = syntax.highlighter(text, loader, range);
        Some(highlighter)
    }

    pub fn overlay_syntax_highlights(
        doc: &Document,
        anchor: usize,
        height: u16,
        text_annotations: &TextAnnotations,
    ) -> OverlayHighlights {
        let text = doc.text().slice(..);
        let row = text.char_to_line(anchor.min(text.len_chars()));

        let mut range = Self::viewport_byte_range(text, row, height);
        range = text.byte_to_char(range.start)..text.byte_to_char(range.end);

        text_annotations.collect_overlay_highlights(range)
    }

    pub fn doc_rainbow_highlights(
        doc: &Document,
        anchor: usize,
        height: u16,
        theme: &Theme,
        loader: &syntax::Loader,
    ) -> Option<OverlayHighlights> {
        let syntax = doc.syntax()?;
        let text = doc.text().slice(..);
        let row = text.char_to_line(anchor.min(text.len_chars()));
        let visible_range = Self::viewport_byte_range(text, row, height);
        let start = syntax::child_for_byte_range(
            &syntax.tree().root_node(),
            visible_range.start as u32..visible_range.end as u32,
        )
        .map_or(visible_range.start as u32, |node| node.start_byte());
        let range = start..visible_range.end as u32;

        Some(syntax.rainbow_highlights(text, theme.rainbow_length(), loader, range))
    }

    /// Get highlight spans for document diagnostics
    pub fn doc_diagnostics_highlights_into(
        doc: &Document,
        theme: &Theme,
        overlay_highlights: &mut Vec<OverlayHighlights>,
    ) {
        // Skip redundant work if no diagnostics.
        if doc.diagnostics().is_empty() {
            return;
        }

        use helix_core::diagnostic::{DiagnosticTag, Range, Severity};
        let get_scope_of = |scope| {
            theme
                .find_highlight_exact(scope)
                // get one of the themes below as fallback values
                .or_else(|| theme.find_highlight_exact("diagnostic"))
                .or_else(|| theme.find_highlight_exact("ui.cursor"))
                .or_else(|| theme.find_highlight_exact("ui.selection"))
                .expect(
                    "at least one of the following scopes must be defined in the theme: `diagnostic`, `ui.cursor`, or `ui.selection`",
                )
        };

        // Diagnostic tags
        let unnecessary = theme.find_highlight_exact("diagnostic.unnecessary");
        let deprecated = theme.find_highlight_exact("diagnostic.deprecated");

        let mut default_vec = Vec::new();
        let mut info_vec = Vec::new();
        let mut hint_vec = Vec::new();
        let mut warning_vec = Vec::new();
        let mut error_vec = Vec::new();
        let mut unnecessary_vec = Vec::new();
        let mut deprecated_vec = Vec::new();

        let push_diagnostic = |vec: &mut Vec<ops::Range<usize>>, range: Range| {
            // If any diagnostic overlaps ranges with the prior diagnostic,
            // merge the two together. Otherwise push a new span.
            match vec.last_mut() {
                Some(existing_range) if range.start <= existing_range.end => {
                    // This branch merges overlapping diagnostics, assuming that the current
                    // diagnostic starts on range.start or later. If this assertion fails,
                    // we will discard some part of `diagnostic`. This implies that
                    // `doc.diagnostics()` is not sorted by `diagnostic.range`.
                    debug_assert!(existing_range.start <= range.start);
                    existing_range.end = range.end.max(existing_range.end)
                }
                _ => vec.push(range.start..range.end),
            }
        };

        for diagnostic in doc.diagnostics() {
            // Separate diagnostics into different Vecs by severity.
            let vec = match diagnostic.severity {
                Some(Severity::Info) => &mut info_vec,
                Some(Severity::Hint) => &mut hint_vec,
                Some(Severity::Warning) => &mut warning_vec,
                Some(Severity::Error) => &mut error_vec,
                _ => &mut default_vec,
            };

            // If the diagnostic has tags and a non-warning/error severity, skip rendering
            // the diagnostic as info/hint/default and only render it as unnecessary/deprecated
            // instead. For warning/error diagnostics, render both the severity highlight and
            // the tag highlight.
            if diagnostic.tags.is_empty()
                || matches!(
                    diagnostic.severity,
                    Some(Severity::Warning | Severity::Error)
                )
            {
                push_diagnostic(vec, diagnostic.range);
            }

            for tag in &diagnostic.tags {
                match tag {
                    DiagnosticTag::Unnecessary => {
                        if unnecessary.is_some() {
                            push_diagnostic(&mut unnecessary_vec, diagnostic.range)
                        }
                    }
                    DiagnosticTag::Deprecated => {
                        if deprecated.is_some() {
                            push_diagnostic(&mut deprecated_vec, diagnostic.range)
                        }
                    }
                }
            }
        }

        overlay_highlights.push(OverlayHighlights::Homogeneous {
            highlight: get_scope_of("diagnostic"),
            ranges: default_vec,
        });
        if let Some(highlight) = unnecessary {
            overlay_highlights.push(OverlayHighlights::Homogeneous {
                highlight,
                ranges: unnecessary_vec,
            });
        }
        if let Some(highlight) = deprecated {
            overlay_highlights.push(OverlayHighlights::Homogeneous {
                highlight,
                ranges: deprecated_vec,
            });
        }
        overlay_highlights.extend([
            OverlayHighlights::Homogeneous {
                highlight: get_scope_of("diagnostic.info"),
                ranges: info_vec,
            },
            OverlayHighlights::Homogeneous {
                highlight: get_scope_of("diagnostic.hint"),
                ranges: hint_vec,
            },
            OverlayHighlights::Homogeneous {
                highlight: get_scope_of("diagnostic.warning"),
                ranges: warning_vec,
            },
            OverlayHighlights::Homogeneous {
                highlight: get_scope_of("diagnostic.error"),
                ranges: error_vec,
            },
        ]);
    }

    pub fn doc_document_highlights(
        doc: &Document,
        view: &View,
        theme: &Theme,
    ) -> Option<OverlayHighlights> {
        let ranges = doc.document_highlights(view.id)?;
        if ranges.is_empty() {
            return None;
        }

        let highlight = theme
            .find_highlight_exact("ui.highlight")
            .or_else(|| theme.find_highlight_exact("ui.selection"))
            .or_else(|| theme.find_highlight_exact("ui.cursor"))?;

        Some(OverlayHighlights::Homogeneous {
            highlight,
            ranges: ranges.to_vec(),
        })
    }

    pub fn doc_document_link_highlights(
        doc: &Document,
        theme: &Theme,
    ) -> Option<OverlayHighlights> {
        let highlight = theme
            .find_highlight_exact("markup.link.url")
            .or_else(|| theme.find_highlight_exact("markup.link"))?;

        if doc.document_links.is_empty() {
            return None;
        }

        let mut ranges: Vec<ops::Range<usize>> = Vec::new();
        for link in &doc.document_links {
            if link.start >= link.end {
                continue;
            }

            match ranges.last_mut() {
                Some(existing_range) if link.start <= existing_range.end => {
                    existing_range.end = existing_range.end.max(link.end);
                }
                _ => ranges.push(link.start..link.end),
            }
        }

        if ranges.is_empty() {
            return None;
        }

        Some(OverlayHighlights::Homogeneous { highlight, ranges })
    }

    /// Get highlight spans for selections in a document view.
    pub fn doc_selection_highlights(
        mode: Mode,
        doc: &Document,
        view: &View,
        theme: &Theme,
        cursor_shape_config: &CursorShapeConfig,
        is_terminal_focused: bool,
    ) -> OverlayHighlights {
        let text = doc.text().slice(..);
        let selection = doc.selection(view.id);
        let primary_idx = selection.primary_index();

        let cursorkind = cursor_shape_config.from_mode(mode);
        let cursor_is_block = cursorkind == CursorKind::Block;

        let selection_scope = theme
            .find_highlight_exact("ui.selection")
            .expect("could not find `ui.selection` scope in the theme!");
        let primary_selection_scope = theme
            .find_highlight_exact("ui.selection.primary")
            .unwrap_or(selection_scope);

        let base_cursor_scope = theme
            .find_highlight_exact("ui.cursor")
            .unwrap_or(selection_scope);
        let base_primary_cursor_scope = theme
            .find_highlight("ui.cursor.primary")
            .unwrap_or(base_cursor_scope);

        let cursor_scope = match mode {
            Mode::Insert => theme.find_highlight_exact("ui.cursor.insert"),
            Mode::Normal
            | Mode::OperatorPending
            | Mode::Visual
            | Mode::VisualLine
            | Mode::VisualBlock => theme.find_highlight_exact("ui.cursor.normal"),
        }
        .unwrap_or(base_cursor_scope);

        let primary_cursor_scope = match mode {
            Mode::Insert => theme.find_highlight_exact("ui.cursor.primary.insert"),
            Mode::Normal
            | Mode::OperatorPending
            | Mode::Visual
            | Mode::VisualLine
            | Mode::VisualBlock => theme.find_highlight_exact("ui.cursor.primary.normal"),
        }
        .unwrap_or(base_primary_cursor_scope);

        let mut spans = Vec::new();
        for (i, range) in selection.iter().enumerate() {
            let selection_is_primary = i == primary_idx;
            let (cursor_scope, selection_scope) = if selection_is_primary {
                (primary_cursor_scope, primary_selection_scope)
            } else {
                (cursor_scope, selection_scope)
            };

            // Special-case: cursor at end of the rope.
            if range.head == range.anchor && range.head == text.len_chars() {
                if !selection_is_primary || (cursor_is_block && is_terminal_focused) {
                    // Bar and underline cursors are drawn by the terminal
                    // BUG: If the editor area loses focus while having a bar or
                    // underline cursor (eg. when a regex prompt has focus) then
                    // the primary cursor will be invisible. This doesn't happen
                    // with block cursors since we manually draw *all* cursors.
                    spans.push((cursor_scope, range.head..range.head + 1));
                }
                continue;
            }

            let range = range.min_width_1(text);
            if range.head > range.anchor {
                // Standard case.
                let cursor_start = prev_grapheme_boundary(text, range.head);
                // non block cursors look like they exclude the cursor
                let selection_end =
                    if selection_is_primary && !cursor_is_block && mode != Mode::Insert {
                        range.head
                    } else {
                        cursor_start
                    };
                spans.push((selection_scope, range.anchor..selection_end));
                // add block cursors
                // skip primary cursor if terminal is unfocused - terminal cursor is used in that case
                if !selection_is_primary || (cursor_is_block && is_terminal_focused) {
                    spans.push((cursor_scope, cursor_start..range.head));
                }
            } else {
                // Reverse case.
                let cursor_end = next_grapheme_boundary(text, range.head);
                // add block cursors
                // skip primary cursor if terminal is unfocused - terminal cursor is used in that case
                if !selection_is_primary || (cursor_is_block && is_terminal_focused) {
                    spans.push((cursor_scope, range.head..cursor_end));
                }
                // non block cursors look like they exclude the cursor
                let selection_start = if selection_is_primary
                    && !cursor_is_block
                    && !(mode == Mode::Insert && cursor_end == range.anchor)
                {
                    range.head
                } else {
                    cursor_end
                };
                spans.push((selection_scope, selection_start..range.anchor));
            }
        }

        OverlayHighlights::Heterogenous { highlights: spans }
    }

    /// Render brace match, etc (meant for the focused view only)
    pub fn highlight_focused_view_elements(
        view: &View,
        doc: &Document,
        theme: &Theme,
    ) -> Option<OverlayHighlights> {
        // Highlight matching braces
        let syntax = doc.syntax()?;
        let highlight = theme.find_highlight_exact("ui.cursor.match")?;
        let text = doc.text().slice(..);
        let pos = doc.selection(view.id).primary().cursor(text);
        let pos = helix_core::match_brackets::find_matching_bracket(syntax, text, pos)?;
        Some(OverlayHighlights::single(highlight, pos..pos + 1))
    }

    pub fn tabstop_highlights(doc: &Document, theme: &Theme) -> Option<OverlayHighlights> {
        let snippet = doc.active_snippet.as_ref()?;
        let highlight = theme.find_highlight_exact("tabstop")?;
        let mut ranges = Vec::new();
        for tabstop in snippet.tabstops() {
            ranges.extend(tabstop.ranges.iter().map(|range| range.start..range.end));
        }
        Some(OverlayHighlights::Homogeneous { highlight, ranges })
    }

    /// The `bufferline` setting: one label per open buffer, the one of the
    /// current window marked, a changed one with `[+]`.
    pub fn render_bufferline(editor: &Editor, viewport: Rect, surface: &mut Surface) {
        surface.clear_with(
            viewport,
            editor
                .theme
                .try_get("ui.bufferline.background")
                .unwrap_or_else(|| editor.theme.get("ui.statusline")),
        );

        let bufferline_active = editor
            .theme
            .try_get("ui.bufferline.active")
            .unwrap_or_else(|| editor.theme.get("ui.statusline.active"));

        let bufferline_inactive = editor
            .theme
            .try_get("ui.bufferline")
            .unwrap_or_else(|| editor.theme.get("ui.statusline.inactive"));

        let mut x = viewport.x;
        let current_doc = view!(editor).doc;

        for doc in editor.documents() {
            let fname = doc
                .path()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("[No Name]");

            let style = if current_doc == doc.id() {
                bufferline_active
            } else {
                bufferline_inactive
            };

            let text = format!(" {}{} ", fname, if doc.is_modified() { "[+]" } else { "" });
            let used_width = x.saturating_sub(viewport.x);
            let rem_width = surface.area.width.saturating_sub(used_width);

            x = surface
                .set_stringn(x, viewport.y, &text, rem_width as usize, style)
                .0;

            if x >= surface.area.right() {
                break;
            }
        }
    }

    /// One label per page, named for its current window. A change in any
    /// window of the page marks the label, including on inactive pages.
    pub fn render_tabline(editor: &Editor, viewport: Rect, surface: &mut Surface) {
        surface.clear_with(
            viewport,
            editor
                .theme
                .try_get("ui.bufferline.background")
                .unwrap_or_else(|| editor.theme.get("ui.statusline")),
        );

        let bufferline_active = editor
            .theme
            .try_get("ui.bufferline.active")
            .unwrap_or_else(|| {
                editor
                    .theme
                    .get("ui.statusline")
                    .add_modifier(Modifier::BOLD)
            });

        let bufferline_inactive = editor
            .theme
            .try_get("ui.bufferline")
            .unwrap_or_else(|| editor.theme.get("ui.statusline.inactive"));

        let mut x = viewport.x;
        for page in 0..editor.tree.tab_count() {
            let view = editor.tree.get(editor.tree.tab_focus(page));
            let doc = &editor.documents[&view.doc];
            let modified = editor
                .tree
                .tab_windows(page)
                .any(|(_, v)| editor.documents[&v.doc].is_modified());
            let fname = doc
                .path()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("[No Name]");

            let style = if page == editor.tree.tab_index() {
                bufferline_active
            } else {
                bufferline_inactive
            };

            let count = editor.tree.tab_windows(page).count();
            let count = if count > 1 {
                count.to_string()
            } else {
                String::new()
            };
            let mark = if modified { "+" } else { "" };
            let gap = if count.is_empty() && !modified {
                ""
            } else {
                " "
            };
            let text = format!(" {count}{mark}{gap}{fname} ");
            let used_width = x.saturating_sub(viewport.x);
            let rem_width = surface.area.width.saturating_sub(used_width);

            x = surface
                .set_stringn(x, viewport.y, &text, rem_width as usize, style)
                .0;

            if x >= surface.area.right() {
                break;
            }
        }
    }

    pub fn render_gutter<'d>(
        editor: &'d Editor,
        doc: &'d Document,
        view: &View,
        viewport: Rect,
        theme: &Theme,
        is_focused: bool,
        decoration_manager: &mut DecorationManager<'d>,
    ) {
        let text = doc.text().slice(..);
        let cursors: Rc<[_]> = doc
            .selection(view.id)
            .iter()
            .map(|range| range.cursor_line(text))
            .collect();

        let mut offset = 0;

        let gutter_style = theme.get("ui.gutter");
        let gutter_selected_style = theme.get("ui.gutter.selected");
        let gutter_style_virtual = theme.get("ui.gutter.virtual");
        let gutter_selected_style_virtual = theme.get("ui.gutter.selected.virtual");

        for gutter_type in view.gutters() {
            let mut gutter = gutter_type.style(editor, doc, view, theme, is_focused);
            let width = gutter_type.width(view, doc);
            // avoid lots of small allocations by reusing a text buffer for each line
            let mut text = String::with_capacity(width);
            let cursors = cursors.clone();
            let gutter_decoration = move |renderer: &mut TextRenderer, pos: LinePos| {
                // TODO handle softwrap in gutters
                let selected = cursors.contains(&pos.doc_line);
                let x = viewport.x + offset;
                let y = pos.visual_line;

                let gutter_style = match (selected, pos.first_visual_line) {
                    (false, true) => gutter_style,
                    (true, true) => gutter_selected_style,
                    (false, false) => gutter_style_virtual,
                    (true, false) => gutter_selected_style_virtual,
                };

                if let Some(style) =
                    gutter(pos.doc_line, selected, pos.first_visual_line, &mut text)
                {
                    renderer.set_stringn(x, y, &text, width, gutter_style.patch(style));
                } else {
                    renderer.set_style(
                        Rect {
                            x,
                            y,
                            width: width as u16,
                            height: 1,
                        },
                        gutter_style,
                    );
                }
                text.clear();
            };
            decoration_manager.add_decoration(gutter_decoration);

            offset += width as u16;
        }
    }

    pub fn render_diagnostics(
        doc: &Document,
        view: &View,
        viewport: Rect,
        surface: &mut Surface,
        theme: &Theme,
    ) {
        use helix_core::diagnostic::Severity;
        use tui::{
            layout::Alignment,
            text::Text,
            widgets::{Paragraph, Widget, Wrap},
        };

        let cursor = doc
            .selection(view.id)
            .primary()
            .cursor(doc.text().slice(..));

        let diagnostics = doc.diagnostics().iter().filter(|diagnostic| {
            diagnostic.range.start <= cursor && diagnostic.range.end >= cursor
        });

        let warning = theme.get("warning");
        let error = theme.get("error");
        let info = theme.get("info");
        let hint = theme.get("hint");

        let mut lines = Vec::new();
        let background_style = theme.get("ui.background");
        for diagnostic in diagnostics {
            let style = Style::reset()
                .patch(background_style)
                .patch(match diagnostic.severity {
                    Some(Severity::Error) => error,
                    Some(Severity::Warning) | None => warning,
                    Some(Severity::Info) => info,
                    Some(Severity::Hint) => hint,
                });
            let text = Text::styled(&diagnostic.message, style);
            lines.extend(text.lines);
            let code = diagnostic.code.as_ref().map(|x| match x {
                NumberOrString::Number(n) => format!("({n})"),
                NumberOrString::String(s) => format!("({s})"),
            });
            if let Some(code) = code {
                let span = Span::styled(code, style);
                lines.push(span.into());
            }
        }

        let text = Text::from(lines);
        let paragraph = Paragraph::new(&text)
            .alignment(Alignment::Right)
            .wrap(Wrap { trim: true });
        let width = 100.min(viewport.width);
        let height = 15.min(viewport.height);
        paragraph.render(
            Rect::new(viewport.right() - width, viewport.y + 1, width, height),
            surface,
        );
    }

    /// Apply the highlighting on the lines where a cursor is active
    pub fn cursorline(doc: &Document, view: &View, theme: &Theme) -> impl Decoration {
        let text = doc.text().slice(..);
        // TODO only highlight the visual line that contains the cursor instead of the full visual line
        let primary_line = doc.selection(view.id).primary().cursor_line(text);

        // The secondary_lines do contain the primary_line, it doesn't matter
        // as the else-if clause in the loop later won't test for the
        // secondary_lines if primary_line == line.
        // It's used inside a loop so the collect isn't needless:
        // https://github.com/rust-lang/rust-clippy/issues/6164
        #[allow(clippy::needless_collect)]
        let secondary_lines: Vec<_> = doc
            .selection(view.id)
            .iter()
            .map(|range| range.cursor_line(text))
            .collect();

        let primary_style = theme.get("ui.cursorline.primary");
        let secondary_style = theme.get("ui.cursorline.secondary");
        let viewport = view.area;

        move |renderer: &mut TextRenderer, pos: LinePos| {
            let area = Rect::new(viewport.x, pos.visual_line, viewport.width, 1);
            if primary_line == pos.doc_line {
                renderer.set_style(area, primary_style);
            } else if secondary_lines.binary_search(&pos.doc_line).is_ok() {
                renderer.set_style(area, secondary_style);
            }
        }
    }

    /// Apply the highlighting on the columns where a cursor is active
    pub fn highlight_cursorcolumn(
        doc: &Document,
        view: &View,
        surface: &mut Surface,
        theme: &Theme,
        viewport: Rect,
        text_annotations: &TextAnnotations,
    ) {
        let text = doc.text().slice(..);

        // Manual fallback behaviour:
        // ui.cursorcolumn.{p/s} -> ui.cursorcolumn -> ui.cursorline.{p/s}
        let primary_style = theme
            .try_get_exact("ui.cursorcolumn.primary")
            .or_else(|| theme.try_get_exact("ui.cursorcolumn"))
            .unwrap_or_else(|| theme.get("ui.cursorline.primary"));
        let secondary_style = theme
            .try_get_exact("ui.cursorcolumn.secondary")
            .or_else(|| theme.try_get_exact("ui.cursorcolumn"))
            .unwrap_or_else(|| theme.get("ui.cursorline.secondary"));

        let inner_area = view.inner_area(doc);

        let selection = doc.selection(view.id);
        let view_offset = doc.view_offset(view.id);
        let primary = selection.primary();
        let text_format = doc.text_format(viewport.width, None);
        for range in selection.iter() {
            let is_primary = primary == *range;
            let cursor = range.cursor(text);

            let Position { col, .. } =
                visual_offset_from_block(text, cursor, cursor, &text_format, text_annotations).0;

            // if the cursor is horizontally in the view
            if col >= view_offset.horizontal_offset
                && inner_area.width > (col - view_offset.horizontal_offset) as u16
            {
                let area = Rect::new(
                    inner_area.x + (col - view_offset.horizontal_offset) as u16,
                    view.area.y,
                    1,
                    view.area.height,
                );
                if is_primary {
                    surface.set_style(area, primary_style)
                } else {
                    surface.set_style(area, secondary_style)
                }
            }
        }
    }

    /// Hands one input of the typeahead queue to whatever takes it: a Helix
    /// command that waits for its next key, the completion popup, or the vim
    /// engine.
    fn handle_input(&mut self, cx: &mut commands::Context, input: Input) {
        let typed = match input {
            Input::Key(key) => Some(key),
            Input::Text(_) => None,
        };
        let waited_for =
            typed.is_some_and(|key| self.on_next_key(OnKeyCallbackKind::PseudoPending, cx, key));

        if !waited_for {
            let mut consumed = false;
            if let (Mode::Insert, Some(key)) = (cx.editor.mode(), typed) {
                // a key read after `CTRL-V` or `CTRL-K` is no key of the popup
                consumed = (!self.vim.reads_specially()
                    && (self.completion_takes(cx, key) || snippet_takes(cx, key)))
                    || (!self.vim.is_insert_command(key)
                        && self.on_next_key(OnKeyCallbackKind::Fallback, cx, key));
            }
            if !consumed {
                self.vim.handle(cx, input);
                if self.completion.is_some() && self.vim.completes() {
                    // a completion begun with a key takes the place of the
                    // automatic popup
                    self.clear_completion(cx.editor);
                }
            }
        }

        self.on_next_key = cx.on_next_key_callback.take();
        match (&self.on_next_key, typed) {
            (Some((_, OnKeyCallbackKind::PseudoPending)), Some(key)) => {
                self.pseudo_pending.push(key)
            }
            _ => self.pseudo_pending.clear(),
        }
    }

    /// The vim engine, whose typeahead queue every key goes through.
    pub fn vim(&mut self) -> &mut vim::Engine {
        &mut self.vim
    }

    /// Handles one input that the typeahead queue handed out.
    pub fn handle_input_event(
        &mut self,
        input: Input,
        context: &mut crate::compositor::Context,
    ) -> EventResult {
        self.with_commands(context, |view, cx| view.handle_input(cx, input))
    }

    /// Has the vim engine run the Inherited command an Ex line asked for
    /// by its name.
    pub fn inherited(
        &mut self,
        name: &'static str,
        context: &mut crate::compositor::Context,
    ) -> EventResult {
        self.with_commands(context, |view, cx| {
            view.vim.inherited(cx, name);
            // the command may wait for its next key, as a jump label does
            if let Some(waits) = cx.on_next_key_callback.take() {
                view.on_next_key = Some(waits);
                view.pseudo_pending.clear();
            }
        })
    }

    /// The keys of a `:normal` are next: if Insert mode is on, they are
    /// typed in Normal mode all the same.
    pub fn normal_begins(&mut self, context: &mut crate::compositor::Context) -> EventResult {
        self.with_commands(context, |view, cx| view.vim.leave_insert_for_keys(cx))
    }

    /// The keys of a `:normal` are over: if it was the command typed after
    /// Insert-mode `CTRL-O`, Insert mode goes on.
    pub fn normal_ended(&mut self, context: &mut crate::compositor::Context) -> EventResult {
        // Ending :normal is not another command. In particular it must
        // not clear an error that the scripted keys just reported.
        if !self.vim.insert_waits_for_keys() {
            return EventResult::Ignored(None);
        }
        let status = context.editor.status_msg.take();
        let result = self.with_commands(context, |view, cx| view.vim.restart_insert(cx));
        if context.editor.status_msg.is_none() {
            context.editor.status_msg = status;
        }
        result
    }

    /// Hands the vim engine the line one of its commands read on the
    /// command line; `None` if the line was given up.
    pub fn line_read(
        &mut self,
        line: Option<String>,
        context: &mut crate::compositor::Context,
    ) -> EventResult {
        self.with_commands(context, |view, cx| view.vim.line_read(cx, line))
    }

    /// Opens the cmdline window for the command line that was being typed:
    /// `line`, with its cursor at the byte `cursor`.
    pub fn open_cmdwin(
        &mut self,
        kind: char,
        line: String,
        cursor: usize,
        context: &mut crate::compositor::Context,
    ) -> EventResult {
        self.with_commands(context, |view, cx| {
            view.vim.cmdwin_from_line(cx, kind, line, cursor)
        })
    }

    /// Runs `run` as the handling of one input: with a context for
    /// commands, and with what follows every input after it.
    fn with_commands(
        &mut self,
        context: &mut crate::compositor::Context,
        run: impl FnOnce(&mut Self, &mut commands::Context),
    ) -> EventResult {
        let mut cx = commands::Context {
            editor: context.editor,
            count: None,
            register: None,
            callback: Vec::new(),
            on_next_key_callback: None,
            jobs: context.jobs,
        };

        cx.editor.reset_idle_timer();

        // clear status
        cx.editor.status_msg = None;

        run(self, &mut cx);
        self.show_pending_keys(cx.editor);

        // appease borrowck
        let callbacks = take(&mut cx.callback);

        // if the command consumed the last view, skip the render.
        // on the next loop cycle the Application will then terminate.
        if cx.editor.should_close() {
            return EventResult::Ignored(None);
        }

        let replaying = self.vim.replay_waits();
        let scrolloff = cx.editor.options.scrolloff();
        let mode = cx.editor.mode();
        let (view, doc) = current!(cx.editor);

        // what the engine replays is one command: the window follows
        // the cursor when the replay is over
        if !replaying {
            view.ensure_cursor_in_view(doc, scrolloff);
        }

        // Store a history state if not in insert mode. This also takes care of
        // committing changes when leaving insert mode.
        if mode != Mode::Insert {
            doc.append_changes_to_history(view);
        }
        let callback = if callbacks.is_empty() {
            None
        } else {
            let callback: crate::compositor::Callback = Box::new(move |compositor, cx| {
                for callback in callbacks {
                    callback(compositor, cx)
                }
            });
            Some(callback)
        };

        EventResult::Consumed(callback)
    }

    /// Lets the automatic popup of completions take `key` if it is one of
    /// its keys. Returns whether it was.
    ///
    /// The popup never changes what another key does: `CTRL-N` and `CTRL-P`
    /// move in it and put the completion they go to in the text, `CTRL-Y`
    /// accepts that completion and `CTRL-E` puts back what was typed; both
    /// take the popup away. Any other key leaves the completion that is in
    /// the text there, as it does in an Insert completion of the Oracle,
    /// and is then the key it is with no popup.
    fn completion_takes(&mut self, cx: &mut commands::Context, key: KeyEvent) -> bool {
        let Some(completion) = &mut self.completion else {
            return false;
        };
        if self.vim.completes() {
            // a completion begun with a key has the keys
            self.clear_completion(cx.editor);
            return false;
        }
        let selected = completion.has_selection();
        let moves = key == crate::ctrl!('n') || key == crate::ctrl!('p');
        let cancels = key == crate::ctrl!('e');
        let accepts = key == crate::ctrl!('y');
        if !(moves || cancels || accepts || selected) {
            return false;
        }
        let mut compositor_cx = Context {
            editor: cx.editor,
            jobs: cx.jobs,
            scroll: None,
        };
        if moves {
            if !selected {
                self.completion_typed = Some(line_in_front(compositor_cx.editor));
            }
            completion.handle_event(&Event::Key(key), &mut compositor_cx);
            return true;
        }
        let event = if cancels || !selected {
            // nothing is put in the text
            Event::Key(crate::ctrl!('c'))
        } else {
            Event::Key(key!(Enter))
        };
        completion.handle_event(&event, &mut compositor_cx);
        let typed = self.completion_typed.take();
        let placeholder = self.clear_completion(cx.editor);
        if selected && !cancels {
            // what the completion took the place of gives way to it in what
            // the dot command repeats
            let (line, text, cursor) = line_in_front(cx.editor);
            if let Some((_, old, was)) = typed.filter(|typed| typed.0 == line) {
                let old: Vec<char> = old.chars().collect();
                let new: Vec<char> = text.chars().collect();
                let common = old[..was]
                    .iter()
                    .zip(&new[..cursor])
                    .take_while(|(a, b)| a == b)
                    .count();
                if old[was..] == new[cursor..] {
                    let old: String = old[common..was].iter().collect();
                    let new: String = new[common..cursor].iter().collect();
                    self.vim.popup_completed(cx, &old, &new);
                }
            }
        }
        if let Some(callback) = placeholder {
            // the key typed over the placeholder of a snippet
            if cancels || accepts {
                cx.on_next_key_callback = Some((callback, OnKeyCallbackKind::Fallback));
            } else {
                self.on_next_key = Some((callback, OnKeyCallbackKind::Fallback));
            }
        }
        cancels || accepts
    }

    /// Shows the count and keys of the command being typed.
    pub fn show_pending_keys(&self, editor: &mut Editor) {
        let mut pending = self.vim.pending_keys();
        for key in &self.pseudo_pending {
            pending.push_str(&key.key_sequence_format());
        }
        editor.pending_keys = pending;
        editor.pending_register = self.vim.pending_register();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_completion(
        &mut self,
        editor: &mut Editor,
        items: Vec<CompletionItem>,
        trigger_offset: usize,
        size: Rect,
    ) -> Option<Rect> {
        let mut completion = Completion::new(editor, items, trigger_offset);

        if completion.is_empty() {
            // skip if we got no completion results
            return None;
        }

        let area = completion.area(size, editor);
        editor.last_completion = Some(CompleteAction::Triggered);

        // TODO : propagate required size on resize to completion too
        self.completion = Some(completion);
        Some(area)
    }

    pub fn clear_completion(&mut self, editor: &mut Editor) -> Option<OnKeyCallback> {
        self.completion = None;
        self.completion_typed = None;
        let mut on_next_key: Option<OnKeyCallback> = None;
        editor.handlers.completions.request_controller.restart();
        editor.handlers.completions.active_completions.clear();
        if let Some(last_completion) = editor.last_completion.take() {
            match last_completion {
                CompleteAction::Triggered => (),
                CompleteAction::Applied { placeholder, .. } => {
                    on_next_key = placeholder.then(over_placeholder)
                }
                CompleteAction::Selected { savepoint } => {
                    let (view, doc) = current!(editor);
                    doc.restore(view, &savepoint, false);
                }
            }
        }
        on_next_key
    }

    fn focus_view(&mut self, editor: &mut Editor, view_id: ViewId) {
        // Clear the completion first: `focus` commits the old view's changes, which
        // invalidates the completion's savepoint.
        if editor.tree.focus != view_id {
            self.clear_completion(editor);
        }
        editor.focus(view_id);
    }

    pub fn handle_idle_timeout(&mut self, cx: &mut commands::Context) -> EventResult {
        commands::compute_inlay_hints_for_all_views(cx.editor, cx.jobs);

        EventResult::Ignored(None)
    }
}

/// Whether the focused doc's workspace is in restricted mode and running `trust` would
/// change something visible at the workspace level.
fn workspace_trust_indicator_visible(editor: &Editor) -> bool {
    let (_, doc) = helix_view::current_ref!(editor);
    editor
        .workspace_trust
        .restricted_for_doc(doc.workspace_root(), doc.servers_to_load())
}

impl EditorView {
    /// must be called whenever the editor processed input that
    /// is not a `KeyEvent`. In these cases any pending keys/on next
    /// key callbacks must be canceled.
    fn handle_non_key_input(&mut self, cxt: &mut commands::Context) {
        cxt.editor.status_msg = None;
        cxt.editor.reset_idle_timer();
        // dismiss any pending keys: a key that no command reads acts as "dismiss"
        let null_key_event = KeyEvent {
            code: KeyCode::Null,
            modifiers: KeyModifiers::empty(),
        };
        if let Some((on_next_key, _)) = self.on_next_key.take() {
            on_next_key(cxt, null_key_event);
        }
        self.vim.cancel(cxt.editor);
        self.pseudo_pending.clear();
        self.show_pending_keys(cxt.editor);
    }

    /// What `event` is of a chord, if anything: a mouse button going down
    /// with CTRL or Shift held or after a key that begins a command, or
    /// that button coming up again.
    fn click_of(&mut self, event: &MouseEvent, editor: &Editor) -> Option<Click> {
        use vim::misc::Chord;
        let button = match event.kind {
            MouseEventKind::Down(button) => button,
            MouseEventKind::Up(button) if self.chord_button == Some(button) => {
                self.chord_button = None;
                return Some(Click::Release);
            }
            _ => return None,
        };
        self.chord_button = None;
        if self.on_next_key.is_some() {
            return None;
        }
        let typed = self.vim.typed();
        let chord = Chord::of(
            button,
            event.modifiers == KeyModifiers::CONTROL,
            event.modifiers == KeyModifiers::SHIFT,
            typed.prefix,
        )?;
        // in Insert mode only `<S-LeftMouse>` is done
        if editor.mode() == Mode::Insert && chord != Chord::Extend {
            return None;
        }
        let at = editor.tree.views().find_map(|(view, _focus)| {
            view.pos_at_screen_coords(&editor.documents[&view.doc], event.row, event.column, true)
                .map(|pos| (pos, view.id))
        });
        // a chord that is done where nothing was clicked is done nowhere
        let (pos, window) = match at {
            None if chord.at_click() => return None,
            None => (0, editor.tree.focus),
            Some(at) => at,
        };
        self.chord_button = Some(button);
        Some(Click::Chord {
            chord,
            typed,
            pos,
            window,
        })
    }

    fn handle_mouse_event(
        &mut self,
        event: &MouseEvent,
        cxt: &mut commands::Context,
    ) -> EventResult {
        if event.kind != MouseEventKind::Moved {
            self.handle_non_key_input(cxt)
        }
        if matches!(
            event.kind,
            MouseEventKind::Down(MouseButton::Left)
                | MouseEventKind::Up(MouseButton::Right | MouseButton::Middle)
        ) {
            self.clear_completion(cxt.editor);
        }

        let config = cxt.editor.config();
        let MouseEvent {
            kind,
            row,
            column,
            modifiers,
            ..
        } = *event;

        let pos_and_view = |editor: &Editor, row, column, ignore_virtual_text| {
            editor.tree.views().find_map(|(view, _focus)| {
                view.pos_at_screen_coords(
                    &editor.documents[&view.doc],
                    row,
                    column,
                    ignore_virtual_text,
                )
                .map(|pos| (pos, view.id))
            })
        };

        let gutter_coords_and_view = |editor: &Editor, row, column| {
            editor.tree.views().find_map(|(view, _focus)| {
                view.gutter_coords_at_screen_coords(row, column)
                    .map(|coords| (coords, view.id))
            })
        };

        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((pos, view_id)) = pos_and_view(cxt.editor, row, column, true) {
                    self.vim.mouse_down(cxt);
                    let editor = &mut cxt.editor;
                    self.focus_view(editor, view_id);
                    self.vim.mouse_cursor(editor, pos);
                    editor.ensure_cursor_in_view(view_id);

                    return EventResult::Consumed(None);
                }

                if let Some((coords, view_id)) = gutter_coords_and_view(cxt.editor, row, column) {
                    self.focus_view(cxt.editor, view_id);

                    let (view, doc) = current!(cxt.editor);

                    let Some(path) = doc.path().map(ToOwned::to_owned) else {
                        return EventResult::Ignored(None);
                    };

                    if let Some(char_idx) =
                        view.pos_at_visual_coords(doc, coords.row as u16, coords.col as u16, true)
                    {
                        let line = doc.text().char_to_line(char_idx);
                        commands::dap_toggle_breakpoint_impl(cxt, path, line);
                        return EventResult::Consumed(None);
                    }
                }

                EventResult::Ignored(None)
            }

            MouseEventKind::Drag(MouseButton::Left) => {
                let (view, doc) = current!(cxt.editor);

                let pos = match view.pos_at_screen_coords(doc, row, column, true) {
                    Some(pos) => pos,
                    None => return EventResult::Ignored(None),
                };

                let view_id = view.id;
                self.vim.mouse_drag(cxt, pos);
                cxt.editor.ensure_cursor_in_view(view_id);
                EventResult::Consumed(None)
            }

            MouseEventKind::ScrollUp
            | MouseEventKind::ScrollDown
            | MouseEventKind::ScrollLeft
            | MouseEventKind::ScrollRight => {
                let wheel = match event.kind {
                    MouseEventKind::ScrollUp => vim::misc::Wheel::Up,
                    MouseEventKind::ScrollDown => vim::misc::Wheel::Down,
                    MouseEventKind::ScrollLeft => vim::misc::Wheel::Left,
                    _ => vim::misc::Wheel::Right,
                };
                let Some((_, view_id)) = pos_and_view(cxt.editor, row, column, false) else {
                    return EventResult::Ignored(None);
                };
                let page = modifiers.contains(KeyModifiers::SHIFT);
                let lines = config.scroll_lines.unsigned_abs();
                self.vim.wheel(cxt, view_id, wheel, page, lines);

                EventResult::Consumed(None)
            }

            MouseEventKind::Up(MouseButton::Left) => {
                if !config.middle_click_paste {
                    return EventResult::Ignored(None);
                }

                let (view, doc) = current!(cxt.editor);

                let should_yank = match cxt.editor.mouse_down_range.take() {
                    Some(down_range) => doc.selection(view.id).primary() != down_range,
                    None => {
                        // This should not happen under normal cases. We fall back to the original
                        // behavior of yanking on non-single-char selections.
                        doc.selection(view.id)
                            .primary()
                            .slice(doc.text().slice(..))
                            .len_chars()
                            > 1
                    }
                };

                if should_yank {
                    commands::yank_main_selection_to_register(
                        cxt.editor,
                        config.mouse_yank_register,
                    );
                    EventResult::Consumed(None)
                } else {
                    EventResult::Ignored(None)
                }
            }

            MouseEventKind::Up(MouseButton::Right) => {
                if let Some((pos, view_id)) = gutter_coords_and_view(cxt.editor, row, column) {
                    self.focus_view(cxt.editor, view_id);

                    if let Some((pos, _)) = pos_and_view(cxt.editor, row, column, true) {
                        doc_mut!(cxt.editor).set_selection(view_id, Selection::point(pos));
                    } else {
                        let (view, doc) = current!(cxt.editor);

                        if let Some(pos) = view.pos_at_visual_coords(doc, pos.row as u16, 0, true) {
                            doc.set_selection(view_id, Selection::point(pos));
                            match modifiers {
                                KeyModifiers::ALT => {
                                    commands::MappableCommand::dap_edit_log.execute(cxt)
                                }
                                _ => commands::MappableCommand::dap_edit_condition.execute(cxt),
                            };
                        }
                    }

                    cxt.editor.ensure_cursor_in_view(view_id);
                    return EventResult::Consumed(None);
                }
                EventResult::Ignored(None)
            }

            MouseEventKind::Up(MouseButton::Middle) => {
                let editor = &mut cxt.editor;
                if !config.middle_click_paste {
                    return EventResult::Ignored(None);
                }

                if let Some((pos, view_id)) = pos_and_view(editor, row, column, true) {
                    self.vim.mouse_down(cxt);
                    self.focus_view(cxt.editor, view_id);
                    if cxt.editor.mode() != Mode::Insert {
                        self.vim.middle_click(cxt, pos, config.mouse_yank_register);
                        return EventResult::Consumed(None);
                    }
                    let doc = doc_mut!(cxt.editor, &view!(cxt.editor, view_id).doc);
                    doc.set_selection(view_id, Selection::point(pos));

                    commands::paste(
                        cxt.editor,
                        config.mouse_yank_register,
                        commands::Paste::Before,
                        cxt.count(),
                    );

                    return EventResult::Consumed(None);
                }

                EventResult::Ignored(None)
            }

            _ => EventResult::Ignored(None),
        }
    }
    fn on_next_key(
        &mut self,
        kind: OnKeyCallbackKind,
        ctx: &mut commands::Context,
        event: KeyEvent,
    ) -> bool {
        if let Some((on_next_key, kind_)) = self.on_next_key.take() {
            if kind == kind_ {
                on_next_key(ctx, event);
                true
            } else {
                self.on_next_key = Some((on_next_key, kind_));
                false
            }
        } else {
            false
        }
    }
}

impl Component for EditorView {
    fn handle_event(
        &mut self,
        event: &Event,
        context: &mut crate::compositor::Context,
    ) -> EventResult {
        let mut cx = commands::Context {
            editor: context.editor,
            count: None,
            register: None,
            callback: Vec::new(),
            on_next_key_callback: None,
            jobs: context.jobs,
        };

        match event {
            Event::Paste(contents) => {
                self.handle_non_key_input(&mut cx);
                cx.count = cx.editor.count;
                commands::paste_bracketed_value(&mut cx, contents.clone());
                cx.editor.count = None;

                let scrolloff = cx.editor.options.scrolloff();
                let mode = cx.editor.mode();
                let (view, doc) = current!(cx.editor);
                view.ensure_cursor_in_view(doc, scrolloff);

                // Store a history state if not in insert mode. Otherwise wait till we exit insert
                // to include any edits to the paste in the history state.
                if mode != Mode::Insert {
                    doc.append_changes_to_history(view);
                }

                EventResult::Consumed(None)
            }
            Event::Resize(_width, _height) => {
                // Ignore this event, we handle resizing just before rendering to screen.
                // Handling it here but not re-rendering will cause flashing
                EventResult::Consumed(None)
            }
            Event::Key(mut key) => {
                vim::keys::canonicalize(&mut key);
                self.handle_input_event(Input::Key(key), context)
            }

            Event::Mouse(event) => match self.click_of(event, cx.editor) {
                Some(Click::Chord {
                    chord,
                    typed,
                    pos,
                    window,
                }) => self.with_commands(context, |view, cx| {
                    view.handle_non_key_input(cx);
                    view.clear_completion(cx.editor);
                    if chord.at_click() {
                        view.focus_view(cx.editor, window);
                    }
                    let register = cx.editor.config().mouse_yank_register;
                    view.vim.chord(cx, chord, pos, typed, register);
                }),
                Some(Click::Release) => EventResult::Consumed(None),
                None => self.handle_mouse_event(event, &mut cx),
            },
            Event::IdleTimeout => self.handle_idle_timeout(&mut cx),
            Event::FocusGained => {
                self.terminal_focused = true;
                EventResult::Consumed(None)
            }
            Event::FocusLost => {
                if context.editor.config().auto_save.focus_lost {
                    let options = commands::WriteAllOptions {
                        force: false,
                        write_scratch: false,
                        skip_readonly: false,
                        auto_format: false,
                        code_actions: false,
                    };
                    if let Err(e) = commands::typed::write_all_impl(context, options) {
                        context.editor.set_error(format!("{}", e));
                    }
                }
                self.terminal_focused = false;
                EventResult::Consumed(None)
            }
        }
    }

    /// The mappings of the mode the engine is in apply, unless a command
    /// inherited from Helix waits for its next key.
    fn typeahead_focus(&self, editor: &Editor) -> Option<vim::Focus> {
        let waited_for = matches!(
            self.on_next_key,
            Some((_, OnKeyCallbackKind::PseudoPending))
        );
        Some(if waited_for {
            vim::Focus::default()
        } else {
            self.vim.focus(editor)
        })
    }

    fn render(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        // clear with background color
        surface.set_style(area, cx.editor.theme.get("ui.background"));
        let config = cx.editor.config();

        let show_tabline = cx.editor.show_tabline();
        let editor_area = area.clip_bottom(1);

        // if the terminal size suddenly changed, we need to trigger a resize
        cx.editor.resize(editor_area);
        // what is drawn are the folds of the text as it is now
        cx.editor.sync_folds();

        if cx.editor.show_tab_pages() {
            Self::render_tabline(cx.editor, area.with_height(1), surface);
        } else if show_tabline {
            Self::render_bufferline(cx.editor, area.with_height(1), surface);
        }

        for (view, is_focused) in cx.editor.tree.views() {
            let doc = cx.editor.document(view.doc).unwrap();
            self.render_view(cx.editor, doc, view, area, surface, is_focused);
        }
        if cx.editor.global_status_line() {
            self.render_global_status_line(cx.editor, surface);
        }

        if config.auto_info {
            if let Some(mut info) = cx.editor.autoinfo.take() {
                info.render(area, surface, cx);
                cx.editor.autoinfo = Some(info)
            }
        }

        let key_width = 15u16; // for the indicators at the right
        let mut status_msg_width = 0;

        // render status msg
        if let Some((status_msg, severity)) = &cx.editor.status_msg {
            status_msg_width = status_msg
                .lines()
                .next_back()
                .map_or(0, UnicodeWidthStr::width);
            use helix_view::editor::Severity;
            let style = if *severity == Severity::Error {
                cx.editor.theme.get("error")
            } else {
                cx.editor.theme.get("ui.text")
            };

            // Listings such as :tabs occupy as many command rows as they need.
            let multiline = status_msg.contains('\n');
            for (y, line) in (area.top()..area.bottom())
                .rev()
                .zip(status_msg.lines().rev())
            {
                if multiline {
                    surface.clear_with(
                        Rect::new(area.x, y, area.width, 1),
                        cx.editor.theme.get("ui.background"),
                    );
                }
                surface.set_string(area.x, y, line, style);
            }
        }

        if area.width.saturating_sub(status_msg_width as u16) > key_width {
            let style = cx.editor.theme.get("ui.text");
            // as the Oracle says it: `recording @q`
            let recording = cx
                .editor
                .macro_recording
                .as_ref()
                .map(|(register, _)| format!("recording @{register}"));
            let macro_width = recording.as_deref().map_or(0, |shown| shown.width() as u16);
            let restricted = workspace_trust_indicator_visible(cx.editor);
            let gap = u16::from(macro_width > 0);
            if restricted {
                let style = style
                    .fg(helix_view::graphics::Color::Yellow)
                    .add_modifier(Modifier::BOLD);
                surface.set_string(
                    area.x
                        .saturating_add(area.width.saturating_sub(3 + gap + macro_width)),
                    area.y + area.height.saturating_sub(1),
                    "[⚠]",
                    style,
                );
            }
            if let Some(recording) = recording {
                let style = style
                    .fg(helix_view::graphics::Color::Yellow)
                    .add_modifier(Modifier::BOLD);
                surface.set_string(
                    area.x + area.width.saturating_sub(macro_width),
                    area.y + area.height.saturating_sub(1),
                    &recording,
                    style,
                );
            }
        }

        if let Some(completion) = self.completion.as_mut() {
            completion.render(area, surface, cx);
        }
    }

    fn cursor(&self, _area: Rect, editor: &Editor) -> (Option<Position>, CursorKind) {
        match editor.cursor() {
            // all block cursors are drawn manually
            (pos, CursorKind::Block) => {
                if self.terminal_focused {
                    (pos, CursorKind::Hidden)
                } else {
                    // use terminal cursor when terminal loses focus
                    (pos, CursorKind::Underline)
                }
            }
            cursor => cursor,
        }
    }
}

/// What the next key does with the placeholder of a snippet the cursor
/// was put in: a character typed there takes its place.
fn over_placeholder() -> OnKeyCallback {
    Box::new(|cx, key| {
        if let Some(c) = key.unmodified_char() {
            let (view, doc) = current!(cx.editor);
            if let Some(snippet) = &doc.active_snippet {
                doc.apply(&snippet.delete_placeholder(doc.text()), view.id);
            }
            commands::insert::insert_char(cx, c);
        }
    })
}

/// Lets the snippet a completion put in the text take `key`: `<Tab>` goes
/// to its next placeholder and `<S-Tab>` to the one before. Returns whether
/// the key was taken.
///
/// With no snippet, and where there is no placeholder to go back to, the
/// keys are what they are in Insert mode. The snippet is over once its
/// last placeholder is gone to.
fn snippet_takes(cx: &mut commands::Context, key: KeyEvent) -> bool {
    let forward = if key == key!(Tab) {
        true
    } else if key == shift!(Tab) {
        false
    } else {
        return false;
    };
    let (view, doc) = current!(cx.editor);
    let Some(mut snippet) = doc.active_snippet.take() else {
        return false;
    };
    let selection = doc.selection(view.id);
    let (selection, last) = if forward {
        snippet.next_tabstop(selection)
    } else if let Some(selection) = snippet.prev_tabstop(selection) {
        (selection, false)
    } else {
        doc.active_snippet = Some(snippet);
        return false;
    };
    doc.set_selection(view.id, selection);
    if !last {
        doc.active_snippet = Some(snippet);
        cx.on_next_key_callback = Some((over_placeholder(), OnKeyCallbackKind::Fallback));
    }
    true
}

/// The number of the line of the cursor, the line without its ending, and
/// the character column of the cursor in it.
fn line_in_front(editor: &Editor) -> (usize, String, usize) {
    let (view, doc) = current_ref!(editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(cursor);
    let start = text.line_to_char(line);
    let content: String = text.line(line).chars().collect();
    let content = content.trim_end_matches(['\n', '\r']).to_string();
    (line, content, cursor - start)
}
