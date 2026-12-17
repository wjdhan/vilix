//! Hand-written tests of family `replace` (ticket 13): Replace mode, digraphs and literal insert.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Here is what a Golden
//! cannot hold: the listing and the messages of `:digraphs`, the command
//! line, a value that is no character, and the mode the statusline names.

use super::*;

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

/// The listing `:digraphs` shows, its lines without the blanks that fill them.
fn listing(app: &Application) -> String {
    let info = app.editor.autoinfo.as_ref().expect("digraph listing");
    let lines: Vec<&str> = info.text.lines().map(str::trim_end).collect();
    lines.join("\n")
}

/// Types `keys` on `text`, in which `#[x|]#` marks the character under the
/// cursor, and compares the text they leave.
async fn expect_text(text: &str, keys: &str, expected: &str) -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().with_input_text(text).build()?,
        Some(keys),
        Some(&|app| {
            let text = helix_view::doc!(app.editor).text().to_string();
            assert_eq!(text, expected, "{keys}: {}", message(app))
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn digraphs_lists_the_default_digraphs_and_the_defined_ones() -> anyhow::Result<()> {
    let check = |app: &Application| {
        let list = listing(app);
        // as the Oracle shows them: the two characters, the character they
        // type (a control character as `^A`, NUL as the line feed it is
        // held as) and its value
        assert!(
            list.starts_with("NU ^@  10    SH ^A   1    SX ^B   2"),
            "{list}"
        );
        assert!(
            list.contains("DT ^? 127    PA <80> 128  HO <81> 129"),
            "{list}"
        );
        assert!(list.contains("a: ä  228"), "{list}");
        assert!(list.contains("Eu €  8364"), "{list}");
        assert!(list.contains("Ka カ 12459"), "{list}");
        // the defined one is the last
        assert!(list.ends_with("st ﬆ  64262  zq ☃  9731"), "{list}");
        assert!(!list.contains("Latin supplement"), "{list}");
    };
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(":digraphs zq 9731<ret>:digraphs<ret>"),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn digraphs_with_a_bang_lists_them_under_headers() -> anyhow::Result<()> {
    let check = |app: &Application| {
        let list = listing(app);
        assert!(list.starts_with("NU ^@  10    SH ^A   1"), "{list}");
        assert!(
            list.contains("NS \u{a0}  160\nLatin supplement\n!I ¡  161"),
            "{list}"
        );
        assert!(list.contains("\nGreek and Coptic\nA% Ά  902"), "{list}");
        assert!(list.contains("\nBopomofo\n"), "{list}");
    };
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some(":dig!<ret>"),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn digraphs_refuses_what_is_no_digraph_and_number() -> anyhow::Result<()> {
    for (keys, expected) in [
        (
            ":digraphs a<ret>",
            "E1214: Digraph must be just two characters: a",
        ),
        (":digraphs ab<ret>", "E39: Number expected"),
        (":digraphs ab x<ret>", "E39: Number expected"),
        (
            ":digraphs ab 12 c<ret>",
            "E1214: Digraph must be just two characters: c",
        ),
        // defined, and listed with no message
        (":digraphs ab 12<ret>", ""),
    ] {
        test_key_sequence(
            &mut AppBuilder::new().build()?,
            Some(keys),
            Some(&|app| assert_eq!(message(app), expected, "{keys}")),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ga_names_a_defined_digraph_before_a_default_one() -> anyhow::Result<()> {
    for (text, keys, expected) in [
        (
            "#[a|]#\n",
            ":digraphs zz 97<ret>ga",
            "<a>  97,  Hex 61,  Oct 141, Digr zz",
        ),
        (
            "#[ä|]#\n",
            ":digraphs zz 228<ret>ga",
            "<ä> 228, Hex 00e4, Oct 344, Digr zz",
        ),
        // of two default ones the first of the table
        ("#[€|]#\n", "ga", "<€> 8364, Hex 20ac, Oct 20254, Digr =e"),
        ("#[A|]#\n", "ga", "<A>  65,  Hex 41,  Octal 101"),
    ] {
        test_key_sequence(
            &mut AppBuilder::new().with_input_text(text).build()?,
            Some(keys),
            Some(&|app| assert_eq!(message(app), expected, "{keys} on {text:?}")),
            false,
        )
        .await?;
    }
    Ok(())
}

/// The reader of Insert mode reads on the command line too: the keys of the
/// command line that start it are the command-line tickets'.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_reads_a_character_by_its_value() -> anyhow::Result<()> {
    for (keys, column) in [
        ("/<C-v>u00e9<ret>", 4),
        ("/<C-v>066<ret>", 7),
        // two of them
        ("/<C-v>x41<C-v>o102<ret>", 6),
        // a number ended by a key that is none of its digits, which is typed
        ("/<C-v>65B<ret>", 6),
        // the next key as it is
        ("/<C-v><tab><ret>", 9),
    ] {
        test_key_sequence(
            &mut AppBuilder::new()
                .with_input_text("#[o|]#ne é ABB\tend\n")
                .build()?,
            Some(keys),
            Some(&|app| {
                let (view, doc) = helix_view::current_ref!(app.editor);
                let cursor = doc
                    .selection(view.id)
                    .primary()
                    .cursor(doc.text().slice(..));
                assert_eq!(cursor, column, "{keys}: {}", message(app));
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

/// A stated deviation: the text of a buffer is Unicode, so a value that is
/// no Unicode character is the replacement character. The Oracle inserts
/// the bytes its encoding of the value would have.
#[tokio::test(flavor = "multi_thread")]
async fn a_value_that_is_no_character_is_the_replacement_character() -> anyhow::Result<()> {
    expect_text("#[o|]#ne\n", "i<C-v>ud800x<esc>", "\u{fffd}xone\n").await?;
    expect_text("#[o|]#ne\n", "i<C-v>U00110000x<esc>", "\u{fffd}xone\n").await?;
    expect_text("#[o|]#ne\n", "r<C-v>Uffffffff", "\u{fffd}ne\n").await
}

/// The line of the screen that is the statusline of the only window.
fn statusline(app: &Application) -> String {
    let screen = app.screen();
    screen[screen.len() - 2].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_statusline_names_replace_mode() -> anyhow::Result<()> {
    use helix_view::editor::ReplaceMode;

    let shows = |keys: &'static str, name: &'static str, mode: Option<ReplaceMode>| async move {
        test_key_sequence(
            &mut AppBuilder::new()
                .with_input_text("#[o|]#ne two\n")
                .build()?,
            Some(keys),
            Some(&|app| {
                assert_eq!(app.editor.replace_mode(), mode, "{keys}");
                let line = statusline(app);
                assert!(line.contains(&format!(" {name} ")), "{keys}: {line}");
            }),
            false,
        )
        .await
    };
    shows("R", "REPLACE", Some(ReplaceMode::Replace)).await?;
    shows("gR", "REPLACE", Some(ReplaceMode::Virtual)).await?;
    // `<Insert>` goes to Insert mode and back
    shows("R<ins>", "INSERT", None).await?;
    shows("R<ins><ins>", "REPLACE", Some(ReplaceMode::Replace)).await?;
    shows("i<ins>", "REPLACE", Some(ReplaceMode::Replace)).await?;
    // Replace mode is over with Insert mode, and goes on after `CTRL-O`
    shows("Rx<esc>", "NORMAL", None).await?;
    shows("Rx<esc>i", "INSERT", None).await?;
    shows("Rx<C-o>l", "REPLACE", Some(ReplaceMode::Replace)).await
}
