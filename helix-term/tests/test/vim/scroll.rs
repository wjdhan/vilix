//! Hand-written tests of family `scroll` (ticket 08): scrolling and viewport keys.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::misc::{cursor, message, sixty_lines, topline, Session};

async fn check_position(
    session: &mut Session,
    keys: &str,
    line: usize,
    top: usize,
) -> anyhow::Result<()> {
    session.keys(keys).await?;
    assert_eq!(
        (cursor(&session.app).0, topline(&session.app)),
        (line, top),
        "{keys}"
    );
    Ok(())
}

/// A 24-row screen has 22 rows of text. The Product default starts
/// scrolling three lines before the cursor reaches either edge.
#[tokio::test(flavor = "multi_thread")]
async fn vertical_motion_keeps_context_until_the_file_runs_out() -> anyhow::Result<()> {
    for edge_only in [false, true] {
        let mut session = Session::new(&sixty_lines()).await?;
        session.keys(":set nowrap<ret>").await?;
        if edge_only {
            session.keys(":set so=0<ret>").await?;
        }
        // Cursor line and first visible line at each margin, from 1.
        for (keys, line, with_context, at_edge) in [
            ("18j", 19, 1, 1),
            ("j", 20, 2, 1),
            ("10j", 30, 12, 9),
            ("17k", 13, 10, 9),
            ("5k", 8, 5, 8),
            ("7k", 1, 1, 1),
            ("G", 60, 39, 39),
            ("30Gzz", 30, 20, 20),
        ] {
            let top = if edge_only { at_edge } else { with_context };
            check_position(&mut session, keys, line, top).await?;
        }
        session.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_split_keeps_only_as_much_context_as_fits() -> anyhow::Result<()> {
    let mut session = Session::new(&sixty_lines()).await?;
    session.keys(":5split<ret>").await?;
    for (keys, line, top) in [
        ("3j", 4, 2),
        ("j", 5, 3),
        ("k", 4, 2),
        ("G", 60, 56),
        ("gg", 1, 1),
    ] {
        check_position(&mut session, keys, line, top).await?;
    }
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn each_window_can_override_the_global_margin() -> anyhow::Result<()> {
    let mut session = Session::new(&sixty_lines()).await?;
    session.keys(":vsplit<ret>:setlocal so=1<ret>21j").await?;
    assert_eq!(topline(&session.app), 2);
    session.keys("<C-w>w21j").await?;
    assert_eq!(topline(&session.app), 4);

    // Setting both scopes clears only this window's override.
    session
        .keys(":setlocal so=5<ret>:set so=0<ret>gg21j")
        .await?;
    assert_eq!(topline(&session.app), 1);
    for (keys, expected) in [
        (":setlocal so?<ret>", "  scrolloff=-1"),
        (":set so?<ret>", "  scrolloff=0"),
        ("<C-w>w:set so?<ret>", "  scrolloff=1"),
        (":setglobal so?<ret>", "  scrolloff=0"),
    ] {
        session.keys(keys).await?;
        assert_eq!(message(&session.app), expected, "{keys}");
    }
    session.keys("gg21j").await?;
    assert_eq!(topline(&session.app), 2);
    session.end().await
}
