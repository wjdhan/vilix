//! Family `macros` (tickets 50 and 21): recording into a register and
//! executing one.
//!
//! A macro is the text of a register. `q{register}` records what is typed,
//! as it is typed and before any mapping, until `q`; `@{register}` puts the
//! text of a register into the [typeahead queue](super::typeahead), where
//! it is read as if it were typed, mappings applied. A command that fails
//! drops what waits there, and with it the rest of the register and of its
//! count.
//!
//! `:normal` types its argument the same way, and `@:` runs the Ex command
//! line entered last again. In linewise Visual mode `@{register}` and `Q`
//! are `:'<,'>normal! @{register}`, as the Oracle maps them.
//!
//! A key is the character it types: a control key its control character,
//! `<Esc>` the character 0x1B. A key that types no character (an arrow, a
//! function key, `<BS>`) is its name in vim key notation after the
//! character [`NAMED`], which no key types: text that only looks like a
//! key name stays text. This differs from the Oracle, which keeps such
//! keys as codes of its own.

use helix_view::{
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    register::{Content, RegisterKind},
    Editor,
};

use super::{cmdline, ex, keys, text, Arg, Bindings, Command, Cx, Engine, State};
use crate::{compositor, ui::PromptEvent};
use helix_core::command_line::Args;
use helix_view::document::Mode;

/// Stands in the text of a register before the name of a key that types
/// no character, as in `\u{80}<Up>`.
pub const NAMED: char = '\u{80}';

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    let execute_arg = Arg::Char(&[
        ("a-z A-Z 0-9 \".*+-:", "Execute register"),
        ("@", "Last executed register"),
    ]);
    let record = Command {
        arg: Arg::Char(&[("a-z A-Z 0-9 \"", "Record macro (uppercase appends)")]),
        ..Command::new(record)
    };
    bindings.normal("q", record);
    bindings.visual("q", record);
    bindings.normal(
        "@",
        Command {
            arg: execute_arg,
            ..Command::new(execute)
        },
    );
    bindings.normal("Q", Command::new(execute_recorded));
    bindings.visual(
        "@",
        Command {
            arg: execute_arg,
            ..Command::new(visual_execute)
        },
    );
    bindings.visual("Q", Command::new(visual_execute_recorded));
}

/// What the family remembers between its commands.
#[derive(Default)]
pub(super) struct Memory {
    /// The register executed last: what `@@` executes.
    executed: Option<char>,
    /// The register recorded last: what `Q` executes.
    recorded: Option<char>,
}

/// The text a key is in a register.
fn text_of(key: &KeyEvent, text: &mut String) {
    let control = |c: char| match c {
        'a'..='z' => Some(char::from(c as u8 - 0x60)),
        '@' | '[' | '\\' | ']' | '^' | '_' => Some(char::from(c as u8 - 0x40)),
        '?' => Some('\x7f'),
        _ => None,
    };
    let c = match (key.code, key.modifiers) {
        (KeyCode::Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) if c != NAMED => Some(c),
        (KeyCode::Char(c), KeyModifiers::CONTROL) => control(c.to_ascii_lowercase()),
        (KeyCode::Esc, KeyModifiers::NONE) => Some('\x1b'),
        (KeyCode::Enter, KeyModifiers::NONE) => Some('\r'),
        (KeyCode::Tab, KeyModifiers::NONE) => Some('\t'),
        _ => None,
    };
    match c {
        Some(c) => text.push(c),
        None => {
            text.push(NAMED);
            text.push_str(&keys::name(key));
        }
    }
}

/// The keys that type `text`, the text of a register.
pub fn keys_of(text: &str) -> Vec<KeyEvent> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if c == NAMED && after.starts_with('<') {
            // a name is read as the one key it names
            let name = after.find('>').map_or("", |end| &after[..=end]);
            if let [key] = keys::parse(name)[..] {
                out.push(key);
                rest = &after[name.len()..];
                continue;
            }
        }
        out.push(cmdline::key_of(c));
        rest = after;
    }
    out
}

/// `q{register}`: what is typed from now on is recorded for the register.
/// An uppercase name appends to the register.
fn record(cx: &mut Cx) {
    let name = cx
        .arg
        .filter(|name| name.is_ascii_alphanumeric() || *name == '"');
    let Some(name) = name else {
        return cx.fail();
    };
    // what was typed ahead is typed while recording
    let typed = cx.state.typeahead.typed_waiting().collect();
    cx.helix.editor.macro_recording = Some((name, typed));
}

/// `q` while recording: what was typed since `q{register}` is the text of
/// the register, without the keys that ended it. The register the unnamed
/// one shows stays the same.
pub(super) fn stop(state: &mut State, editor: &mut Editor) {
    let Some((name, mut typed)) = editor.macro_recording.take() else {
        return;
    };
    let ending = state.typeahead.typed_since_last();
    typed.truncate(typed.len().saturating_sub(ending));
    let mut text = String::new();
    for key in &typed {
        text_of(key, &mut text);
    }
    let register = match name.to_ascii_lowercase() {
        '"' => '0',
        register => register,
    };
    state.macros.recorded = Some(register);
    let appended = name
        .is_ascii_uppercase()
        .then(|| editor.registers.content(Some(register), editor))
        .flatten();
    let content = match appended {
        // what was typed goes on in the last line, whatever the type
        Some(mut old) => {
            let end = match old.kind {
                RegisterKind::Linewise if old.text.ends_with('\n') => old.text.len() - 1,
                _ => old.text.len(),
            };
            old.text.insert_str(end, &text);
            old
        }
        None => Content::new(text, RegisterKind::Charwise),
    };
    editor.registers.set(register, content);
}

/// `@{register}`: types the text of the register, as often as the count.
/// `@@` is the register executed last.
fn execute(cx: &mut Cx) {
    let register = match cx.arg {
        Some('@') => match cx.state.macros.executed {
            Some(register) => register,
            None => {
                cx.helix
                    .editor
                    .set_error("E748: No previously used register");
                return cx.fail();
            }
        },
        Some(name) if name.is_ascii_alphanumeric() || "\".*+-:".contains(name) => {
            name.to_ascii_lowercase()
        }
        // The black-hole and search registers contribute no keys.
        Some('_' | '/') | None => return,
        // No expression evaluator: do not run the rest as if it succeeded.
        Some('=') => return cx.fail(),
        Some(name) => {
            cx.helix
                .editor
                .set_error(format!("E354: Invalid register name: '{name}'"));
            return cx.fail();
        }
    };
    execute_register(cx, register, false);
}

/// `@{register}` in Visual mode. In linewise Visual mode the register is
/// executed at each of the selected lines, whatever the count; in the
/// other two its text is typed in Visual mode.
fn visual_execute(cx: &mut Cx) {
    if cx.helix.editor.mode == Mode::VisualLine {
        let keys = cx.arg.map(cmdline::key_of);
        return at_selected_lines(cx, keys);
    }
    let line = match cx.arg {
        Some(':') => true,
        Some('@') => cx.state.macros.executed == Some(':'),
        _ => false,
    };
    if line {
        // as `:` in Visual mode: the line runs with the range `'<,'>`
        let count = cx.count;
        ex::leave_visual(cx);
        cx.count = count;
        return execute_register(cx, ':', true);
    }
    execute(cx);
}

/// `Q` in Visual mode: as `@{register}` there, with the register recorded
/// last.
fn visual_execute_recorded(cx: &mut Cx) {
    if cx.helix.editor.mode == Mode::VisualLine {
        let keys = cx.state.macros.recorded.map(cmdline::key_of);
        return at_selected_lines(cx, keys);
    }
    execute_recorded(cx);
}

/// `:'<,'>normal! @{register}`, for linewise Visual mode: Visual mode
/// ends, and `@` and the key after it are typed at each line that was
/// selected. Without that key the `@` is a command that is not finished.
fn at_selected_lines(cx: &mut Cx, register: Option<KeyEvent>) {
    let (anchor, head) = (cx.state.visual_anchor, cx.cursor());
    ex::leave_visual(cx);
    let (first, last) = cx.with_text(|t| {
        let (anchor, head) = (text::line_of(t, anchor), text::line_of(t, head));
        (anchor.min(head) + 1, anchor.max(head) + 1)
    });
    let keys = std::iter::once(cmdline::key_of('@'))
        .chain(register)
        .collect();
    let bound = bound(cx.helix.editor);
    if !cx
        .state
        .typeahead
        .normal(keys, Some((first, last)), false, bound)
    {
        cx.helix.editor.set_error(TOO_DEEP);
        cx.fail();
    }
}

const TOO_DEEP: &str = "E192: Recursive use of :normal too deep";

/// How deep executed registers and `:normal` commands go: `maxmapdepth`.
fn bound(editor: &Editor) -> usize {
    usize::try_from(editor.options.maxmapdepth).unwrap_or(1)
}

/// `:[range]normal[!] {keys}`: asks the engine to type the keys when the
/// Ex line is over, with mappings if `remap`.
pub fn ex_normal(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
    remap: bool,
) -> anyhow::Result<()> {
    if event != PromptEvent::Validate {
        return Ok(());
    }
    let keys = args.first().unwrap_or_default();
    let keys = keys.trim_start_matches([' ', '\t']);
    if keys.is_empty() {
        cx.editor.set_error("E471: Argument required");
        return Ok(());
    }
    // a closed fold a range of two addresses starts or ends in is taken
    // whole
    let lines = cx.editor.ex.range.map(|range| {
        if range.addresses < 2 {
            return (range.start, range.end);
        }
        let (first, last) = ex::line::lines(cx.editor);
        (first + 1, last + 1)
    });
    if cx.editor.ex.entered && cx.editor.ex.normal_of.is_none() {
        cx.editor.ex.normal_of = cx.editor.registers.newest(':');
        cx.editor.ex.normal_is_held = false;
    }
    cx.editor.ex.normal.push(helix_view::ex::Normal {
        keys: keys.to_string(),
        lines,
        remap,
    });
    Ok(())
}

impl Engine {
    /// Puts what the `:normal` commands of the Ex line that ran asked for
    /// into the typeahead queue.
    pub fn type_normal(&mut self, editor: &mut Editor) {
        let bound = bound(editor);
        // a `:global` or a `:cdo` whose command asked goes on when the
        // keys are over
        let waits = helix_view::ex::GlobalWaits::Keys;
        let waiting = matches!(&editor.ex.global, Some(global) if global.waits == waits)
            || matches!(&editor.ex.list_do, Some(run) if run.waits == waits);
        if waiting && !editor.ex.normal.is_empty() {
            self.state.typeahead.resume();
        }
        // each goes in front of what waits: the first one last
        for normal in std::mem::take(&mut editor.ex.normal).into_iter().rev() {
            let keys = keys_of(&normal.keys);
            let typeahead = &mut self.state.typeahead;
            if typeahead.normal(keys, normal.lines, normal.remap, bound) {
                editor.ex.normal_depth += 1;
            } else {
                editor.set_error(TOO_DEEP);
            }
        }
        if editor.ex.normal_depth == 0 {
            editor.ex.normal_of = None;
        }
    }

    /// The keys of a `:normal` with a range are typed at `line` next, from
    /// 1: the cursor goes to its start. A line the buffer has no more is
    /// its last one.
    pub fn normal_at_line(&mut self, editor: &mut Editor, line: usize) {
        if !editor.tree.contains(editor.tree.focus) {
            return;
        }
        let start = {
            let (_, doc) = helix_view::current_ref!(editor);
            let t = doc.text().slice(..);
            let last = text::last_line(t);
            let at = if line > last + 1 {
                super::fold::closed_at(editor, last).map_or(last, |(first, _)| first)
            } else {
                line.saturating_sub(1)
            };
            text::line_start(t, at)
        };
        super::set_cursor(editor, start);
        self.state.want_column = None;
    }
}

/// `Q`: executes the register recorded last, as often as the count.
fn execute_recorded(cx: &mut Cx) {
    match cx.state.macros.recorded {
        Some(register) => execute_register(cx, register, false),
        None => cx.fail(),
    }
}

/// Executes `register`, as often as the count. `selected` is for the
/// register `:` in Visual mode: the line runs with the lines that were
/// selected as its range, and without a range the times after that.
fn execute_register(cx: &mut Cx, register: char, selected: bool) {
    cx.state.macros.executed = Some(register);
    let editor = &mut *cx.helix.editor;
    if register == ':'
        && !editor.ex.normal_is_held
        && editor.ex.normal_of.is_some()
        && editor.ex.normal_of == editor.registers.newest(':')
    {
        // typed by the `:normal` of the line entered last: the register
        // holds the line entered before that one, and goes on holding it
        editor.registers.forget_newest(':');
    }
    let text = editor
        .registers
        .content(Some(register), editor)
        .map(|content| content.text)
        .filter(|text| !text.is_empty());
    let Some(text) = text else {
        if register == ':' {
            editor.set_error("E30: No previous command line");
        }
        return cx.fail();
    };
    let bound = bound(editor);
    let count = cx.count1();
    let typeahead = &mut cx.state.typeahead;
    let executed = match register {
        // the Ex command line entered last runs again
        ':' if selected => {
            (count == 1 || typeahead.execute_line(&text, count - 1, bound))
                && typeahead.execute_line(&format!("'<,'>{text}"), 1, bound)
        }
        ':' => typeahead.execute_line(&text, count, bound),
        _ => typeahead.execute_register(keys_of(&text), count, bound),
    };
    if !executed {
        let editor = &mut *cx.helix.editor;
        editor.set_error("E132: Register executes itself too deep: see 'maxmapdepth'");
        cx.fail();
    }
}
