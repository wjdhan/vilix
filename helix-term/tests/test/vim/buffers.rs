//! Hand-written tests of family `files` (ticket 26): the buffer list and
//! the argument list, on temporary files.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::files::{buffer, message, read, steps};
use super::*;

use std::path::Path;

const E37: &str = "E37: No write since last change (add ! to override)";

/// A directory of its own with the files `f1`, `f2` and `f3`, each of one
/// line that is its name.
fn files() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    for name in ["f1", "f2", "f3"] {
        std::fs::write(dir.path().join(name), format!("{name}\n"))?;
    }
    Ok(dir)
}

/// A part of the name of the buffer of the file `name` of `dir` that is
/// part of the name of no other buffer of its files: `name`, unless the
/// path of the directory happens to hold a name of one of the files; then
/// with as much of the path in front of it as it takes. A buffer is named
/// by its path, and what the temporary directory is called is the
/// machine's.
fn part(dir: &tempfile::TempDir, name: &str) -> String {
    let dir = dir.path().canonicalize().unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let (whole, others) = (path(name), ["f1", "f2", "f3"]);
    let others: Vec<String> = others
        .iter()
        .filter(|o| **o != name)
        .map(|o| path(o))
        .collect();
    (name.len()..=whole.len())
        .filter(|len| whole.is_char_boundary(whole.len() - len))
        .map(|len| &whole[whole.len() - len..])
        .find(|part| !others.iter().any(|other| other.contains(part)))
        .unwrap()
        .to_string()
}

/// A name that is part of the name of no buffer of the files of `dir`:
/// `zz`, unless the path of the directory happens to hold that.
fn absent(dir: &tempfile::TempDir) -> String {
    let dir = dir.path().canonicalize().unwrap();
    let dir = dir.to_string_lossy();
    std::iter::once("zz".to_string())
        .chain((0..).map(|n| format!("zz{n}")))
        .find(|name| !dir.contains(name.as_str()))
        .unwrap()
}

/// The application as `vx f1 f2 f3` starts it.
fn editing_all(dir: &tempfile::TempDir) -> anyhow::Result<Application> {
    let dir = dir.path().canonicalize()?;
    AppBuilder::new()
        .with_file(dir.join("f1"), None)
        .with_file(dir.join("f2"), None)
        .with_file(dir.join("f3"), None)
        .build()
}

/// The name of the file of the current buffer.
fn name(app: &Application) -> String {
    buffer(app).0
}

/// The number of the current buffer.
fn number(app: &Application) -> String {
    helix_view::doc!(app.editor).id().to_string()
}

fn windows(app: &Application) -> usize {
    app.editor.tree.views().count()
}

/// The numbers of the buffers there are.
fn numbers(app: &Application) -> Vec<String> {
    app.editor
        .documents()
        .map(|doc| doc.id().to_string())
        .collect()
}

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

fn write(dir: &Path, name: &str, text: &str) {
    // a time of change that is later than the one the buffer has
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(dir.join(name), text).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = std::fs::File::options()
        .write(true)
        .open(dir.join(name))
        .unwrap();
    file.set_modified(later).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn buffer_commands_walk_the_buffer_list() -> anyhow::Result<()> {
    let dir = files()?;
    let f2 = part(&dir, "f2");
    let zz = absent(&dir);
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("", &|app, _| assert_eq!(name(app), "f1")),
            (":bnext<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":bn<ret>", &|app, _| assert_eq!(name(app), "f3")),
            // around the end of the list
            (":bn<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":2bn<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":bn 2<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":bprevious<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":bp<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":bN 2<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":3bp<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":blast<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":bfirst<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":bl<ret>:br<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":bl<ret>:bf<ret>", &|app, _| assert_eq!(name(app), "f1")),
            // by number and by name
            (":buffer 3<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":2b<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":b1<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":b {d}/f3<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (&format!(":b {f2}<ret>"), &|app, _| {
                assert_eq!(name(app), "f2")
            }),
            (":b #<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":b#<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":b %<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":b<ret>", &|app, _| {
                assert_eq!(name(app), "f2");
                assert_eq!(message(app), "");
            }),
            // what is refused
            (":b 9<ret>", &|app, _| {
                assert_eq!(message(app), "E86: Buffer 9 does not exist");
                assert_eq!(name(app), "f2");
            }),
            (&format!(":b {zz}<ret>"), &|app, _| {
                assert_eq!(message(app), format!("E94: No matching buffer for {zz}"))
            }),
            (":b f<ret>", &|app, _| {
                assert_eq!(message(app), "E93: More than one match for f")
            }),
            (":b 0<ret>", &|app, _| {
                assert_eq!(message(app), "E939: Positive count required")
            }),
            (":bn 0<ret>", &|app, _| {
                assert_eq!(message(app), "E939: Positive count required")
            }),
            (":bn x<ret>", &|app, _| {
                assert_eq!(message(app), "E488: Trailing characters: x")
            }),
            (":bf x<ret>", &|app, _| {
                assert_eq!(message(app), "E488: Trailing characters: x");
                assert_eq!(name(app), "f2");
            }),
            // a command after a bar runs in the buffer the first one went to
            (":b 1 | bn<ret>", &|app, _| assert_eq!(name(app), "f2")),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buffer_list_is_on_the_keys_of_neovims_default_mappings() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("]b", &|app, _| assert_eq!(name(app), "f2")),
            ("2]b", &|app, _| assert_eq!(name(app), "f1")),
            ("[b", &|app, _| assert_eq!(name(app), "f3")),
            ("2[b", &|app, _| assert_eq!(name(app), "f1")),
            ("]B", &|app, _| assert_eq!(name(app), "f3")),
            ("[B", &|app, _| assert_eq!(name(app), "f1")),
            // with a count, the buffer of that number
            ("2]B", &|app, _| assert_eq!(name(app), "f2")),
            ("3[B", &|app, _| assert_eq!(name(app), "f3")),
            ("9[B", &|app, _| {
                assert_eq!(message(app), "E86: Buffer 9 does not exist");
                assert_eq!(name(app), "f3");
            }),
            ("9]B", &|app, _| {
                assert_eq!(message(app), "E86: Buffer 9 does not exist")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ls_lists_the_buffers() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":bn<ret>ix<esc>:bn<ret>:set ro<ret>:ls<ret>", &|app, d| {
                let d = d.to_string_lossy();
                let listed = message(app).replace(&format!("{d}/"), "");
                let lines: Vec<&str> = listed.lines().collect();
                assert_eq!(lines.len(), 3, "{listed}");
                assert!(lines[0].starts_with("  1  h   \""), "{listed}");
                assert!(lines[0].contains("f1\""), "{listed}");
                assert!(lines[1].starts_with("  2 #h + \""), "{listed}");
                assert!(lines[2].starts_with("  3 %a=  \""), "{listed}");
                assert!(lines[2].ends_with("line 1"), "{listed}");
            }),
            (":buffers<ret>", &|app, _| {
                assert_eq!(message(app).lines().count(), 3)
            }),
            (":files<ret>", &|app, _| {
                assert_eq!(message(app).lines().count(), 3)
            }),
            (":2ls<ret>", &|app, _| {
                assert_eq!(message(app), "E481: No range allowed")
            }),
            (":enew<ret>:ls<ret>", &|app, _| {
                let listed = message(app);
                assert!(
                    listed
                        .lines()
                        .any(|line| line.starts_with("  4 %a   \"[No Name]\"")),
                    "{listed}"
                );
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn bdelete_and_bwipeout_forget_buffers() -> anyhow::Result<()> {
    let dir = files()?;
    let f2 = part(&dir, "f2");
    let f3 = part(&dir, "f3");
    let zz = absent(&dir);
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            // the window shows the buffer it showed before
            (":b 3<ret>:b 2<ret>:bdelete<ret>", &|app, _| {
                assert_eq!(name(app), "f3");
                assert_eq!(numbers(app), ["1", "3"]);
            }),
            (":bd 7<ret>", &|app, _| {
                assert_eq!(message(app), "E516: No buffers were deleted")
            }),
            (":bw 7<ret>", &|app, _| {
                assert_eq!(message(app), "E517: No buffers were wiped out")
            }),
            (&format!(":bd {zz}<ret>"), &|app, _| {
                assert_eq!(message(app), format!("E94: No matching buffer for {zz}"))
            }),
            // changes are in the way, whatever `hidden` says
            ("ix<esc>:bd<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    "E89: No write since last change for buffer 3 (add ! to override)"
                );
                assert_eq!(name(app), "f3");
            }),
            (":bw<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    "E89: No write since last change for buffer 3 (add ! to override)"
                );
            }),
            (":bd!<ret>", &|app, d| {
                assert_eq!(name(app), "f1");
                assert_eq!(numbers(app), ["1"]);
                assert_eq!(read(d, "f3"), "f3\n");
            }),
            // the windows that show a deleted buffer close
            (
                ":e {d}/f2<ret>:split {d}/f3<ret>:split {d}/f1<ret>",
                &|app, _| assert_eq!(windows(app), 3),
            ),
            (&format!(":bd {f2}<ret>"), &|app, _| {
                assert_eq!(windows(app), 2);
                assert_eq!(name(app), "f1");
            }),
            (":bd<ret>", &|app, _| {
                assert_eq!(windows(app), 1);
                assert_eq!(name(app), "f3");
            }),
            // several by number, and a range
            (":e {d}/f1<ret>:e {d}/f2<ret>:enew<ret>", &|app, _| {
                assert_eq!(numbers(app), ["5", "6", "7", "8"])
            }),
            (":bd 6 7<ret>", &|app, _| {
                assert_eq!(message(app), "2 buffers deleted");
                assert_eq!(numbers(app).len(), 2);
            }),
            // the empty buffer gave its number to the file edited in it
            (
                &format!(":e {{d}}/f1<ret>:e {{d}}/f2<ret>:b {f3}<ret>"),
                &|app, _| assert_eq!(numbers(app), ["5", "8", "9"]),
            ),
            (":8,9bw<ret>", &|app, _| {
                assert_eq!(message(app), "2 buffers wiped out");
                assert_eq!(name(app), "f3");
            }),
            // the last buffer leaves a new, empty one, which stays
            (":%bd<ret>", &|app, _| {
                assert_eq!(name(app), "");
                assert_eq!(numbers(app).len(), 1);
                assert_eq!(text(app), "\n");
            }),
            (":bd<ret>", &|app, _| {
                assert_eq!(numbers(app).len(), 1);
                assert_eq!(message(app), "");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn sbuffer_forms_split_the_window() -> anyhow::Result<()> {
    let dir = files()?;
    let f2 = part(&dir, "f2");
    let mut app = editing_all(&dir)?;
    let side_by_side = |app: &Application| {
        let mut rows: Vec<u16> = app
            .editor
            .tree
            .views()
            .map(|(view, _)| view.area.y)
            .collect();
        rows.dedup();
        rows.len() == 1
    };
    steps(
        &mut app,
        dir.path(),
        &[
            (":sbuffer 2<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f2".into()))
            }),
            (":sbnext<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (3, "f3".into()))
            }),
            (":sbprevious<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (4, "f2".into()))
            }),
            (":only<ret>:sbN<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f1".into()))
            }),
            (":sblast<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (3, "f3".into()))
            }),
            (":sbfirst<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (4, "f1".into()))
            }),
            (":only<ret>:sbl<ret>:sbrewind<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (3, "f1".into()))
            }),
            (":only<ret>:2sbn<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f3".into()))
            }),
            (&format!(":only<ret>:sb {f2}<ret>"), &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f2".into()))
            }),
            // with no buffer named, the current one
            (":only<ret>:sb<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f2".into()))
            }),
            (":sb 9<ret>", &|app, _| {
                assert_eq!(message(app), "E86: Buffer 9 does not exist");
                assert_eq!(windows(app), 2);
            }),
            (":only<ret>:vertical sb 1<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f1".into()));
                assert!(side_by_side(app));
            }),
            (":only<ret>:tab sb 3<ret>", &|app, _| {
                assert_eq!(name(app), "f3");
                assert_eq!(app.editor.tree.tab_count(), 2);
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn hidden_says_whether_a_changed_buffer_may_be_left() -> anyhow::Result<()> {
    let dir = files()?;
    let f3 = part(&dir, "f3");
    let mut app = editing_all(&dir)?;
    let changed = |app: &Application| {
        app.editor
            .documents()
            .filter(|doc| doc.is_modified())
            .count()
    };
    steps(
        &mut app,
        dir.path(),
        &[
            // on: the buffer is hidden with its changes
            ("ix<esc>:bn<ret>", &|app, _| {
                assert_eq!((name(app), changed(app)), ("f2".into(), 1))
            }),
            (":bp<ret>", &|app, _| assert_eq!(text(app), "xf1\n")),
            ("<C-^>", &|app, _| assert_eq!(name(app), "f2")),
            // off: the changes are in the way
            (":b 1<ret>:set nohidden<ret>:bn<ret>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(name(app), "f1");
            }),
            (":bp<ret>", &|app, _| assert_eq!(message(app), E37)),
            (":bl<ret>", &|app, _| assert_eq!(message(app), E37)),
            (":b 2<ret>", &|app, _| assert_eq!(message(app), E37)),
            (&format!(":b {f3}<ret>"), &|app, _| {
                assert_eq!(message(app), E37)
            }),
            ("<C-^>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(name(app), "f1");
            }),
            ("]b", &|app, _| assert_eq!(message(app), E37)),
            // the buffer it is in already is no other buffer
            (":bf<ret>", &|app, _| assert_eq!(message(app), "")),
            (":b 1<ret>", &|app, _| assert_eq!(message(app), "")),
            // a new window is no leaving
            (":sbn<ret>", &|app, _| {
                assert_eq!((windows(app), name(app)), (2, "f2".into()))
            }),
            (":only<ret>:b 1<ret>", &|app, _| assert_eq!(name(app), "f1")),
            // `!` hides the buffer with its changes
            (":bn!<ret>", &|app, _| {
                assert_eq!((name(app), changed(app)), ("f2".into(), 1))
            }),
            (":b! 1<ret>:b! 3<ret>", &|app, d| {
                assert_eq!((name(app), changed(app)), ("f3".into(), 1));
                assert_eq!(read(d, "f1"), "f1\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn autowrite_writes_a_changed_buffer_that_is_left() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            // off, the default: nothing is written
            (":set nohidden<ret>ix<esc>:bn<ret>", &|app, d| {
                assert_eq!(message(app), E37);
                assert_eq!(read(d, "f1"), "f1\n");
            }),
            (":set autowrite<ret>:bn<ret>", &|app, d| {
                assert_eq!(name(app), "f2");
                assert_eq!(read(d, "f1"), "xf1\n");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            ("iy<esc><C-^>", &|app, d| {
                assert_eq!(name(app), "f1");
                assert_eq!(read(d, "f2"), "yf2\n");
            }),
            ("iz<esc>:b 3<ret>", &|app, d| {
                assert_eq!(name(app), "f3");
                assert_eq!(read(d, "f1"), "zxf1\n");
            }),
            ("iw<esc>:rewind<ret>", &|app, d| {
                assert_eq!(name(app), "f1");
                assert_eq!(read(d, "f3"), "wf3\n");
            }),
            ("iq<esc>:next<ret>", &|app, d| {
                assert_eq!(name(app), "f2");
                assert_eq!(read(d, "f1"), "qzxf1\n");
            }),
            // deleting a buffer writes nothing
            ("ia<esc>:bd<ret>", &|app, d| {
                assert_eq!(
                    message(app),
                    "E89: No write since last change for buffer 2 (add ! to override)"
                );
                assert_eq!(read(d, "f2"), "yf2\n");
            }),
            // a `readonly` buffer is written with `!` only
            (":set ro<ret>:bn<ret>", &|app, d| {
                assert_eq!(message(app), E37);
                assert_eq!(read(d, "f2"), "yf2\n");
            }),
            (":bn!<ret>", &|app, d| {
                assert_eq!(name(app), "f3");
                assert_eq!(read(d, "f2"), "ayf2\n");
            }),
            // with `hidden` on the buffer is hidden and not written
            (":set hidden<ret>ih<esc>:bn<ret>", &|app, d| {
                assert_eq!(name(app), "f1");
                assert_eq!(read(d, "f3"), "wf3\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn autoread_reads_a_file_again_that_was_changed_outside() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    let outside = |name: &'static str, text: &'static str| {
        move |_: &Application, d: &Path| write(d, name, text)
    };
    steps(
        &mut app,
        dir.path(),
        &[
            // on, the default
            (":bn<ret>", &outside("f1", "new\n")),
            (":bp<ret>", &|app, _| assert_eq!(text(app), "new\n")),
            // a buffer with changes of its own keeps them
            (":bn<ret>ix<esc>:bn<ret>", &outside("f2", "new\n")),
            (":bp<ret>", &|app, _| {
                assert_eq!(text(app), "xf2\n");
                assert!(
                    message(app).starts_with("W12: Warning: File \""),
                    "{}",
                    message(app)
                );
            }),
            // off: the buffer stays what it is, and a warning says so
            (":set noautoread<ret>:b 1<ret>", &outside("f3", "new\n")),
            (":b 3<ret>", &|app, _| {
                assert_eq!(text(app), "f3\n");
                assert!(
                    message(app).ends_with("f3\" has changed since editing started"),
                    "{}",
                    message(app)
                );
                assert!(message(app).starts_with("W11: Warning: File \""));
            }),
            (":set autoread<ret>:b 1<ret>:b 3<ret>", &|app, _| {
                assert_eq!(text(app), "new\n")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn confirm_asks_what_to_do_with_changes_that_are_in_the_way() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    let asks = |app: &Application, name: &str| {
        let message = message(app);
        assert!(message.starts_with("Save changes to \""), "{message}");
        assert!(
            message.ends_with(&format!("{name}\"? [Y]es, (N)o, (C)ancel: ")),
            "{message}"
        );
    };
    steps(
        &mut app,
        dir.path(),
        &[
            // off, the default
            (":set nohidden<ret>ix<esc>:bn<ret>", &|app, _| {
                assert_eq!(message(app), E37)
            }),
            (":set confirm<ret>:bn<ret>", &|app, _| {
                asks(app, "f1");
                assert_eq!(name(app), "f1");
            }),
            // `c` gives the command up
            ("c", &|app, d| {
                assert_eq!(buffer(app), ("f1".into(), true));
                assert_eq!(message(app), "");
                assert_eq!(read(d, "f1"), "f1\n");
            }),
            (":bn<ret><esc>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), true))
            }),
            // `y` writes the buffer, and the command runs
            (":bn<ret>y", &|app, d| {
                assert_eq!(buffer(app), ("f2".into(), false));
                assert_eq!(read(d, "f1"), "xf1\n");
            }),
            // `n` gives the changes up, and the command runs
            ("iy<esc><C-^>", &|app, _| asks(app, "f2")),
            ("n", &|app, d| {
                assert_eq!(name(app), "f1");
                assert_eq!(read(d, "f2"), "f2\n");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            (":b 2<ret>", &|app, _| assert_eq!(text(app), "f2\n")),
            // the commands of the argument list ask too
            (":first<ret>iz<esc>:next<ret>", &|app, _| asks(app, "f1")),
            ("y", &|app, d| {
                assert_eq!(name(app), "f2");
                assert_eq!(read(d, "f1"), "zxf1\n");
            }),
            // the rest waits until the answer, and runs even after cancellation
            ("iu<esc>:next | bd 1<ret>", &|app, _| {
                asks(app, "f2");
                assert_eq!(numbers(app), ["1", "2", "3"]);
            }),
            ("c", &|app, _| {
                assert_eq!(buffer(app), ("f2".into(), true));
                assert_eq!(numbers(app), ["2", "3"]);
            }),
            ("u", &|app, _| assert_eq!(buffer(app), ("f2".into(), false))),
            // with `!` nothing is asked
            ("iw<esc>:bn!<ret>", &|app, _| {
                assert_eq!(name(app), "f3");
                assert_eq!(message(app), "");
            }),
            // deleting a buffer asks whatever `hidden` says
            (":set hidden<ret>:b 2<ret>:bd<ret>", &|app, _| {
                asks(app, "f2");
                assert_eq!(name(app), "f2");
            }),
            ("n", &|app, d| {
                assert_eq!(numbers(app), ["3"]);
                assert_eq!(read(d, "f2"), "f2\n");
            }),
            (":b 3<ret>iv<esc>:bw<ret>y", &|app, d| {
                assert!(!numbers(app).contains(&"3".to_string()));
                assert_eq!(read(d, "f3"), "vf3\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_caret_edits_the_alternate_file() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("<C-^>", &|app, _| {
                assert_eq!(message(app), "E23: No alternate file");
                assert_eq!(name(app), "f1");
            }),
            (":b #<ret>", &|app, _| {
                assert_eq!(message(app), "E23: No alternate file")
            }),
            (":b 3<ret><C-^>", &|app, _| assert_eq!(name(app), "f1")),
            ("<C-^>", &|app, _| assert_eq!(name(app), "f3")),
            ("<C-6>", &|app, _| assert_eq!(name(app), "f1")),
            // with a count, the buffer of that number
            ("2<C-^>", &|app, _| assert_eq!(name(app), "f2")),
            ("<C-^>", &|app, _| assert_eq!(name(app), "f1")),
            ("9<C-^>", &|app, _| {
                assert_eq!(message(app), "E92: Buffer 9 not found");
                assert_eq!(name(app), "f1");
            }),
            // the register `#` is the name of the alternate file
            (":enew<ret>\"#p", &|app, d| {
                let d = d.to_string_lossy();
                assert_eq!(text(app).replace(&format!("{d}/"), ""), "f1\n");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_files_of_the_command_line_are_the_argument_list() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    let listed = |app: &Application, d: &Path| {
        let d = d.to_string_lossy();
        message(app).replace(&format!("{d}/"), "")
    };
    steps(
        &mut app,
        dir.path(),
        &[
            (":args<ret>", &|app, d| {
                assert_eq!(listed(app, d), "[f1] f2 f3");
                assert_eq!(number(app), "1");
            }),
            (":next<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":args<ret>", &|app, d| {
                assert_eq!(listed(app, d), "f1 [f2] f3")
            }),
            (":n<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":next<ret>", &|app, _| {
                assert_eq!(message(app), "E165: Cannot go beyond last file");
                assert_eq!(name(app), "f3");
            }),
            (":previous<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":2prev<ret>", &|app, _| {
                assert_eq!(message(app), "E164: Cannot go before first file");
                assert_eq!(name(app), "f2");
            }),
            (":Next<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":N<ret>", &|app, _| {
                assert_eq!(message(app), "E164: Cannot go before first file")
            }),
            (":2next<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":prev 2<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":3next<ret>", &|app, _| {
                assert_eq!(message(app), "E165: Cannot go beyond last file")
            }),
            (":last<ret>", &|app, _| assert_eq!(name(app), "f3")),
            (":first<ret>", &|app, _| assert_eq!(name(app), "f1")),
            (":la<ret>:rewind<ret>", &|app, _| {
                assert_eq!(name(app), "f1")
            }),
            (":2last<ret>", &|app, _| {
                assert_eq!(message(app), "E481: No range allowed")
            }),
            // the keys of Neovim's default mappings
            ("]a", &|app, _| assert_eq!(name(app), "f2")),
            ("]a]a", &|app, _| {
                assert_eq!(message(app), "E165: Cannot go beyond last file");
                assert_eq!(name(app), "f3");
            }),
            ("2[a", &|app, _| assert_eq!(name(app), "f1")),
            ("[a", &|app, _| {
                assert_eq!(message(app), "E164: Cannot go before first file")
            }),
            ("]A", &|app, _| assert_eq!(name(app), "f3")),
            ("[A", &|app, _| assert_eq!(name(app), "f1")),
            ("2]A", &|app, _| assert_eq!(name(app), "f2")),
            ("9[A", &|app, _| {
                assert_eq!(message(app), "E165: Cannot go beyond last file");
                assert_eq!(name(app), "f2");
            }),
            // a buffer that is not of the list leaves the place in it
            (":enew<ret>:next<ret>", &|app, _| {
                assert_eq!(name(app), "f3")
            }),
            // the other commands of vim's argument list are Excluded
            (":argument 1<ret>", &|app, _| {
                assert_eq!(message(app), "E492: Not an editor command: argument 1");
                assert_eq!(name(app), "f3");
            }),
            (":argadd x<ret>", &|app, _| {
                assert_eq!(message(app), "E492: Not an editor command: argadd x")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn args_defines_the_argument_list() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = AppBuilder::new().build()?;
    let listed = |app: &Application, d: &Path| {
        let d = d.to_string_lossy();
        message(app).replace(&format!("{d}/"), "")
    };
    steps(
        &mut app,
        dir.path(),
        &[
            // no argument list
            (":args<ret>", &|app, _| assert_eq!(message(app), "")),
            (":next<ret>", &|app, _| {
                assert_eq!(message(app), "E163: There is only one file to edit")
            }),
            (":prev<ret>", &|app, _| {
                assert_eq!(message(app), "E163: There is only one file to edit")
            }),
            (":first<ret>", &|app, _| {
                assert_eq!(message(app), "E163: There is only one file to edit")
            }),
            (":last<ret>", &|app, _| {
                assert_eq!(message(app), "E163: There is only one file to edit")
            }),
            ("]a", &|app, _| {
                assert_eq!(message(app), "E163: There is only one file to edit")
            }),
            // the first file is edited, in the empty buffer the editor
            // started with, which so keeps its number
            (":args {d}/f2 {d}/f3<ret>", &|app, _| {
                assert_eq!(name(app), "f2");
                assert_eq!(number(app), "1");
                assert_eq!(numbers(app), ["1"]);
            }),
            (":args<ret>", &|app, d| {
                assert_eq!(listed(app, d), "[f2] f3")
            }),
            (":next<ret>", &|app, _| {
                assert_eq!((name(app), number(app)), ("f3".into(), "2".into()))
            }),
            // `:next {files}` is `:args {files}`
            (":next {d}/f1 {d}/new<ret>", &|app, _| {
                assert_eq!(name(app), "f1")
            }),
            (":ar<ret>", &|app, d| assert_eq!(listed(app, d), "[f1] new")),
            (":last<ret>", &|app, _| {
                assert_eq!(name(app), "new");
                assert_eq!(text(app), "\n");
            }),
            // one file
            (":args {d}/f1<ret>:next<ret>", &|app, _| {
                assert_eq!(message(app), "E163: There is only one file to edit");
                assert_eq!(name(app), "f1");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bang_on_an_argument_list_command_gives_up_changes() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing_all(&dir)?;
    steps(
        &mut app,
        dir.path(),
        &[
            // `hidden` on: the buffer is hidden with its changes
            ("ix<esc>:next<ret>", &|app, _| assert_eq!(name(app), "f2")),
            (":prev<ret>", &|app, _| {
                assert_eq!(buffer(app), ("f1".into(), true))
            }),
            // off: the changes are in the way
            (":set nohidden<ret>:next<ret>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(name(app), "f1");
            }),
            (":last<ret>", &|app, _| assert_eq!(message(app), E37)),
            (":args {d}/f2 {d}/f3<ret>", &|app, _| {
                assert_eq!(message(app), E37);
                assert_eq!(name(app), "f1");
            }),
            ("]a", &|app, _| assert_eq!(message(app), E37)),
            // `!` gives them up
            (":next!<ret>", &|app, d| {
                assert_eq!(name(app), "f2");
                assert_eq!(read(d, "f1"), "f1\n");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            (":prev<ret>", &|app, _| assert_eq!(text(app), "f1\n")),
            ("ix<esc>:last!<ret>", &|app, _| {
                assert_eq!(name(app), "f3");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            ("ix<esc>:first!<ret>", &|app, _| assert_eq!(name(app), "f1")),
            ("ix<esc>:args! {d}/f3 {d}/f2<ret>", &|app, _| {
                assert_eq!(name(app), "f3");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
            (":next<ret>ix<esc>:prev!<ret>", &|app, _| {
                assert_eq!(name(app), "f3");
                assert!(app.editor.documents().all(|doc| !doc.is_modified()));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_buffer_with_no_name_gives_its_number_to_the_file_edited_in_it(
) -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = AppBuilder::new().build()?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":e {d}/f1<ret>", &|app, _| {
                assert_eq!((name(app), number(app)), ("f1".into(), "1".into()));
                assert_eq!(numbers(app), ["1"]);
            }),
            (":e {d}/f2<ret>", &|app, _| {
                assert_eq!(number(app), "2");
                assert_eq!(numbers(app), ["1", "2"]);
            }),
            (":enew<ret>:e {d}/f3<ret>", &|app, _| {
                assert_eq!(number(app), "3");
                assert_eq!(numbers(app), ["1", "2", "3"]);
            }),
            // a buffer with no name that holds text stays
            (":enew<ret>ix<esc>:e {d}/f1<ret>", &|app, _| {
                assert_eq!(number(app), "1");
                assert_eq!(numbers(app), ["1", "2", "3", "4"]);
            }),
        ],
        false,
    )
    .await
}
