//! Family `leader` (ticket 33): the Leader menu.
//!
//! The menu itself is nothing but mappings: the ones the editor starts
//! with, `<Leader>{keys}` to `<Cmd>{name}<CR>`, listed in
//! [`helix_view::mappings::LEADER_MENU`]. A user mapping of the same keys
//! replaces one, `:unmap` removes one. Here is what they need:
//!
//! - the Ex commands of the Inherited features that had no name: an Ex
//!   command of [`COMMANDS`] asks the engine, with [`request`], to run what
//!   it names, and the engine does when the Ex line is over;
//! - the info box of the keys that wait for the rest of a mapping
//!   ([`menu`]), which only shows them: no key goes through it.

use helix_core::{
    graphemes::{next_grapheme_boundary, prev_grapheme_boundary},
    match_brackets,
    movement::{self, Direction},
    Range, Selection,
};
use helix_view::{
    document::Mode,
    editor::InfoLanguage,
    info::Info,
    input::KeyEvent,
    mappings::{MapMode, Mapped, Mappings, Modes, LEADER_GROUPS},
    tree, Editor,
};

use super::{inherited, keys, surround, text, typeahead::Input, visual, Bindings, Cx, RegionKind};
use crate::{commands::MappableCommand, guidance};

/// Registers the bindings of this family: it has none. The Leader menu is
/// mappings, and the typeahead queue resolves them.
pub(super) fn register(_bindings: &mut Bindings) {}

// ----- the Ex commands of the menu -------------------------------------------

type Run = fn(&mut Cx);

/// The Ex commands that the engine runs: Inherited features that need what
/// only a key gets, such as the count, Visual mode and the layers a picker
/// is pushed on. The command table has each under this name.
pub const COMMANDS: &[(&str, Run)] = &[
    // pickers
    ("file-picker", |cx| open(cx, &MappableCommand::file_picker)),
    ("file-picker-cwd", |cx| {
        open(cx, &MappableCommand::file_picker_in_current_directory)
    }),
    ("file-picker-buffer-directory", |cx| {
        open(
            cx,
            &MappableCommand::file_picker_in_current_buffer_directory,
        )
    }),
    ("file-explorer-cwd", |cx| {
        open(cx, &MappableCommand::file_explorer_in_current_directory)
    }),
    ("file-explorer", |cx| {
        open(cx, &MappableCommand::file_explorer)
    }),
    ("file-explorer-buffer-directory", |cx| {
        open(
            cx,
            &MappableCommand::file_explorer_in_current_buffer_directory,
        )
    }),
    ("buffer-picker", |cx| {
        open(cx, &MappableCommand::buffer_picker)
    }),
    ("jumplist-picker", |cx| {
        open(cx, &MappableCommand::jumplist_picker)
    }),
    ("symbol-picker", |cx| {
        open(cx, &MappableCommand::lsp_or_syntax_symbol_picker)
    }),
    ("workspace-symbol-picker", |cx| {
        open(cx, &MappableCommand::lsp_or_syntax_workspace_symbol_picker)
    }),
    ("syntax-symbol-picker", |cx| {
        open(cx, &MappableCommand::syntax_symbol_picker)
    }),
    ("syntax-workspace-symbol-picker", |cx| {
        open(cx, &MappableCommand::syntax_workspace_symbol_picker)
    }),
    ("diagnostics-picker", |cx| {
        open(cx, &MappableCommand::diagnostics_picker)
    }),
    ("workspace-diagnostics-picker", |cx| {
        open(cx, &MappableCommand::workspace_diagnostics_picker)
    }),
    ("changed-file-picker", |cx| {
        open(cx, &MappableCommand::changed_file_picker)
    }),
    ("global-search", |cx| {
        open(cx, &MappableCommand::global_search)
    }),
    ("command-palette", |cx| {
        open(cx, &MappableCommand::command_palette)
    }),
    ("last-picker", |cx| open(cx, &MappableCommand::last_picker)),
    // the gotos of the language server
    ("goto-definition", |cx| {
        open(cx, &MappableCommand::goto_definition)
    }),
    ("goto-declaration", |cx| {
        open(cx, &MappableCommand::goto_declaration)
    }),
    ("goto-type-definition", |cx| {
        open(cx, &MappableCommand::goto_type_definition)
    }),
    ("goto-implementation", |cx| {
        open(cx, &MappableCommand::goto_implementation)
    }),
    ("goto-reference", |cx| {
        open(cx, &MappableCommand::goto_reference)
    }),
    // the debugger
    ("debug-launch", |cx| {
        cx.inherited(&MappableCommand::dap_launch)
    }),
    ("debug-restart", |cx| {
        cx.inherited(&MappableCommand::dap_restart)
    }),
    ("debug-toggle-breakpoint", |cx| {
        cx.inherited(&MappableCommand::dap_toggle_breakpoint)
    }),
    ("debug-continue", |cx| {
        cx.inherited(&MappableCommand::dap_continue)
    }),
    ("debug-pause", |cx| {
        cx.inherited(&MappableCommand::dap_pause)
    }),
    ("debug-step-in", |cx| {
        cx.inherited(&MappableCommand::dap_step_in)
    }),
    ("debug-step-out", |cx| {
        cx.inherited(&MappableCommand::dap_step_out)
    }),
    ("debug-step-over", |cx| {
        cx.inherited(&MappableCommand::dap_next)
    }),
    ("debug-variables", |cx| {
        cx.inherited(&MappableCommand::dap_variables)
    }),
    ("debug-terminate", |cx| {
        cx.inherited(&MappableCommand::dap_terminate)
    }),
    ("debug-edit-condition", |cx| {
        cx.inherited(&MappableCommand::dap_edit_condition)
    }),
    ("debug-edit-log", |cx| {
        cx.inherited(&MappableCommand::dap_edit_log)
    }),
    ("debug-switch-thread", |cx| {
        cx.inherited(&MappableCommand::dap_switch_thread)
    }),
    ("debug-switch-frame", |cx| {
        cx.inherited(&MappableCommand::dap_switch_stack_frame)
    }),
    ("debug-enable-exceptions", |cx| {
        cx.inherited(&MappableCommand::dap_enable_exceptions)
    }),
    ("debug-disable-exceptions", |cx| {
        cx.inherited(&MappableCommand::dap_disable_exceptions)
    }),
    // the syntax tree
    ("syntax-expand", |cx| {
        select(cx, &MappableCommand::expand_selection)
    }),
    ("syntax-shrink", |cx| {
        select(cx, &MappableCommand::shrink_selection)
    }),
    ("syntax-next-sibling", |cx| {
        select(cx, &MappableCommand::select_next_sibling)
    }),
    ("syntax-previous-sibling", |cx| {
        select(cx, &MappableCommand::select_prev_sibling)
    }),
    ("syntax-parent-end", |cx| {
        parent_bound(cx, Direction::Forward)
    }),
    ("syntax-parent-start", |cx| {
        parent_bound(cx, Direction::Backward)
    }),
    ("match-brackets", match_brackets),
    // tree-sitter motions
    ("goto-next-function", |cx| {
        object(cx, "function", Direction::Forward)
    }),
    ("goto-previous-function", |cx| {
        object(cx, "function", Direction::Backward)
    }),
    ("goto-next-class", |cx| {
        object(cx, "class", Direction::Forward)
    }),
    ("goto-previous-class", |cx| {
        object(cx, "class", Direction::Backward)
    }),
    ("goto-next-argument", |cx| {
        object(cx, "parameter", Direction::Forward)
    }),
    ("goto-previous-argument", |cx| {
        object(cx, "parameter", Direction::Backward)
    }),
    ("goto-next-comment", |cx| {
        object(cx, "comment", Direction::Forward)
    }),
    ("goto-previous-comment", |cx| {
        object(cx, "comment", Direction::Backward)
    }),
    ("goto-next-test", |cx| {
        object(cx, "test", Direction::Forward)
    }),
    ("goto-previous-test", |cx| {
        object(cx, "test", Direction::Backward)
    }),
    ("goto-next-entry", |cx| {
        object(cx, "entry", Direction::Forward)
    }),
    ("goto-previous-entry", |cx| {
        object(cx, "entry", Direction::Backward)
    }),
    ("goto-next-xml-element", |cx| {
        object(cx, "xml-element", Direction::Forward)
    }),
    ("goto-previous-xml-element", |cx| {
        object(cx, "xml-element", Direction::Backward)
    }),
    // the changes against the diff base
    ("goto-next-change", |cx| change(cx, Change::Next)),
    ("goto-previous-change", |cx| change(cx, Change::Previous)),
    ("goto-first-change", |cx| change(cx, Change::First)),
    ("goto-last-change", |cx| change(cx, Change::Last)),
    ("goto-last-modified-file", last_modified_file),
    // sub-words
    ("goto-next-sub-word-start", |cx| {
        inherited::sub_word(cx, true, true)
    }),
    ("goto-previous-sub-word-start", |cx| {
        inherited::sub_word(cx, false, true)
    }),
    ("goto-next-sub-word-end", |cx| {
        inherited::sub_word(cx, true, false)
    }),
    ("goto-previous-sub-word-end", |cx| {
        inherited::sub_word(cx, false, false)
    }),
    // a character on whichever line it is
    ("find-next-char", |cx| inherited::find(cx, true, false)),
    ("find-previous-char", |cx| inherited::find(cx, false, false)),
    ("till-next-char", |cx| inherited::find(cx, true, true)),
    ("till-previous-char", |cx| inherited::find(cx, false, true)),
    ("repeat-find-char", |cx| inherited::repeat_find(cx, false)),
    ("repeat-find-char-reverse", |cx| {
        inherited::repeat_find(cx, true)
    }),
    ("repeat-last-motion", |cx| match cx.state.last_motion {
        Some(motion) => run(cx, motion),
        None => cx.fail(),
    }),
    ("search-word-bounded", inherited::search_word_bounded),
    ("increment", |cx| inherited::increment(cx, true)),
    ("decrement", |cx| inherited::increment(cx, false)),
    ("ranges", super::ranges::open),
    ("reference-ranges", super::ranges::references),
    ("saved-ranges", super::ranges::saved),
    ("jump-label", jump_label),
    ("surround-add", surround_add),
    // windows: what the `CTRL-W` key does
    ("window-next", |cx| typed(cx, "<C-w>w")),
    ("window-left", |cx| typed(cx, "<C-w>h")),
    ("window-down", |cx| typed(cx, "<C-w>j")),
    ("window-up", |cx| typed(cx, "<C-w>k")),
    ("window-right", |cx| typed(cx, "<C-w>l")),
    ("window-move-left", |cx| typed(cx, "<C-w>H")),
    ("window-move-down", |cx| typed(cx, "<C-w>J")),
    ("window-move-up", |cx| typed(cx, "<C-w>K")),
    ("window-move-right", |cx| typed(cx, "<C-w>L")),
    // windows: what no `CTRL-W` key does
    ("window-swap-left", |cx| swap(cx, tree::Direction::Left)),
    ("window-swap-down", |cx| swap(cx, tree::Direction::Down)),
    ("window-swap-up", |cx| swap(cx, tree::Direction::Up)),
    ("window-swap-right", |cx| swap(cx, tree::Direction::Right)),
    ("window-transpose", transpose),
    ("align-view-middle", super::scroll::middle),
    // the clipboard: the register `+`
    ("clipboard-yank", |cx| {
        if cx.helix.editor.mode.is_visual() {
            typed(cx, "\"+y")
        } else {
            typed(cx, "\"+yy")
        }
    }),
    ("clipboard-paste-after", |cx| typed(cx, "\"+p")),
    ("clipboard-paste-before", |cx| typed(cx, "\"+P")),
    ("clipboard-paste-replace", |cx| {
        if cx.helix.editor.mode.is_visual() {
            // `P` leaves the registers as they are, `p` would not
            typed(cx, "\"+P")
        } else {
            cx.helix
                .editor
                .set_error("clipboard-paste-replace replaces what is selected in Visual mode");
            cx.fail();
        }
    }),
];

/// Asks the engine to run the command of [`COMMANDS`] that `name` is, once
/// the Ex line that runs is over. This is all the Ex command does.
pub fn request(editor: &mut Editor, name: &'static str) {
    editor.ex.inherited.push(name);
}

/// What [`request_from_visual`] asks for before the command: the Visual
/// area the Ex line was typed from, selected again.
const VISUAL_AREA: &str = "'<,'>";

/// Whether the Leader menu has a key for the command `name` in Visual
/// mode: typed there by its name, it works on the area as its key does.
pub fn in_visual_mode(name: &str) -> bool {
    helix_view::mappings::LEADER_MENU
        .iter()
        .any(|(_, modes, command)| *command == name && modes.intersects(Modes::VISUAL))
}

/// [`request`] for a line typed from Visual mode (`:'<,'>{name}`): the
/// area is selected again first, so the command finds what its key finds.
pub fn request_from_visual(editor: &mut Editor, name: &'static str) {
    editor.ex.inherited.push(VISUAL_AREA);
    editor.ex.inherited.push(name);
}

/// Runs the command of [`COMMANDS`] that `name` is.
pub(super) fn run(cx: &mut Cx, name: &str) {
    if name == VISUAL_AREA {
        visual::reselect(cx);
        if !cx.helix.editor.mode.is_visual() {
            // there is no area: the command that was to work on it is dropped
            cx.helix.editor.ex.inherited.clear();
        }
        return;
    }
    if let Some((name, run)) = COMMANDS.iter().find(|(command, _)| *command == name) {
        if let Some(again) = repeated_as(name) {
            cx.state.last_motion = Some(again);
        }
        run(cx);
    }
}

/// What `:repeat-last-motion` runs after the command `name`, if that is a
/// motion of the Leader menu: the command itself, or for one that waits
/// for a character the command that finds the same character again.
fn repeated_as(name: &'static str) -> Option<&'static str> {
    match name {
        "find-next-char" | "find-previous-char" | "till-next-char" | "till-previous-char" => {
            Some("repeat-find-char")
        }
        "repeat-find-char" | "repeat-find-char-reverse" => Some(name),
        "match-brackets" => Some(name),
        // not the gotos of the language server, nor the first and the last
        // change, nor the pickers of the syntax tree
        _ if ["goto-next-", "goto-previous-", "syntax-"]
            .iter()
            .any(|motion| name.starts_with(motion))
            && !name.ends_with("-picker") =>
        {
            Some(name)
        }
        _ => None,
    }
}

/// Leaves Visual mode, as an Operator does, and runs a command that opens
/// something or goes somewhere else: a picker, a prompt, a goto.
fn open(cx: &mut Cx, command: &MappableCommand) {
    if cx.helix.editor.mode.is_visual() {
        visual::finish(cx);
    }
    cx.inherited(command);
}

/// Types `notation` as the keys of a command: no mapping applies to them.
/// The count typed before goes with them.
pub(super) fn typed(cx: &mut Cx, notation: &str) {
    let count = cx.count.map(|count| count.to_string()).unwrap_or_default();
    let keys = keys::parse(&count)
        .into_iter()
        .chain(keys::parse(notation))
        .map(Input::Key);
    cx.state.typeahead.replay(keys);
}

fn no_syntax_tree(cx: &mut Cx) {
    cx.helix
        .editor
        .set_error("Syntax-tree is not available in current buffer");
    cx.fail();
}

fn has_syntax_tree(cx: &Cx) -> bool {
    helix_view::doc!(cx.helix.editor).syntax().is_some()
}

/// What is selected, as the commands inherited from Helix see it: the
/// Visual area, which is left, or the character under the cursor.
pub(super) fn selected(cx: &mut Cx) -> Range {
    if !cx.helix.editor.mode.is_visual() {
        let pos = cx.cursor();
        return cx.with_text(|text| Range::new(pos, next_grapheme_boundary(text, pos)));
    }
    let backwards = cx.cursor() < cx.state.visual_anchor;
    let region = visual::finish(cx);
    let range = cx.with_text(|text| match region.kind {
        RegionKind::Charwise => Range::new(region.start, region.end.max(region.start)),
        RegionKind::Linewise => {
            let (first, last) = region.lines(text);
            Range::new(text::line_start(text, first), text::line_end(text, last))
        }
    });
    if backwards {
        range.flip()
    } else {
        range
    }
}

/// Starts charwise Visual mode on `range`, the cursor at the end the range
/// has its head at.
fn select_range(cx: &mut Cx, range: Range) {
    let (anchor, head) = cx.with_text(|text| {
        let last = prev_grapheme_boundary(text, range.to()).max(range.from());
        if range.head < range.anchor {
            (last, range.from())
        } else {
            (range.from(), last)
        }
    });
    cx.state.visual_anchor = anchor;
    cx.set_mode(Mode::Visual);
    visual::extend(cx.helix.editor, anchor, head);
    cx.state.want_column = None;
}

/// Selects, in Visual mode, the syntax node `command` goes to from what is
/// selected: the parent node, the node selected before, or a sibling.
fn select(cx: &mut Cx, command: &MappableCommand) {
    if !has_syntax_tree(cx) {
        return no_syntax_tree(cx);
    }
    let range = selected(cx);
    let (view, doc) = helix_view::current!(cx.helix.editor);
    doc.set_selection(view.id, Selection::single(range.anchor, range.head));
    cx.count = None;
    cx.inherited(command);
    let (view, doc) = helix_view::current_ref!(cx.helix.editor);
    let range = doc.selection(view.id).primary();
    select_range(cx, range);
}

/// Goes to where `pos` is for the mode: the cursor in Normal mode, the end
/// of the Visual area in Visual mode.
fn go(cx: &mut Cx, pos: usize) {
    super::jumps::set_pcmark(cx.helix.editor);
    match cx.helix.editor.mode {
        Mode::VisualBlock => {
            super::visual_block::moved(cx.state, cx.helix.editor, pos);
        }
        mode if mode.is_visual() => {
            visual::extend(cx.helix.editor, cx.state.visual_anchor, pos);
            cx.state.want_column = None;
        }
        _ => cx.set_cursor(pos),
    }
}

/// The cursor goes to the last character, or to the first, of the syntax
/// node around it: of the smallest one that has it elsewhere than where the
/// cursor is. So typing it again goes on to the node around that one.
fn parent_bound(cx: &mut Cx, direction: Direction) {
    let pos = cx.cursor();
    let target = {
        let doc = helix_view::doc!(cx.helix.editor);
        let Some(syntax) = doc.syntax() else {
            return no_syntax_tree(cx);
        };
        let text = doc.text().slice(..);
        let from = text.char_to_byte(pos) as u32;
        let to = text.char_to_byte(next_grapheme_boundary(text, pos)) as u32;
        let mut node = syntax.named_descendant_for_byte_range(from, to);
        loop {
            let Some(around) = node else { break None };
            let (start, end) = (
                text.byte_to_char(around.start_byte() as usize),
                text.byte_to_char(around.end_byte() as usize),
            );
            match direction {
                Direction::Forward => {
                    // a node may end in a line break: the cursor rests
                    // on the character before it
                    let last = text::on_character(text, prev_grapheme_boundary(text, end));
                    if last > pos && end > start {
                        break Some(last);
                    }
                }
                Direction::Backward if start < pos => break Some(start),
                Direction::Backward => {}
            }
            node = around.parent();
        }
    };
    match target {
        Some(target) => go(cx, target),
        None => cx.fail(),
    }
}

/// The cursor goes to the start of the count-th tree-sitter object of the
/// kind `object` after it, or before it.
///
/// In Visual mode the area takes the object in, or gives it up: it reaches
/// to the last character of the object, so going on adds the next object to
/// the ones selected and going back takes the last one away again. An
/// object that ends before the area began is one to go backwards to: the
/// area reaches to its first character.
fn object(cx: &mut Cx, object: &str, direction: Direction) {
    let pos = cx.cursor();
    let count = cx.count1();
    let anchor = match cx.helix.editor.mode {
        Mode::Visual | Mode::VisualLine => Some(cx.state.visual_anchor),
        _ => None,
    };
    let target = {
        let editor = &cx.helix.editor;
        let doc = helix_view::doc!(editor);
        let Some(syntax) = doc.syntax() else {
            return no_syntax_tree(cx);
        };
        let loader = editor.syn_loader.load();
        let text = doc.text().slice(..);
        let cursor = Range::new(pos, next_grapheme_boundary(text, pos));
        let found = movement::goto_treesitter_object(
            text, cursor, object, direction, syntax, &loader, count,
        );
        match anchor {
            _ if found == cursor => pos,
            Some(anchor) if found.to() > anchor => {
                prev_grapheme_boundary(text, found.to()).max(found.from())
            }
            _ => found.from(),
        }
    };
    if target == pos {
        return cx.fail();
    }
    go(cx, target);
}

/// The cursor goes to the bracket that matches the one it is on, as the
/// syntax tree pairs them: a bracket in a string or a comment matches none.
/// From inside a pair it goes to the bracket that closes it. A buffer with
/// no syntax tree is searched as text. `%` is Vim's, and reads no tree.
fn match_brackets(cx: &mut Cx) {
    let pos = cx.cursor();
    let target = {
        let doc = helix_view::doc!(cx.helix.editor);
        let text = doc.text().slice(..);
        match doc.syntax() {
            Some(syntax) => match_brackets::find_matching_bracket_fuzzy(syntax, text, pos),
            None => match_brackets::find_matching_bracket_plaintext(text, pos),
        }
    };
    match target {
        Some(target) if target != pos => go(cx, target),
        _ => cx.fail(),
    }
}

/// Which change against the diff base [`change`] goes to.
#[derive(Clone, Copy)]
enum Change {
    Next,
    Previous,
    First,
    Last,
}

/// The cursor goes to the first line of a change of the buffer against its
/// diff base (the file as the last commit has it): the count-th one after
/// the line of the cursor or before it, the first or the last. Lines that
/// were removed are a change on the line after them. A Visual area that
/// started before the change reaches to its last line.
fn change(cx: &mut Cx, which: Change) {
    let pos = cx.cursor();
    let count = cx.count1().saturating_sub(1) as u32;
    let lines = {
        let doc = helix_view::doc!(cx.helix.editor);
        let line = text::line_of(doc.buffer_text(), pos) as u32;
        doc.diff_handle().map(|handle| {
            let diff = handle.load();
            let last = diff.len().checked_sub(1)?;
            let index = match which {
                Change::Next => diff.next_hunk(line).map(|index| (index + count).min(last)),
                Change::Previous => diff
                    .prev_hunk(line)
                    .map(|index| index.saturating_sub(count)),
                Change::First => Some(0),
                Change::Last => Some(last),
            };
            index.map(|index| diff.nth_hunk(index).after)
        })
    };
    let Some(lines) = lines else {
        cx.helix
            .editor
            .set_error("Diff is not available in current buffer");
        return cx.fail();
    };
    let Some(lines) = lines else {
        return cx.fail();
    };
    let visual_anchor = cx
        .helix
        .editor
        .mode
        .is_visual()
        .then_some(cx.state.visual_anchor);
    let target = cx.with_text(|text| {
        // the diff is computed in the background: it may be older than
        // the last edit
        let line = |line: u32| (line as usize).min(text::last_line(text));
        let first = text::first_nonblank(text, line(lines.start));
        match visual_anchor {
            Some(anchor) if anchor < first && !lines.is_empty() => {
                text::line_last_char(text, line(lines.end - 1))
            }
            _ => first,
        }
    });
    if target == pos {
        return cx.fail();
    }
    go(cx, target);
}

/// The window shows the buffer that was changed last before it showed
/// another one, as `:buffer` of its number does.
fn last_modified_file(cx: &mut Cx) {
    let view = helix_view::view!(cx.helix.editor);
    let buffers = super::buffers::list(cx.helix.editor);
    let found = view
        .last_modified_docs
        .into_iter()
        .flatten()
        .find(|id| *id != view.doc && buffers.contains(id));
    match found {
        Some(id) => super::buffers::run_for_key(cx, format!("buffer {id}")),
        None => {
            cx.helix.editor.set_error("no last modified buffer");
            cx.fail();
        }
    }
}

/// Exchanges the window with the one next to it in `direction`: each takes
/// the place and the size of the other, and the cursor stays in its window.
fn swap(cx: &mut Cx, direction: tree::Direction) {
    if cx
        .helix
        .editor
        .tree
        .swap_split_in_direction(direction)
        .is_none()
    {
        cx.fail();
    }
}

/// Turns the windows that share a row or a column with this one: side by
/// side becomes one above the other, and the reverse.
fn transpose(cx: &mut Cx) {
    cx.helix.editor.tree.transpose();
}

/// Shows a label of two characters on every word in the window and waits
/// for one to be typed: the cursor goes to the word.
fn jump_label(cx: &mut Cx) {
    match cx.helix.editor.mode {
        // a block has its corners in columns: a label names a character
        Mode::VisualBlock => cx.fail(),
        _ => cx.inherited(&MappableCommand::goto_word),
    }
}

/// Where the cursor goes when the label of the word at `pos` is typed.
/// `before` is the selection when the labels were shown: in Visual mode the
/// area keeps the end the cursor was not at.
pub(crate) fn jumped(editor: &mut Editor, pos: usize, before: Range) {
    super::jumps::set_pcmark(editor);
    if editor.mode.is_visual() {
        let anchor = {
            let doc = helix_view::doc!(editor);
            let text = doc.text().slice(..);
            if before.anchor <= before.head {
                before.anchor
            } else {
                prev_grapheme_boundary(text, before.anchor)
            }
        };
        visual::extend(editor, anchor, pos);
    } else {
        super::set_cursor(editor, pos);
    }
}

/// Visual mode: waits for the character that names a pair and puts the
/// pair around what was selected, as `ys` does around a Motion.
fn surround_add(cx: &mut Cx) {
    if !cx.helix.editor.mode.is_visual() {
        cx.helix
            .editor
            .set_error("surround-add puts a pair around what is selected in Visual mode");
        return cx.fail();
    }
    if super::modifiable::is_off(cx.helix.editor) {
        cx.helix
            .editor
            .set_error("E21: Cannot make changes, 'modifiable' is off");
        return cx.fail();
    }
    let region = visual::take_region(cx);
    // as for an Operator, the cursor is where the area begins: undo of the
    // pair puts it there
    cx.set_cursor(region.start);
    surround::add(cx, &region);
}

// ----- the info box ------------------------------------------------------------

/// What the info box says of a mapping: what its Ex command is for, or its
/// right-hand side as it was written.
fn described(mapping: &helix_view::mappings::Mapping, language: InfoLanguage) -> String {
    if let [Mapped::Cmd(line)] = mapping.rhs.as_slice() {
        if let Some(command) = super::ex::line::command_of(line) {
            return guidance::commands::summary(language, command).to_owned();
        }
    }
    mapping.rhs_text.clone()
}

/// The info box of the keys that wait for the rest of a mapping of `mode`:
/// each key that can follow `waiting`, with what it does, or with the name
/// of the group of mappings it leads on to. `None` where no box is shown:
/// nothing can follow, or the keys are typed as text.
pub(super) fn menu<D: Into<String>>(
    mappings: &Mappings,
    language: InfoLanguage,
    mode: MapMode,
    waiting: &[KeyEvent],
    raw_choices: impl FnOnce(&[KeyEvent]) -> Vec<(String, D)>,
) -> Option<Info> {
    let first = waiting.first()?;
    if private_text_map(mode, first) {
        return None;
    }
    let (mut rows, shadowed, consumed) = mapping_level(mappings, language, mode, waiting, &[]);
    if shadowed.is_empty() {
        return None;
    }
    if !consumed {
        rows.extend(
            raw_choices(&shadowed)
                .into_iter()
                .map(|(key, doc)| (key, doc.into())),
        );
        if mode == MapMode::Normal && waiting == [crate::key!('g')] {
            rows.sort_by_key(|(key, _)| match key.as_str() {
                "g" => 0,
                "d" => 1,
                _ => 2,
            });
        }
    }
    let title = group(mappings, waiting)
        .map(|name| guidance::leader_group(language, name).to_owned())
        .unwrap_or_else(|| waiting.iter().map(keys::display).collect());
    (!rows.is_empty()).then(|| Info::new(title, &rows))
}

fn group(mappings: &Mappings, keys: &[KeyEvent]) -> Option<&'static str> {
    LEADER_GROUPS
        .iter()
        .find(|(group, _)| mappings.leader_keys(group) == keys)
        .map(|(_, name)| *name)
}

type Rows = Vec<(String, String)>;

fn private_text_map(mode: MapMode, first: &KeyEvent) -> bool {
    matches!(mode, MapMode::Insert | MapMode::Cmdline)
        && first.unmodified_char().is_some_and(|c| !c.is_control())
}

/// The resolver considers these branches before releasing the first key of
/// `waiting`. Its longest complete mapping, even a no-op, ends raw projection.
/// Use this at each mappable reader, not just the outermost wait.
pub(super) fn mapping_level(
    mappings: &Mappings,
    language: InfoLanguage,
    mode: MapMode,
    waiting: &[KeyEvent],
    excluded: &[KeyEvent],
) -> (Rows, Vec<KeyEvent>, bool) {
    let (mut rows, claimed) = branches(mappings, language, mode, waiting, excluded);
    if let helix_view::mappings::Found::Mapping(shorter) = mappings.find(mode, waiting, true) {
        if !shorter.rhs.is_empty() && !private_text_map(mode, &shorter.lhs[0]) {
            let label = guidance::Label::new("Fallback", "대체 동작").get(language);
            rows.insert(
                0,
                (
                    String::new(),
                    format!("{label}: {}", described(shorter, language)),
                ),
            );
        }
        (rows, claimed, true)
    } else {
        (rows, claimed, false)
    }
}

/// A raw prefix can leave another mappable reader (e.g. d or Ctrl-X).
/// Outer mapping branches still own their next key in that projection.
pub(super) fn reader_rows(
    mappings: &Mappings,
    language: InfoLanguage,
    mode: MapMode,
    excluded: &[KeyEvent],
    counting: bool,
    raw: impl FnOnce(&[KeyEvent]) -> Vec<(String, &'static str)>,
) -> Rows {
    let mut skipped = excluded.to_vec();
    if counting {
        skipped.push(crate::key!('0'));
    } // the resolver takes this digit raw
    let (mut rows, mut claimed) = branches(mappings, language, mode, &[], &skipped);
    claimed.extend_from_slice(excluded);
    rows.extend(
        raw(&claimed)
            .into_iter()
            .map(|(key, doc)| (key, doc.into())),
    );
    rows
}

fn branches(
    mappings: &Mappings,
    language: InfoLanguage,
    mode: MapMode,
    waiting: &[KeyEvent],
    excluded: &[KeyEvent],
) -> (Rows, Vec<KeyEvent>) {
    // Keep definition order. A disabled leaf still claims the key; it
    // contributes neither an action nor a count to a group of descendants.
    let mut branches = indexmap::IndexMap::new();
    for mapping in mappings.maps(Modes::of(mode)) {
        let Some((next, rest)) = mapping
            .lhs
            .strip_prefix(waiting)
            .and_then(|tail| tail.split_first())
        else {
            continue;
        };
        if excluded.contains(next) {
            continue;
        }
        let (leaf, longer) = branches.entry(*next).or_insert((None, 0usize));
        if !mapping.rhs.is_empty() {
            if rest.is_empty() {
                *leaf = Some(mapping);
            } else {
                *longer += 1;
            }
        }
    }
    let mut rows = Vec::new();
    for (&next, &(leaf, longer)) in &branches {
        // Even at a selector wait, printable-first Insert maps are private.
        if private_text_map(mode, waiting.first().unwrap_or(&next)) {
            continue;
        }
        let description = if longer == 0 {
            let Some(leaf) = leaf else { continue };
            described(leaf, language)
        } else if let Some(name) = group(mappings, &[waiting, &[next]].concat()) {
            format!("+{}", guidance::leader_group(language, name))
        } else {
            guidance::mapping_count(language, longer)
        };
        let key = if next.unmodified_char() == Some(' ') {
            "<Space>".to_owned()
        } else {
            keys::display(&next)
        };
        rows.push((key, description));
    }
    (rows, branches.into_keys().collect())
}
