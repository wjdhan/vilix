//! Hand-written tests of the Inherited features that go by the changes of
//! a buffer and by the layout of its windows (parity ticket 16): the
//! changes against the diff base, the buffer changed last, and windows
//! exchanged or turned. The Oracle has no command for them, so there is no
//! Golden to compare them with.

use std::time::Duration;

use super::*;
use helix_view::document::Mode;

const BASE: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
/// Three changes: line 2 is another, two lines are new after `four`, and
/// `seven` is gone.
const CHANGED: &str = "one\n  TWO\nthree\nfour\nnew a\nnew b\nfive\nsix\neight\n";

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

/// The cursor as line and column, both from 0.
fn cursor(app: &Application) -> (usize, usize) {
    helix_term::vim::marks::cursor_pos(&app.editor)
}

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

/// An application on `CHANGED` whose diff base is `BASE`, once the diff of
/// the two is made.
async fn changed() -> anyhow::Result<Application> {
    let mut app = AppBuilder::new()
        .with_input_text(&format!("#[o|]#{}", &CHANGED[1..]))
        .build()?;
    helix_view::doc_mut!(app.editor).set_diff_base(BASE.as_bytes().to_vec());
    for _ in 0..400 {
        let made = helix_view::doc!(app.editor)
            .diff_handle()
            .is_some_and(|handle| handle.load().len() == 3);
        if made {
            return Ok(app);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    anyhow::bail!("the diff was not made")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cursor_goes_through_the_changes() -> anyhow::Result<()> {
    let steps: &[(&'static str, (usize, usize))] = &[
        // the first nonblank of the first line of each change
        ("\\]g", (1, 2)),
        ("\\]g", (4, 0)),
        // lines that are gone are a change on the line after them
        ("\\]g", (8, 0)),
        // there is none after the last one
        ("\\]g", (8, 0)),
        ("\\[g", (4, 0)),
        ("\\[G", (1, 2)),
        ("\\]G", (8, 0)),
        // a count goes that many changes, at most to the first or the last
        ("2\\[g", (1, 2)),
        ("gg5\\]g", (8, 0)),
        // by name, and back with the jumplist
        ("gg:goto-last-change<ret>", (8, 0)),
        ("<C-o>", (0, 0)),
        (":goto-next-change<ret>", (1, 2)),
        (":goto-first-change<ret>", (1, 2)),
        ("G", (8, 2)),
        // a name that begins with `goto` starts from where the cursor is,
        // not from where it was when such a name was typed before
        (":goto-previous-change<ret>", (4, 0)),
    ];
    let checks: Vec<_> = steps
        .iter()
        .map(|&(keys, at)| {
            move |app: &Application| {
                assert_eq!(cursor(app), at, "after {keys}");
                assert_eq!(app.editor.mode, Mode::Normal);
            }
        })
        .collect();
    let mut app = changed().await?;
    test_key_sequences(
        &mut app,
        steps
            .iter()
            .zip(&checks)
            .map(|((keys, _), check)| (Some(*keys), Some(check as &dyn Fn(&Application))))
            .collect(),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn one_change_is_reset_and_the_others_stay() -> anyhow::Result<()> {
    let mut app = changed().await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\]g\\]g:reset-diff-change<ret>"),
                Some(&|app| {
                    assert_eq!(
                        text(app),
                        "one\n  TWO\nthree\nfour\nfive\nsix\neight\n",
                        "only the two new lines are gone"
                    );
                    assert_eq!(message(app), "Reset 1 change");
                }),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
            (
                Some("gg:reset-diff-change<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), CHANGED);
                    assert_eq!(
                        message(app),
                        "'reset-diff-change': There are no changes under any selection"
                    );
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_changes_in_a_range_of_lines_are_reset() -> anyhow::Result<()> {
    let mut app = changed().await?;
    test_key_sequences(
        &mut app,
        vec![
            // the lines 2 to 5 have the first two changes
            (
                Some(":2,5reset-diff-change<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), "one\ntwo\nthree\nfour\nfive\nsix\neight\n");
                    assert_eq!(message(app), "Reset 2 changes");
                }),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
            // the Visual area, by the other name
            (
                Some("4GVj:diffget<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), "one\n  TWO\nthree\nfour\nfive\nsix\neight\n");
                    assert_eq!(message(app), "Reset 1 change");
                }),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
            (
                Some(":%reset-diff-change<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), BASE);
                    assert_eq!(message(app), "Reset 3 changes");
                }),
            ),
            // one undo for all of them
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_visual_area_reaches_to_the_end_of_the_change() -> anyhow::Result<()> {
    let mut app = changed().await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("3GV\\]g"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::VisualLine);
                    assert_eq!(cursor(app).0, 5, "the last line of the change");
                }),
            ),
            (
                Some("d"),
                Some(&|app| assert_eq!(text(app), "one\n  TWO\nfive\nsix\neight\n")),
            ),
            // backwards the area reaches to the first line of the change
            (
                Some("uGv\\[g"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(cursor(app), (4, 0));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_buffer_without_a_diff_base_says_so() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne\ntwo\n")
        .build()?;
    let check = |app: &Application| {
        assert_eq!(cursor(app), (0, 0));
        assert_eq!(message(app), "Diff is not available in current buffer");
    };
    test_key_sequences(
        &mut app,
        ["\\]g", "\\[g", "\\]G", "\\[G", ":goto-next-change<ret>"]
            .into_iter()
            .map(|keys| (Some(keys), Some(&check as &dyn Fn(&Application))))
            .collect(),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buffer_changed_last_is_gone_back_to() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\gm"),
                Some(&|app| assert_eq!(message(app), "no last modified buffer")),
            ),
            // the first buffer is changed, the second is not, the third is
            (
                Some(":set hidden<ret>ifirst<esc>:enew<ret>:enew<ret>ithird<esc>:enew<ret>"),
                Some(&|app| assert_eq!(text(app), "\n")),
            ),
            (Some("\\gm"), Some(&|app| assert_eq!(text(app), "third\n"))),
            (
                Some(":goto-last-modified-file<ret>"),
                Some(&|app| assert_eq!(text(app), "first\n")),
            ),
        ],
        false,
    )
    .await
}

/// The text of each window with its place, from the top left: row, column.
fn windows(app: &Application) -> (Vec<(u16, u16, String)>, usize) {
    let mut windows: Vec<_> = app
        .editor
        .tree
        .views()
        .map(|(view, focused)| {
            let text = app.editor.documents[&view.doc].text().to_string();
            ((view.area.y, view.area.x, text), focused)
        })
        .collect();
    windows.sort();
    let current = windows.iter().position(|(_, focused)| *focused).unwrap();
    (
        windows.into_iter().map(|(window, _)| window).collect(),
        current,
    )
}

/// The texts of the windows in the order of their places, and which of
/// them has the cursor.
fn order(app: &Application) -> (String, usize) {
    let (windows, current) = windows(app);
    let texts: Vec<_> = windows.iter().map(|(_, _, text)| text.trim()).collect();
    (texts.join(" "), current)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_is_exchanged_with_its_neighbour_only() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set splitright<ret>ia<esc>:vnew<ret>ib<esc>:vnew<ret>ic<esc><C-w>t"),
                Some(&|app| assert_eq!(order(app), ("a b c".to_string(), 0))),
            ),
            // `CTRL-W L` would put `a` at the far right: `b c a`
            (
                Some("\\wxl"),
                Some(&|app| assert_eq!(order(app), ("b a c".to_string(), 1))),
            ),
            (
                Some(":window-swap-right<ret>"),
                Some(&|app| assert_eq!(order(app), ("b c a".to_string(), 2))),
            ),
            // no window is further right
            (
                Some(":window-swap-right<ret>"),
                Some(&|app| assert_eq!(order(app), ("b c a".to_string(), 2))),
            ),
            (
                Some("\\wxh"),
                Some(&|app| assert_eq!(order(app), ("b a c".to_string(), 1))),
            ),
            (
                Some(":window-swap-left<ret>"),
                Some(&|app| assert_eq!(order(app), ("a b c".to_string(), 0))),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn windows_above_each_other_are_exchanged() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set splitbelow<ret>ia<esc>:new<ret>ib<esc>"),
                Some(&|app| assert_eq!(order(app), ("a b".to_string(), 1))),
            ),
            (
                Some("\\wxk"),
                Some(&|app| assert_eq!(order(app), ("b a".to_string(), 0))),
            ),
            (
                Some("\\wxj"),
                Some(&|app| assert_eq!(order(app), ("a b".to_string(), 1))),
            ),
            (
                Some(":window-swap-up<ret>:window-swap-down<ret>"),
                Some(&|app| assert_eq!(order(app), ("a b".to_string(), 1))),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn windows_side_by_side_are_turned_and_turned_back() -> anyhow::Result<()> {
    let side_by_side = |app: &Application| {
        let (windows, _) = windows(app);
        assert_eq!(windows.len(), 3);
        let rows: Vec<_> = windows.iter().map(|(row, _, _)| *row).collect();
        rows.iter().all(|row| *row == rows[0])
    };
    let mut app = AppBuilder::new().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set splitright<ret>ia<esc>:vnew<ret>ib<esc>:vnew<ret>ic<esc>"),
                Some(&|app| {
                    assert!(side_by_side(app));
                    assert_eq!(order(app), ("a b c".to_string(), 2));
                }),
            ),
            (
                Some("\\wt"),
                Some(&|app| {
                    assert!(!side_by_side(app));
                    // the same order from the top, the cursor where it was
                    assert_eq!(order(app), ("a b c".to_string(), 2));
                    let (windows, _) = windows(app);
                    assert!(windows.iter().all(|(_, column, _)| *column == 0));
                }),
            ),
            (
                Some(":window-transpose<ret>"),
                Some(&|app| {
                    assert!(side_by_side(app));
                    assert_eq!(order(app), ("a b c".to_string(), 2));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_column_of_the_cursor_is_put_in_the_middle() -> anyhow::Result<()> {
    let left = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        doc.view_offset(view.id).horizontal_offset
    };
    let width = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        usize::from(view.inner_width(doc))
    };
    let line = "0123456789".repeat(40);
    let mut app = AppBuilder::new()
        .with_input_text(&format!("#[0|]#{}\nshort\n", &line[1..]))
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            // with `wrap` on nothing is scrolled
            (
                Some("200|:align-view-middle<ret>"),
                Some(&|app| assert_eq!(left(app), 0)),
            ),
            (
                Some(":set nowrap<ret>0200|:align-view-middle<ret>"),
                Some(&|app| {
                    assert_eq!(left(app), 199 - width(app) / 2);
                    assert_eq!(cursor(app), (0, 199), "the cursor stays");
                }),
            ),
            // near the start of the line the window cannot go further left
            (
                Some("05|:align-view-middle<ret>"),
                Some(&|app| {
                    assert_eq!(left(app), 0);
                    assert_eq!(cursor(app), (0, 4));
                }),
            ),
        ],
        false,
    )
    .await
}

/// `<Leader>.` does the last motion of the Leader menu again (parity
/// ticket 17): here the one to the next change, and not the jump to the
/// first one.
#[tokio::test(flavor = "multi_thread")]
async fn the_motion_to_a_change_is_done_again() -> anyhow::Result<()> {
    let mut app = changed().await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\]g\\."),
                Some(&|app| assert_eq!(cursor(app), (4, 0))),
            ),
            (Some("\\[G"), Some(&|app| assert_eq!(cursor(app), (1, 2)))),
            (Some("2\\."), Some(&|app| assert_eq!(cursor(app), (8, 0)))),
        ],
        false,
    )
    .await
}
