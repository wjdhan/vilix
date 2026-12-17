//! Family `windows` (ticket 24): window sizes and the `CTRL-W` keys.
//!
//! The layout itself, with vim's rules for sizes, is
//! [`helix_view::tree::Tree`]. Here are the keys and the Ex commands that
//! drive it: what a count means for each, which errors they give, and what
//! happens to buffers when their window goes.

use std::collections::HashMap;

use helix_view::{
    editor::Action,
    options::{Opt, Options, Value},
    tree::{Direction, Layout, LayoutError},
    DocumentId, Editor, ViewId,
};

use super::{Bindings, Command, Cx};
use crate::compositor;

const NO_ROOM: &str = "E36: Not enough room";

/// Registers the bindings of this family.
pub(super) fn register(b: &mut Bindings) {
    // a command, the keys after `CTRL-W` that run it, and whether the same
    // keys with CTRL run it too
    type WindowBinding = (
        fn(&mut Cx),
        &'static [&'static str],
        bool,
        Option<&'static str>,
    );
    let commands: [WindowBinding; 33] = [
        (
            |cx| split_key(cx, Layout::Horizontal),
            &["s", "S"],
            true,
            Some("Split horizontally"),
        ),
        (
            |cx| split_key(cx, Layout::Vertical),
            &["v"],
            true,
            Some("Split vertically"),
        ),
        (new_key, &["n"], true, Some("New empty window")),
        (
            alternate_key,
            &["^"],
            true,
            Some("Split with alternate buffer"),
        ),
        (close_key, &["c"], false, Some("Close window")),
        // `CTRL-W CTRL-C` only ends the command
        (|cx| cx.fail(), &["<C-c>"], false, None),
        // the preview window is Excluded: its keys are taken and do nothing
        (|cx| cx.fail(), &["z"], true, None),
        (|cx| cx.fail(), &["P", "}", "g}"], false, None),
        (quit_key, &["q"], true, Some("Quit window")),
        (only_key, &["o"], true, Some("Keep only this window")),
        (
            |cx| go(cx, Direction::Left),
            &["h", "<Left>", "<BS>"],
            true,
            Some("Focus window left"),
        ),
        (
            |cx| go(cx, Direction::Down),
            &["j", "<Down>"],
            true,
            Some("Focus window below"),
        ),
        (
            |cx| go(cx, Direction::Up),
            &["k", "<Up>"],
            true,
            Some("Focus window above"),
        ),
        (
            |cx| go(cx, Direction::Right),
            &["l", "<Right>"],
            true,
            Some("Focus window right"),
        ),
        (
            |cx| cycle(cx, true),
            &["w"],
            true,
            Some("Cycle to next window"),
        ),
        (
            |cx| cycle(cx, false),
            &["W"],
            false,
            Some("Cycle to previous window"),
        ),
        (previous_key, &["p"], true, Some("Previously used window")),
        (
            |cx| go_to(cx, |editor| editor.tree.first()),
            &["t"],
            true,
            Some("Focus first window"),
        ),
        (
            |cx| go_to(cx, |editor| editor.tree.last()),
            &["b"],
            true,
            Some("Focus last window"),
        ),
        (
            |cx| rotate_key(cx, false),
            &["r"],
            true,
            Some("Rotate windows down"),
        ),
        (
            |cx| rotate_key(cx, true),
            &["R"],
            false,
            Some("Rotate windows up"),
        ),
        (exchange_key, &["x"], true, Some("Exchange windows")),
        (
            |cx| move_key(cx, Direction::Left),
            &["H"],
            false,
            Some("Move window to far left"),
        ),
        (
            |cx| move_key(cx, Direction::Down),
            &["J"],
            false,
            Some("Move window to bottom"),
        ),
        (
            |cx| move_key(cx, Direction::Up),
            &["K"],
            false,
            Some("Move window to top"),
        ),
        (
            |cx| move_key(cx, Direction::Right),
            &["L"],
            false,
            Some("Move window to far right"),
        ),
        (
            |cx| height_key(cx, Size::More),
            &["+"],
            false,
            Some("Increase height"),
        ),
        (
            |cx| height_key(cx, Size::Less),
            &["-"],
            false,
            Some("Decrease height"),
        ),
        (
            |cx| height_key(cx, Size::Exact),
            &["_"],
            true,
            Some("Set window height"),
        ),
        (
            |cx| width_key(cx, Size::More),
            &[">"],
            false,
            Some("Increase width"),
        ),
        (
            |cx| width_key(cx, Size::Less),
            &["<lt>"],
            false,
            Some("Decrease width"),
        ),
        (
            |cx| width_key(cx, Size::Exact),
            &["|"],
            false,
            Some("Set window width"),
        ),
        (equalize_key, &["="], false, Some("Equalize window sizes")),
    ];
    for (run, keys, with_ctrl, doc) in commands {
        let command = Command::new(run);
        for key in keys {
            let mut forms = vec![key.to_string()];
            if with_ctrl && key.chars().count() == 1 {
                forms.push(format!("<C-{key}>"));
            }
            for form in forms {
                let path = format!("<C-w>{form}");
                b.normal(&path, command);
                if let Some(doc) = doc {
                    b.describe_normal(&[(&path, doc)]);
                }
                b.normal_with_count("<C-w>", &form, command);
            }
        }
    }
    // `CTRL-W CTRL-G` is `CTRL-W g`, whatever key follows
    b.describe_normal(&[("<C-w>g", "Tab, file and tag commands")]);
    b.prefix_alias("<C-w><C-g>", "<C-w>g");
    // the window commands are those of Visual mode too
    b.in_visual_too("<C-w>");
    b.normal_with_count("z", "<CR>", Command::new(height_by_z));
    b.describe_counted("z", "<CR>", "Set window height");
}

// ----- the cursor column of each window ----------------------------------------

/// The screen column vertical Motions aim for, kept for every window: a
/// window that gets the focus back aims for the column it aimed for before.
#[derive(Default)]
pub struct WantColumns {
    /// The window the column of the engine belongs to.
    current: Option<ViewId>,
    /// The buffer that window showed at the last call.
    shown: Option<helix_view::DocumentId>,
    /// The windows that had the focus, each with its cursor and the column
    /// it aimed for when it lost the focus.
    left: HashMap<ViewId, (usize, Option<usize>)>,
}

impl WantColumns {
    /// Call before a key is handled. If the focus is on another window than
    /// at the last call, `want_column` is put aside for the window that had
    /// it and becomes that of the window that has it now: the one it had
    /// before, if its cursor is where it was, and the one of the old window
    /// if it is a split of it.
    pub fn follow(&mut self, editor: &Editor, want_column: &mut Option<usize>) {
        let focus = editor.tree.focus;
        let Some(view) = editor.tree.try_get(focus) else {
            return;
        };
        // a window that shows another buffer aims for the column its cursor
        // is in there
        let shown = self.shown.replace(view.doc);
        if self.current == Some(focus) {
            if shown != Some(view.doc) {
                *want_column = None;
            }
            return;
        }
        let cursor = |view: ViewId| {
            let view = editor.tree.try_get(view)?;
            let doc = editor.document(view.doc)?;
            let cursor = doc.selections().get(&view.id)?.primary();
            Some((view.doc, cursor.cursor(doc.text().slice(..))))
        };
        self.left.retain(|&view, _| editor.tree.contains(view));
        let old = self.current.replace(focus);
        let from = old.and_then(cursor);
        if let (Some(old), Some((_, position))) = (old, from) {
            self.left.insert(old, (position, *want_column));
        }
        let now = cursor(focus);
        *want_column = match self.left.remove(&focus) {
            Some((position, column)) if now.map(|(_, at)| at) == Some(position) => column,
            Some(_) => None,
            // a new window on the same text at the same place: a split
            None if now.is_some() && now == from => *want_column,
            None => None,
        };
    }
}

// ----- counts ----------------------------------------------------------------

/// The count of a window command: the one before `CTRL-W` times the one
/// after it.
pub(super) fn count(cx: &Cx) -> Option<usize> {
    match (cx.count, cx.inner_count) {
        (None, None) => None,
        (before, after) => Some(before.unwrap_or(1).saturating_mul(after.unwrap_or(1))),
    }
}

/// Shows the error of a command that could not run and drops what was typed
/// ahead.
fn report(cx: &mut Cx, result: Result<(), String>) {
    if let Err(message) = result {
        cx.fail();
        if !message.is_empty() {
            cx.helix.editor.set_error(message);
        }
    }
}

// ----- opening windows -------------------------------------------------------

fn action(layout: Layout) -> Action {
    match layout {
        Layout::Horizontal => Action::HorizontalSplit,
        Layout::Vertical => Action::VerticalSplit,
    }
}

/// Makes the next split `size` lines or columns large, if there is room for
/// a split at all.
pub(super) fn prepare_split(
    editor: &mut Editor,
    layout: Layout,
    size: Option<usize>,
) -> Result<(), String> {
    if !editor.tree.has_room_to_split(layout) {
        return Err(NO_ROOM.into());
    }
    let size = size.filter(|&size| size > 0);
    editor
        .tree
        .size_next_split(size.map(|size| size.min(u16::MAX.into()) as u16));
    Ok(())
}

/// Splits the current window as `:split` and `:vsplit` do: the new window
/// shows the same buffer at the same place and is `size` lines or columns
/// large, or half of the current one.
pub fn split(editor: &mut Editor, layout: Layout, size: Option<usize>) -> Result<(), String> {
    prepare_split(editor, layout, size)?;
    let doc = helix_view::doc!(editor).id();
    editor.switch(doc, action(layout));
    Ok(())
}

/// Splits the current window and shows a new, empty buffer in the new one,
/// as `:new` and `:vnew` do.
pub fn new(editor: &mut Editor, layout: Layout, size: Option<usize>) -> Result<(), String> {
    prepare_split(editor, layout, size)?;
    editor.new_file(action(layout));
    Ok(())
}

/// Splits the current window and shows `doc` in the new one.
pub fn split_with(
    editor: &mut Editor,
    doc: DocumentId,
    layout: Layout,
    size: Option<usize>,
) -> Result<(), String> {
    prepare_split(editor, layout, size)?;
    editor.switch(doc, action(layout));
    Ok(())
}

fn split_key(cx: &mut Cx, layout: Layout) {
    super::visual::end(cx);
    let size = count(cx);
    let result = split(cx.helix.editor, layout, size);
    report(cx, result);
}

fn new_key(cx: &mut Cx) {
    let size = count(cx);
    let result = new(cx.helix.editor, Layout::Horizontal, size);
    report(cx, result);
}

/// `CTRL-W ^`: splits and edits the alternate file, or with a count the
/// buffer of that number.
fn alternate_key(cx: &mut Cx) {
    let number = count(cx);
    let editor = &mut *cx.helix.editor;
    let doc = match number {
        Some(number) => editor
            .documents()
            .map(|doc| doc.id())
            .find(|id| id.to_string() == number.to_string())
            .ok_or_else(|| format!("E92: Buffer {number} not found")),
        None => super::files::alternate_buffer(editor)
            .ok_or_else(|| "E23: No alternate file".to_string()),
    };
    let result = doc.and_then(|doc| split_with(editor, doc, Layout::Horizontal, None));
    report(cx, result);
}

// ----- closing windows -------------------------------------------------------

/// Whether closing the window `view` would hide changes that `hidden` being
/// off does not allow to hide: its buffer is modified and in no other window.
pub(crate) fn would_lose_changes(editor: &Editor, view: ViewId) -> bool {
    if editor.options.hidden {
        return false;
    }
    let doc = editor.tree.get(view).doc;
    let elsewhere = editor
        .tree
        .all_views()
        .any(|(other, _)| other.id != view && other.doc == doc);
    !elsewhere && editor.document(doc).is_some_and(|doc| doc.is_modified())
}

/// Closes the window `view`, as `:close` does: never the last one, and with
/// `hidden` off not one that holds the only view of a modified buffer,
/// unless `force`.
pub fn close(editor: &mut Editor, view: ViewId, force: bool) -> Result<(), String> {
    if editor.tree.len() <= 1 && editor.tree.tab_count() == 1 {
        return Err("E444: Cannot close last window".into());
    }
    if !force && would_lose_changes(editor, view) {
        return Err("E37: No write since last change (add ! to override)".into());
    }
    editor.close(view);
    Ok(())
}

/// Closes every window but the current one, as `:only` does. With `hidden`
/// off a window that holds the only view of a modified buffer stays, unless
/// `force`.
pub fn only(editor: &mut Editor, force: bool) -> Result<(), String> {
    let current = editor.tree.focus;
    let others: Vec<_> = editor
        .tree
        .traverse()
        .map(|(id, _)| id)
        .filter(|&id| id != current)
        .collect();
    let mut kept = false;
    for view in others {
        if !force && would_lose_changes(editor, view) {
            kept = true;
        } else {
            editor.close(view);
        }
    }
    if kept {
        Err("E445: Other window contains changes".into())
    } else {
        Ok(())
    }
}

/// The window numbered `number` from 1, if there is one.
pub fn window(editor: &Editor, number: usize) -> Option<ViewId> {
    let mut views = editor.tree.traverse().map(|(id, _)| id);
    views.nth(number.checked_sub(1)?)
}

fn close_key(cx: &mut Cx) {
    let number = count(cx);
    let editor = &mut *cx.helix.editor;
    // a count names the window; one that is too large names the last one
    let view = match number {
        Some(number) => editor.tree.nth(number),
        None => editor.tree.focus,
    };
    let result = close(editor, view, false);
    report(cx, result);
}

fn quit_key(cx: &mut Cx) {
    let number = count(cx);
    let editor = &mut *cx.helix.editor;
    let view = match number {
        Some(number) => editor.tree.nth(number),
        None => editor.tree.focus,
    };
    if editor.tree.len() > 1 {
        let result = close(editor, view, false);
        return report(cx, result);
    }
    // the last window: the editor quits, as after `:quit`, once this key is
    // dealt with; Visual mode does not go with it to another tab page
    super::visual::end(cx);
    cx.helix
        .callback
        .push(Box::new(|_, cx: &mut compositor::Context| {
            crate::commands::typed::execute_ex_line(cx, "quit");
        }));
}

fn only_key(cx: &mut Cx) {
    super::visual::end(cx);
    // a count names the window that stays
    if let Some(number) = count(cx) {
        let editor = &mut *cx.helix.editor;
        let view = editor.tree.nth(number);
        editor.focus(view);
    }
    let result = only(cx.helix.editor, false);
    report(cx, result);
}

// ----- moving between windows --------------------------------------------------

/// Where the cursor is on the screen, as column and line.
fn cursor_on_screen(editor: &Editor) -> (u16, u16) {
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let area = view.inner_area(doc);
    match view.screen_coords_at_pos(doc, text, cursor) {
        Some(at) => (
            area.x.saturating_add(at.col.min(u16::MAX.into()) as u16),
            area.y.saturating_add(at.row.min(u16::MAX.into()) as u16),
        ),
        None => (area.x, area.y),
    }
}

fn go(cx: &mut Cx, direction: Direction) {
    let steps = count(cx).unwrap_or(1).max(1);
    let editor = &mut *cx.helix.editor;
    let to = editor
        .tree
        .neighbor(direction, steps, cursor_on_screen(editor));
    editor.focus(to);
}

fn go_to(cx: &mut Cx, window: fn(&Editor) -> ViewId) {
    let to = window(cx.helix.editor);
    cx.helix.editor.focus(to);
}

/// `CTRL-W w` and `CTRL-W W`: the next or the previous window, or with a
/// count the window of that number.
fn cycle(cx: &mut Cx, forward: bool) {
    let number = count(cx);
    let editor = &mut *cx.helix.editor;
    if editor.tree.len() == 1 && number != Some(1) {
        return cx.fail();
    }
    let to = match number {
        Some(number) => editor.tree.nth(number),
        None if forward => editor.tree.next(),
        None => editor.tree.prev(),
    };
    editor.focus(to);
}

fn previous_key(cx: &mut Cx) {
    match cx.helix.editor.tree.previous() {
        Some(to) => cx.helix.editor.focus(to),
        None => cx.fail(),
    }
}

// ----- moving windows ----------------------------------------------------------

fn rotate_key(cx: &mut Cx, upwards: bool) {
    super::visual::end(cx);
    let times = count(cx).unwrap_or(1).max(1);
    let result = cx.helix.editor.tree.rotate(upwards, times);
    cx.helix.editor.windows_resized();
    report(cx, result.map_err(message));
}

fn exchange_key(cx: &mut Cx) {
    let number = count(cx);
    let editor = &mut *cx.helix.editor;
    match editor.tree.exchange(number) {
        Some(other) => editor.focus(other),
        None => cx.fail(),
    }
}

fn move_key(cx: &mut Cx, direction: Direction) {
    let size = count(cx).map(|size| size.min(u16::MAX.into()) as u16);
    let result = cx.helix.editor.tree.move_to_edge(direction, size);
    cx.helix.editor.windows_resized();
    report(cx, result.map_err(message));
}

fn message(error: LayoutError) -> String {
    match error {
        LayoutError::OnlyWindow => String::new(),
        LayoutError::SiblingIsSplit => {
            "E443: Cannot rotate when another window is split".to_string()
        }
        LayoutError::NoRoom => NO_ROOM.to_string(),
    }
}

// ----- sizes -------------------------------------------------------------------

/// How a size command reads its number.
#[derive(Clone, Copy)]
pub enum Size {
    /// That many more lines or columns; one without a number.
    More,
    /// That many fewer.
    Less,
    /// Exactly that many; as many as possible without a number.
    Exact,
}

/// Sets the height of the window `view`, as `:resize` does.
pub fn set_height(editor: &mut Editor, view: ViewId, how: Size, number: Option<usize>) {
    let now = usize::from(editor.tree.window_height(view));
    let height = match how {
        Size::More => now.saturating_add(number.unwrap_or(1)),
        Size::Less => now.saturating_sub(number.unwrap_or(1)),
        Size::Exact => number.unwrap_or(usize::MAX),
    };
    editor.tree.set_window_height(view, height);
    editor.windows_resized();
}

/// Sets the width of the window `view`, as `:vertical resize` does.
pub fn set_width(editor: &mut Editor, view: ViewId, how: Size, number: Option<usize>) {
    let now = usize::from(editor.tree.window_width(view));
    let width = match how {
        Size::More => now.saturating_add(number.unwrap_or(1)),
        Size::Less => now.saturating_sub(number.unwrap_or(1)),
        Size::Exact => number.unwrap_or(usize::MAX),
    };
    editor.tree.set_window_width(view, width);
    editor.windows_resized();
}

/// Why `:set` cannot give the size option `opt` the value `value`: a window
/// cannot have a minimum above what the current window is given.
pub fn size_conflict(options: &Options, opt: Opt, value: &Value) -> Option<&'static str> {
    let &Value::Number(number) = value else {
        return None;
    };
    let height = "E591: 'winheight' cannot be smaller than 'winminheight'";
    let width = "E592: 'winwidth' cannot be smaller than 'winminwidth'";
    match opt {
        Opt::Winminheight if number > options.winheight => Some(height),
        Opt::Winheight if number < options.winminheight => Some(height),
        Opt::Winminwidth if number > options.winwidth => Some(width),
        Opt::Winwidth if number < options.winminwidth => Some(width),
        _ => None,
    }
}

fn height_key(cx: &mut Cx, how: Size) {
    let number = count(cx);
    let view = cx.helix.editor.tree.focus;
    set_height(cx.helix.editor, view, how, number);
}

fn width_key(cx: &mut Cx, how: Size) {
    let number = count(cx);
    let view = cx.helix.editor.tree.focus;
    set_width(cx.helix.editor, view, how, number);
}

fn equalize_key(cx: &mut Cx) {
    cx.helix.editor.tree.equalize();
    cx.helix.editor.windows_resized();
}

/// `z{height}<CR>`: makes the current window `height` lines high.
fn height_by_z(cx: &mut Cx) {
    if let Some(height) = cx.inner_count {
        let view = cx.helix.editor.tree.focus;
        set_height(cx.helix.editor, view, Size::Exact, Some(height));
    }
}

// ----- Ex commands -------------------------------------------------------------

/// The Ex commands of this family: `:split`, `:vsplit`, `:new`, `:vnew`,
/// `:only`, `:close`, `:hide`, `:resize` and `:vertical`.
pub mod ex {
    use helix_core::command_line::Args;
    use helix_view::tree::Layout;

    use super::Size;
    use crate::{commands::typed, compositor, ui::PromptEvent};

    /// The commands, each with the shortest name vim accepts for it.
    const COMMANDS: [(&str, &str); 9] = [
        ("split", "sp"),
        ("vsplit", "vs"),
        ("new", "new"),
        ("vnew", "vne"),
        ("only", "on"),
        ("close", "clo"),
        ("hide", "hid"),
        ("resize", "res"),
        ("vertical", "vert"),
    ];

    /// A command line taken apart: `[count]name[!] arguments`.
    struct Line<'a> {
        count: Option<usize>,
        name: &'static str,
        bang: bool,
        arguments: &'a str,
    }

    /// Reads `line` as one of the commands of this family, by its name or
    /// an abbreviation vim accepts.
    fn parse(line: &str) -> Option<Line<'_>> {
        let line = line.trim_start_matches([' ', '\t', ':']);
        let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let count = match &line[..digits] {
            "" => None,
            digits => Some(digits.parse().ok()?),
        };
        let rest = line[digits..].trim_start();
        let letters = rest.len()
            - rest
                .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                .len();
        let typed = &rest[..letters];
        let &(name, _) = COMMANDS
            .iter()
            .find(|(name, short)| name.starts_with(typed) && typed.len() >= short.len())?;
        let rest = &rest[letters..];
        let (bang, rest) = match rest.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, rest),
        };
        // the name ends where the arguments begin
        let sized =
            name == "resize" && rest.starts_with(|c: char| "+-".contains(c) || c.is_ascii_digit());
        if !(rest.is_empty() || rest.starts_with([' ', '\t']) || sized) {
            return None;
        }
        Some(Line {
            count,
            name,
            bang,
            arguments: rest.trim(),
        })
    }

    /// Runs `line` if it is a command of this family, with the count and the
    /// `!` it may have. `None` if it is another command.
    pub fn run(
        cx: &mut compositor::Context,
        line: &str,
        event: PromptEvent,
    ) -> Option<anyhow::Result<()>> {
        let line = parse(line)?;
        if event != PromptEvent::Validate {
            return Some(Ok(()));
        }
        Some(match execute(cx, line, false) {
            Ok(()) => Ok(()),
            Err(Failure::Message(message)) => {
                // vim's message as it is, without the name of the command
                cx.editor.set_error(message);
                Ok(())
            }
            Err(Failure::Other(error)) => Err(error),
        })
    }

    enum Failure {
        /// An error in vim's words.
        Message(String),
        Other(anyhow::Error),
    }

    impl From<String> for Failure {
        fn from(message: String) -> Self {
            Failure::Message(message)
        }
    }

    const TRAILING: &str = "E488: Trailing characters";

    fn execute(cx: &mut compositor::Context, line: Line, vertical: bool) -> Result<(), Failure> {
        let Line {
            count,
            name,
            bang,
            arguments,
        } = line;
        let editor = &mut *cx.editor;
        // the window a count names
        let window = |editor: &helix_view::Editor| match count {
            Some(number) => super::window(editor, number).ok_or("E16: Invalid range".to_string()),
            None => Ok(editor.tree.focus),
        };
        let no_arguments = || match arguments {
            "" => Ok(()),
            _ => Err(format!("{TRAILING}: {arguments}")),
        };
        match name {
            "vertical" => {
                if crate::vim::buffers::run_vertical(cx, arguments).is_some() {
                    return Ok(());
                }
                let line = parse(arguments)
                    .filter(|line| line.name != "vertical")
                    .ok_or_else(|| format!("E492: Not an editor command: {arguments}"))?;
                return execute(cx, line, true);
            }
            // a `!` changes nothing for these
            "split" | "vsplit" | "new" | "vnew" => {
                let layout = if vertical || name.starts_with('v') {
                    Layout::Vertical
                } else {
                    Layout::Horizontal
                };
                let new = name.ends_with("new");
                if arguments.is_empty() && new {
                    super::new(editor, layout, count)?;
                } else if arguments.is_empty() {
                    super::split(editor, layout, count)?;
                } else {
                    // the file is opened as by the commands inherited from
                    // Helix, in a window of the size asked for
                    let arguments = &crate::vim::files::expand_names(editor, arguments)?;
                    let from = helix_view::view!(editor).doc;
                    let known: Vec<_> = editor.documents().map(|doc| doc.id()).collect();
                    super::prepare_split(editor, layout, count)?;
                    let command = match layout {
                        Layout::Vertical => "vsplit",
                        Layout::Horizontal => "hsplit",
                    };
                    let command = typed::TYPABLE_COMMAND_MAP[command];
                    let result =
                        typed::execute_command(cx, command, arguments, PromptEvent::Validate);
                    cx.editor.tree.size_next_split(None);
                    result.map_err(Failure::Other)?;
                    let opened = helix_view::view!(cx.editor).doc;
                    if !known.contains(&opened) {
                        crate::vim::files::name_as_typed(cx.editor, opened, arguments);
                    }
                    crate::vim::files::alternate_from(cx.editor, from);
                }
            }
            "only" => {
                no_arguments()?;
                let view = window(editor)?;
                editor.focus(view);
                super::only(editor, bang)?;
            }
            "close" => {
                no_arguments()?;
                let view = window(editor)?;
                super::close(editor, view, bang)?;
            }
            // the buffer is hidden whatever `hidden` says
            "hide" => {
                no_arguments()?;
                let view = window(editor)?;
                super::close(editor, view, true)?;
            }
            "resize" => {
                let view = window(editor)?;
                let (how, number) = match arguments.as_bytes().first() {
                    Some(b'+') => (Size::More, &arguments[1..]),
                    Some(b'-') => (Size::Less, &arguments[1..]),
                    _ => (Size::Exact, arguments),
                };
                // as vim reads it: the digits at the start, 0 without any
                let digits = number.trim_start_matches(|c: char| c.is_ascii_digit());
                let digits = &number[..number.len() - digits.len()];
                let number = match digits.parse() {
                    Ok(number) => Some(number),
                    Err(_) if arguments.is_empty() => None,
                    Err(_) => Some(0),
                };
                if vertical {
                    super::set_width(editor, view, how, number);
                } else {
                    super::set_height(editor, view, how, number);
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    /// The commands as entries of the command list: `name` is run with the
    /// arguments of `args`.
    fn listed(
        cx: &mut compositor::Context,
        name: &str,
        args: Args,
        event: PromptEvent,
    ) -> anyhow::Result<()> {
        let line = format!("{name} {}", args.first().unwrap_or_default());
        run(cx, &line, event).unwrap_or(Ok(()))
    }

    macro_rules! listed {
        ($($function:ident => $name:literal;)*) => {
            $(
                pub fn $function(
                    cx: &mut compositor::Context,
                    args: Args,
                    event: PromptEvent,
                ) -> anyhow::Result<()> {
                    listed(cx, $name, args, event)
                }
            )*
        };
    }

    listed! {
        split => "split";
        vsplit => "vsplit";
        new => "new";
        vnew => "vnew";
        only => "only";
        only_bang => "only!";
        close => "close";
        close_bang => "close!";
        hide => "hide";
        resize => "resize";
        vertical => "vertical";
    }
}
