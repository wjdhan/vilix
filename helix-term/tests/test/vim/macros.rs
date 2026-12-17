//! Hand-written tests of family `macros` (tickets 50 and 21): macros and
//! `:normal`.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use helix_view::document::Mode;

use super::*;

/// Types `keys`, lets the screen be drawn, and hands the application to
/// `check`.
async fn after_keys(buffer: &str, keys: &str, check: &dyn Fn(&Application)) -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(buffer).build()?;
    test_key_sequence(&mut app, Some(keys), Some(check), false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_register_aborts_the_remaining_macro() -> anyhow::Result<()> {
    for name in ['%', '?'] {
        after_keys(
            "#[a|]#bcd\n",
            &format!("O@{name}x<esc>0\"ay$dd@a"),
            &|app| {
                assert_eq!(helix_view::doc!(app.editor).text().to_string(), "abcd\n");
                assert_eq!(
                    app.editor.get_status().unwrap().0.as_ref(),
                    format!("E354: Invalid register name: '{name}'")
                );
            },
        )
        .await?;
    }
    Ok(())
}

/// The text of register `name`.
fn register(app: &Application, name: char) -> Option<String> {
    let content = app.editor.registers.content(Some(name), &app.editor);
    content.map(|content| content.text)
}

/// A register that is executed while another one is recorded is executed
/// once when that one is: what it typed was not recorded with the `@a`.
#[tokio::test(flavor = "multi_thread")]
async fn macro_play_within_macro_record() -> anyhow::Result<()> {
    // <https://github.com/helix-editor/helix/issues/12697>
    //
    // * `qaihello<esc>q` records the insert of "hello" into register a
    // * `:%d<ret>` empties the buffer
    // * `qb@aa<space>world<esc>q` records into register b: register a is
    //   executed, and " world" appended
    // * `:%d<ret>` empties the buffer
    // * `@b` executes register b
    test((
        "#[\n|]#",
        "qaihello<esc>q:%d<ret>qb@aa<space>world<esc>q:%d<ret>@b",
        "hello worl#[d|]#\n",
    ))
    .await?;
    after_keys(
        "#[\n|]#",
        "qaihello<esc>q:%d<ret>qb@aa<space>world<esc>q",
        &|app| {
            assert_eq!(register(app, 'a').as_deref(), Some("ihello\x1b"));
            assert_eq!(register(app, 'b').as_deref(), Some("@aa world\x1b"));
        },
    )
    .await
}

/// A register that executes itself and never fails ends at the depth
/// `maxmapdepth` bounds, with an error. The Oracle has no bound and does
/// not end, so no Golden can hold this.
#[tokio::test(flavor = "multi_thread")]
async fn a_register_that_executes_itself_ends_at_the_depth_bound() -> anyhow::Result<()> {
    // recorded: `ix<esc>@q`, with register q still empty
    let record = ":set maxmapdepth=20<ret>qqqqqix<esc>@qq";
    after_keys("#[\n|]#", &format!("{record}@q"), &|app| {
        let (message, severity) = app.editor.get_status().expect("an error");
        assert_eq!(*severity, helix_view::editor::Severity::Error);
        assert!(message.contains("maxmapdepth"), "{message}");
        // once typed, and once for each of the 20 levels
        let text = helix_view::doc!(app.editor).text().to_string();
        assert_eq!(text, format!("{}\n", "x".repeat(21)));
        assert_eq!(app.editor.mode(), Mode::Normal);
    })
    .await?;
    // what is typed afterwards is read as ever
    after_keys("#[\n|]#", &format!("{record}@qdd"), &|app| {
        assert_eq!(helix_view::doc!(app.editor).text().to_string(), "\n");
    })
    .await?;
    // a count is no depth
    test((
        "#[\n|]#",
        "qqix<esc>q:set maxmapdepth=3<ret>9@q",
        "#[x|]#xxxxxxxxx\n",
    ))
    .await
}

/// A key that types no character is in the register by its name, after
/// the character that says the name is one: the text is put, yanked back
/// and executed as the keys it was recorded from. The Oracle keeps such a
/// key as codes of its own, so no Golden holds the text.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_with_no_character_form_is_recorded_by_its_name() -> anyhow::Result<()> {
    let recorded = "A\u{80}<Left>X\x1b";
    after_keys("#[a|]#b\n", "qqA<left>X<esc>q", &|app| {
        assert_eq!(register(app, 'q').as_deref(), Some(recorded));
    })
    .await?;
    test(("#[a|]#b\n", "qqA<left>X<esc>q@q", "aX#[X|]#b\n")).await?;
    // put as text, yanked back and executed
    let put_and_yanked = "qqA<left>X<esc>qo<esc>\"qp0\"qy$";
    after_keys("#[a|]#b\n", put_and_yanked, &|app| {
        let text = helix_view::doc!(app.editor).text().to_string();
        assert_eq!(text, format!("aXb\n{recorded}\n"));
        assert_eq!(register(app, 'q').as_deref(), Some(recorded));
    })
    .await?;
    test((
        "#[a|]#b\n",
        &format!("{put_and_yanked}ddgg@q")[..],
        "aX#[X|]#b\n",
    ))
    .await?;
    // edited on the way: the `X` it inserts is now `Y`
    test((
        "#[a|]#b\n",
        "qqA<left>X<esc>qo<esc>\"qpFXrY0\"qy$ddgg@q",
        "aX#[Y|]#b\n",
    ))
    .await?;
    // other keys of the kind
    after_keys(
        "#[a|]#b\n",
        "qqi<backspace><del><F5><A-x><S-tab><esc>q",
        &|app| {
            assert_eq!(
                register(app, 'q').as_deref(),
                Some("i\u{80}<BS>\u{80}<Del>\u{80}<F5>\u{80}<M-x>\u{80}<S-Tab>\x1b")
            );
        },
    )
    .await?;
    // text that only looks like the name of a key is text
    test((
        "#[a|]#b\n",
        "qqi<lt>Left<gt><esc>q@q",
        "<Left<Left#[>|]#>ab\n",
    ))
    .await
}

/// The last row of the screen, as drawn after the keys.
async fn last_row_after(keys: &str) -> anyhow::Result<String> {
    let mut app = AppBuilder::new().with_input_text("#[o|]#ne\n").build()?;
    let row = std::sync::Mutex::new(String::new());
    test_key_sequence(
        &mut app,
        Some(keys),
        Some(&|app| *row.lock().unwrap() = app.screen().last().cloned().unwrap_or_default()),
        false,
    )
    .await?;
    Ok(row.into_inner().unwrap())
}

/// While a register is recorded the statusline says so, with the name as
/// it was typed, and no longer once the recording is over.
#[tokio::test(flavor = "multi_thread")]
async fn the_statusline_shows_the_register_being_recorded() -> anyhow::Result<()> {
    assert!(!last_row_after("x").await?.contains("recording"));
    let row = last_row_after("qq").await?;
    assert!(row.trim_end().ends_with("recording @q"), "{row:?}");
    // it stays while keys are typed, in every mode
    let row = last_row_after("qqxix").await?;
    assert!(row.trim_end().ends_with("recording @q"), "{row:?}");
    // an uppercase name appends, and is shown as it is
    let row = last_row_after("qA").await?;
    assert!(row.trim_end().ends_with("recording @A"), "{row:?}");
    assert!(!last_row_after("qqxq").await?.contains("recording"));
    // a register that is executed is not being recorded
    assert!(!last_row_after("qqxq@q").await?.contains("recording"));
    Ok(())
}

/// The error messages of `@:` and `:normal`, which no Golden holds.
#[tokio::test(flavor = "multi_thread")]
async fn at_colon_and_normal_say_what_is_wrong() -> anyhow::Result<()> {
    let error_after = |keys: &'static str, expected: &'static str| async move {
        after_keys("#[o|]#ne\ntwo\n", keys, &|app| {
            let (message, severity) = app.editor.get_status().expect("an error");
            assert_eq!(*severity, helix_view::editor::Severity::Error, "{keys}");
            assert!(message.starts_with(expected), "{keys}: {message}");
        })
        .await
    };
    // no Ex command line was entered yet
    error_after("@:", "E30").await?;
    error_after(":normal<ret>", "E471").await?;
    error_after(":normal!<ret>", "E471").await?;
    // a `:normal` whose keys run it again ends at the depth `maxmapdepth`
    // bounds
    error_after(
        ":set maxmapdepth=20<ret>:nnoremap Z :normal Z<lt>CR<gt><ret>Z",
        "E192",
    )
    .await?;
    // and what is typed afterwards is read as ever
    test((
        "#[o|]#ne\ntwo\n",
        ":set maxmapdepth=20<ret>:nnoremap Z :normal Z<lt>CR<gt><ret>Zx",
        "#[n|]#e\ntwo\n",
    ))
    .await
}
