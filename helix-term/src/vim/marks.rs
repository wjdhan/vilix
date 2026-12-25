//! Family `marks` (ticket 18): marks. The jumplist and the changelist are in [`super::jumps`].
//!
//! A mark is a line and a byte column, kept by the buffer
//! ([`helix_view::marks`]), by the window (the mark `'`) or by the editor
//! (`A`–`Z` and `0`–`9`, which name a file as well). `'{mark}` and
//! `` `{mark} `` are Motions; in Normal mode they are commands, because
//! only there a mark leads to another file.

use helix_view::{
    editor::Action,
    input::KeyEvent,
    marks::{GlobalMarks, Pos},
    DocumentId, Editor,
};

use super::{
    jumps, motions, set_cursor, text, Arg, Bindings, Command, Cx, Motion, MotionCx, MotionKind,
    Target,
};

const HEADING: &str = "mark line  col file/text";
pub const NOT_SET: &str = "E20: Mark not set";
const INVALID_LINE: &str = "E19: Mark has invalid line number";

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.describe_normal(&[
        ("'", "Line of mark"),
        ("`", "Position of mark"),
        ("['", "Previous marked line"),
        ("]'", "Next marked line"),
        ("[`", "Previous mark"),
        ("]`", "Next mark"),
        ("g'", "Line of mark, keep jumplist"),
        ("g`", "Position of mark, keep jumplist"),
    ]);
    bindings.normal(
        "m",
        Command {
            arg: Arg::Char(&[
                ("a-z", "Set mark in buffer"),
                ("A-Z 0-9", "Set file mark"),
                ("' ` [ ] \" < >", "Set special mark"),
            ]),
            ..Command::new(set)
        },
    );

    type Run = fn(&MotionCx) -> Option<Target>;
    type Binding = (&'static str, Run, fn(&mut Cx), bool);
    let to_mark: [Binding; 4] = [
        ("'", |cx| mark(cx, true), |cx| go(cx, true, true), true),
        ("`", |cx| mark(cx, false), |cx| go(cx, false, true), true),
        ("g'", |cx| mark(cx, true), |cx| go(cx, true, false), false),
        ("g`", |cx| mark(cx, false), |cx| go(cx, false, false), false),
    ];
    let arg = Arg::Char(&[
        ("a-z A-Z 0-9", "Jump to mark"),
        ("' `", "Previous jump position"),
        ("[ ] < >", "Change or selection boundary"),
        ("\" ^ .", "Last cursor, insertion or change"),
        ("( ) { }", "Sentence or paragraph boundary"),
    ]);
    for (keys, run, command, jump) in to_mark {
        bindings.motion(keys, Motion { run, arg, jump });
        bindings.normal_for_motion(
            keys,
            Command {
                arg,
                ..Command::new(command)
            },
        );
    }

    bindings.motion("]'", Motion::jump(|cx| neighbour(cx, true, true)));
    bindings.motion("]`", Motion::jump(|cx| neighbour(cx, true, false)));
    bindings.motion("['", Motion::jump(|cx| neighbour(cx, false, true)));
    bindings.motion("[`", Motion::jump(|cx| neighbour(cx, false, false)));
}

/// The keys of a command as the dot command types them again. The name of
/// the mark that `g'` and ``g` `` go to is not among them: the Oracle reads
/// it anew, from what is typed after `.`, or from what the Change inserted.
pub(super) fn keys_of_change(keys: &[KeyEvent]) -> &[KeyEvent] {
    match keys {
        [g, quote, _]
            if g.unmodified_char() == Some('g')
                && matches!(quote.unmodified_char(), Some('\'' | '`')) =>
        {
            &keys[..2]
        }
        _ => keys,
    }
}

/// Line, from 0, and byte column of the cursor.
pub fn cursor_pos(editor: &Editor) -> Pos {
    let (_, doc) = helix_view::current_ref!(editor);
    text::coords(doc.text().slice(..), super::cursor(editor))
}

/// Where a mark is.
pub enum Place {
    /// In the current buffer.
    Here(Pos),
    /// In a buffer that is open, or in the file `path` that is not.
    Elsewhere {
        doc: Option<DocumentId>,
        path: Option<std::path::PathBuf>,
        pos: Pos,
    },
}

/// The names `:marks` lists after `'`, the lowercase and the file marks.
pub const SPECIAL: &str = "\"[]^.<>";

/// Whether `name` is a mark that can be asked for.
pub fn is_name(name: char) -> bool {
    name.is_ascii_alphanumeric() || SPECIAL.contains(name) || "'`(){}".contains(name)
}

/// The mark `name`, which is not one of `( ) { }`. `None` if it is not set.
pub fn place(editor: &Editor, name: char) -> Option<Place> {
    let (view, doc) = helix_view::current_ref!(editor);
    let here = match name {
        '\'' | '`' => view.pcmark(doc),
        '[' => doc.change_marks[0],
        ']' => doc.change_marks[1],
        name if GlobalMarks::is_name(name) => {
            let mark = editor.global_marks.get(name)?;
            let other = mark.doc.filter(|&id| id != doc.id());
            return Some(match (mark.doc, other) {
                (Some(_), None) => Place::Here(mark.pos(&doc.marks)),
                (_, other) => Place::Elsewhere {
                    doc: other,
                    path: mark.path.clone(),
                    pos: match other.and_then(|id| editor.document(id)) {
                        Some(other) => mark.pos(&other.marks),
                        None => mark.pos_in_file(),
                    },
                },
            });
        }
        name => doc.marks.get(name),
    };
    here.map(Place::Here)
}

/// The mark `name` in the current buffer, for the Motions.
fn here(cx: &MotionCx, name: char) -> Result<Pos, &'static str> {
    if let '(' | ')' | '{' | '}' = name {
        // where the Motion of that name goes from the cursor
        let target = motions::boundary(
            &MotionCx {
                count: 1,
                has_count: false,
                operator: false,
                operator_char: None,
                ..cx.clone()
            },
            name,
        );
        return target
            .map(|target| text::coords(cx.text, target.pos))
            .ok_or(NOT_SET);
    }
    match place(cx.editor, name) {
        Some(Place::Here(pos)) => Ok(pos),
        // an Operator does not follow a mark into another file
        Some(Place::Elsewhere { .. }) | None => Err(NOT_SET),
    }
}

/// Where the cursor goes for a mark at `pos`: with `line` to the first
/// character of its line that is not a blank.
fn target_at(cx: &MotionCx, (line, column): Pos, linewise: bool) -> Result<Target, &'static str> {
    if line > text::last_line(cx.text) {
        return Err(INVALID_LINE);
    }
    let (pos, kind) = if linewise {
        (text::first_nonblank(cx.text, line), MotionKind::Linewise)
    } else {
        (
            // a mark after the end of its line is on its last character,
            // for an Operator too
            text::at_coords(cx.text, (line, column)).min(text::line_last_char(cx.text, line)),
            MotionKind::Exclusive,
        )
    };
    Ok(Target {
        pos,
        kind,
        want_column: None,
        takes_line_break: false,
        failed: false,
    })
}

/// `'{mark}` and `` `{mark} ``.
fn mark(cx: &MotionCx, linewise: bool) -> Option<Target> {
    let found = cx
        .arg
        .filter(|&name| is_name(name))
        .ok_or(NOT_SET)
        .and_then(|name| here(cx, name))
        .and_then(|pos| target_at(cx, pos, linewise));
    match found {
        Ok(target) => Some(target),
        Err(error) => {
            cx.error.set(Some(error));
            None
        }
    }
}

/// `'{mark}`, `` `{mark} `` and their `g` forms in Normal mode. With
/// `context` the position left is the mark `'`.
fn go(cx: &mut Cx, linewise: bool, context: bool) {
    let Some(name) = cx.arg.filter(|&name| is_name(name)) else {
        cx.helix.editor.set_error(NOT_SET);
        return cx.fail();
    };
    let elsewhere = match place(cx.helix.editor, name) {
        Some(Place::Elsewhere { doc, path, pos }) => Some((doc, path, pos)),
        _ => None,
    };
    if let Some((doc, path, pos)) = elsewhere {
        // going to another file leaves the mark `'` in this one
        let editor = &mut *cx.helix.editor;
        let opened = match (doc, path) {
            (Some(doc), _) => {
                if context {
                    jumps::set_pcmark(editor);
                }
                editor.show_document(editor.tree.focus, doc);
                true
            }
            (None, Some(path)) => match editor.open(&path, Action::Load) {
                Ok(doc) => {
                    if context {
                        jumps::set_pcmark(editor);
                    }
                    editor.show_document(editor.tree.focus, doc);
                    true
                }
                Err(error) => {
                    editor.set_error(error.to_string());
                    false
                }
            },
            (None, None) => false,
        };
        if !opened {
            return cx.fail();
        }
        let (_, doc) = helix_view::current_ref!(editor);
        let text = doc.text().slice(..);
        let line = pos.0.min(text::last_line(text));
        let pos = if linewise {
            text::first_nonblank(text, line)
        } else {
            text::at_coords(text, (line, pos.1))
        };
        return cx.set_cursor(pos);
    }

    let found = {
        let editor = &*cx.helix.editor;
        let (_, doc) = helix_view::current_ref!(editor);
        let error = std::cell::Cell::new(None);
        let last_find = std::cell::Cell::new(None);
        let text = doc.text().slice(..);
        let motion_cx = MotionCx {
            editor,
            line_ending: doc.line_ending,
            text,
            pos: text::on_character(text, super::cursor(editor)),
            count: 1,
            has_count: false,
            operator: false,
            operator_char: None,
            virtual_space: super::VirtualSpace::of(editor),
            last_find: &last_find,
            want_column: 0,
            tab_width: doc.tab_width(),
            arg: Some(name),
            error: &error,
            jumps: None,
        };
        mark(&motion_cx, linewise).ok_or(error.take().unwrap_or(NOT_SET))
    };
    match found {
        Ok(target) => {
            if context {
                jumps::set_pcmark(cx.helix.editor);
            }
            cx.set_cursor(target.pos);
        }
        Err(error) => {
            cx.helix.editor.set_error(error);
            cx.fail();
        }
    }
}

/// `m{mark}`.
fn set(cx: &mut Cx) {
    let Some(name) = cx.arg else {
        return cx.fail();
    };
    let pos = cursor_pos(cx.helix.editor);
    if !set_at(cx.helix.editor, name, pos) {
        cx.fail();
    }
}

/// Sets the mark `name` at `pos` of the current buffer. Returns whether
/// `name` is a mark that can be set.
pub fn set_at(editor: &mut Editor, name: char, pos: Pos) -> bool {
    let (view, doc) = helix_view::current!(editor);
    match name {
        '\'' | '`' => {
            view.jumps.push(helix_view::view::JumpEntry::new(doc, pos));
            // it stays even when the cursor does not move
            view.jumps.keep_pcmark();
        }
        '[' => doc.change_marks[0] = Some(pos),
        ']' => doc.change_marks[1] = Some(pos),
        // the marks vim sets itself only
        '^' | '.' => return false,
        name if GlobalMarks::is_name(name) => {
            let path = doc.path().map(|path| path.to_path_buf());
            editor
                .global_marks
                .set(name, doc.id(), path, &doc.marks, pos);
        }
        name => return doc.marks.set(name, pos),
    }
    true
}

/// Insert mode was left with the cursor at `pos`: the mark `^`.
pub(super) fn insert_left(editor: &mut Editor, pos: Pos) {
    helix_view::doc_mut!(editor).marks.set('^', pos);
}

/// `]'`, `` ]` ``, `['` and `` [` ``: to the `count`th lowercase mark after
/// or before the cursor, or as far as there are marks.
fn neighbour(cx: &MotionCx, forward: bool, linewise: bool) -> Option<Target> {
    let (_, doc) = helix_view::current_ref!(cx.editor);
    let marks = doc.marks.named();
    let mut pos = text::coords(cx.text, cx.pos);
    for _ in 0..cx.count {
        // by lines, a mark of the line of the cursor is not the next one
        let from = match (linewise, forward) {
            (false, _) => pos,
            (true, true) => (pos.0, usize::MAX),
            (true, false) => (pos.0, 0),
        };
        let next = if forward {
            marks
                .iter()
                .map(|&(_, at)| at)
                .filter(|&at| at > from)
                .min()
        } else {
            marks
                .iter()
                .map(|&(_, at)| at)
                .filter(|&at| at < from)
                .max()
        };
        match next {
            Some(next) => pos = next,
            None => break,
        }
    }
    target_at(cx, pos, linewise).ok()
}

/// Moves the cursor to the character at a line and a byte column.
pub(super) fn set_cursor_at(editor: &mut Editor, pos: Pos) {
    let at = {
        let (_, doc) = helix_view::current_ref!(editor);
        text::at_coords(doc.text().slice(..), pos)
    };
    set_cursor(editor, at);
}

// ----- :marks and :delmarks -------------------------------------------------------

/// The text of the line `line` as the listings show it: without its indent.
pub(super) fn line_text(doc: &helix_view::Document, line: usize) -> String {
    let text = doc.text().slice(..);
    if line > text::last_line(text) {
        return String::new();
    }
    let (start, end) = (text::line_start(text, line), text::line_end(text, line));
    text.slice(start..end)
        .to_string()
        .trim_start_matches([' ', '\t'])
        .to_string()
}

/// What `:marks` shows: every mark that is set, or those named in `names`.
/// `Err` is the message when there is none.
pub fn listing(editor: &Editor, names: &str) -> Result<String, String> {
    let (_, doc) = helix_view::current_ref!(editor);
    let wanted = |name: char| names.is_empty() || names.contains(name);
    let mut out = String::new();
    let all = std::iter::once('\'')
        .chain('a'..='z')
        .chain('A'..='Z')
        .chain('0'..='9')
        .chain(SPECIAL.chars());
    for name in all.filter(|&name| wanted(name)) {
        let location = if matches!(name, '<' | '>') {
            doc.marks.visual_bounds()[usize::from(name == '>')].map(Place::Here)
        } else {
            place(editor, name)
        };
        let (pos, shown) = match location {
            Some(Place::Here(pos)) => (pos, line_text(doc, pos.0)),
            Some(Place::Elsewhere { doc, path, pos }) => {
                let name = doc
                    .and_then(|id| editor.document(id))
                    .map(|doc| doc.display_name().into_owned())
                    .or_else(|| path.map(|path| path.display().to_string()));
                (pos, name.unwrap_or_default())
            }
            None => continue,
        };
        out.push_str(&format!("\n {name} {:6} {:4} {shown}", pos.0 + 1, pos.1));
    }
    if !out.is_empty() {
        Ok(format!("{HEADING}{out}"))
    } else if names.is_empty() {
        Err("No marks set".into())
    } else {
        Err(format!("E283: No marks matching \"{names}\""))
    }
}

/// `:delmarks {marks}` and, with `all`, `:delmarks!`. `Err` is the message
/// for arguments vim refuses.
pub fn delete(editor: &mut Editor, names: &str, all: bool) -> Result<(), String> {
    let doc = helix_view::doc_mut!(editor);
    match (all, names.is_empty()) {
        (true, true) => {
            doc.marks.clear();
            doc.change_marks = [None; 2];
            return Ok(());
        }
        (true, false) => return Err("E474: Invalid argument".into()),
        (false, true) => return Err("E471: Argument required".into()),
        (false, false) => {}
    }
    let chars: Vec<char> = names.chars().collect();
    let invalid = |at: usize| {
        let rest: String = chars[at..].iter().collect();
        Err(format!("E475: Invalid argument: {rest}"))
    };
    let mut at = 0;
    while at < chars.len() {
        let name = chars[at];
        if name.is_ascii_alphanumeric() {
            let same_class = |other: char| {
                (name.is_ascii_lowercase() && other.is_ascii_lowercase())
                    || (name.is_ascii_uppercase() && other.is_ascii_uppercase())
                    || (name.is_ascii_digit() && other.is_ascii_digit())
            };
            let last = if chars.get(at + 1) == Some(&'-') {
                match chars.get(at + 2) {
                    Some(&last) if same_class(last) && last >= name => last,
                    _ => return invalid(at),
                }
            } else {
                name
            };
            for name in name..=last {
                if GlobalMarks::is_name(name) {
                    editor.global_marks.delete(name);
                } else {
                    helix_view::doc_mut!(editor).marks.delete(name);
                }
            }
            at += if last == name && chars.get(at + 1) != Some(&'-') {
                1
            } else {
                3
            };
            continue;
        }
        let doc = helix_view::doc_mut!(editor);
        match name {
            '[' => doc.change_marks[0] = None,
            ']' => doc.change_marks[1] = None,
            '"' | '^' | '.' | '<' | '>' => doc.marks.delete(name),
            ' ' => {}
            // a `"` is written with a backslash, which a comment begins
            // without
            '\\' if chars.get(at + 1) == Some(&'"') => {}
            _ => return invalid(at),
        }
        at += 1;
    }
    Ok(())
}

/// The Ex commands of this family: `:marks`, `:delmarks`, `:jumps`,
/// `:clearjumps` and `:changes`.
pub mod ex {
    use helix_core::command_line::Args;
    use helix_view::info::Info;

    use crate::{compositor, guidance::Label, ui::PromptEvent, vim::jumps};

    /// Shows a listing, whose first line is its heading, or the message
    /// there is in its place.
    fn show(cx: &mut compositor::Context, title: Label, listing: Listing) {
        match listing {
            Ok(listing) => {
                let lines: Vec<(&str, &str)> =
                    listing.lines().skip(1).map(|line| (line, "")).collect();
                let mut info = Info::new(title.get(cx.editor.config().info_language), &lines);
                info.width = info
                    .width
                    .min(cx.editor.tree.area().width.saturating_sub(4));
                cx.editor.show_output(info);
            }
            // vim's message as it is, without the name of the command before it
            Err(error) => cx.editor.set_error(error),
        }
    }

    type Result = anyhow::Result<()>;
    type Listing = std::result::Result<String, String>;

    pub fn mark(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        if event == PromptEvent::Validate {
            let argument = args.first().unwrap_or_default().trim();
            // a `"` begins a comment
            if argument.is_empty() || argument.starts_with('"') {
                cx.editor.set_error("E471: Argument required");
                return Ok(());
            }
            let mut names = argument.chars();
            // the last line of the range, or the line of the cursor; a
            // range of two addresses that ends in a closed fold ends with
            // the fold
            let pos = {
                let line = crate::vim::ex::line::lines_given(cx.editor).1;
                let two = cx.editor.ex.range.is_some_and(|range| range.addresses >= 2);
                let line = crate::vim::fold::closed_at(cx.editor, line)
                    .filter(|_| two && !cx.editor.ex.each_line)
                    .map_or(line, |(_, last)| last);
                let (_, doc) = helix_view::current_ref!(cx.editor);
                let text = doc.text().slice(..);
                super::text::coords(text, super::text::first_nonblank(text, line))
            };
            if !(matches!((names.next(), names.next()), (Some(name), None) if super::set_at(cx.editor, name, pos)))
            {
                cx.editor
                    .set_error(format!("E488: Trailing characters: {argument}"));
            }
            // the command puts the cursor where it was: vertical Motions
            // aim for its column from now on
            let (_, doc) = helix_view::current_ref!(cx.editor);
            let text = doc.text().slice(..);
            let column =
                super::text::column_of(text, crate::vim::cursor(cx.editor), doc.tab_width());
            cx.editor.ex.kept_column = Some(column);
        }
        Ok(())
    }

    pub fn marks(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        if event == PromptEvent::Validate {
            let listing = super::listing(cx.editor, args.first().unwrap_or_default().trim());
            show(
                cx,
                Label::new(super::HEADING, " 마크   줄   열 파일/텍스트"),
                listing,
            );
        }
        Ok(())
    }

    fn delete(cx: &mut compositor::Context, args: Args, event: PromptEvent, all: bool) -> Result {
        if event == PromptEvent::Validate {
            let names = args.first().unwrap_or_default().trim().to_string();
            if let Err(error) = super::delete(cx.editor, &names, all) {
                cx.editor.set_error(error);
            }
        }
        Ok(())
    }

    pub fn delmarks(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        delete(cx, args, event, false)
    }

    pub fn delmarks_bang(cx: &mut compositor::Context, args: Args, event: PromptEvent) -> Result {
        delete(cx, args, event, true)
    }

    pub fn jumps(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> Result {
        if event == PromptEvent::Validate {
            let listing = jumps::listing(cx.editor);
            show(
                cx,
                Label::new(jumps::JUMPS_HEADING, " 점프    줄   열 파일/텍스트"),
                Ok(listing),
            );
        }
        Ok(())
    }

    pub fn clearjumps(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> Result {
        if event == PromptEvent::Validate {
            jumps::clear(cx.editor);
        }
        Ok(())
    }

    pub fn changes(cx: &mut compositor::Context, _args: Args, event: PromptEvent) -> Result {
        if event == PromptEvent::Validate {
            let listing = jumps::changes(cx.editor);
            show(
                cx,
                Label::new(jumps::CHANGES_HEADING, "  변경    줄   열 텍스트"),
                Ok(listing),
            );
        }
        Ok(())
    }
}
