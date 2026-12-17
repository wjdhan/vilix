//! Hand-written tests of family `engine` (ticket 05): the state machine, the typeahead queue, the modes and the cursor rule.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

use helix_view::document::Mode;

/// The line of the screen that is the statusline of the only window.
fn statusline(app: &Application) -> String {
    let screen = app.screen();
    screen[screen.len() - 2].clone()
}

/// Types `keys`, lets the screen be drawn, and hands the application to
/// `check`.
async fn after_keys(buffer: &str, keys: &str, check: &dyn Fn(&Application)) -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(buffer).build()?;
    test_key_sequence(&mut app, Some(keys), Some(check), false).await
}

/// The very first cursor in an opened file rests on its first character.
#[tokio::test(flavor = "multi_thread")]
async fn cursor_position_newly_opened_file() -> anyhow::Result<()> {
    let test = |content: &str, expected_sel: Selection| -> anyhow::Result<()> {
        let file = helpers::temp_file_with_contents(content)?;
        let mut app = helpers::AppBuilder::new()
            .with_file(file.path(), None)
            .build()?;

        let (view, doc) = helix_view::current!(app.editor);
        let sel = doc.selection(view.id).clone();
        assert_eq!(expected_sel, sel);

        Ok(())
    };

    test("foo", Selection::single(0, 1))?;
    test("👨‍👩‍👧‍👦 foo", Selection::single(0, 7))?;
    test("", Selection::single(0, 0))?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cursor_cannot_rest_past_the_last_character_in_normal_mode() -> anyhow::Result<()> {
    test(("#[o|]#ne\ntwo\n", "$", "on#[e|]#\ntwo\n")).await?;
    test(("#[o|]#ne\ntwo\n", "9l", "on#[e|]#\ntwo\n")).await?;
    test(("on#[e|]#\ntwo\n", "x", "o#[n|]#\ntwo\n")).await?;
    test(("o#[n|]#e\ntwo\n", "d$", "#[o|]#\ntwo\n")).await?;
    // on an empty line it rests on the line itself
    test(("#[o|]#ne\n\n", "j$", "one\n#[\n|]#")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn escape_from_insert_mode_moves_the_cursor_left() -> anyhow::Result<()> {
    test(("one #[t|]#wo\n", "i<esc>", "one#[ |]#two\n")).await?;
    test(("one #[t|]#wo\n", "a<esc>", "one #[t|]#wo\n")).await?;
    test(("one #[t|]#wo\n", "ix<esc>", "one #[x|]#two\n")).await?;
    // but not out of the line
    test(("one\n#[t|]#wo\n", "i<esc>", "one\n#[t|]#wo\n")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_statusline_names_the_mode() -> anyhow::Result<()> {
    after_keys("#[o|]#ne two\n", "", &|app| {
        assert_eq!(app.editor.mode(), Mode::Normal);
        assert!(statusline(app).contains(" NORMAL "), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\n", "i", &|app| {
        assert_eq!(app.editor.mode(), Mode::Insert);
        assert!(statusline(app).contains(" INSERT "), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\n", "d", &|app| {
        assert_eq!(app.editor.mode(), Mode::OperatorPending);
        assert!(
            statusline(app).contains(" O-PENDING "),
            "{}",
            statusline(app)
        );
    })
    .await?;
    after_keys("#[o|]#ne two\n", "d<esc>", &|app| {
        assert_eq!(app.editor.mode(), Mode::Normal);
        assert!(statusline(app).contains(" NORMAL "), "{}", statusline(app));
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_statusline_shows_the_pending_keys_and_count() -> anyhow::Result<()> {
    after_keys("#[o|]#ne two\n", "2", &|app| {
        assert!(statusline(app).contains(" 2 "), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\n", "2d3", &|app| {
        assert!(statusline(app).contains(" 2d3 "), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\n", "\"a2d", &|app| {
        assert!(statusline(app).contains(" \"a2d "), "{}", statusline(app));
    })
    .await?;
    // a complete command leaves nothing pending
    after_keys("#[o|]#ne two three four five six seven\n", "2d3w", &|app| {
        assert_eq!(app.editor.pending_keys, "");
        assert!(!statusline(app).contains("2d3"), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\n", "2d<esc>", &|app| {
        assert_eq!(app.editor.pending_keys, "");
    })
    .await
}

/// The keys Helix bound in Normal mode, as they were when the engine took
/// Normal mode over. This list is history and is never edited: the test
/// below leaves out the keys the engine binds.
const HELIX_NORMAL_KEYS: &[&str] = &[
    "v",
    "c",
    "y",
    "p",
    "P",
    "o",
    "O",
    "r",
    "R",
    "~",
    "J",
    "C",
    "s",
    "S",
    "%",
    "&",
    "_",
    ";",
    ",",
    "f",
    "t",
    "F",
    "T",
    "W",
    "B",
    "E",
    "G",
    "I",
    "A",
    "X",
    "Q",
    "q",
    "m",
    "n",
    "N",
    "*",
    "/",
    "?",
    "<lt>",
    "<gt>",
    "=",
    "|",
    "!",
    "g",
    "z",
    "[",
    "]",
    "<space>",
    "<backspace>",
    "<tab>",
    "<ret>",
    "<C-a>",
    "<C-x>",
    "<C-w>",
    "<C-s>",
    "<C-c>",
    "<C-o>",
    "<C-i>",
    "<C-d>",
    "<C-u>",
    "<C-f>",
    "<C-b>",
    "<A-.>",
    "<A-d>",
    "<A-c>",
    "<A-s>",
    "<A-;>",
    "<A-x>",
    "<A-u>",
    "<A-o>",
    "<A-i>",
    "gg",
    "gs",
    "mm",
    "zz",
    "zt",
    "<C-w>v",
    "<C-w>s",
    "<space>f",
    "<pageup>",
    "<pagedown>",
    "<home>",
    "<end>",
    "<left>",
    "<right>",
    "<up>",
    "<down>",
];

/// A key Helix bound in Normal mode that is no vim binding of the engine
/// does nothing: the buffer, the cursor, the mode and the windows stay what
/// they were. (A key the engine does not know ends the command; of two such
/// keys each is looked up on its own.) Which keys those are is computed, so
/// a ticket that binds one of them has nothing to change here.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_without_a_vim_binding_does_nothing() -> anyhow::Result<()> {
    let buffer = "one #[t|]#wo three\nsecond line\n";
    let engine = helix_term::vim::Engine::default();
    let unbound: Vec<&str> = HELIX_NORMAL_KEYS
        .iter()
        .copied()
        .filter(|keys| {
            // read as the test helpers read the keys they type
            let typed = helix_view::input::parse_macro(keys).unwrap();
            !engine.binds_in_normal(&typed)
        })
        .collect();
    // the Alt keys of Helix are no vim binding and never will be
    assert!(unbound.contains(&"<A-.>"), "{unbound:?}");
    for keys in unbound {
        test((buffer, keys, buffer))
            .await
            .map_err(|error| error.context(format!("after the keys {keys}")))?;
        after_keys(buffer, keys, &|app| {
            assert_eq!(app.editor.mode(), Mode::Normal, "after the keys {keys}");
            assert_eq!(app.editor.tree.views().count(), 1, "after the keys {keys}");
        })
        .await?;
    }
    Ok(())
}

/// What `.` repeats goes through the typeahead queue like typed keys: the
/// keys that follow it wait until all of it is done.
#[tokio::test(flavor = "multi_thread")]
async fn the_dot_command_is_done_before_the_keys_typed_after_it() -> anyhow::Result<()> {
    test((
        "#[o|]#ne two three\n",
        "3iab<esc>w.x",
        "abababone ababa#[t|]#wo three\n",
    ))
    .await?;
    // text that was inserted is replayed as text, not as commands
    test(("#[o|]#ne\ntwo\n", "idd<esc>j0.", "ddone\nd#[d|]#two\n")).await
}

/// A count and an Operator that were typed are forgotten when something
/// else than a key comes in.
#[tokio::test(flavor = "multi_thread")]
async fn typing_goes_on_after_a_command_is_given_up() -> anyhow::Result<()> {
    test(("#[o|]#ne two three\n", "3<esc>x", "#[n|]#e two three\n")).await?;
    test(("#[o|]#ne two three\n", "d<esc>w", "one #[t|]#wo three\n")).await?;
    test(("#[o|]#ne two three\n", "dQw", "one #[t|]#wo three\n")).await
}
