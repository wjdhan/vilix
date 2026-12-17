//! Hand-written tests of family `persist` (tickets 63 and 35): state that survives a restart.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.
//!
//! Each test starts the in-memory application against a temporary data
//! directory, types keys, quits, and starts a second one against the same
//! directory. What is expected of the second one is what Neovim 0.11.5 does
//! with its default `shada` (`nvim --clean -i {file}`).

use super::*;

use helix_view::register::{Content, RegisterKind};
use std::path::Path;

const TEXT: &str = "#[o|]#ne a a a\ntwo a a a\nthree a a a\nfour\nfive\n";

fn app_in(data_dir: &Path) -> anyhow::Result<Application> {
    AppBuilder::new()
        .with_data_dir(data_dir)
        .with_input_text(TEXT)
        .build()
}

/// One run of the application in `data_dir`: types `keys` and quits.
async fn session(data_dir: &Path, keys: &str) -> anyhow::Result<()> {
    let mut app = app_in(data_dir)?;
    test_key_sequence(&mut app, Some(keys), None, false).await
}

/// One run of the application in `data_dir`: types `keys`, checks, quits.
async fn session_then(
    data_dir: &Path,
    keys: &str,
    check: &dyn Fn(&Application),
) -> anyhow::Result<()> {
    let mut app = app_in(data_dir)?;
    test_key_sequence(&mut app, Some(keys), Some(check), false).await
}

fn register(app: &Application, name: char) -> Option<Content> {
    app.editor.registers.content(Some(name), &app.editor)
}

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn registers_survive_a_restart_with_their_type() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    // `0` charwise, `a` linewise, `b` blockwise, `1` a deleted line, and
    // last the small delete register, which the unnamed one then shows
    session(dir.path(), "yiwj\"ayygg<C-v>jl\"byGddggx").await?;
    session_then(dir.path(), "", &|app| {
        let charwise = |text: &str| Some(Content::new(text, RegisterKind::Charwise));
        assert_eq!(register(app, '0'), charwise("one"));
        assert_eq!(
            register(app, 'a'),
            Some(Content::new("two a a a\n", RegisterKind::Linewise))
        );
        assert_eq!(
            register(app, 'b'),
            Some(Content::new("on\ntw", RegisterKind::Blockwise { width: 2 }))
        );
        assert_eq!(
            register(app, '1'),
            Some(Content::new("five\n", RegisterKind::Linewise))
        );
        assert_eq!(register(app, '-'), charwise("o"));
        assert_eq!(register(app, '"'), charwise("o"));
        assert_eq!(register(app, 'c'), None);
    })
    .await?;
    // and they are put as what they are
    session_then(dir.path(), "\"bp", &|app| {
        assert_eq!(
            text(app),
            "oonne a a a\nttwwo a a a\nthree a a a\nfour\nfive\n"
        );
    })
    .await
}

fn history(app: &Application, kind: helix_view::cmdline::Kind) -> Vec<&str> {
    let entries = app.editor.cmdline_history.of(kind).entries();
    entries.iter().map(|entry| entry.line.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_and_the_search_history_survive_a_restart() -> anyhow::Result<()> {
    use helix_view::cmdline::Kind;

    let dir = tempfile::tempdir()?;
    session(dir.path(), ":s/a/b/g<ret>?two?e<ret>:2<ret>ixyz<esc>").await?;
    session_then(dir.path(), "", &|app| {
        // the line that quit is the newest one
        assert_eq!(history(app, Kind::Command), ["s/a/b/g", "2", "qa!"]);
        assert_eq!(history(app, Kind::Search), ["a", "two?e"]);
        // the registers `:` and `.` are of one run only
        assert_eq!(register(app, ':'), None);
        assert_eq!(register(app, '.'), None);
    })
    .await?;
    // the lines are there for the command line: the third from the newest
    session_then(dir.path(), ":<up><up><up><ret>", &|app| {
        assert_eq!(text(app), "one b b b\ntwo a a a\nthree a a a\nfour\nfive\n");
    })
    .await?;
    // and for the search line: that substitute made `a` the newest again
    session_then(dir.path(), "/<up><ret>", &|app| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        let cursor = doc
            .selection(view.id)
            .primary()
            .cursor(doc.text().slice(..));
        assert_eq!(cursor, 4, "the first `a`");
    })
    .await
}

/// The cursor as line and column, both from 0.
fn cursor(app: &Application) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(cursor);
    (line, cursor - text.line_to_char(line))
}

/// A run that leaves a last search pattern (`two`, backwards, to the end of
/// the match) and a last substitute (`a` to `b`, with the flag `g`), and
/// then a run that types `keys`.
async fn after_a_search_and_a_substitute(
    keys: &str,
    check: &dyn Fn(&Application),
) -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    session(dir.path(), ":s/a/b/g<ret>?two?e<ret>").await?;
    session_then(dir.path(), keys, check).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_search_pattern_survives_a_restart() -> anyhow::Result<()> {
    // `n` goes the way the search went and to its offset
    after_a_search_and_a_substitute("n", &|app| {
        assert_eq!(cursor(app), (1, 2));
        assert_eq!(
            register(app, '/'),
            Some(Content::new("two", RegisterKind::Charwise))
        );
    })
    .await?;
    after_a_search_and_a_substitute("GN", &|app| assert_eq!(cursor(app), (1, 2))).await?;
    // nothing is highlighted until a search command runs
    after_a_search_and_a_substitute("", &|app| {
        assert!(!app.editor.search.borrow().highlight);
    })
    .await?;
    after_a_search_and_a_substitute("n", &|app| {
        assert!(app.editor.search.borrow().highlight);
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_substitute_survives_a_restart_without_its_flags() -> anyhow::Result<()> {
    const REST: &str = "four\nfive\n";
    // the pattern is the one of the `:substitute`, not the one searched for
    after_a_search_and_a_substitute("3G&", &|app| {
        assert_eq!(
            text(app),
            format!("one a a a\ntwo a a a\nthree b a a\n{REST}")
        );
    })
    .await?;
    // the flag `g` is not kept
    after_a_search_and_a_substitute("3G:&&<ret>", &|app| {
        assert_eq!(
            text(app),
            format!("one a a a\ntwo a a a\nthree b a a\n{REST}")
        );
    })
    .await?;
    after_a_search_and_a_substitute("/a<ret>g&", &|app| {
        assert_eq!(
            text(app),
            format!("one b a a\ntwo b a a\nthree b a a\n{REST}")
        );
    })
    .await?;
    // `~` is the substitute string
    after_a_search_and_a_substitute("3G:s/a/[~]/<ret>", &|app| {
        assert_eq!(
            text(app),
            format!("one a a a\ntwo a a a\nthree [b] a a\n{REST}")
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_register_over_50_lines_or_10_kib_is_not_kept() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    // a line of 10241 characters, then 51 short ones
    let text = format!("#[x|]#{}\n{}", "x".repeat(10240), "l\n".repeat(51));
    let mut app = AppBuilder::new()
        .with_data_dir(dir.path())
        .with_input_text(text)
        .build()?;
    let keys = "\"ay$l\"by$j0\"c50yy\"d51yyv49j\"ey<esc>ggjv50j\"fy<esc>ggj<C-v>50j\"gy";
    test_key_sequence(&mut app, Some(keys), None, false).await?;
    session_then(dir.path(), "", &|app| {
        let lines = |name: char| register(app, name).map(|content| content.lines().len());
        assert_eq!(register(app, 'a'), None, "10241 bytes");
        assert_eq!(
            register(app, 'b').map(|content| content.text.len()),
            Some(10240)
        );
        assert_eq!(lines('c'), Some(50));
        assert_eq!(lines('d'), None);
        assert_eq!(lines('e'), Some(50));
        assert_eq!(lines('f'), None);
        assert_eq!(lines('g'), None);
    })
    .await
}

fn status(app: &Application) -> String {
    let status = app.editor.get_status();
    status
        .map(|(status, _)| status.to_string())
        .unwrap_or_default()
}

fn has_error(app: &Application) -> bool {
    use helix_view::editor::Severity;
    matches!(app.editor.get_status(), Some((_, Severity::Error)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_state_file_is_written_when_the_application_is_closed() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    // the data directory need not be there either
    let data_dir = dir.path().join("share").join("vilix");
    session_then(&data_dir, "", &|app| {
        assert!(!has_error(app), "{}", status(app));
    })
    .await?;
    let written = std::fs::read_to_string(data_dir.join("state.json"))?;
    let state: serde_json::Value = serde_json::from_str(&written)?;
    assert_eq!(state["version"], 1);
    // for its owner only, as registers hold whatever was yanked
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(data_dir.join("state.json"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_state_file_that_is_refused_is_said_and_left_as_it_is() -> anyhow::Result<()> {
    let newer = r#"{"version": 2, "registers": [{"name": "a", "kind": "charwise", "text": "x"}]}"#;
    for (contents, why) in [
        ("no state file at all", "it is no vilix state file"),
        (r#"{"registers": []}"#, "it is no vilix state file"),
        (
            r#"{"version": 1, "registers": 3}"#,
            "it is no vilix state file",
        ),
        (newer, "a newer vilix wrote it (format 2, this one reads 1)"),
    ] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.json");
        std::fs::write(&path, contents)?;
        // the application starts, with nothing of the file
        session_then(dir.path(), "", &|app| {
            assert!(has_error(app), "{contents}");
            let expected = format!(
                "State file {} is not read and will not be written: {why}",
                path.display()
            );
            assert_eq!(status(app), expected);
            assert_eq!(register(app, 'a'), None);
        })
        .await?;
        // and a run that has something to keep does not write over it
        session(dir.path(), "\"ayy:s/a/b/<ret>").await?;
        assert_eq!(std::fs::read_to_string(&path)?, contents);
        let left: Vec<_> = std::fs::read_dir(dir.path())?.collect();
        assert_eq!(left.len(), 1, "no second file");
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_state_file_that_cannot_be_read_is_refused() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    // a directory of that name cannot be read as a file
    let path = dir.path().join("state.json");
    std::fs::create_dir(&path)?;
    session_then(dir.path(), "\"ayy", &|app| {
        assert!(register(app, 'a').is_some());
    })
    .await?;
    session_then(dir.path(), "", &|app| {
        assert!(has_error(app));
        assert!(status(app).starts_with("State file "), "{}", status(app));
        assert_eq!(register(app, 'a'), None);
    })
    .await?;
    assert!(path.is_dir());
    Ok(())
}

// ----- ticket 35: marks, the jumplist and the merge of several runs ---------------

/// Three files of thirty lines each, in a directory of their own.
struct Files {
    _dir: tempfile::TempDir,
    a: std::path::PathBuf,
    b: std::path::PathBuf,
    c: std::path::PathBuf,
}

fn files() -> anyhow::Result<Files> {
    let dir = tempfile::tempdir()?;
    let root = helix_stdx::path::canonicalize(dir.path());
    let file = |name: &str, word: &str| -> anyhow::Result<std::path::PathBuf> {
        let path = root.join(name);
        let text: String = (1..=30).map(|line| format!("{word} {line}\n")).collect();
        std::fs::write(&path, text)?;
        Ok(path)
    };
    Ok(Files {
        a: file("a.txt", "line")?,
        b: file("b.txt", "bee")?,
        c: file("c.txt", "sea")?,
        _dir: dir,
    })
}

/// The application in `data_dir`, started on `file` or on no file.
fn app_on(data_dir: &Path, file: Option<&Path>) -> anyhow::Result<Application> {
    let builder = AppBuilder::new().with_data_dir(data_dir);
    match file {
        Some(file) => builder.with_file(file, None).build(),
        None => builder.build(),
    }
}

/// One run of the application in `data_dir` on `file`: types `keys`, quits.
async fn run(data_dir: &Path, file: Option<&Path>, keys: &str) -> anyhow::Result<()> {
    let mut app = app_on(data_dir, file)?;
    test_key_sequence(&mut app, Some(keys), None, false).await
}

/// As [`run`], with a look at the application before it quits.
async fn run_then(
    data_dir: &Path,
    file: Option<&Path>,
    keys: &str,
    check: &dyn Fn(&Application),
) -> anyhow::Result<()> {
    let mut app = app_on(data_dir, file)?;
    test_key_sequence(&mut app, Some(keys), Some(check), false).await
}

/// Types `keys` in an application that goes on running.
async fn type_keys(app: &mut Application, keys: &str) -> anyhow::Result<()> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx_stream = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
    for key in helix_view::input::parse_macro(keys)? {
        tx.send(Ok(terminal_key(key)))?;
    }
    assert!(app.event_loop_until_idle(&mut rx_stream).await);
    Ok(())
}

/// The keys that edit `file`.
fn edit(file: &Path) -> String {
    format!(":e {}<ret>", file.display())
}

/// The file of the current buffer, and the line, from 0, and the byte
/// column of the cursor.
fn place_of(app: &Application) -> (Option<std::path::PathBuf>, usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(cursor);
    (
        doc.path().map(Path::to_path_buf),
        line,
        text.char_to_byte(cursor) - text.line_to_byte(line),
    )
}

/// The uppercase or numbered mark `name`: its file, line and byte column.
fn file_mark(app: &Application, name: char) -> Option<(std::path::PathBuf, usize, usize)> {
    let mark = app.editor.global_marks.get(name)?;
    let (line, column) = match mark.doc.and_then(|id| app.editor.document(id)) {
        Some(doc) => mark.pos(&doc.marks),
        None => mark.pos_in_file(),
    };
    Some((mark.path.clone()?, line, column))
}

#[tokio::test(flavor = "multi_thread")]
async fn uppercase_marks_survive_a_restart() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    let keys = format!("3GllmA{}5GmB", edit(&files.b));
    run(dir.path(), Some(&files.a), &keys).await?;
    // with no file open, the marks are in their files
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(file_mark(app, 'A'), Some((files.a.clone(), 2, 2)));
        assert_eq!(file_mark(app, 'B'), Some((files.b.clone(), 4, 0)));
        assert_eq!(file_mark(app, 'C'), None);
    })
    .await?;
    // and the mark Motions go there
    run_then(dir.path(), None, "`A", &|app| {
        assert_eq!(place_of(app), (Some(files.a.clone()), 2, 2));
    })
    .await?;
    // also in a run that started in the file of the mark
    run_then(dir.path(), Some(&files.b), "G'B", &|app| {
        assert_eq!(place_of(app), (Some(files.b.clone()), 4, 0));
    })
    .await?;
    // a mark that is deleted is not there in the next run
    run(dir.path(), None, ":delmarks A<ret>").await?;
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(file_mark(app, 'A'), None);
        assert_eq!(file_mark(app, 'B'), Some((files.b.clone(), 4, 0)));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_numbered_marks_are_where_the_last_runs_ended() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    run(dir.path(), Some(&files.a), "3Gl").await?;
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(file_mark(app, '0'), Some((files.a.clone(), 2, 1)));
        assert_eq!(file_mark(app, '1'), None);
    })
    .await?;
    // a run that ends in no file leaves them as they are; the next ones
    // move each mark to the next number
    run(dir.path(), Some(&files.b), "5G").await?;
    run(dir.path(), Some(&files.c), "7G").await?;
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(file_mark(app, '0'), Some((files.c.clone(), 6, 0)));
        assert_eq!(file_mark(app, '1'), Some((files.b.clone(), 4, 0)));
        assert_eq!(file_mark(app, '2'), Some((files.a.clone(), 2, 1)));
        assert_eq!(file_mark(app, '3'), None);
    })
    .await?;
    // a place that is there already moves to `0`: no place is there twice
    run(dir.path(), Some(&files.b), "5G").await?;
    run_then(dir.path(), None, "'0", &|app| {
        assert_eq!(file_mark(app, '0'), Some((files.b.clone(), 4, 0)));
        assert_eq!(file_mark(app, '1'), Some((files.c.clone(), 6, 0)));
        assert_eq!(file_mark(app, '2'), Some((files.a.clone(), 2, 1)));
        assert_eq!(file_mark(app, '3'), None);
        // `'0` goes to where the last run ended
        assert_eq!(place_of(app), (Some(files.b.clone()), 4, 0));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_ends_in_its_current_window() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    // two windows, the new one on the second file; the run ends in it
    let keys = format!("3G:split<ret>{}5G", edit(&files.b));
    run(dir.path(), Some(&files.a), &keys).await?;
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(file_mark(app, '0'), Some((files.b.clone(), 4, 0)));
    })
    .await?;
    // and now in the other one
    let keys = format!("3G:split<ret>{}7G<C-w>w", edit(&files.b));
    run(dir.path(), Some(&files.a), &keys).await?;
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(file_mark(app, '0'), Some((files.a.clone(), 2, 0)));
        assert_eq!(file_mark(app, '1'), Some((files.b.clone(), 4, 0)));
    })
    .await?;
    // each file has the cursor of its window as its mark `"`
    run_then(dir.path(), None, &edit(&files.b), &|app| {
        assert_eq!(helix_view::doc!(app.editor).marks.get('"'), Some((6, 0)));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_marks_of_a_file_survive_a_restart() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    // the marks `a` and `b`, a change in line 4, and the cursor left in
    // line 6; the column stays, as `startofline` is off
    run(dir.path(), Some(&files.a), "2Gma3Gllmb4Gix<esc>6Gl").await?;
    let check = |app: &Application| {
        let marks = &helix_view::doc!(app.editor).marks;
        assert_eq!(marks.get('a'), Some((1, 0)));
        assert_eq!(marks.get('b'), Some((2, 2)));
        assert_eq!(marks.get('c'), None);
        assert_eq!(marks.get('"'), Some((5, 3)), "the last cursor position");
        assert_eq!(marks.get('.'), Some((3, 2)));
        assert_eq!(marks.get('^'), Some((3, 3)));
        assert_eq!(marks.changelist(), vec![(3, 2)]);
    };
    // the change was not written: the file is as it was
    let mut app = app_on(dir.path(), Some(&files.a))?;
    test_key_sequences(
        &mut app,
        vec![
            (
                None,
                Some(&|app| {
                    check(app);
                    // the cursor is not put there: that is what `` `" `` is for
                    assert_eq!(place_of(app), (Some(files.a.clone()), 0, 0));
                }),
            ),
            (
                Some("`\""),
                Some(&|app| {
                    assert_eq!(place_of(app), (Some(files.a.clone()), 5, 3));
                }),
            ),
        ],
        false,
    )
    .await?;
    run_then(dir.path(), Some(&files.a), "'b", &|app| {
        assert_eq!(place_of(app), (Some(files.a.clone()), 2, 0));
    })
    .await?;
    // a run that does not open the file keeps what is known of it
    run(dir.path(), Some(&files.b), "9Gmz").await?;
    run(dir.path(), None, "").await?;
    // and a file that is opened later in a run gets its marks then
    run_then(dir.path(), None, &edit(&files.a), &|app| {
        let marks = &helix_view::doc!(app.editor).marks;
        assert_eq!(marks.get('a'), Some((1, 0)));
        assert_eq!(marks.get('b'), Some((2, 2)));
        assert_eq!(marks.get('z'), None);
        assert_eq!(marks.changelist(), vec![(3, 2)]);
    })
    .await?;
    run_then(dir.path(), None, &edit(&files.b), &|app| {
        let marks = &helix_view::doc!(app.editor).marks;
        assert_eq!(marks.get('z'), Some((8, 0)));
        assert_eq!(marks.get('a'), None);
    })
    .await?;
    // a mark that is deleted is not there in the next run
    run(dir.path(), Some(&files.a), ":delmarks a<ret>").await?;
    run_then(dir.path(), Some(&files.a), "", &|app| {
        let marks = &helix_view::doc!(app.editor).marks;
        assert_eq!(marks.get('a'), None);
        assert_eq!(marks.get('b'), Some((2, 2)));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_jumplist_survives_a_restart() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    // jumps from the lines 1 and 5 of the first file and, by `:e`, from
    // its line 10; a jump from line 1 of the second one, which the run
    // leaves in line 7
    let keys = format!("5G10G{}7Gl", edit(&files.b));
    run(dir.path(), Some(&files.a), &keys).await?;
    let places = |app: &Application| -> Vec<(std::path::PathBuf, usize, usize)> {
        let view = helix_view::view!(app.editor);
        view.jumps
            .iter()
            .filter_map(|entry| match app.editor.document(entry.doc_id) {
                Some(doc) => {
                    let (line, column) = entry.pos(doc);
                    Some((doc.path()?.to_path_buf(), line, column))
                }
                None => {
                    let (line, column) = entry.pos_in_file();
                    let path = app.editor.files.path_of(entry.doc_id)?;
                    Some((path.to_path_buf(), line, column))
                }
            })
            .collect()
    };
    let (a, b) = (files.a.clone(), files.b.clone());
    let expected = vec![
        (a.clone(), 0, 0),
        (a.clone(), 4, 0),
        (a.clone(), 9, 0),
        (b.clone(), 0, 0),
        // where the run ended
        (b.clone(), 6, 1),
    ];
    // with no file open the entries are in files that are not open
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(places(app), expected);
        assert_eq!(app.editor.documents().count(), 1, "no file is read yet");
    })
    .await?;
    // `:jumps` lists them with their files
    run_then(dir.path(), None, ":jumps<ret>", &|app| {
        let listing = &app.editor.autoinfo.as_ref().expect("jump listing").text;
        let lines: Vec<&str> = listing.lines().map(str::trim_end).collect();
        assert_eq!(lines.len(), 6, "{listing}");
        assert!(lines[0].starts_with("   5     1    0 "), "{listing}");
        assert!(lines[0].ends_with("a.txt"), "{listing}");
        assert!(lines[4].starts_with("   1     7    1 "), "{listing}");
        assert!(lines[4].ends_with("b.txt"), "{listing}");
        assert_eq!(lines[5], ">");
    })
    .await?;
    // `CTRL-O` reads the file of the entry it goes to
    run_then(dir.path(), None, "<C-o>", &|app| {
        assert_eq!(place_of(app), (Some(b.clone()), 6, 1));
    })
    .await?;
    // that run ended where the newest entry is: the list is as it was
    run_then(dir.path(), None, "<C-o><C-o>", &|app| {
        assert_eq!(place_of(app), (Some(b.clone()), 0, 0));
    })
    .await?;
    // where a run ends is the newest entry of the next one
    run_then(dir.path(), None, "3<C-o>", &|app| {
        assert_eq!(place_of(app), (Some(a.clone()), 9, 0));
    })
    .await?;
    run_then(dir.path(), None, "", &|app| {
        let expected = vec![
            (a.clone(), 0, 0),
            (a.clone(), 4, 0),
            (b.clone(), 6, 1),
            (b.clone(), 0, 0),
            (a.clone(), 9, 0),
        ];
        assert_eq!(places(app), expected);
    })
    .await
}

/// Each child is an independent editor with its own process and register.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simultaneous_exits_keep_each_editors_register() -> anyhow::Result<()> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    const CHILD: &str = "VILIX_TEST_STATE_WRITER";
    const DIR: &str = "VILIX_TEST_STATE_DIR";
    if let Ok(name) = std::env::var(CHILD) {
        let dir = std::path::PathBuf::from(std::env::var_os(DIR).unwrap());
        let mut app = app_in(&dir)?;
        let line = name.as_bytes()[0] - b'a' + 1;
        type_keys(&mut app, &format!("\"{name}yy:{line}<ret>")).await?;
        std::fs::write(dir.join(name), [])?;
        // Parent closes all pipes once everyone is ready to exit.
        std::io::stdin().read_to_end(&mut Vec::new())?;
        return helpers::close(&mut app).await;
    }
    let dir = tempfile::tempdir()?;
    let mut children = Vec::new();
    for name in 'a'..='d' {
        children.push(
            Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "test::vim::persist::simultaneous_exits_keep_each_editors_register",
                ])
                .env(CHILD, name.to_string())
                .env(DIR, dir.path())
                .stdin(Stdio::piped())
                .spawn()?,
        );
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !('a'..='d').all(|name| dir.path().join(name.to_string()).exists()) {
        anyhow::ensure!(std::time::Instant::now() < deadline, "writers not ready");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    for child in &mut children {
        drop(child.stdin.take());
    }
    for mut child in children {
        assert!(child.wait()?.success());
    }
    session_then(dir.path(), "", &|app| {
        let commands = history(app, helix_view::cmdline::Kind::Command);
        for name in 'a'..='d' {
            assert_eq!(
                register(app, name),
                Some(Content::new("one a a a\n", RegisterKind::Linewise)),
                "register {name}"
            );
            assert!(
                commands.contains(&(name as u8 - b'a' + 1).to_string().as_str()),
                "{commands:?}"
            );
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn two_runs_that_end_leave_what_was_set_last_in_either() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    run(dir.path(), Some(&files.a), "\"ayymAmd:1<ret>").await?;
    // two runs at the same time, which both start with what the first left
    let mut first = app_on(dir.path(), Some(&files.b))?;
    let mut second = app_on(dir.path(), Some(&files.a))?;
    type_keys(&mut first, "2G\"ayymA\"cyymb:2<ret>/bee<ret>").await?;
    // the second one sets the register `a` and the mark `A` later, and
    // ends first
    test_key_sequence(&mut second, Some("3G\"ayymA\"byymd:3<ret>"), None, false).await?;
    test_key_sequence(&mut first, Some("4GmC"), None, false).await?;

    let linewise = |text: &str| Some(Content::new(text, RegisterKind::Linewise));
    run_then(dir.path(), None, "", &|app| {
        // the newer register and mark, not those of the run that ended last
        assert_eq!(register(app, 'a'), linewise("line 3\n"));
        assert_eq!(file_mark(app, 'A'), Some((files.a.clone(), 2, 0)));
        // and what only one of them set
        assert_eq!(register(app, 'b'), linewise("line 3\n"));
        assert_eq!(register(app, 'c'), linewise("bee 2\n"));
        assert_eq!(file_mark(app, 'C'), Some((files.b.clone(), 3, 0)));
        // the lines of both histories, in the order they were entered in
        let history: Vec<&str> = app
            .editor
            .cmdline_history
            .command
            .entries()
            .iter()
            .map(|entry| entry.line.as_str())
            .collect();
        assert_eq!(history, vec!["1", "2", "3", "qa!"]);
        let search = app.editor.search.borrow();
        assert_eq!(
            search.last.as_ref().map(|last| last.pattern.as_str()),
            Some("bee")
        );
        // where the three runs ended, the last one first
        assert_eq!(file_mark(app, '0'), Some((files.b.clone(), 3, 0)));
        assert_eq!(file_mark(app, '1'), Some((files.a.clone(), 2, 0)));
        assert_eq!(file_mark(app, '2'), Some((files.a.clone(), 0, 0)));
    })
    .await?;
    // the marks of each file: those of the run that had it open, and the
    // mark `d` as the run that set it last left it
    run_then(dir.path(), Some(&files.a), "", &|app| {
        let marks = &helix_view::doc!(app.editor).marks;
        assert_eq!(marks.get('d'), Some((2, 0)));
        assert_eq!(marks.get('b'), None);
    })
    .await?;
    run_then(dir.path(), Some(&files.b), "", &|app| {
        let marks = &helix_view::doc!(app.editor).marks;
        assert_eq!(marks.get('b'), Some((1, 0)));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_set_nothing_keeps_what_another_one_wrote() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    run(
        dir.path(),
        Some(&files.a),
        "\"ayymA/line 2<ret>:s/l/L/<ret>",
    )
    .await?;
    let mut idle = app_on(dir.path(), None)?;
    run(
        dir.path(),
        Some(&files.b),
        "5G\"ayymAmb/bee 7<ret>:s/b/B/<ret>",
    )
    .await?;
    // it ends last and writes the file last, with nothing of its own
    test_key_sequence(&mut idle, None, None, false).await?;
    run_then(dir.path(), None, "", &|app| {
        assert_eq!(
            register(app, 'a'),
            Some(Content::new("bee 5\n", RegisterKind::Linewise))
        );
        assert_eq!(file_mark(app, 'A'), Some((files.b.clone(), 4, 0)));
        let search = app.editor.search.borrow();
        assert_eq!(
            search.last.as_ref().map(|last| last.pattern.as_str()),
            Some("b")
        );
        let substitute = &app.editor.ex.substitute;
        assert_eq!(
            substitute.replacement.as_ref().map(|s| s.as_str()),
            Some("B")
        );
        let searches: Vec<&str> = app
            .editor
            .cmdline_history
            .search
            .entries()
            .iter()
            .map(|entry| entry.line.as_str())
            .collect();
        // a pattern of `:s` is a line of the search history too
        assert_eq!(searches, vec!["line 2", "l", "bee 7", "b"]);
        assert_eq!(file_mark(app, '0'), Some((files.b.clone(), 6, 0)));
    })
    .await?;
    run_then(dir.path(), Some(&files.b), "", &|app| {
        assert_eq!(helix_view::doc!(app.editor).marks.get('b'), Some((4, 0)));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_marks_of_the_last_100_files_are_kept() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    // a state file that knows 120 files, the one of the greatest number
    // left last
    let known: Vec<serde_json::Value> = (1..=120)
        .map(|number| {
            serde_json::json!({
                "file": format!("/nowhere/{number}.txt"),
                "time": number,
                "cursor": [number, 0],
                "marks": [{"name": "a", "line": number, "column": 1, "time": number}],
            })
        })
        .collect();
    let state = serde_json::json!({"version": 1, "files": known});
    let path = dir.path().join("state.json");
    std::fs::write(&path, serde_json::to_vec(&state)?)?;
    run(dir.path(), Some(&files.a), "2Gma").await?;
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    let kept: Vec<&str> = state["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["file"].as_str().unwrap())
        .collect();
    assert_eq!(kept.len(), 100);
    // the file of this run, then the 99 that were left last
    assert_eq!(kept[0], files.a.to_str().unwrap());
    assert_eq!(kept[1], "/nowhere/120.txt");
    assert_eq!(kept[99], "/nowhere/22.txt");
    assert_eq!(state["files"][1]["marks"][0]["line"], 120);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_state_file_of_ticket_63_is_read() -> anyhow::Result<()> {
    // history lines without a time, registers without one
    let state = r#"{"version": 1,
        "registers": [{"name": "a", "kind": "linewise", "text": "old\n"}],
        "command_history": ["first", "second"], "search_history": ["one"]}"#;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("state.json"), state)?;
    session_then(dir.path(), "", &|app| {
        assert!(!has_error(app), "{}", status(app));
        assert_eq!(
            register(app, 'a'),
            Some(Content::new("old\n", RegisterKind::Linewise))
        );
        let history = app.editor.cmdline_history.command.entries();
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].line, "second");
    })
    .await?;
    // what has no time is older than anything a run sets
    session_then(dir.path(), "", &|app| {
        let history: Vec<&str> = app
            .editor
            .cmdline_history
            .command
            .entries()
            .iter()
            .map(|entry| entry.line.as_str())
            .collect();
        assert_eq!(history, vec!["first", "second", "qa!"]);
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn there_is_no_shada_option_and_no_command_to_read_or_write_it() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for (keys, error) in [
        (":set shada?<ret>", "E518: Unknown option: shada?"),
        (":rshada<ret>", "E492: Not an editor command: rshada"),
        (":wshada<ret>", "E492: Not an editor command: wshada"),
    ] {
        session_then(dir.path(), keys, &|app| {
            assert!(has_error(app), "{keys}");
            assert_eq!(status(app), error, "{keys}");
        })
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_place_that_is_no_longer_in_its_file_does_no_harm() -> anyhow::Result<()> {
    let (dir, files) = (tempfile::tempdir()?, files()?);
    // the file had more lines when the marks were set
    let place =
        |line: usize| serde_json::json!({"file": files.a, "line": line, "column": 9, "time": line});
    let mut upper = place(800);
    upper["name"] = "A".into();
    let state = serde_json::json!({
        "version": 1,
        "marks": [upper],
        "jumps": [place(700)],
        "files": [{
            "file": files.a, "time": 1, "cursor": [900, 9], "last_change": [600, 9],
            "changes": [[600, 9]],
            "marks": [{"name": "a", "line": 500, "column": 9, "time": 1}],
        }],
    });
    for keys in [
        "'a",
        "`a",
        "`\"",
        "'A",
        "`A",
        "<C-o>",
        "g;",
        "`.",
        ":marks<ret>",
        ":jumps<ret>",
    ] {
        std::fs::write(dir.path().join("state.json"), serde_json::to_vec(&state)?)?;
        run_then(dir.path(), Some(&files.a), keys, &|app| {
            let (file, line, _) = place_of(app);
            assert_eq!(file, Some(files.a.clone()), "{keys}");
            assert!(line < 30, "{keys}: line {line}");
        })
        .await?;
        // from a run with no file open as well
        std::fs::write(dir.path().join("state.json"), serde_json::to_vec(&state)?)?;
        run_then(dir.path(), None, keys, &|app| {
            let (_, line, _) = place_of(app);
            assert!(line < 30, "{keys}: line {line}");
        })
        .await?;
    }
    Ok(())
}

/// A smoke case of `conformance/smoke/expected.txt`: what the smoke script
/// types into the real binary, and what Neovim 0.11.5 left.
struct SmokeCase {
    name: String,
    buffer: String,
    /// The keys of each run of the editor, in vim key notation.
    sessions: Vec<String>,
    text: String,
    /// The line, from 1, and the byte column, from 0.
    cursor: (usize, usize),
}

fn smoke_cases() -> Vec<SmokeCase> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../conformance/smoke/expected.txt");
    let recorded = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut cases: Vec<SmokeCase> = Vec::new();
    for line in recorded.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once(':').expect("a line is `key:value`");
        if key == "case" {
            cases.push(SmokeCase {
                name: value.to_string(),
                buffer: String::new(),
                sessions: Vec::new(),
                text: String::new(),
                cursor: (0, 0),
            });
            continue;
        }
        let case = cases.last_mut().expect("the first line names a case");
        match key {
            "buffer" => case.buffer += &format!("{value}\n"),
            "keys" => case.sessions.push(value.to_string()),
            "text" => case.text += &format!("{value}\n"),
            "cursor" => {
                let (line, column) = value.split_once(' ').expect("a cursor is two numbers");
                case.cursor = (line.parse().unwrap(), column.parse().unwrap());
            }
            _ => panic!("{}: cannot read the line: {line}", path.display()),
        }
    }
    cases
}

/// The smoke script starts the real binary several times for the cases of
/// `conformance/smoke/restart.toml`. Here the same keys go through the
/// application key seam, each run ended as the script ends it, and the file
/// and the cursor are what was recorded from the Oracle. The cases of one run
/// are Conformance cases (`conformance/cases/smoke/`).
#[tokio::test(flavor = "multi_thread")]
async fn the_restart_cases_of_the_smoke_script_end_as_recorded() -> anyhow::Result<()> {
    let cases: Vec<SmokeCase> = smoke_cases()
        .into_iter()
        .filter(|case| case.sessions.len() > 1)
        .collect();
    assert!(!cases.is_empty(), "the smoke script has a restart case");

    for case in cases {
        let (data, files) = (tempfile::tempdir()?, tempfile::tempdir()?);
        let file = helix_stdx::path::canonicalize(files.path()).join("file.txt");
        std::fs::write(&file, &case.buffer)?;

        let mut cursor = (0, 0);
        for keys in &case.sessions {
            let mut app = app_on(data.path(), Some(&file))?;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let mut rx_stream = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
            for key in helix_term::vim::keys::parse(&format!("{keys}:w<CR>")) {
                tx.send(Ok(terminal_key(key)))?;
            }
            assert!(app.event_loop_until_idle(&mut rx_stream).await);
            let (_, line, column) = place_of(&app);
            cursor = (line + 1, column);
            for key in helix_term::vim::keys::parse(":qa<CR>") {
                tx.send(Ok(terminal_key(key)))?;
            }
            assert!(
                !app.event_loop_until_idle(&mut rx_stream).await,
                "case `{}`: `:qa` ends the run",
                case.name
            );
            helpers::close(&mut app).await?;
        }

        assert_eq!(
            std::fs::read_to_string(&file)?,
            case.text,
            "case `{}`: the written file",
            case.name
        );
        assert_eq!(cursor, case.cursor, "case `{}`: the cursor", case.name);
    }
    Ok(())
}
