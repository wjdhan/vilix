//! Hand-written tests of ticket 99: the marks `"` and `'` of buffers, the
//! alternate file and the lists, on temporary files. What is expected is
//! what the Oracle (`nvim --clean`, Neovim 0.11.5) leaves after the same
//! keys.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::files::{message, steps};
use super::*;

use helix_term::vim::marks::{place, Place};

/// A line from 1 and a byte column from 0, as the Oracle's `getpos()`
/// gives a mark (its column less one).
type At = (usize, usize);

/// A directory of its own with the files `a` (6 lines), `b` (9 lines) and
/// `c` (3 lines).
fn files() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    for (name, lines) in [("a", 6), ("b", 9), ("c", 3)] {
        let text: String = (1..=lines)
            .map(|line| format!("{name}{line} abcdefgh\n"))
            .collect();
        std::fs::write(dir.path().join(name), text)?;
    }
    Ok(dir)
}

/// The application as `vx a b c` starts it.
fn editing(dir: &tempfile::TempDir, names: &[&str]) -> anyhow::Result<Application> {
    let dir = dir.path().canonicalize()?;
    let mut builder = AppBuilder::new();
    for name in names {
        builder = builder.with_file(dir.join(name), None);
    }
    builder.build()
}

/// The mark `name` of the current buffer and window.
fn mark(app: &Application, name: char) -> Option<At> {
    match place(&app.editor, name)? {
        Place::Here((line, column)) => Some((line + 1, column)),
        Place::Elsewhere { .. } => None,
    }
}

/// The mark `"` of the buffer of the file `name`.
fn last_cursor(app: &Application, name: &str) -> Option<At> {
    let doc = app
        .editor
        .documents()
        .find(|doc| doc.path().and_then(|path| path.file_name()) == Some(name.as_ref()))?;
    doc.marks.get('"').map(|(line, column)| (line + 1, column))
}

fn cursor(app: &Application) -> At {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(cursor);
    (
        line + 1,
        text.char_to_byte(cursor) - text.line_to_byte(line),
    )
}

/// The name of the file of the current buffer.
fn name(app: &Application) -> String {
    super::files::buffer(app).0
}

/// The keys that take the cursor from the start of a buffer to `at`, by
/// Motions that are no jumps.
fn go((line, column): At) -> String {
    let mut keys = String::new();
    if line > 1 {
        keys.push_str(&format!("{}j", line - 1));
    }
    if column > 1 {
        keys.push_str(&format!("{}l", column - 1));
    }
    keys
}

/// Each row: the command that shows the file `a` again; where the cursor
/// was in `a` and where it is in `b` when the command runs, as line and
/// column from 1; the file the window shows then, its cursor and its mark
/// `'`.
#[rustfmt::skip]
const BACK_TO_A_BUFFER: &[(&str, At, At, char, At, At)] = &[
    (":b1<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":b1<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 4)),
    (":b1<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":b1<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 4)),
    (":b1<ret>", (1, 1), (3, 1), 'a', (1, 0), (3, 0)),
    (":b1<ret>", (1, 3), (4, 5), 'a', (1, 2), (4, 4)),
    (":b1<ret>", (3, 3), (3, 5), 'a', (3, 2), (3, 4)),
    (":b1<ret>", (3, 3), (4, 5), 'a', (3, 2), (4, 4)),
    (":b1<ret>", (4, 2), (3, 1), 'a', (4, 1), (3, 0)),
    (":b1<ret>", (2, 1), (9, 3), 'a', (2, 0), (9, 2)),
    (":bp<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":bp<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 4)),
    (":bp<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":bp<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 4)),
    (":bp<ret>", (1, 1), (3, 1), 'a', (1, 0), (3, 0)),
    (":bp<ret>", (1, 3), (4, 5), 'a', (1, 2), (4, 4)),
    (":bp<ret>", (3, 3), (3, 5), 'a', (3, 2), (3, 4)),
    (":bp<ret>", (3, 3), (4, 5), 'a', (3, 2), (4, 4)),
    (":bp<ret>", (4, 2), (3, 1), 'a', (4, 1), (3, 0)),
    (":bp<ret>", (2, 1), (9, 3), 'a', (2, 0), (9, 2)),
    ("<C-^>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    ("<C-^>", (1, 3), (1, 5), 'a', (1, 2), (1, 0)),
    ("<C-^>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    ("<C-^>", (3, 4), (1, 5), 'a', (3, 3), (1, 0)),
    ("<C-^>", (1, 1), (3, 1), 'a', (1, 0), (1, 0)),
    ("<C-^>", (1, 3), (4, 5), 'a', (1, 2), (1, 0)),
    ("<C-^>", (3, 3), (3, 5), 'a', (3, 2), (1, 0)),
    ("<C-^>", (3, 3), (4, 5), 'a', (3, 2), (1, 0)),
    ("<C-^>", (4, 2), (3, 1), 'a', (4, 1), (1, 0)),
    ("<C-^>", (2, 1), (9, 3), 'a', (2, 0), (1, 0)),
    (":e #<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":e #<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 0)),
    (":e #<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":e #<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 0)),
    (":e #<ret>", (1, 1), (3, 1), 'a', (1, 0), (1, 0)),
    (":e #<ret>", (1, 3), (4, 5), 'a', (1, 2), (1, 0)),
    (":e #<ret>", (3, 3), (3, 5), 'a', (3, 2), (1, 0)),
    (":e #<ret>", (3, 3), (4, 5), 'a', (3, 2), (1, 0)),
    (":e #<ret>", (4, 2), (3, 1), 'a', (4, 1), (1, 0)),
    (":e #<ret>", (2, 1), (9, 3), 'a', (2, 0), (1, 0)),
    (":e {d}/a<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":e {d}/a<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 0)),
    (":e {d}/a<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":e {d}/a<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 0)),
    (":e {d}/a<ret>", (1, 1), (3, 1), 'a', (1, 0), (1, 0)),
    (":e {d}/a<ret>", (1, 3), (4, 5), 'a', (1, 2), (1, 0)),
    (":e {d}/a<ret>", (3, 3), (3, 5), 'a', (3, 2), (1, 0)),
    (":e {d}/a<ret>", (3, 3), (4, 5), 'a', (3, 2), (1, 0)),
    (":e {d}/a<ret>", (4, 2), (3, 1), 'a', (4, 1), (1, 0)),
    (":e {d}/a<ret>", (2, 1), (9, 3), 'a', (2, 0), (1, 0)),
    (":prev<ret>", (1, 1), (1, 1), 'b', (1, 0), (1, 0)),
    (":prev<ret>", (1, 3), (1, 5), 'b', (1, 4), (1, 0)),
    (":prev<ret>", (3, 1), (1, 1), 'b', (1, 0), (1, 0)),
    (":prev<ret>", (3, 4), (1, 5), 'b', (1, 4), (1, 0)),
    (":prev<ret>", (1, 1), (3, 1), 'b', (3, 0), (1, 0)),
    (":prev<ret>", (1, 3), (4, 5), 'b', (4, 4), (1, 0)),
    (":prev<ret>", (3, 3), (3, 5), 'b', (3, 4), (1, 0)),
    (":prev<ret>", (3, 3), (4, 5), 'b', (4, 4), (1, 0)),
    (":prev<ret>", (4, 2), (3, 1), 'b', (3, 0), (1, 0)),
    (":prev<ret>", (2, 1), (9, 3), 'b', (9, 2), (1, 0)),
    (":first<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":first<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 2)),
    (":first<ret>", (3, 1), (1, 1), 'a', (3, 0), (3, 0)),
    (":first<ret>", (3, 4), (1, 5), 'a', (3, 3), (3, 3)),
    (":first<ret>", (1, 1), (3, 1), 'a', (1, 0), (1, 0)),
    (":first<ret>", (1, 3), (4, 5), 'a', (1, 2), (1, 2)),
    (":first<ret>", (3, 3), (3, 5), 'a', (3, 2), (3, 2)),
    (":first<ret>", (3, 3), (4, 5), 'a', (3, 2), (3, 2)),
    (":first<ret>", (4, 2), (3, 1), 'a', (4, 1), (4, 1)),
    (":first<ret>", (2, 1), (9, 3), 'a', (2, 0), (2, 0)),
    (":brewind<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":brewind<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 4)),
    (":brewind<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":brewind<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 4)),
    (":brewind<ret>", (1, 1), (3, 1), 'a', (1, 0), (3, 0)),
    (":brewind<ret>", (1, 3), (4, 5), 'a', (1, 2), (4, 4)),
    (":brewind<ret>", (3, 3), (3, 5), 'a', (3, 2), (3, 4)),
    (":brewind<ret>", (3, 3), (4, 5), 'a', (3, 2), (4, 4)),
    (":brewind<ret>", (4, 2), (3, 1), 'a', (4, 1), (3, 0)),
    (":brewind<ret>", (2, 1), (9, 3), 'a', (2, 0), (9, 2)),
    (":sb1<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":sb1<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 4)),
    (":sb1<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":sb1<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 4)),
    (":sb1<ret>", (1, 1), (3, 1), 'a', (1, 0), (3, 0)),
    (":sb1<ret>", (1, 3), (4, 5), 'a', (1, 2), (4, 4)),
    (":sb1<ret>", (3, 3), (3, 5), 'a', (3, 2), (3, 4)),
    (":sb1<ret>", (3, 3), (4, 5), 'a', (3, 2), (4, 4)),
    (":sb1<ret>", (4, 2), (3, 1), 'a', (4, 1), (3, 0)),
    (":sb1<ret>", (2, 1), (9, 3), 'a', (2, 0), (9, 2)),
    (":sp {d}/a<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":sp {d}/a<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 0)),
    (":sp {d}/a<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":sp {d}/a<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 0)),
    (":sp {d}/a<ret>", (1, 1), (3, 1), 'a', (1, 0), (1, 0)),
    (":sp {d}/a<ret>", (1, 3), (4, 5), 'a', (1, 2), (1, 0)),
    (":sp {d}/a<ret>", (3, 3), (3, 5), 'a', (3, 2), (1, 0)),
    (":sp {d}/a<ret>", (3, 3), (4, 5), 'a', (3, 2), (1, 0)),
    (":sp {d}/a<ret>", (4, 2), (3, 1), 'a', (4, 1), (1, 0)),
    (":sp {d}/a<ret>", (2, 1), (9, 3), 'a', (2, 0), (1, 0)),
    (":sp #<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":sp #<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 0)),
    (":sp #<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":sp #<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 0)),
    (":sp #<ret>", (1, 1), (3, 1), 'a', (1, 0), (1, 0)),
    (":sp #<ret>", (1, 3), (4, 5), 'a', (1, 2), (1, 0)),
    (":sp #<ret>", (3, 3), (3, 5), 'a', (3, 2), (1, 0)),
    (":sp #<ret>", (3, 3), (4, 5), 'a', (3, 2), (1, 0)),
    (":sp #<ret>", (4, 2), (3, 1), 'a', (4, 1), (1, 0)),
    (":sp #<ret>", (2, 1), (9, 3), 'a', (2, 0), (1, 0)),
    (":1b<ret>", (1, 1), (1, 1), 'a', (1, 0), (1, 0)),
    (":1b<ret>", (1, 3), (1, 5), 'a', (1, 2), (1, 4)),
    (":1b<ret>", (3, 1), (1, 1), 'a', (3, 0), (1, 0)),
    (":1b<ret>", (3, 4), (1, 5), 'a', (3, 3), (1, 4)),
    (":1b<ret>", (1, 1), (3, 1), 'a', (1, 0), (3, 0)),
    (":1b<ret>", (1, 3), (4, 5), 'a', (1, 2), (4, 4)),
    (":1b<ret>", (3, 3), (3, 5), 'a', (3, 2), (3, 4)),
    (":1b<ret>", (3, 3), (4, 5), 'a', (3, 2), (4, 4)),
    (":1b<ret>", (4, 2), (3, 1), 'a', (4, 1), (3, 0)),
    (":1b<ret>", (2, 1), (9, 3), 'a', (2, 0), (9, 2)),
];

/// Item 2 of ticket 99. With the cursor at one place in `a` and at another
/// in `b`, a command that shows `a` again leaves the mark `'` where the
/// Oracle does: the buffer commands (`:b`, `:bp`, `:brewind`, `:sb`) at the
/// place the cursor had in `b`; the commands that edit a file (`:e`,
/// `CTRL-^`, `:sp {file}`) in the first line; `:first` where the cursor is.
#[tokio::test(flavor = "multi_thread")]
async fn the_mark_of_the_last_jump_after_a_command_shows_another_buffer() -> anyhow::Result<()> {
    let mut wrong = Vec::new();
    for &(command, in_a, in_b, shown, at, context) in BACK_TO_A_BUFFER {
        let dir = files()?;
        let mut app = editing(&dir, &["a", "b", "c"])?;
        let keys = format!("{}:e {{d}}/b<ret>{}{command}", go(in_a), go(in_b));
        let row = format!("{command} {in_a:?} {in_b:?}");
        let wrong = std::cell::RefCell::new(&mut wrong);
        steps(
            &mut app,
            dir.path(),
            &[(&keys, &|app, _| {
                let is = (name(app), cursor(app), mark(app, '\''));
                let expected = (shown.to_string(), at, Some(context));
                if is != expected {
                    wrong
                        .borrow_mut()
                        .push(format!("{row}: {is:?}, Oracle {expected:?}"));
                }
            })],
            false,
        )
        .await?;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

fn windows(app: &Application) -> usize {
    app.editor.tree.views().count()
}

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

fn read(dir: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_else(|_| "<no file>".into())
}

/// The names of the files of the buffers there are, in the order of their
/// numbers.
fn buffers(app: &Application) -> Vec<String> {
    app.editor
        .documents()
        .filter_map(|doc| Some(doc.path()?.file_name()?.to_string_lossy().into_owned()))
        .collect()
}

/// Filename expansion fails before `:read` sets any marks.
#[tokio::test(flavor = "multi_thread")]
async fn empty_file_name_expansion_does_not_set_the_start_mark() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    steps(
        &mut app,
        dir.path(),
        &[(":e {d}/plain<ret>:r !echo %:e<ret>", &|app, _| {
            assert!(message(app).starts_with("E500:"), "{}", message(app));
            assert_eq!(mark(app, '['), None);
        })],
        false,
    )
    .await
}

/// Item 1 of ticket 99, where files are needed. The mark `"` of a buffer
/// is where the cursor was when its last window closed (`:q`, `CTRL-W o`)
/// or the buffer was deleted; a file that is edited again after `:bdelete`
/// has the cursor in its first line and the mark where it was. A buffer
/// that was never left has it at the start, where `O` above the first line
/// leaves it.
#[tokio::test(flavor = "multi_thread")]
async fn the_mark_of_the_last_cursor_of_buffers_that_are_hidden_and_deleted() -> anyhow::Result<()>
{
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    steps(
        &mut app,
        dir.path(),
        &[
            // a window that closes: Oracle `"` of `b` (2,0), of `a` (1,0)
            ("2j:sp {d}/b<ret>j:q<ret>", &|app, _| {
                assert_eq!(name(app), "a");
                assert_eq!(cursor(app), (3, 0));
                assert_eq!(last_cursor(app, "b"), Some((2, 0)));
                assert_eq!(last_cursor(app, "a"), Some((1, 0)));
            }),
            // the buffer is shown again where it was left
            (":b {d}/b<ret>", &|app, _| {
                assert_eq!(cursor(app), (2, 0));
                assert_eq!(mark(app, '"'), Some((2, 0)));
                assert_eq!(mark(app, '\''), Some((3, 0)));
            }),
            // `CTRL-W o` hides the buffer of the other window: Oracle `"`
            // of `a` (6,0)
            (":sp {d}/a<ret>3j<C-w>w<C-w>o", &|app, _| {
                assert_eq!(name(app), "b");
                assert_eq!(windows(app), 1);
                assert_eq!(last_cursor(app, "a"), Some((6, 0)));
            }),
            // `:bdelete`: the file edited again has the cursor at its
            // start and the mark where the cursor was
            ("G:bdelete<ret>", &|app, _| assert_eq!(name(app), "a")),
            (":e {d}/b<ret>", &|app, _| {
                assert_eq!(cursor(app), (1, 0));
                assert_eq!(mark(app, '"'), Some((9, 0)));
            }),
            // a file that is new: Oracle `"` (1,0) after `O` above line 1
            (":e {d}/new<ret>ione<ret>two<esc>ggOx<esc>", &|app, _| {
                assert_eq!(text(app), "x\none\ntwo\n");
                assert_eq!(mark(app, '"'), Some((1, 0)));
            }),
            ("dd", &|app, _| assert_eq!(mark(app, '"'), Some((1, 0)))),
            (":w<ret>:e {d}/a<ret>", &|app, _| {
                assert_eq!(last_cursor(app, "new"), Some((1, 0)));
            }),
        ],
        false,
    )
    .await
}

/// The alternate file of the current window, as `CTRL-^` and `#` take it.
fn alternate(app: &Application) -> Option<String> {
    let view = helix_view::view!(app.editor);
    let path = match &view.alternate_file {
        Some(path) => path.clone(),
        None => app
            .editor
            .document(*view.docs_access_history.last()?)?
            .path()?
            .to_path_buf(),
    };
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// Item 5 of ticket 99. The file a `:write` wrote a copy to, in whole, in
/// part or appended, is the alternate file, though it is no buffer; after
/// `:saveas` the file the buffer had is; `:read {file}` makes its file the
/// alternate one too. Oracle: `bufname('#')` after each, and `:ls`.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_written_to_is_the_alternate_file() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    steps(
        &mut app,
        dir.path(),
        &[
            // its own file: no alternate file
            (":w<ret>:w {d}/a<ret>", &|app, _| {
                assert_eq!(alternate(app), None)
            }),
            (":e {d}/b<ret>:w {d}/x<ret>", &|app, d| {
                assert_eq!(read(d, "x"), read(d, "b"));
                assert_eq!(name(app), "b");
                assert_eq!(alternate(app).as_deref(), Some("x"));
                // it is no buffer
                assert_eq!(buffers(app), ["a", "b"]);
            }),
            (":2,3w {d}/y<ret>", &|app, _| {
                assert_eq!(alternate(app).as_deref(), Some("y"))
            }),
            (":w <gt><gt> {d}/x<ret>", &|app, _| {
                assert_eq!(alternate(app).as_deref(), Some("x"))
            }),
            // `CTRL-^` edits it
            ("<C-^>", &|app, _| {
                assert_eq!(name(app), "x");
                assert_eq!(alternate(app).as_deref(), Some("b"));
            }),
            ("<C-^>", &|app, _| assert_eq!(name(app), "b")),
            // `#` is its name
            (":w! {d}/y<ret>:e #<ret>", &|app, _| {
                assert_eq!(name(app), "y")
            }),
            // `:saveas`: the buffer has the new file, the old one is the
            // alternate file
            (":e {d}/b<ret>:sav {d}/z<ret>", &|app, d| {
                assert_eq!(name(app), "z");
                assert_eq!(read(d, "z"), read(d, "b"));
                assert_eq!(alternate(app).as_deref(), Some("b"));
            }),
            ("<C-^>", &|app, _| {
                assert_eq!(name(app), "b");
                assert_eq!(alternate(app).as_deref(), Some("z"));
            }),
            (":r {d}/c<ret>", &|app, _| {
                assert_eq!(alternate(app).as_deref(), Some("c"));
                assert_eq!(text(app).lines().nth(1), Some("c1 abcdefgh"));
            }),
        ],
        false,
    )
    .await
}

/// The title of the current quickfix list.
fn title(app: &Application) -> String {
    app.editor
        .quickfix
        .stack
        .list()
        .map(|list| list.title.clone())
        .unwrap_or_default()
}

/// Item 4 of ticket 99. The title of a list is the command with `%` and
/// `#` in its file names read as the names they stand for; a pattern of
/// file names stays as it was typed. Oracle: `getqflist({'title': 1})`
/// after `:vimgrep /foo/ %` is `:vimgrep /foo/ a.txt`, after `:vimgrep
/// /foo/ *.txt` it is `:vimgrep /foo/ *.txt`, after `:vimgrep /foo/ \%`
/// it is `:vimgrep /foo/ %`.
#[tokio::test(flavor = "multi_thread")]
async fn the_title_of_a_list_names_the_files_percent_and_hash_stand_for() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    // the names `%` and `#` stand for, from the current directory
    let shown = |d: &std::path::Path, name: &str| {
        helix_stdx::path::get_relative_path(d.join(name))
            .to_string_lossy()
            .into_owned()
    };
    steps(
        &mut app,
        dir.path(),
        &[
            (":vimgrep /a1/ %<ret>", &|app, d| {
                assert_eq!(title(app), format!(":vimgrep /a1/ {}", shown(d, "a")));
            }),
            (":vimgrep /1/g % {d}/b<ret>", &|app, d| {
                let (a, b) = (shown(d, "a"), d.join("b"));
                assert_eq!(title(app), format!(":vimgrep /1/g {a} {}", b.display()));
            }),
            (":e {d}/b<ret>:vimgrep /1/ # %<ret>", &|app, d| {
                let (a, b) = (shown(d, "a"), shown(d, "b"));
                assert_eq!(title(app), format!(":vimgrep /1/ {a} {b}"));
            }),
            (":vimgrepadd /2/ %<ret>", &|app, d| {
                assert_eq!(
                    title(app),
                    format!(":vimgrep /1/ {} {}", shown(d, "a"), shown(d, "b"))
                );
            }),
            // a pattern of names stays, and so does a `%` after a backslash
            (":vimgrep /1/ {d}/[ab]<ret>", &|app, d| {
                assert_eq!(title(app), format!(":vimgrep /1/ {}/[ab]", d.display()));
            }),
            (":vimgrep /1/ \\%<ret>", &|app, _| {
                assert_eq!(title(app), ":vimgrep /1/ %");
            }),
            // the pattern is no file name
            (":vimgrep /%1\\|a1/ %<ret>", &|app, d| {
                assert_eq!(title(app), format!(":vimgrep /%1\\|a1/ {}", shown(d, "a")));
            }),
            (":grep a1 %<ret>", &|app, d| {
                assert_eq!(title(app), format!(":grep a1 {}", shown(d, "a")));
            }),
        ],
        false,
    )
    .await
}

/// Item 8 of ticket 99. `:ls` calls the buffer of the quickfix window
/// `[Quickfix List]` and that of the window of a location list `[Location
/// List]`, as the Oracle does (`2 %a-  "[Quickfix List]"  line 1`).
#[tokio::test(flavor = "multi_thread")]
async fn ls_names_the_buffers_of_the_windows_of_lists() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    let listed = |app: &Application, name: &str| {
        let message = message(app);
        let line = message.lines().find(|line| line.contains(name));
        let line = line.unwrap_or_else(|| panic!("no {name} in {message}"));
        // the current buffer, shown, and not to be changed
        assert!(line.contains("%a- "), "{line}");
        assert!(!message.contains("[No Name]"), "{message}");
    };
    steps(
        &mut app,
        dir.path(),
        &[
            (":vimgrep /1/ %<ret>:copen<ret>:ls<ret>", &|app, _| {
                listed(app, "\"[Quickfix List]\"")
            }),
            (
                ":cclose<ret>:lvimgrep /1/ %<ret>:lopen<ret>:ls<ret>",
                &|app, _| listed(app, "\"[Location List]\""),
            ),
        ],
        false,
    )
    .await
}

/// Item 8 of ticket 99. `:vimgrep` searches a file that is no UTF-8 too,
/// read a character a byte as the Oracle reads it: of the file `foo
/// <ff><fe> bar` the Oracle's entry for `/bar/` is in column 10, the two
/// bytes being two characters of two bytes each.
#[tokio::test(flavor = "multi_thread")]
async fn vimgrep_searches_a_file_that_is_no_utf8() -> anyhow::Result<()> {
    let dir = files()?;
    std::fs::write(dir.path().join("bin"), b"foo \xff\xfe bar\nfoo\n")?;
    let mut app = editing(&dir, &["a"])?;
    let entries = |app: &Application| -> Vec<(usize, usize, String)> {
        let list = app.editor.quickfix.stack.list();
        list.map(|list| {
            list.entries
                .iter()
                .map(|entry| (entry.line() + 1, entry.col + 1, entry.text_line()))
                .collect()
        })
        .unwrap_or_default()
    };
    steps(
        &mut app,
        dir.path(),
        &[
            (":vimgrep /bar/j {d}/bin<ret>", &|app, _| {
                assert_eq!(entries(app), [(1, 10, "foo \u{ff}\u{fe} bar".into())]);
            }),
            (":vimgrep /foo/j {d}/bin {d}/a<ret>", &|app, _| {
                assert_eq!(
                    entries(app),
                    [
                        (1, 1, "foo \u{ff}\u{fe} bar".to_string()),
                        (2, 1, "foo".to_string())
                    ]
                );
            }),
        ],
        false,
    )
    .await
}

/// The names of the files of the argument list.
fn arguments(app: &Application) -> Vec<String> {
    let names = app.editor.ex.args.iter();
    names
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

/// Item 8 of ticket 99. `:args {files}` and `:next {files}` read `*`, `?`,
/// `[...]` and `**` in a name as the Oracle does: the files of such names,
/// in the order of their names; a name that stands for no file, and one
/// with a backslash before the character, is a name as it is (Oracle:
/// `:args zz*` edits the file `zz*`).
#[tokio::test(flavor = "multi_thread")]
async fn args_reads_patterns_of_file_names() -> anyhow::Result<()> {
    let dir = files()?;
    std::fs::create_dir(dir.path().join("sub"))?;
    std::fs::write(dir.path().join("sub/d"), "d1\n")?;
    std::fs::write(dir.path().join("ab"), "ab1\n")?;
    let mut app = editing(&dir, &["a"])?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":args {d}/?<ret>", &|app, _| {
                assert_eq!(arguments(app), ["a", "b", "c"]);
                assert_eq!(name(app), "a");
            }),
            (":args {d}/[bc]<ret>", &|app, _| {
                assert_eq!(arguments(app), ["b", "c"]);
                assert_eq!(name(app), "b");
            }),
            (":args {d}/a* {d}/sub/*<ret>", &|app, _| {
                assert_eq!(arguments(app), ["a", "ab", "d"]);
            }),
            (":args {d}/**/d<ret>", &|app, _| {
                assert_eq!(arguments(app), ["d"]);
                assert_eq!(name(app), "d");
            }),
            (":next {d}/c {d}/a?<ret>", &|app, _| {
                assert_eq!(arguments(app), ["c", "ab"]);
                assert_eq!(name(app), "c");
            }),
            // no such file: the name as it is
            (":args {d}/zz*<ret>", &|app, _| {
                assert_eq!(arguments(app), ["zz*"]);
                assert_eq!(name(app), "zz*");
            }),
            (":args {d}/a {d}/zz*<ret>", &|app, _| {
                assert_eq!(arguments(app), ["a", "zz*"]);
            }),
            (":args {d}/\\?<ret>", &|app, _| {
                assert_eq!(arguments(app), ["?"]);
            }),
        ],
        false,
    )
    .await
}

fn asks(app: &Application, name: &str, several: bool) {
    let message = message(app);
    let answers = if several {
        "[Y]es, (N)o, Save (A)ll, (D)iscard All, (C)ancel: "
    } else {
        "[Y]es, (N)o, (C)ancel: "
    };
    assert!(
        message.starts_with("Save changes to \""),
        "expected question for {name}: {message}"
    );
    assert!(
        message.ends_with(&format!("{name}\"? {answers}")),
        "{message}"
    );
}

/// Item 7 of ticket 99. With `confirm` the commands that quit, edit a file
/// and close windows ask what to do with the changes in their way, as
/// those of the buffer list do, and what follows the command in its line
/// runs after the answer, whatever it is. Oracle (Neovim 0.11.5 in a
/// terminal): `:q`, `:e {file}`, `:enew`, `:close`, `:only` and `:tabclose`
/// ask `Save changes to "{name}"?`; after `:e b | normal! Ay` the answer
/// `n` leaves `b` with the `y`, and the answer `c` the buffer the command
/// was typed in.
#[tokio::test(flavor = "multi_thread")]
async fn confirm_asks_for_the_commands_that_quit_edit_and_close() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":set confirm nohidden<ret>ix<esc>:q<ret>", &|app, _| {
                asks(app, "a", false);
            }),
            ("c", &|app, _| {
                assert_eq!(super::files::buffer(app), ("a".into(), true));
                assert_eq!(message(app), "");
            }),
            (":enew<ret>", &|app, _| asks(app, "a", false)),
            ("c", &|app, _| assert_eq!(name(app), "a")),
            // `c`: the rest of the line runs where the command was typed
            (":e {d}/b | normal! Ay<ret>", &|app, _| {
                asks(app, "a", false)
            }),
            ("c", &|app, _| {
                assert_eq!(name(app), "a");
                assert_eq!(text(app).lines().next(), Some("xa1 abcdefghy"));
            }),
            // `n`: the changes are given up, the file is edited, the rest
            // of the line runs there
            (":e {d}/b | normal! Ay<ret>", &|app, _| {
                asks(app, "a", false)
            }),
            ("n", &|app, d| {
                assert_eq!(name(app), "b");
                assert_eq!(text(app).lines().next(), Some("b1 abcdefghy"));
                assert_eq!(read(d, "a").lines().next(), Some("a1 abcdefgh"));
            }),
            // `y`: the buffer is written first
            (":e {d}/a | normal! Az<ret>", &|app, _| {
                asks(app, "b", false)
            }),
            ("y", &|app, d| {
                assert_eq!(name(app), "a");
                assert_eq!(read(d, "b").lines().next(), Some("b1 abcdefghy"));
                assert_eq!(text(app).lines().next(), Some("a1 abcdefghz"));
            }),
            ("u", &|app, _| assert_eq!(text(app), read(dir.path(), "a"))),
            // the windows
            (":sp {d}/c<ret>ix<esc>:close<ret>", &|app, _| {
                asks(app, "c", false);
                assert_eq!(windows(app), 2);
            }),
            ("y", &|app, d| {
                assert_eq!(windows(app), 1);
                assert_eq!(read(d, "c").lines().next(), Some("xc1 abcdefgh"));
            }),
            (":sp {d}/c<ret>iy<esc><C-w>w:only<ret>", &|app, _| {
                asks(app, "c", false);
                assert_eq!(windows(app), 2);
            }),
            ("n", &|app, d| {
                assert_eq!(windows(app), 1);
                assert_eq!(name(app), "a");
                assert_eq!(read(d, "c").lines().next(), Some("xc1 abcdefgh"));
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            (":tabe {d}/c<ret>iz<esc>:tabclose<ret>", &|app, _| {
                asks(app, "c", false);
            }),
            ("n", &|app, _| {
                assert_eq!(name(app), "a");
                assert_eq!(app.editor.tree.tab_count(), 1);
            }),
            // several buffers with changes: all of them can be answered for
            (
                ":set hidden<ret>ix<esc>:e {d}/b<ret>iy<esc>:qa<ret>",
                &|app, _| {
                    let message = message(app);
                    assert!(
                        message.ends_with("[Y]es, (N)o, Save (A)ll, (D)iscard All, (C)ancel: "),
                        "{message}"
                    );
                },
            ),
            ("c", &|app, _| {
                assert_eq!(
                    app.editor
                        .documents()
                        .filter(|doc| doc.is_modified())
                        .count(),
                    2
                );
            }),
            // with a `!` nothing is asked
            (":e! {d}/c<ret>", &|app, _| {
                assert_eq!(name(app), "c");
                assert_eq!(message(app), "");
            }),
        ],
        false,
    )
    .await
}

/// Item 7 of ticket 99: the answer `a` to the question of `:qa` writes
/// every buffer that has changes, and the editor quits (Oracle: both files
/// are written).
#[tokio::test(flavor = "multi_thread")]
async fn confirm_writes_all_buffers_for_the_answer_a() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, &["a"])?;
    let keys = ":set confirm<ret>ix<esc>:e {d}/b<ret>iy<esc>:qa<ret>a";
    steps(&mut app, dir.path(), &[(keys, &|_, _| {})], true).await?;
    assert_eq!(read(dir.path(), "a").lines().next(), Some("xa1 abcdefgh"));
    assert_eq!(read(dir.path(), "b").lines().next(), Some("yb1 abcdefgh"));
    Ok(())
}
