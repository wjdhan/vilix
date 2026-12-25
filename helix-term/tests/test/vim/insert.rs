//! Hand-written tests of family `insert` (ticket 12): entering Insert mode and the keys typed in it.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn insert_mode_cursor_position() -> anyhow::Result<()> {
    test(TestCase {
        in_text: String::new(),
        in_selection: Selection::single(0, 0),
        in_keys: "i".into(),
        out_text: String::new(),
        out_selection: Selection::single(0, 0),
        line_feed_handling: LineFeedHandling::AsIs,
    })
    .await?;

    test(("#[\n|]#", "i", "#[|\n]#")).await?;
    test(("#[\n|]#", "i<esc>", "#[|\n]#")).await?;
    test(("#[\n|]#", "i<esc>i", "#[|\n]#")).await?;

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn pasting_an_opener_is_literal_but_typing_the_next_one_pairs() -> anyhow::Result<()> {
    let mut session = super::misc::Session::new("#[\n|]#").await?;
    session.keys("i").await?;
    session.paste("(").await?;
    session.keys("(<esc>").await?;
    let text = helix_view::doc!(session.app.editor).text().to_string();
    assert_eq!(text.lines().collect::<Vec<_>>(), ["(()"]);
    session.end().await
}

/// `CTRL-C` leaves Insert mode as `<Esc>` does, but repeats nothing for a
/// count and expands no abbreviation. No Golden can pin it: the Oracle reads
/// a `CTRL-C` fed to it as an interrupt and drops what was typed before.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_leaves_insert_mode() -> anyhow::Result<()> {
    test(("#[o|]#ne two\n", "iab<C-c>", "a#[b|]#one two\n")).await?;
    // in the first column the cursor stays
    test(("#[o|]#ne two\n", "i<C-c>", "#[o|]#ne two\n")).await?;
    // after the last character of a line
    test(("on#[e|]#\n", "a!<C-c>", "one#[!|]#\n")).await?;
    // the text is not repeated for a count
    test(("#[o|]#ne two\n", "3iab<C-c>", "a#[b|]#one two\n")).await?;
    // what was typed is what the dot command repeats
    test(("#[o|]#ne two\n", "iab<C-c>.", "aa#[b|]#bone two\n")).await?;
    // an abbreviation is not expanded
    test((
        "#[o|]#ne two\n",
        ":iab ab expanded<ret>iab<C-c>",
        "a#[b|]#one two\n",
    ))
    .await?;
    test((
        "#[o|]#ne two\n",
        ":iab ab expanded<ret>iab<esc>",
        "expande#[d|]#one two\n",
    ))
    .await?;
    Ok(())
}

/// Leaving Insert mode records where it was left (the mark `^`), which is
/// where `gi` goes on, and where the text was changed last (the mark `.`).
/// Text typed ahead is one change, as in the Oracle: the mark `.` is where
/// it starts.
#[tokio::test(flavor = "multi_thread")]
async fn insert_mode_records_where_it_was_left() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("ione two<esc>"),
                Some(&|app| {
                    let doc = helix_view::doc!(app.editor);
                    assert_eq!(doc.marks.get('^'), Some((0, 7)));
                    assert_eq!(doc.marks.get('.'), Some((0, 0)));
                }),
            ),
            // a key that moves the cursor is where Insert mode is left
            (
                Some("0ia<left><left><esc>"),
                Some(&|app| {
                    let doc = helix_view::doc!(app.editor);
                    assert_eq!(doc.marks.get('^'), Some((0, 0)));
                    assert_eq!(doc.marks.get('.'), Some((0, 0)));
                }),
            ),
            (
                Some("$gi!<esc>"),
                Some(&|app| {
                    let doc = helix_view::doc!(app.editor);
                    assert_eq!(doc.text().to_string(), "!aone two\n");
                    assert_eq!(doc.marks.get('^'), Some((0, 1)));
                }),
            ),
        ],
        false,
    )
    .await
}

/// `o` and `O` give the new line the indent of the cursor line also when the
/// buffer has a language.
#[tokio::test(flavor = "multi_thread")]
async fn open_line_keeps_the_indent_with_a_language() -> anyhow::Result<()> {
    test((
        "Helix #[i|]#s cool\n",
        ":lang markdown<ret>Oa<esc>",
        "#[a|]#\nHelix is cool\n",
    ))
    .await?;
    test((
        "  two blanks in fron#[t|]#\n",
        ":lang markdown<ret>Oa<esc>",
        "  #[a|]#\n  two blanks in front\n",
    ))
    .await?;
    test((
        "I use\n    b#[t|]#w.\n",
        ":lang markdown<ret>Ohelix<esc>",
        "I use\n    heli#[x|]#\n    btw.\n",
    ))
    .await?;
    test((
        "I use\n    b#[t|]#w.\n",
        ":lang markdown<ret>ohelix<esc>",
        "I use\n    btw.\n    heli#[x|]#\n",
    ))
    .await?;
    // an indent nothing is typed after does not stay
    test((
        "    if true #[{|]#\n    }\n",
        ":lang rust<ret>o<esc>",
        "    if true {\n#[\n|]#    }\n",
    ))
    .await?;
    Ok(())
}

/// `<CR>` keeps blanks that were typed, unlike the indent it put itself.
#[tokio::test(flavor = "multi_thread")]
async fn typed_blanks_stay_when_insert_mode_is_left() -> anyhow::Result<()> {
    test((
        "on#[e|]#\n",
        ":set noautoindent<ret>a<ret>  <esc>",
        "one\n #[ |]#\n",
    ))
    .await?;
    test(("  on#[e|]#\n", "a<ret><esc>", "  one\n#[\n|]#")).await?;
    Ok(())
}

/// `modifiable` switched off in the middle of an insert: a key that would
/// change the text fails with E21 (the message of nvim 0.11.5) and Insert
/// mode goes on. Blockwise `I` and `A` start Insert mode where it is off,
/// and what is typed there fails the same way.
#[tokio::test(flavor = "multi_thread")]
async fn insert_keys_fail_with_e21_where_modifiable_is_off() -> anyhow::Result<()> {
    const E21: &str = "E21: Cannot make changes, 'modifiable' is off";
    let failed = |text: &'static str| {
        move |app: &Application| {
            assert_eq!(helix_view::doc!(app.editor).text().to_string(), text);
            assert_eq!(app.editor.mode(), helix_view::document::Mode::Insert);
            let status = app.editor.get_status().map(|(m, _)| m.to_string());
            assert_eq!(status.unwrap_or_default(), E21);
        }
    };
    for key in [
        "x",
        "<backspace>",
        "<del>",
        "<ret>",
        "<tab>",
        "<C-w>",
        "<C-u>",
        "<C-t>",
        "<C-d>",
        "<C-a>",
        "<C-@>",
        "<C-r>.",
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("#[o|]#ne two\n")
            .build()?;
        let keys = format!("ia<C-o>:set nomodifiable<ret>{key}");
        test_key_sequence(&mut app, Some(&keys), Some(&failed("aone two\n")), false).await?;
    }
    for key in ["I", "A"] {
        let mut app = AppBuilder::new()
            .with_input_text("#[o|]#ne\ntwo\n")
            .build()?;
        let keys = format!(":set nomodifiable<ret><C-v>j{key}x");
        test_key_sequence(&mut app, Some(&keys), Some(&failed("one\ntwo\n")), false).await?;
    }
    Ok(())
}

/// The editor with `[editor.smart-tab] enable = true`.
fn smart_tab() -> AppBuilder {
    AppBuilder::new().with_config(Config {
        editor: helix_view::editor::Config {
            smart_tab: Some(helix_view::editor::SmartTabConfig {
                enable: true,
                supersede_menu: false,
            }),
            ..test_editor_config()
        },
        ..Default::default()
    })
}

/// `smart-tab` is off unless the configuration turns it on: `<Tab>` after
/// text is the `<Tab>` of the Oracle, also where there is a syntax tree.
#[tokio::test(flavor = "multi_thread")]
async fn tab_inserts_unless_smart_tab_is_on() -> anyhow::Result<()> {
    test((
        "[1#[0|]#, 222]\n",
        ":lang json<ret>:set noet sts=0<ret>i<tab>X<esc>",
        "[1\t#[X|]#0, 222]\n",
    ))
    .await?;
    Ok(())
}

/// With `smart-tab` on, `<Tab>` after text goes behind the end of the syntax
/// node the cursor is in, and typed again behind the one around that. In
/// the indent, and where there is no syntax tree, it is the `<Tab>` it was.
#[tokio::test(flavor = "multi_thread")]
async fn smart_tab_goes_behind_the_syntax_node() -> anyhow::Result<()> {
    test_with_config(
        smart_tab(),
        (
            "[1#[0|]#, 222]\n",
            ":lang json<ret>:set noet sts=0<ret>i<tab>X<esc>",
            "[10#[X|]#, 222]\n",
        ),
    )
    .await?;
    test_with_config(
        smart_tab(),
        (
            "[1#[0|]#, 222]\n",
            ":lang json<ret>:set noet sts=0<ret>i<tab><tab>X<esc>",
            "[10, 222]#[X|]#\n",
        ),
    )
    .await?;
    // in the indent
    test_with_config(
        smart_tab(),
        (
            "#[[|]#10, 222]\n",
            ":lang json<ret>:set noet sts=0<ret>i<tab>X<esc>",
            "\t#[X|]#[10, 222]\n",
        ),
    )
    .await?;
    // no syntax tree
    test_with_config(
        smart_tab(),
        (
            "[1#[0|]#, 222]\n",
            ":set noet sts=0<ret>i<tab>X<esc>",
            "[1\t#[X|]#0, 222]\n",
        ),
    )
    .await?;
    // a tab that is typed literally, and one of a register
    test_with_config(
        smart_tab(),
        (
            "[1#[0|]#, 222]\n",
            ":lang json<ret>:set noet sts=0<ret>i<C-v><tab>X<esc>",
            "[1\t#[X|]#0, 222]\n",
        ),
    )
    .await?;
    // what was typed before the cursor went is an undo step of its own
    test_with_config(
        smart_tab(),
        (
            "[1#[0|]#, 222]\n",
            ":lang json<ret>iA<tab>X<esc>u",
            "[1A0#[,|]# 222]\n",
        ),
    )
    .await?;
    Ok(())
}
