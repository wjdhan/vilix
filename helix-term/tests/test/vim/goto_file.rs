//! Hand-written tests of family `files` (ticket 26): the file whose name
//! is under the cursor (`gf`, `gF`, `CTRL-W f`, `CTRL-W F`, `CTRL-W gf`,
//! `CTRL-W gF`), on temporary files.
//!
//! What is expected is what Neovim 0.11.5 (`nvim --clean`) does with the
//! same files and keys. The Conformance cases, of names that are no
//! files, are in `conformance/cases/files/gf.toml`.

use super::files::{buffer, message, read, steps};
use super::*;

use std::path::PathBuf;

/// A directory of its own with `main.txt`, which holds `main`, and the
/// files a name in it can stand for.
fn files(main: &str) -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let at = dir.path().canonicalize()?;
    std::fs::create_dir(at.join("sub"))?;
    for (name, text) in [
        ("main.txt", main),
        ("a.txt", "a1\n  a2\na3\na4\na5\n"),
        ("my file.txt", "spaced\n"),
        ("sub/a.txt", "sub a\n"),
        ("sub/c.txt", "sub c\n"),
    ] {
        let text = text.replace("{d}", &at.to_string_lossy());
        std::fs::write(at.join(name), text)?;
    }
    Ok(dir)
}

fn editing(dir: &tempfile::TempDir) -> anyhow::Result<Application> {
    AppBuilder::new()
        .with_file(dir.path().canonicalize()?.join("main.txt"), None)
        .build()
}

/// The name of the file of the current buffer.
fn name(app: &Application) -> String {
    buffer(app).0
}

fn path(app: &Application) -> PathBuf {
    helix_view::doc!(app.editor).path().unwrap().to_path_buf()
}

/// The line and the column of the cursor, from 0.
fn cursor(app: &Application) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(cursor);
    (line, cursor - text.line_to_char(line))
}

/// The name of the current buffer and where the cursor is in it.
fn at(app: &Application) -> (String, (usize, usize)) {
    (name(app), cursor(app))
}

fn windows(app: &Application) -> usize {
    app.editor.tree.views().count()
}

/// How many tab pages there are, and which is the current one, from 0.
fn tabs(app: &Application) -> (usize, usize) {
    (app.editor.tree.tab_count(), app.editor.tree.tab_index())
}

#[tokio::test(flavor = "multi_thread")]
async fn visual_file_commands_open_the_highlighted_name_with_spaces() -> anyhow::Result<()> {
    let dir = files("my file.txt\nsee my file.txt:2\n")?;
    std::fs::write(dir.path().join("my file.txt"), "one\ntwo\n")?;
    for (keys, expected_line) in [("v$hgf", 0), ("v$hgF", 0), ("2Gwv10lgF", 1)] {
        let mut app = editing(&dir)?;
        steps(
            &mut app,
            dir.path(),
            &[(keys, &|app, _| {
                assert_eq!(at(app), ("my file.txt".into(), (expected_line, 0)));
                assert_eq!(app.editor.mode(), helix_view::document::Mode::Normal);
            })],
            false,
        )
        .await?;
    }
    Ok(())
}

const BACK: &str = ":b main.txt<ret>";

#[tokio::test(flavor = "multi_thread")]
async fn gf_edits_the_file_whose_name_is_under_the_cursor() -> anyhow::Result<()> {
    let dir = files(concat!(
        "see a.txt here\n",
        "(a.txt) 'a.txt'; a.txt.\n",
        "nofile.txt\n",
        "\n",
        "my\\ file.txt\n",
        "sub/c.txt ./a.txt\n",
        "main.txt x\n",
        "{d}/sub/c.txt $VILIX_NO_SUCH_VARIABLE/a.txt\n",
    ))?;
    let mut app = editing(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            // a name that is no file
            ("gf", &|app, _| {
                assert_eq!(message(app), "E447: Can't find file \"see\" in path");
                assert_eq!(at(app), ("main.txt".into(), (0, 0)));
            }),
            ("wgf", &|app, _| {
                assert_eq!(at(app), ("a.txt".into(), (0, 0)));
                assert!(!app.editor.is_err());
            }),
            // the place that was left is a jump, and its file the alternate file
            ("<C-o>", &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (0, 4)))
            }),
            ("<C-^>", &|app, _| assert_eq!(name(app), "a.txt")),
            ("3G<C-^>", &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (0, 4)))
            }),
            // a buffer that is there keeps its cursor
            ("gf", &|app, _| {
                assert_eq!(at(app), ("a.txt".into(), (2, 0)))
            }),
            // the keys are no command of the Ex line
            (&format!("{BACK}:gotofile<ret>"), &|app, _| {
                assert!(message(app).starts_with("E492:"), "{}", message(app));
                assert_eq!(name(app), "main.txt");
            }),
            ("999999999999999999999999gf", &|app, _| {
                assert_eq!(message(app), "E347: No more file \"a.txt\" found in path");
            }),
            // `[f` and `]f` are `gf`
            (&format!("{BACK}[f"), &|app, _| {
                assert_eq!(name(app), "a.txt")
            }),
            (&format!("{BACK}]f"), &|app, _| {
                assert_eq!(name(app), "a.txt")
            }),
            // the name after the cursor, without what is around it
            (&format!("{BACK}2G0gf"), &|app, _| {
                assert_eq!(name(app), "a.txt")
            }),
            (&format!("{BACK}2G0f'gf"), &|app, _| {
                assert_eq!(name(app), "a.txt")
            }),
            (&format!("{BACK}2G0f;gf"), &|app, _| {
                assert_eq!(name(app), "a.txt")
            }),
            (&format!("{BACK}2G$gf"), &|app, _| {
                assert_eq!(name(app), "a.txt")
            }),
            (&format!("{BACK}3G0gf"), &|app, _| {
                assert_eq!(message(app), "E447: Can't find file \"nofile.txt\" in path");
                assert_eq!(at(app), ("main.txt".into(), (2, 0)));
            }),
            ("4G0gf", &|app, _| {
                assert_eq!(message(app), "E446: No file name under cursor");
                assert_eq!(at(app), ("main.txt".into(), (3, 0)));
            }),
            // an escaped space is a space
            ("5G0gf", &|app, _| assert_eq!(name(app), "my file.txt")),
            // directories in the name, from the directory of the buffer
            (&format!("{BACK}6G0gf"), &|app, d| {
                assert_eq!(path(app), d.join("sub/c.txt"))
            }),
            // `./` is the directory of the buffer
            (&format!("{BACK}6G$gf"), &|app, d| {
                assert_eq!(path(app), d.join("a.txt"))
            }),
            // the file of the buffer itself: nothing happens
            (&format!("{BACK}7G0gf"), &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (6, 0)));
                assert!(!app.editor.is_err());
            }),
            // a whole path, and a variable there is none of
            ("8G0gf", &|app, d| {
                assert_eq!(path(app), d.join("sub/c.txt"))
            }),
            (&format!("{BACK}8G$gf"), &|app, _| {
                assert_eq!(
                    message(app),
                    "E447: Can't find file \"$VILIX_NO_SUCH_VARIABLE/a.txt\" in path"
                );
            }),
        ],
        false,
    )
    .await
}

/// The name of a file of the current directory of the test program,
/// whatever directory that is: the first one, by name, that is a word a
/// file name is and none of the names of [`files`]. A directory that has no
/// such file gets one for as long as the returned file lives.
fn file_of_the_current_directory() -> anyhow::Result<(String, Option<tempfile::NamedTempFile>)> {
    let here = helix_stdx::env::current_working_dir();
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&here)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
        let taken = ["main.txt", "a.txt", "sub"].contains(&name.as_str());
        if entry.file_type()?.is_file() && name.chars().all(plain) && !taken {
            names.push(name);
        }
    }
    names.sort();
    if let Some(name) = names.into_iter().next() {
        return Ok((name, None));
    }
    let file = tempfile::Builder::new()
        .prefix("second")
        .suffix(".txt")
        .tempfile_in(&here)?;
    let name = file.path().file_name().unwrap().to_string_lossy();
    Ok((name.into_owned(), Some(file)))
}

#[tokio::test(flavor = "multi_thread")]
async fn gf_with_a_count_edits_that_one_of_the_files_found() -> anyhow::Result<()> {
    // The directory of the buffer comes first, the current directory
    // second: a file of that one, whatever the test program runs in, has a
    // file of its name beside the buffer too.
    let (second, _made) = file_of_the_current_directory()?;
    let here = helix_stdx::env::current_working_dir().join(&second);
    let no_more = format!("E347: No more file \"{second}\" found in path");
    let dir = files(&format!("{second} a.txt\n"))?;
    std::fs::write(dir.path().join(&second), "the one beside the buffer\n")?;
    let mut app = editing(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("gf", &|app, d| assert_eq!(path(app), d.join(&second))),
            (&format!("{BACK}1gf"), &|app, d| {
                assert_eq!(path(app), d.join(&second))
            }),
            (&format!("{BACK}2gf"), &|app, _| assert_eq!(path(app), here)),
            (&format!("{BACK}3gf"), &|app, _| {
                assert_eq!(message(app), no_more);
                assert_eq!(name(app), "main.txt");
            }),
            ("$2gf", &|app, _| {
                assert_eq!(message(app), "E347: No more file \"a.txt\" found in path");
                assert_eq!(name(app), "main.txt");
            }),
            // the keys that split take the count before or after `CTRL-W`
            ("02<C-w>f", &|app, _| {
                assert_eq!((windows(app), path(app)), (2, here.clone()))
            }),
            (":q<ret><C-w>2F", &|app, _| {
                assert_eq!((windows(app), path(app)), (2, here.clone()))
            }),
            (":q<ret>3<C-w>f", &|app, _| {
                assert_eq!(message(app), no_more);
                assert_eq!((windows(app), name(app)), (1, "main.txt".into()));
            }),
            ("2<C-w>gf", &|app, _| {
                assert_eq!((tabs(app), path(app)), ((2, 1), here.clone()))
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn gf_upper_goes_to_the_line_whose_number_follows_the_name() -> anyhow::Result<()> {
    let dir = files(concat!(
        "a.txt:3 a.txt @ 4 a.txt (2) a.txt 5\n",
        "a.txt:99 a.txt:0 a.txt line 2 a.txt::3 a.txt\n",
        "main.txt:2 nofile:3\n",
    ))?;
    let mut app = editing(&dir)?;
    let line = |keys: &str| format!("{BACK}{keys}gF");
    steps(
        &mut app,
        dir.path(),
        &[
            ("gF", &|app, _| {
                assert_eq!(at(app), ("a.txt".into(), (2, 0)))
            }),
            (&line("gg0W"), &|app, _| assert_eq!(cursor(app), (3, 0))),
            // the cursor is in the first column, whatever is there
            (&line("gg04W"), &|app, _| assert_eq!(cursor(app), (1, 0))),
            (&line("gg$"), &|app, _| {
                assert_eq!(message(app), "E447: Can't find file \"5\" in path");
                assert_eq!(name(app), "main.txt");
            }),
            ("bbgF", &|app, _| {
                assert_eq!(message(app), "");
                assert_eq!(at(app), ("a.txt".into(), (4, 0)))
            }),
            // a number after the last line, and none
            (&line("2G0"), &|app, _| assert_eq!(cursor(app), (4, 0))),
            (&line("2G0W"), &|app, _| assert_eq!(cursor(app), (0, 0))),
            (&line("2G02W"), &|app, _| assert_eq!(cursor(app), (1, 0))),
            // no number: the buffer keeps its cursor, as after `gf`
            ("3G", &|_, _| {}),
            (&line("2G05W"), &|app, _| assert_eq!(cursor(app), (2, 0))),
            (&line("2G$"), &|app, _| assert_eq!(cursor(app), (2, 0))),
            // `gf` does not read the number
            (&format!("{BACK}gg0gf"), &|app, _| {
                assert_eq!(at(app), ("a.txt".into(), (2, 0)))
            }),
            // in the file of the buffer the line is a jump
            (&line("3G0"), &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (1, 0)));
                assert!(!app.editor.is_err());
            }),
            ("<C-o>", &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (2, 0)))
            }),
            ("WgF", &|app, _| {
                assert_eq!(message(app), "E447: Can't find file \"nofile\" in path");
                assert_eq!(at(app), ("main.txt".into(), (2, 11)));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_w_f_edits_the_file_in_a_new_window_and_ctrl_w_gf_in_a_new_tab_page(
) -> anyhow::Result<()> {
    let dir = files("a.txt:3 nofile main.txt:1\n")?;
    let mut app = editing(&dir)?;
    // whether the current window is the upper one of two
    let above = |app: &Application| {
        let focus = helix_view::view!(app.editor).area.y;
        app.editor
            .tree
            .views()
            .all(|(view, _)| view.area.y >= focus)
    };
    steps(
        &mut app,
        dir.path(),
        &[
            ("<C-w>f", &|app, _| {
                assert_eq!((windows(app), at(app)), (2, ("a.txt".into(), (0, 0))));
                assert!(above(app));
            }),
            // the new window has the place it was split at as a jump
            ("<C-o>", &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (0, 0)))
            }),
            ("<C-w>j", &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (0, 0)))
            }),
            (":only<ret><C-w><C-f>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "a.txt".into()))
            }),
            (":q<ret><C-w>F", &|app, _| {
                assert_eq!((windows(app), at(app)), (2, ("a.txt".into(), (2, 0))));
            }),
            (":q<ret>:set splitbelow<ret><C-w>f", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "a.txt".into()));
                assert!(!above(app));
            }),
            // no window for a name that is no file
            (":q<ret>:set nosplitbelow<ret>W<C-w>f", &|app, _| {
                assert_eq!(message(app), "E447: Can't find file \"nofile\" in path");
                assert_eq!((windows(app), at(app)), (1, ("main.txt".into(), (0, 8))));
            }),
            ("<C-w>F", &|app, _| assert_eq!(windows(app), 1)),
            ("<C-w>gf", &|app, _| {
                assert_eq!(at(app), ("main.txt".into(), (0, 8)));
                assert_eq!(message(app), "E447: Can't find file \"nofile\" in path");
                assert_eq!(tabs(app), (1, 0));
            }),
            ("<C-w>gF", &|app, _| assert_eq!(tabs(app), (1, 0))),
            // the file of the buffer: another window on it
            ("W<C-w>f", &|app, _| {
                assert_eq!((windows(app), at(app)), (2, ("main.txt".into(), (0, 15))));
            }),
            (":q<ret>0<C-w>gf", &|app, _| {
                assert_eq!((tabs(app), name(app)), ((2, 1), "a.txt".into()));
            }),
            // the new tab page comes after the current one
            ("gTgg0<C-w>gF", &|app, _| {
                assert_eq!((tabs(app), at(app)), ((3, 1), ("a.txt".into(), (2, 0))));
            }),
            ("1gtgg0<C-w><C-g>f", &|app, _| {
                assert_eq!((tabs(app), name(app)), ((4, 1), "a.txt".into()));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn gf_leaves_a_changed_buffer_as_hidden_autowrite_and_confirm_say() -> anyhow::Result<()> {
    let dir = files("a.txt nofile main.txt\n")?;
    let mut app = editing(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":set nohidden<ret>A x<esc>0gf", &|app, _| {
                assert_eq!(message(app), "E37: No write since last change");
                assert_eq!(buffer(app), ("main.txt".into(), true));
            }),
            // a name that is no file is said first
            ("WgF", &|app, _| {
                assert_eq!(message(app), "E447: Can't find file \"nofile\" in path");
            }),
            // the file of the buffer is left as any other
            ("Wgf", &|app, _| {
                assert_eq!(message(app), "E37: No write since last change");
            }),
            // a new window leaves nothing
            ("0<C-w>f", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "a.txt".into()))
            }),
            (":q<ret>:set autowrite<ret>gf", &|app, d| {
                assert_eq!(name(app), "a.txt");
                assert_eq!(read(d, "main.txt"), "a.txt nofile main.txt x\n");
            }),
            (
                &format!("{BACK}:set noautowrite confirm<ret>A y<esc>0gf"),
                &|app, _| {
                    assert!(message(app).starts_with("Save changes to \""));
                    assert_eq!(name(app), "main.txt");
                },
            ),
            ("c", &|app, _| {
                assert_eq!(buffer(app), ("main.txt".into(), true))
            }),
            ("gfy", &|app, d| {
                assert_eq!(name(app), "a.txt");
                assert_eq!(read(d, "main.txt"), "a.txt nofile main.txt x y\n");
            }),
            // with `hidden` the buffer is left with its changes
            (
                &format!("{BACK}:set noconfirm hidden<ret>A z<esc>0gf"),
                &|app, d| {
                    assert_eq!(name(app), "a.txt");
                    assert_eq!(read(d, "main.txt"), "a.txt nofile main.txt x y\n");
                },
            ),
            ("<C-^>", &|app, _| {
                assert_eq!(buffer(app), ("main.txt".into(), true))
            }),
        ],
        false,
    )
    .await
}
