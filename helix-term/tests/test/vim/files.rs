//! Hand-written tests of family `files` (ticket 26): file, buffer and argument-list commands.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

use std::path::Path;

/// A directory of its own with the files `f1` (`a`, `b`) and `f2` (`x`).
fn files() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("f1"), "a\nb\n")?;
    std::fs::write(dir.path().join("f2"), "x\n")?;
    Ok(dir)
}

fn editing(dir: &tempfile::TempDir, name: &str) -> anyhow::Result<Application> {
    AppBuilder::new()
        .with_file(dir.path().join(name), None)
        .build()
}

pub(super) fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

pub(super) fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_else(|_| "<no file>".into())
}

/// The delayed focus-loss callback for f1 must not dismiss a command
/// opened in f2 by the rest of the same burst.
#[tokio::test(flavor = "multi_thread")]
async fn typeahead_after_edit_preserves_the_next_prompt() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":edit {d}/f2<ret>:vsplit {d}/f1", &|app, _| {
                assert_eq!(buffer(app).0, "f2");
                assert_eq!(app.editor.tree.views().count(), 1);
            }),
            ("<ret>", &|app, _| {
                assert_eq!(app.editor.tree.views().count(), 2);
                assert_eq!(buffer(app).0, "f1");
            }),
        ],
        false,
    )
    .await
}

/// The name of the file of the current buffer, and whether it has changes.
pub(super) fn buffer(app: &Application) -> (String, bool) {
    let doc = helix_view::doc!(app.editor);
    let name = doc
        .path()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    (name, doc.is_modified())
}

/// Runs the steps: keys, in which `{d}` is the directory, and what holds
/// after them.
pub(super) async fn steps(
    app: &mut Application,
    dir: &Path,
    steps: &[(&str, &dyn Fn(&Application, &Path))],
    should_exit: bool,
) -> anyhow::Result<()> {
    let dir = dir.canonicalize()?;
    let keys: Vec<String> = steps
        .iter()
        .map(|(keys, _)| keys.replace("{d}", &dir.to_string_lossy()))
        .collect();
    let checks: Vec<Box<dyn Fn(&Application)>> = steps
        .iter()
        .map(|(_, check)| {
            Box::new(|app: &Application| check(app, &dir)) as Box<dyn Fn(&Application)>
        })
        .collect();
    let inputs = keys
        .iter()
        .zip(&checks)
        .map(|(keys, check)| (Some(keys.as_str()), Some(check.as_ref())))
        .collect();
    helpers::test_key_sequences(app, inputs, should_exit).await
}

#[tokio::test(flavor = "multi_thread")]
async fn write_writes_the_buffer_to_its_file_and_copies_to_others() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("ix<esc>:w<ret>", &|app, d| {
                assert_eq!(read(d, "f1"), "xa\nb\n");
                assert_eq!(buffer(app), ("f1".into(), false));
                assert!(
                    message(app).ends_with("f1\" 2L, 5B written"),
                    "{}",
                    message(app)
                );
            }),
            // another file that exists is not written over
            ("iy<esc>:w {d}/f2<ret>", &|app, d| {
                assert_eq!(message(app), "E13: File exists (add ! to override)");
                assert_eq!(read(d, "f2"), "x\n");
            }),
            // a copy leaves the buffer its name and its changes
            (":w! {d}/f2<ret>", &|app, d| {
                assert_eq!(read(d, "f2"), "yxa\nb\n");
                assert_eq!(buffer(app), ("f1".into(), true));
                assert_eq!(read(d, "f1"), "xa\nb\n");
                assert!(
                    message(app).ends_with("f2\" 2L, 6B written"),
                    "{}",
                    message(app)
                );
            }),
            (":w {d}/new<ret>", &|app, d| {
                assert_eq!(read(d, "new"), "yxa\nb\n");
                assert_eq!(buffer(app), ("f1".into(), true));
                assert!(
                    message(app).ends_with("new\" [New] 2L, 6B written"),
                    "{}",
                    message(app)
                );
            }),
            // a range writes its lines
            (":2w {d}/part<ret>", &|app, d| {
                assert_eq!(read(d, "part"), "b\n");
                assert!(
                    message(app).ends_with("part\" [New] 1L, 2B written"),
                    "{}",
                    message(app)
                );
            }),
            (":2w {d}/part<ret>", &|app, _| {
                assert_eq!(message(app), "E13: File exists (add ! to override)");
            }),
            (":1,1w<ret>", &|app, d| {
                assert_eq!(message(app), "E140: Use ! to write partial buffer");
                assert_eq!(read(d, "f1"), "xa\nb\n");
            }),
            (":%w<ret>", &|app, d| {
                assert_eq!(read(d, "f1"), "yxa\nb\n");
                assert_eq!(buffer(app), ("f1".into(), false));
            }),
            (":1,1w!<ret>", &|_, d| {
                assert_eq!(read(d, "f1"), "yxa\n");
            }),
            // `>>` appends: to a file that exists
            (":w <gt><gt> {d}/part<ret>", &|app, d| {
                assert_eq!(read(d, "part"), "b\nyxa\nb\n");
                assert!(
                    message(app).ends_with("part\" 2L, 6B appended"),
                    "{}",
                    message(app)
                );
            }),
            (":2w <gt><gt>{d}/part<ret>", &|_, d| {
                assert_eq!(read(d, "part"), "b\nyxa\nb\nb\n");
            }),
            (":w <gt><gt> {d}/none<ret>", &|app, d| {
                assert!(message(app).starts_with("E212: Can't open file for writing"));
                assert_eq!(read(d, "none"), "<no file>");
            }),
            (":w <gt><gt><ret>", &|_, d| {
                assert_eq!(read(d, "f1"), "yxa\nyxa\nb\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn write_names_a_buffer_that_has_no_file() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = AppBuilder::new().build()?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":w<ret>", &|app, _| {
                assert_eq!(message(app), "E32: No file name")
            }),
            ("ihello<esc>:w<ret>", &|app, _| {
                assert_eq!(message(app), "E32: No file name");
                assert_eq!(buffer(app), (String::new(), true));
            }),
            (":up<ret>", &|app, _| {
                assert_eq!(message(app), "E32: No file name")
            }),
            (":w {d}/f2<ret>", &|app, _| {
                assert_eq!(message(app), "E13: File exists (add ! to override)");
                assert_eq!(buffer(app), (String::new(), true));
            }),
            (":w {d}/named<ret>", &|app, d| {
                assert_eq!(read(d, "named"), "hello\n");
                assert_eq!(buffer(app), ("named".into(), false));
                assert!(
                    message(app).ends_with("named\" [New] 1L, 6B written"),
                    "{}",
                    message(app)
                );
            }),
            // from then on another file gets a copy
            ("ix<esc>:w {d}/other<ret>", &|app, d| {
                assert_eq!(read(d, "other"), "hellxo\n");
                assert_eq!(read(d, "named"), "hello\n");
                assert_eq!(buffer(app), ("named".into(), true));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn update_writes_only_a_buffer_that_has_changes() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":up<ret>", &|app, _| assert_eq!(message(app), "")),
            ("ix<esc>:up<ret>", &|app, d| {
                assert_eq!(read(d, "f1"), "xa\nb\n");
                assert_eq!(buffer(app), ("f1".into(), false));
                assert!(message(app).ends_with("written"));
            }),
            (":<esc>:update<ret>", &|app, _| assert_eq!(message(app), "")),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_makes_missing_directories_only_when_asked() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            // a copy, without and with a `!`: the directory is not made
            ("ix<esc>:w {d}/new/copy<ret>", &|app, d| {
                assert!(message(app).starts_with("E212:"), "{}", message(app));
                assert!(!d.join("new").exists());
            }),
            (":w! {d}/new/copy<ret>", &|app, d| {
                assert!(message(app).starts_with("E212:"), "{}", message(app));
                assert!(!d.join("new").exists());
            }),
            (":w ++p {d}/new/deep/copy<ret>", &|app, d| {
                assert_eq!(read(d, "new/deep/copy"), "xa\nb\n");
                assert_eq!(buffer(app), ("f1".into(), true));
            }),
            // lines of the buffer, and appended ones
            (":2w ++p {d}/part/lines<ret>", &|_, d| {
                assert_eq!(read(d, "part/lines"), "b\n")
            }),
            (":1w! ++p <gt><gt> {d}/more/lines<ret>", &|_, d| {
                assert_eq!(read(d, "more/lines"), "xa\n")
            }),
            // the file that becomes the buffer's
            (":sav ++p {d}/moved/here/f3<ret>", &|app, d| {
                assert_eq!(read(d, "moved/here/f3"), "xa\nb\n");
                assert_eq!(buffer(app), ("f3".into(), false));
            }),
            // a file is in the way of a directory
            (":w ++p {d}/f2/under<ret>", &|app, d| {
                assert!(message(app).starts_with("E739:"), "{}", message(app));
                assert_eq!(read(d, "f2"), "x\n");
            }),
            // the buffers have their directories already
            (":wa ++p<ret>", &|app, _| {
                assert_eq!(message(app), "E474: Invalid argument: ++p")
            }),
            // written when it leaves
            ("iy<esc>:x ++p {d}/last/copy<ret>", &|_, d| {
                assert_eq!(read(d, "last/copy"), "yxa\nb\n")
            }),
        ],
        false,
    )
    .await
}

/// A space of a file name is written after a backslash, as completion
/// writes it: the name has the space and no backslash.
#[tokio::test(flavor = "multi_thread")]
async fn a_backslash_before_a_space_is_no_part_of_a_file_name() -> anyhow::Result<()> {
    let dir = files()?;
    std::fs::write(dir.path().join("c d"), "spaced\n")?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":w {d}/a\\ b<ret>", &|_, d| {
                assert_eq!(read(d, "a b"), "a\nb\n");
                assert!(!d.join("a\\ b").exists());
            }),
            (":e {d}/c\\ d<ret>", &|app, _| {
                assert_eq!(buffer(app), ("c d".into(), false));
                assert_eq!(helix_view::doc!(app.editor).text().to_string(), "spaced\n");
            }),
            (":r {d}/a\\ b<ret>", &|app, _| {
                assert_eq!(
                    helix_view::doc!(app.editor).text().to_string(),
                    "spaced\na\nb\n"
                );
            }),
            // completion writes the name that way
            (":e! {d}/c<tab><ret>", &|app, _| {
                assert_eq!(buffer(app), ("c d".into(), false));
                assert_eq!(helix_view::doc!(app.editor).text().to_string(), "spaced\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn saveas_writes_the_buffer_to_a_file_that_becomes_its_file() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("ix<esc>:sav<ret>", &|app, _| {
                assert_eq!(message(app), "E471: Argument required")
            }),
            (":sav {d}/f2<ret>", &|app, d| {
                assert_eq!(message(app), "E13: File exists (add ! to override)");
                assert_eq!(read(d, "f2"), "x\n");
                assert_eq!(buffer(app), ("f1".into(), true));
            }),
            (":saveas {d}/third<ret>", &|app, d| {
                assert_eq!(read(d, "third"), "xa\nb\n");
                assert_eq!(read(d, "f1"), "a\nb\n");
                assert_eq!(buffer(app), ("third".into(), false));
                assert!(
                    message(app).ends_with("third\" [New] 2L, 5B written"),
                    "{}",
                    message(app)
                );
            }),
            ("iy<esc>:sav! {d}/f2<ret>", &|app, d| {
                assert_eq!(read(d, "f2"), "yxa\nb\n");
                assert_eq!(buffer(app), ("f2".into(), false));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_readonly_buffer_is_written_only_with_a_bang() -> anyhow::Result<()> {
    const E45: &str = "E45: 'readonly' option is set (add ! to override)";
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    let readonly = |app: &Application| helix_view::doc!(app.editor).readonly;
    steps(
        &mut app,
        dir.path(),
        &[
            (":set ro<ret>ix<esc>:w<ret>", &|app, d| {
                assert_eq!(message(app), E45);
                assert_eq!(read(d, "f1"), "a\nb\n");
            }),
            (":up<ret>", &|app, _| assert_eq!(message(app), E45)),
            (":wq<ret>", &|app, _| assert_eq!(message(app), E45)),
            (":x<ret>", &|app, _| assert_eq!(message(app), E45)),
            ("ZZ", &|app, _| assert_eq!(message(app), E45)),
            (":wa<ret>", &|app, d| {
                assert!(message(app).starts_with("E45: 'readonly' option is set"));
                assert_eq!(read(d, "f1"), "a\nb\n");
            }),
            // a copy is no write of the buffer
            (":w {d}/copy<ret>", &|app, d| {
                assert_eq!(read(d, "copy"), "xa\nb\n");
                assert!(readonly(app));
            }),
            (":w!<ret>", &|app, d| {
                assert_eq!(read(d, "f1"), "xa\nb\n");
                assert!(!readonly(app));
                assert_eq!(buffer(app), ("f1".into(), false));
            }),
        ],
        false,
    )
    .await?;

    // a file that may not be written makes its buffer `readonly`
    let file = helpers::new_readonly_tempfile()?;
    let mut app = AppBuilder::new().with_file(file.path(), None).build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some("ix<esc>:w<ret>"),
                Some(&|app| {
                    assert!(helix_view::doc!(app.editor).readonly);
                    assert_eq!(message(app), E45);
                }),
            ),
            (
                Some(":w!<ret>"),
                Some(&|app| {
                    assert!(!helix_view::doc!(app.editor).readonly);
                    assert!(!helix_view::doc!(app.editor).is_modified());
                }),
            ),
        ],
        false,
    )
    .await?;
    assert_eq!(std::fs::read_to_string(file.path())?, "x\n");
    Ok(())
}

const E37: &str = "E37: No write since last change (add ! to override)";

#[tokio::test(flavor = "multi_thread")]
async fn quit_closes_a_window_and_keeps_changes_from_being_lost() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    let windows = |app: &Application| app.editor.tree.views().count();
    steps(
        &mut app,
        dir.path(),
        &[
            ("ix<esc>:q<ret>", &|app, _| assert_eq!(message(app), E37)),
            // a window of several closes, its buffer stays
            (":split<ret>:q<ret>", &|app, _| {
                assert_eq!(windows(app), 1);
                assert_eq!(buffer(app), ("f1".into(), true));
            }),
            (":quit now<ret>", &|app, _| {
                assert_eq!(message(app), "E488: Trailing characters: now");
            }),
            // with `hidden` off not the only window of a changed buffer
            (":set nohidden<ret>:split {d}/f2<ret><C-w>w:q<ret>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(windows(app), 2);
            }),
            // `!` gives up the changes of a buffer no other window shows
            (":q!<ret>", &|app, _| {
                assert_eq!(windows(app), 1);
                assert_eq!(buffer(app), ("f2".into(), false));
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            (":set hidden<ret>:new<ret>iz<esc>:q!<ret>", &|app, _| {
                assert_eq!(windows(app), 1);
                assert_eq!(app.editor.documents().count(), 2);
            }),
            // the last window: a changed buffer that is hidden is shown
            (":e {d}/f1<ret>ix<esc>:e #<ret>:q<ret>", &|app, _| {
                assert!(message(app).starts_with("E162: No write since last change for buffer"));
                assert_eq!(buffer(app), ("f1".into(), true));
            }),
            (":qa<ret>", &|app, _| assert_eq!(message(app), E37)),
            (":e! {d}/f2<ret>ix<esc>:e #<ret>ix<esc>:q!<ret>", &|app, _| {
                // `:q!` gives up the changes of the current buffer only
                assert!(message(app).starts_with("E162: No write since last change for buffer"));
            }),
            (":qa<ret>", &|app, _| assert_eq!(message(app), E37)),
        ],
        false,
    )
    .await?;
    assert_eq!(read(dir.path(), "f1"), "a\nb\n");

    for keys in [
        "ix<esc>:q!<ret>",
        "ix<esc>ZQ",
        ":q<ret>",
        "ix<esc>:qa!<ret>",
        ":qa<ret>",
    ] {
        let mut app = editing(&dir, "f1")?;
        test_key_sequence(&mut app, Some(keys), None, true).await?;
        assert_eq!(read(dir.path(), "f1"), "a\nb\n", "{keys}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn wq_and_x_write_and_quit() -> anyhow::Result<()> {
    // what is written, and whether the editor quits
    for (keys, written, quits) in [
        ("ix<esc>:wq<ret>", "xa\nb\n", true),
        ("ix<esc>:x<ret>", "xa\nb\n", true),
        ("ix<esc>ZZ", "xa\nb\n", true),
        ("ix<esc>:exit<ret>", "xa\nb\n", true),
        ("ix<esc>:1wq<ret>", "a\nb\n", false),
        ("ix<esc>:wq {d}/f2<ret>", "a\nb\n", false),
        ("ix<esc>:set ro<ret>:wq!<ret>", "xa\nb\n", true),
        ("ix<esc>:set ro<ret>:x!<ret>", "xa\nb\n", true),
    ] {
        let dir = files()?;
        let mut app = editing(&dir, "f1")?;
        steps(&mut app, dir.path(), &[(keys, &|_, _| {})], quits).await?;
        assert_eq!(read(dir.path(), "f1"), written, "{keys}");
        assert_eq!(read(dir.path(), "f2"), "x\n", "{keys}");
    }

    // `:x` and `ZZ` do not write a buffer that has no changes, `:wq` does
    for (keys, written) in [(":x<ret>", "new"), ("ZZ", "new"), (":wq<ret>", "a\nb\n")] {
        let dir = files()?;
        let mut app = editing(&dir, "f1")?;
        helpers::run_event_loop_until_idle(&mut app).await;
        std::fs::write(dir.path().join("f1"), "new")?;
        // the file is no newer than the buffer
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(dir.path().join("f1"))?
            .set_modified(then)?;
        test_key_sequence(&mut app, Some(keys), None, true).await?;
        assert_eq!(read(dir.path(), "f1"), written, "{keys}");
    }

    // a buffer with no file
    let dir = files()?;
    let mut app = AppBuilder::new().build()?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":wq<ret>", &|app, _| {
                assert_eq!(message(app), "E32: No file name")
            }),
            ("iz<esc>:x<ret>", &|app, _| {
                assert_eq!(message(app), "E32: No file name")
            }),
            ("ZZ", &|app, _| {
                assert_eq!(message(app), "E32: No file name")
            }),
            (":wq {d}/zed<ret>", &|_, _| {}),
        ],
        true,
    )
    .await?;
    assert_eq!(read(dir.path(), "zed"), "z\n");
    let mut app = AppBuilder::new().build()?;
    test_key_sequence(&mut app, Some(":x<ret>"), None, true).await
}

#[tokio::test(flavor = "multi_thread")]
async fn wall_writes_every_changed_buffer_and_wqall_quits() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("ix<esc>:e {d}/f2<ret>iy<esc>:wa<ret>", &|app, d| {
                assert_eq!(read(d, "f1"), "xa\nb\n");
                assert_eq!(read(d, "f2"), "yx\n");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
                assert!(
                    message(app).contains("f1\" 2L, 5B written"),
                    "{}",
                    message(app)
                );
                assert!(
                    message(app).contains("f2\" 1L, 3B written"),
                    "{}",
                    message(app)
                );
            }),
            // a buffer with no file is not written; the others are
            ("iz<esc>:ene<ret>iq<esc>:wa<ret>", &|app, d| {
                assert!(
                    message(app).starts_with("E141: No file name for buffer"),
                    "{}",
                    message(app)
                );
                assert_eq!(read(d, "f2"), "zyx\n");
            }),
            (":wqa<ret>", &|app, _| {
                assert!(message(app).starts_with("E141: No file name for buffer"));
            }),
            (":xa<ret>", &|app, _| {
                assert!(message(app).starts_with("E141: No file name for buffer"));
            }),
            (":wa now<ret>", &|app, _| {
                assert_eq!(message(app), "E488: Trailing characters: now");
            }),
        ],
        false,
    )
    .await?;

    for keys in [":wqa<ret>", ":xa<ret>", ":wqall<ret>", ":xall<ret>"] {
        let dir = files()?;
        let mut app = editing(&dir, "f1")?;
        let keys = format!("ix<esc>:e {{d}}/f2<ret>iy<esc>{keys}");
        steps(&mut app, dir.path(), &[(&keys, &|_, _| {})], true).await?;
        assert_eq!(read(dir.path(), "f1"), "xa\nb\n", "{keys}");
        assert_eq!(read(dir.path(), "f2"), "yx\n", "{keys}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn edit_opens_a_file_and_reads_the_buffer_again() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    let text = |app: &Application| helix_view::doc!(app.editor).text().to_string();
    steps(
        &mut app,
        dir.path(),
        &[
            (":e #<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    "E194: No alternate file name to substitute for '#'"
                );
            }),
            ("ix<esc>:e<ret>", &|app, _| assert_eq!(message(app), E37)),
            (":e {d}/f1<ret>", &|app, _| assert_eq!(message(app), E37)),
            (":e %<ret>", &|app, _| assert_eq!(message(app), E37)),
            // with `hidden` a changed buffer is left as it is
            (":e {d}/f2<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f2".into(), false));
                assert_eq!(text(app), "x\n");
            }),
            (":e #<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), true));
                assert_eq!(text(app), "xa\nb\n");
            }),
            (":edit #<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f2".into(), false))
            }),
            // `#0` is the alternate file too, as in Neovim 0.11.5
            (":e #0<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), true))
            }),
            (":e #<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f2".into(), false))
            }),
            (":e #99<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    "E194: No alternate file name to substitute for '#'"
                );
            }),
            // without `hidden` its changes are in the way
            (":e #<ret>:set nohidden<ret>:e {d}/f2<ret>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(buffer(app), ("f1".into(), true));
            }),
            (":e! {d}/f2<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f2".into(), false))
            }),
            (":e #<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), false));
                assert_eq!(text(app), "a\nb\n");
            }),
            // `:e!` reads the file again
            ("iy<esc>:e!<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), false));
                assert_eq!(text(app), "a\nb\n");
            }),
            // a file that is not there yet
            (":e {d}/none<ret>", &|app, d| {
                assert_eq!(buffer(app), ("none".into(), false));
                assert_eq!(read(d, "none"), "<no file>");
            }),
            (":e<ret>", &|app, _| {
                assert_eq!(buffer(app), ("none".into(), false))
            }),
        ],
        false,
    )
    .await?;

    // the file as another program left it
    let mut app = editing(&dir, "f1")?;
    helpers::run_event_loop_until_idle(&mut app).await;
    std::fs::write(dir.path().join("f1"), "other\n")?;
    test_key_sequence(
        &mut app,
        Some(":e<ret>"),
        Some(&|app| assert_eq!(text(app), "other\n")),
        false,
    )
    .await?;

    // a buffer with no file
    let mut app = AppBuilder::new().build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some(":e<ret>"),
                Some(&|app| assert_eq!(message(app), "E32: No file name")),
            ),
            (
                Some(":e!<ret>"),
                Some(&|app| assert_eq!(message(app), "E32: No file name")),
            ),
            (
                Some("ix<esc>:e<ret>"),
                Some(&|app| assert_eq!(message(app), E37)),
            ),
            (
                Some(":e!<ret>"),
                Some(&|app| assert_eq!(message(app), "E32: No file name")),
            ),
            (
                Some(":e %<ret>"),
                Some(&|app| {
                    assert!(message(app).starts_with("E499: Empty file name for '%' or '#'"))
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn enew_edits_a_new_buffer() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    let text = |app: &Application| helix_view::doc!(app.editor).text().to_string();
    steps(
        &mut app,
        dir.path(),
        &[
            ("ix<esc>:ene<ret>", &|app, _| {
                assert_eq!(buffer(app), (String::new(), false));
                assert_eq!(text(app), "\n");
                assert_eq!(app.editor.documents().count(), 2);
            }),
            (":e #<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), true))
            }),
            (":set nohidden<ret>:enew<ret>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(buffer(app), ("f1".into(), true));
            }),
            (":ene!<ret>", &|app, _| {
                assert_eq!(buffer(app), (String::new(), false))
            }),
            (":e #<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), false));
                assert_eq!(text(app), "a\nb\n");
            }),
            (":ene<ret>iz<esc>:ene<ret>", &|app, _| {
                assert_eq!(message(app), E37)
            }),
            (":ene!<ret>", &|app, _| {
                assert_eq!(buffer(app), (String::new(), false));
                assert_eq!(text(app), "\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn cd_and_pwd_change_and_say_the_current_directory() -> anyhow::Result<()> {
    // The current directory is that of the whole test program: this test
    // only ever changes it to what it is.
    let here = helix_stdx::env::current_working_dir();
    let dir = files()?;
    let mut app = AppBuilder::new().build()?;
    let here_is = |app: &Application| assert_eq!(message(app), here.to_string_lossy());
    let cd_here = format!(":cd {}<ret>:pwd<ret>", here.display());
    steps(
        &mut app,
        dir.path(),
        &[
            (":pwd<ret>", &|app, _| here_is(app)),
            (":cd -<ret>", &|app, _| {
                assert_eq!(message(app), "E186: No previous directory")
            }),
            (":cd {d}/none<ret>", &|app, d| {
                let expected = format!(
                    "E344: Can't find directory \"{}/none\" in cdpath",
                    d.display()
                );
                assert_eq!(message(app), expected);
            }),
            (":cd {d}/f1<ret>", &|app, _| {
                assert!(message(app).starts_with("E344:"))
            }),
            (&cd_here, &|app, _| here_is(app)),
            (":cd -<ret>:pw<ret>", &|app, _| here_is(app)),
            (":cd! .<ret>:pwd<ret>", &|app, _| here_is(app)),
            (":pwd now<ret>", &|app, _| {
                assert_eq!(message(app), "E488: Trailing characters: now");
            }),
        ],
        false,
    )
    .await?;
    assert_eq!(helix_stdx::env::current_working_dir(), here);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn fileformat_and_fixendofline_say_how_lines_end_in_the_file() -> anyhow::Result<()> {
    let dir = files()?;
    std::fs::write(dir.path().join("dos"), "d\r\ne\r\n")?;
    std::fs::write(dir.path().join("noeol"), "noeol")?;
    let bytes = |d: &Path, name: &str| read(d, name);
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":set ff=dos<ret>:w {d}/d1<ret>", &|_, d| {
                assert_eq!(bytes(d, "d1"), "a\r\nb\r\n")
            }),
            (":w<ret>", &|_, d| assert_eq!(bytes(d, "f1"), "a\r\nb\r\n")),
            (":2w! {d}/d1<ret>", &|_, d| {
                assert_eq!(bytes(d, "d1"), "b\r\n")
            }),
            ("Goc<esc>:set ff=unix<ret>:w<ret>", &|_, d| {
                assert_eq!(bytes(d, "f1"), "a\nb\nc\n")
            }),
            // a file of lines that end in CR LF is `dos`
            (":e {d}/dos<ret>:set ff?<ret>", &|app, _| {
                assert_eq!(message(app), "  fileformat=dos")
            }),
            ("ox<esc>:w<ret>", &|_, d| {
                assert_eq!(bytes(d, "dos"), "d\r\nx\r\ne\r\n")
            }),
            (":set ff=unix<ret>:w<ret>", &|_, d| {
                assert_eq!(bytes(d, "dos"), "d\nx\ne\n")
            }),
            // `fixendofline` ends the last line of a file that did not end it
            (":e {d}/noeol<ret>:w {d}/n1<ret>", &|_, d| {
                assert_eq!(bytes(d, "n1"), "noeol\n")
            }),
            (":set nofixeol<ret>:w {d}/n2<ret>", &|_, d| {
                assert_eq!(bytes(d, "n2"), "noeol")
            }),
            ("ox<esc>:w<ret>", &|_, d| {
                assert_eq!(bytes(d, "noeol"), "noeol\nx")
            }),
            (":set fixeol<ret>:w<ret>", &|_, d| {
                assert_eq!(bytes(d, "noeol"), "noeol\nx\n")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn literal_cr_survives_fileformat_changes_and_reopening() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("A<C-v><ret><esc>:w<ret>", &|_, d| {
                assert_eq!(read(d, "f1"), "a\r\nb\n")
            }),
            (":e!<ret>:set ff?<ret>", &|app, _| {
                assert_eq!(message(app), "  fileformat=unix")
            }),
            (":set ff=dos<ret>:w {d}/dos<ret>", &|_, d| {
                assert_eq!(read(d, "dos"), "a\r\r\nb\r\n")
            }),
            (":e {d}/dos<ret>:set ff?<ret>", &|app, _| {
                assert_eq!(message(app), "  fileformat=dos")
            }),
            ("gg$l", &|app, _| {
                assert_eq!(helix_term::vim::cursor(&app.editor), 1)
            }),
            ("j$l", &|app, _| {
                assert_eq!(helix_term::vim::cursor(&app.editor), 4)
            }),
            (":set ff=unix<ret>:w {d}/unix<ret>", &|_, d| {
                assert_eq!(read(d, "unix"), "a\r\nb\n")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_buffer_with_no_lines_is_written_as_no_bytes() -> anyhow::Result<()> {
    let dir = files()?;
    std::fs::write(dir.path().join("empty"), "")?;
    std::fs::write(dir.path().join("one"), "\n")?;
    let no_lines = |app: &Application| message(app).contains("--No lines in buffer--");
    let mut app = editing(&dir, "empty")?;
    steps(
        &mut app,
        dir.path(),
        &[
            // an empty file has no lines
            ("<C-g>", &|app, _| {
                assert!(no_lines(app), "{}", message(app))
            }),
            (":w {d}/e2<ret>", &|app, d| {
                assert_eq!(read(d, "e2"), "");
                assert!(
                    message(app).ends_with("e2\" [New] 0L, 0B written"),
                    "{}",
                    message(app)
                );
            }),
            // a line that was emptied is a line
            ("ix<esc>x:w {d}/e3<ret>", &|app, d| {
                assert_eq!(read(d, "e3"), "\n");
                assert!(
                    message(app).ends_with("e3\" [New] 1L, 1B written"),
                    "{}",
                    message(app)
                );
            }),
            // the last line deleted leaves none
            ("dd:w {d}/e4<ret>", &|_, d| assert_eq!(read(d, "e4"), "")),
            ("<C-g>", &|app, _| {
                assert!(no_lines(app), "{}", message(app))
            }),
            ("ox<esc>dd:w {d}/e5<ret>", &|_, d| {
                assert_eq!(read(d, "e5"), "\n")
            }),
            ("ix<esc>0D:w {d}/e6<ret>", &|_, d| {
                assert_eq!(read(d, "e6"), "\n")
            }),
            (":%d<ret>:w {d}/e7<ret>", &|_, d| {
                assert_eq!(read(d, "e7"), "")
            }),
            ("i<esc>:w {d}/e8<ret>", &|_, d| {
                assert_eq!(read(d, "e8"), "")
            }),
            // undo brings back the state
            ("ix<esc>u:w {d}/e9<ret>", &|_, d| {
                assert_eq!(read(d, "e9"), "")
            }),
            (":w<ret>", &|_, d| assert_eq!(read(d, "empty"), "")),
            // a file that holds one empty line has one line
            (":e {d}/one<ret><C-g>", &|app, _| {
                assert!(message(app).contains("1 line --100%--"), "{}", message(app));
            }),
            (":w {d}/o2<ret>", &|_, d| assert_eq!(read(d, "o2"), "\n")),
            ("ix<esc>:w<ret>dd:w {d}/o3<ret>", &|_, d| {
                assert_eq!(read(d, "o3"), "")
            }),
            ("u:w {d}/o4<ret>", &|_, d| assert_eq!(read(d, "o4"), "x\n")),
        ],
        false,
    )
    .await?;

    // a new buffer has no lines
    let mut app = AppBuilder::new().build()?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":w {d}/n1<ret>", &|_, d| assert_eq!(read(d, "n1"), "")),
            (":e {d}/none<ret>:w<ret>", &|_, d| {
                assert_eq!(read(d, "none"), "")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn zz_and_zq_close_the_window_of_several() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "f1")?;
    let windows = |app: &Application| app.editor.tree.views().count();
    steps(
        &mut app,
        dir.path(),
        &[
            // `ZZ` writes a changed buffer and closes the window
            (":split {d}/f2<ret>ix<esc>ZZ", &|app, d| {
                assert_eq!(read(d, "f2"), "xx\n");
                assert_eq!(windows(app), 1);
                assert_eq!(buffer(app), ("f1".into(), false));
            }),
            // `ZQ` closes it whatever `hidden` says, and writes nothing
            (
                ":set nohidden<ret>:split {d}/f2<ret>iy<esc>ZQ",
                &|app, d| {
                    assert_eq!(read(d, "f2"), "xx\n");
                    assert_eq!(windows(app), 1);
                    assert_eq!(buffer(app), ("f1".into(), false));
                    assert!(app.editor.documents().all(|doc| !doc.is_modified()));
                },
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Moved here by ticket 05 from `tests/test/commands.rs`, and rewritten by
// ticket 26 to vim's `gf`: the file has to be there, there is one cursor,
// and a cursor after the name is on no name. The other tests of `gf` are in
// `goto_file.rs`.
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_goto_file_impl() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let at = dir.path().canonicalize()?;
    for name in ["main", "one.js", "one123.js"] {
        std::fs::write(at.join(name), "")?;
    }

    fn match_paths(app: &Application, matches: Vec<&str>) -> usize {
        app.editor
            .documents()
            .filter_map(|d| d.path()?.file_name())
            .filter(|n| matches.iter().any(|m| *m == n.to_string_lossy()))
            .count()
    }
    let editing = || AppBuilder::new().with_file(at.join("main"), None).build();

    // Cursor in the name
    test_key_sequence(
        &mut editing()?,
        Some("ione.js<esc>gf"),
        Some(&|app| {
            assert_eq!(1, match_paths(app, vec!["one.js"]));
            assert_eq!(buffer(app).0, "one.js");
        }),
        false,
    )
    .await?;

    // A name that is no file is not edited
    test_key_sequence(
        &mut editing()?,
        Some("itwo.js<esc>gf"),
        Some(&|app| {
            assert_eq!(0, match_paths(app, vec!["two.js"]));
            assert_eq!(message(app), "E447: Can't find file \"two.js\" in path");
        }),
        false,
    )
    .await?;

    // Cursor on first quote
    test_key_sequence(
        &mut editing()?,
        Some("iimport 'one.js'<esc>0f'gf"),
        Some(&|app| {
            assert_eq!(1, match_paths(app, vec!["one.js"]));
        }),
        false,
    )
    .await?;

    // Cursor on last quote: no name is under the cursor or after it
    test_key_sequence(
        &mut editing()?,
        Some("iimport 'one.js'<esc>gf"),
        Some(&|app| {
            assert_eq!(0, match_paths(app, vec!["one.js"]));
            assert_eq!(message(app), "E446: No file name under cursor");
        }),
        false,
    )
    .await?;

    // ';' is behind the path
    test_key_sequence(
        &mut editing()?,
        Some("iimport one.js;<esc>hgf"),
        Some(&|app| {
            assert_eq!(1, match_paths(app, vec!["one.js"]));
        }),
        false,
    )
    .await?;

    // allow numeric values in path
    test_key_sequence(
        &mut editing()?,
        Some("iimport 'one123.js'<esc>hgf"),
        Some(&|app| {
            assert_eq!(1, match_paths(app, vec!["one123.js"]));
        }),
        false,
    )
    .await?;

    Ok(())
}
