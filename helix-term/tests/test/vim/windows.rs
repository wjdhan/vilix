//! Hand-written tests of family `windows` (ticket 24): window sizes and the `CTRL-W` keys.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Here is what a Golden
//! cannot hold: messages, the editor quitting, a terminal that changes its
//! size, files, and `CTRL-W CTRL-C`, which in the Oracle also drops the keys
//! that arrive with it.

use super::*;

use tokio_stream::wrappers::UnboundedReceiverStream;

/// The windows as `[row, column, width, height]` of their text, sorted by
/// row and column, and the index of the current one: what a Golden records.
fn layout(app: &Application) -> (Vec<[u16; 4]>, usize) {
    let mut windows: Vec<_> = app
        .editor
        .tree
        .views()
        .map(|(view, focused)| {
            let area = view.area.clip_bottom(1);
            ([area.y, area.x, area.width, area.height], focused)
        })
        .collect();
    windows.sort();
    let current = windows.iter().position(|(_, focused)| *focused).unwrap();
    (
        windows.into_iter().map(|(window, _)| window).collect(),
        current,
    )
}

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

#[cfg(not(windows))]
fn resize_event(cols: u16, rows: u16) -> termina::event::Event {
    termina::event::Event::WindowResized(termina::WindowSize {
        cols,
        rows,
        pixel_width: None,
        pixel_height: None,
    })
}

#[cfg(windows)]
fn resize_event(cols: u16, rows: u16) -> crossterm::event::Event {
    crossterm::event::Event::Resize(cols, rows)
}

/// Types `keys` into an application that shows `text` on a screen of 80
/// columns and 24 lines, the screen of the Oracle, and hands it to `check`.
async fn on_80x24(text: &str, keys: &str, check: &dyn Fn(&Application)) -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(text).build()?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx_stream = UnboundedReceiverStream::new(rx);
    tx.send(Ok(resize_event(80, 24)))?;
    for key in helix_view::input::parse_macro(keys)? {
        tx.send(Ok(helpers::terminal_key(key)))?;
    }
    assert!(app.event_loop_until_idle(&mut rx_stream).await);
    check(&app);
    helpers::quit(&mut app, &tx, &mut rx_stream).await?;
    helpers::close(&mut app).await
}

// ---------------------------------------------------------------------------
// Moved here by ticket 05 from `tests/test/splits.rs` and rewritten to vim
// keys. They panicked in Helix when a change in one window was not applied to
// the other windows on the same buffer.
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_changes_in_splits_apply_to_all_views() -> anyhow::Result<()> {
    // See <https://github.com/helix-editor/helix/issues/4732>.
    // Transactions must be applied to any view that has the changed document open.
    //
    // * <C-w>v       Create a vertical split of the current buffer.
    //                Both views look at the same doc.
    // * i<ret><esc>  Add a line ending at the beginning of the document.
    //                The cursor is now at line 2 in window 2.
    // * <C-w>w       Switch to window 1.
    // * kdd          Delete line 1 in window 1.
    // * <C-w>q       Close window 1, focusing window 2.
    // * dd           Delete line 1 in window 2.
    test((
        "#[\n|]#",
        "<C-w>vi<ret><esc><C-w>wkdd<C-w>qdd",
        "#[\n|]#",
        LineFeedHandling::AsIs,
    ))
    .await?;

    // Transactions are applied to the views for windows lazily when they are focused.
    // This case panics if the transactions and inversions are not applied in the
    // correct order as we switch between windows.
    test((
        "#[\n|]#",
        "i<ret><esc>i<ret><esc>i<ret><esc><C-w>vuuu<C-w>w<C-r><C-r><C-r><C-w>quuu",
        "#[\n|]#",
        LineFeedHandling::AsIs,
    ))
    .await?;

    // See <https://github.com/helix-editor/helix/issues/4957>.
    // This sequence undoes part of the history and then adds new changes, creating a
    // new branch in the history tree, while another window is on the old one.
    // * i<ret><esc> ×3  Create three empty lines.
    // * <C-w>v<C-w>w    Create a split and switch back to the first window.
    // * uu              Undo twice (not three times, which would bring us back
    //                   to the root of the tree).
    // * i<ret><esc> ×3  Create three empty lines.
    // * <C-w>q          Close the window, focusing the other one and causing a sync.
    // * kkkkk9dd        Clean up the buffer.
    test((
        "#[\n|]#",
        "i<ret><esc>i<ret><esc>i<ret><esc><C-w>v<C-w>wuui<ret><esc>i<ret><esc>i<ret><esc><C-w>qkkkkk9dd",
        "#[\n|]#",
        LineFeedHandling::AsIs,
    ))
    .await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_changes_in_splits_jumplist_sync() -> anyhow::Result<()> {
    // See <https://github.com/helix-editor/helix/issues/9833>
    // When jumping backwards (<C-o>) switches between two documents, we need to
    // ensure that the current view has been synced with all changes to the
    // document that occurred since the last time the view focused this document.
    // If the view isn't synced then this case panics since we try to form a
    // selection on the name (which was deleted in the other view).
    //
    // vim's `gf` edits a file that is there: the buffer holds the whole
    // path of one, so it is found wherever the test program runs.
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path().canonicalize()?;
    let path = path.to_string_lossy();
    let (first, rest) = path.split_at(1);
    test((
        format!("#[{first}|]#{rest}"),
        "<C-w>sgf<C-w>wdd<C-w>w<C-o><C-w>qdd",
        "#[|]#",
        LineFeedHandling::AsIs,
    ))
    .await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_reload_all_with_split_jumplist() -> anyhow::Result<()> {
    // See reproduction from <https://github.com/helix-editor/helix/issues/9830>: what the
    // second split remembers of the buffer has to be mapped through the reload.
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(b"line1\nline2\nline3\n")?;
    file.flush()?;

    let mut app = helpers::AppBuilder::new()
        .with_file(file.path(), None)
        .build()?;

    test_key_sequence(
        &mut app,
        Some("<C-w>sjddx:rla<ret>jdd<C-w>q"),
        Some(&|app| {
            helpers::assert_status_not_error(&app.editor);
            assert_eq!(1, app.editor.tree.views().count());
        }),
        false,
    )
    .await?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// `CTRL-W CTRL-C` ends the window command and closes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_w_ctrl_c_closes_nothing() -> anyhow::Result<()> {
    for keys in ["<C-w>s<C-w><C-c>", "<C-w>s2<C-w><C-c>", "<C-w>s<C-w>2<C-c>"] {
        on_80x24("#[o|]#ne\n", keys, &|app| {
            let (windows, current) = layout(app);
            assert_eq!(windows, [[0, 0, 80, 11], [12, 0, 80, 10]], "{keys}");
            assert_eq!(current, 0, "{keys}");
            assert_eq!(message(app), "", "{keys}");
        })
        .await?;
    }
    Ok(())
}

/// `CTRL-W q` closes a window like `CTRL-W c` while there is another one; in
/// the last window it quits the editor, as `:quit` does.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_w_q_in_the_last_window_quits() -> anyhow::Result<()> {
    for keys in ["<C-w>q", "<C-w><C-q>", "<C-w>s<C-w>q<C-w>q"] {
        let file = helpers::temp_file_with_contents("one\n")?;
        let mut app = AppBuilder::new().with_file(file.path(), None).build()?;
        test_key_sequence(&mut app, Some(keys), None, true).await?;
    }
    // not with changes that would be lost: the window stays, with a refusal
    on_80x24("#[o|]#ne\n", "x<C-w>q", &|app| {
        assert_eq!(1, app.editor.tree.views().count());
        assert!(app.editor.is_err());
    })
    .await
}

/// The keys of the preview window are Excluded. They are still window
/// commands: the key after `CTRL-W` is taken and nothing happens.
#[tokio::test(flavor = "multi_thread")]
async fn the_preview_window_keys_are_taken_and_do_nothing() -> anyhow::Result<()> {
    let keys = "<C-w>zx<C-w><C-z>x<C-w>Px<C-w>}x<C-w>g}x";
    on_80x24("#[a|]#bcdef\n", keys, &|app| {
        assert_eq!(1, app.editor.tree.views().count());
        assert_eq!("f\n", helix_view::doc!(app.editor).text().to_string());
    })
    .await
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

/// A window command that cannot run says why in vim's words.
#[tokio::test(flavor = "multi_thread")]
async fn window_commands_report_vims_errors() -> anyhow::Result<()> {
    let twelve_splits = "<C-w>s".repeat(12);
    let rows: [(&str, &str); 22] = [
        ("<C-w>c", "E444: Cannot close last window"),
        (":close<ret>", "E444: Cannot close last window"),
        (":hide<ret>", "E444: Cannot close last window"),
        (&twelve_splits, "E36: Not enough room"),
        (":set noea<ret><C-w>s<C-w>1_<C-w>s", "E36: Not enough room"),
        ("<C-w>v20<C-w>-<C-w>K", "E36: Not enough room"),
        (
            "<C-w>s<C-w>j<C-w>v<C-w>k<C-w>r",
            "E443: Cannot rotate when another window is split",
        ),
        (
            "<C-w>s<C-w>j<C-w>v<C-w>k<C-w>R",
            "E443: Cannot rotate when another window is split",
        ),
        ("<C-w>^", "E23: No alternate file"),
        ("9<C-w>^", "E92: Buffer 9 not found"),
        ("<C-w>s:9close<ret>", "E16: Invalid range"),
        ("<C-w>s:9only<ret>", "E16: Invalid range"),
        (
            ":set nohidden<ret><C-w>nix<esc><C-w>c",
            "E37: No write since last change (add ! to override)",
        ),
        (
            ":set nohidden<ret><C-w>nix<esc>:close<ret>",
            "E37: No write since last change (add ! to override)",
        ),
        (
            ":set nohidden<ret><C-w>nix<esc><C-w>j<C-w>o",
            "E445: Other window contains changes",
        ),
        (
            ":set nohidden<ret><C-w>nix<esc><C-w>j:only<ret>",
            "E445: Other window contains changes",
        ),
        (":close now<ret>", "E488: Trailing characters: now"),
        (":vertical<ret>", "E492: Not an editor command: "),
        (
            ":set winminheight=2<ret>",
            "E591: 'winheight' cannot be smaller than 'winminheight': winminheight=2",
        ),
        (
            ":set wh=5 wmh=5<ret>:set wh=4<ret>",
            "E591: 'winheight' cannot be smaller than 'winminheight': wh=4",
        ),
        (
            ":set winminwidth=21<ret>",
            "E592: 'winwidth' cannot be smaller than 'winminwidth': winminwidth=21",
        ),
        (
            ":set wmw=5<ret>:set wiw=4<ret>",
            "E592: 'winwidth' cannot be smaller than 'winminwidth': wiw=4",
        ),
    ];
    for (keys, expected) in rows {
        on_80x24("#[o|]#ne\n", keys, &|app| {
            assert_eq!(message(app), expected, "after {keys}");
            assert!(app.editor.is_err(), "after {keys}");
        })
        .await?;
    }
    // what works says nothing
    for keys in [
        "<C-w>s<C-w>c",
        ":set nohidden<ret><C-w>nix<esc>:close!<ret>",
        ":set nohidden<ret><C-w>nix<esc><C-w>j:only!<ret>",
        ":set nohidden<ret><C-w>nix<esc>:hide<ret>",
        "<C-w>s<C-w>r",
    ] {
        on_80x24("#[o|]#ne\n", keys, &|app| {
            assert!(!app.editor.is_err(), "after {keys}: {}", message(app))
        })
        .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The terminal changes its size
// ---------------------------------------------------------------------------

/// A terminal that grows gives its lines and columns to the last windows; one
/// that shrinks takes them from the last windows first, down to one line and
/// one column each. The sizes are the Oracle's for the same steps
/// (`:set lines=`, `:set columns=`).
#[tokio::test(flavor = "multi_thread")]
async fn windows_keep_their_sizes_when_the_terminal_changes_its_size() -> anyhow::Result<()> {
    let steps: [((u16, u16), &[[u16; 4]]); 6] = [
        (
            (80, 24),
            &[[0, 0, 40, 7], [0, 41, 39, 7], [8, 0, 80, 7], [16, 0, 80, 6]],
        ),
        (
            (80, 40),
            &[
                [0, 0, 40, 7],
                [0, 41, 39, 7],
                [8, 0, 80, 7],
                [16, 0, 80, 22],
            ],
        ),
        (
            (120, 40),
            &[
                [0, 0, 40, 7],
                [0, 41, 79, 7],
                [8, 0, 120, 7],
                [16, 0, 120, 22],
            ],
        ),
        (
            (120, 20),
            &[
                [0, 0, 40, 7],
                [0, 41, 79, 7],
                [8, 0, 120, 7],
                [16, 0, 120, 2],
            ],
        ),
        (
            (60, 20),
            &[[0, 0, 40, 7], [0, 41, 19, 7], [8, 0, 60, 7], [16, 0, 60, 2]],
        ),
        (
            (60, 8),
            &[[0, 0, 40, 2], [0, 41, 19, 2], [3, 0, 60, 1], [5, 0, 60, 1]],
        ),
    ];

    let mut app = AppBuilder::new().with_input_text("#[o|]#ne\n").build()?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx_stream = UnboundedReceiverStream::new(rx);
    tx.send(Ok(resize_event(80, 24)))?;
    for key in helix_view::input::parse_macro("<C-w>s<C-w>s<C-w>v")? {
        tx.send(Ok(helpers::terminal_key(key)))?;
    }
    for ((cols, rows), expected) in steps {
        tx.send(Ok(resize_event(cols, rows)))?;
        assert!(app.event_loop_until_idle(&mut rx_stream).await);
        let (windows, current) = layout(&app);
        assert_eq!(windows, expected, "at {cols}x{rows}");
        assert_eq!(current, 0, "at {cols}x{rows}");
    }
    helpers::quit(&mut app, &tx, &mut rx_stream).await?;
    helpers::close(&mut app).await
}

/// A window that changes its height with the terminal keeps the cursor line
/// as far down, in proportion, as it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_window_scrolls_its_text_when_the_terminal_gets_lower() -> anyhow::Result<()> {
    let lines: String = (2..=60).map(|line| format!("line {line}\n")).collect();
    let text = format!("#[l|]#ine 1\n{lines}");
    let mut app = AppBuilder::new().with_input_text(text).build()?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx_stream = UnboundedReceiverStream::new(rx);
    tx.send(Ok(resize_event(80, 24)))?;
    // the cursor in line 16, the 16th of the 22 lines of the window
    for key in helix_view::input::parse_macro("15j")? {
        tx.send(Ok(helpers::terminal_key(key)))?;
    }
    assert!(app.event_loop_until_idle(&mut rx_stream).await);
    let top = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        doc.text().char_to_line(doc.view_offset(view.id).anchor) + 1
    };
    assert_eq!(top(&app), 1);
    // 11 lines: the Oracle shows the line as the 8th (`:set lines=13`)
    tx.send(Ok(resize_event(80, 13)))?;
    assert!(app.event_loop_until_idle(&mut rx_stream).await);
    assert_eq!(top(&app), 9);
    helpers::quit(&mut app, &tx, &mut rx_stream).await?;
    helpers::close(&mut app).await
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

/// `:split {file}` and `:vsplit {file}` edit the file in a new window, which
/// has the size a count asks for.
#[tokio::test(flavor = "multi_thread")]
async fn split_with_a_file_name_edits_the_file_in_the_new_window() -> anyhow::Result<()> {
    let file = helpers::temp_file_with_contents("in the file\n")?;
    let path = file.path().to_string_lossy().into_owned();
    let rows: [(String, [[u16; 4]; 2]); 4] = [
        (
            format!(":split {path}<ret>"),
            [[0, 0, 80, 11], [12, 0, 80, 10]],
        ),
        (
            format!(":5split {path}<ret>"),
            [[0, 0, 80, 5], [6, 0, 80, 16]],
        ),
        (
            format!(":vsplit {path}<ret>"),
            [[0, 0, 40, 22], [0, 41, 39, 22]],
        ),
        (
            format!(":30vsplit {path}<ret>"),
            [[0, 0, 30, 22], [0, 31, 49, 22]],
        ),
    ];
    for (keys, expected) in rows {
        on_80x24("#[o|]#ne\n", &keys, &|app| {
            helpers::assert_status_not_error(&app.editor);
            let (windows, current) = layout(app);
            assert_eq!(windows, expected, "after {keys}");
            assert_eq!(current, 0, "after {keys}");
            let text = helix_view::doc!(app.editor).text().to_string();
            assert_eq!(text, LineFeedHandling::Native.apply("in the file\n"));
        })
        .await?;
    }
    Ok(())
}
