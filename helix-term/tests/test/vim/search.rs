//! Hand-written tests of family `search` (ticket 19): searching.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn word_boundaries_at_eof() -> anyhow::Result<()> {
    test(("#[o|]#ne stone one", "*", "one stone #[o|]#ne")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn search_abort_after_async_edit() -> anyhow::Result<()> {
    test_key_sequences(
        &mut AppBuilder::new()
            .with_input_text("one\ntwo #[x|]#\n")
            .build()?,
        vec![
            (
                Some("/"),
                Some(&|_| {
                    // Simulate a formatter changing the document while the search prompt is open.
                    helix_term::job::dispatch_blocking(|editor, _| {
                        let (view, doc) = helix_view::current!(editor);
                        let transaction = helix_core::Transaction::change(
                            doc.text(),
                            std::iter::once((0, 4, None)),
                        );
                        doc.apply(&transaction, view.id);
                        doc.append_changes_to_history(view);
                    });
                }),
            ),
            (None, None),
            (
                Some("<esc>"),
                Some(&|app| {
                    let (view, doc) = helix_view::current_ref!(app.editor);
                    assert_eq!(doc.text(), "two x\n");
                    assert_eq!(doc.selection(view.id), &Selection::single(4, 5));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn vim_search_errors_do_not_move_the_cursor() -> anyhow::Result<()> {
    for (keys, expected) in [
        ("n", "E35: No previous regular expression"),
        ("/absent<ret>", "E486: Pattern not found: absent"),
        (
            ":set nowrapscan<ret>/absent<ret>",
            "E385: Search hit BOTTOM without match for: absent",
        ),
        (
            ":set nowrapscan<ret>?absent<ret>",
            "E384: Search hit TOP without match for: absent",
        ),
        (r"/x\@!<ret>", r"unsupported pattern: \@!"),
        (r"/fo.\&foo<ret>", r"unsupported pattern: \&"),
        (r":s/fo.\&foo/X/<ret>", r"unsupported pattern: \&"),
        (
            r"/^\c*<ret>",
            "E866: (NFA regexp) Misplaced *\nE383: Invalid search string: ^\\c*",
        ),
        (
            r"?a\@x<ret>",
            "E869: (NFA) Unknown operator '\\@x'\nE383: Invalid search string: a\\@x",
        ),
        (
            r"/\%q<ret>",
            "E867: (NFA) Unknown operator '\\%q'\nE383: Invalid search string: \\%q",
        ),
        (
            r"/a\{x}<ret>",
            "E554: Syntax error in \\{...}\nE870: (NFA regexp) Error reading repetition limits",
        ),
        (
            r"/a**<ret>",
            "E871: (NFA regexp) Can't have a multi follow a multi",
        ),
        (r"/\(a<ret>", r"E54: Unmatched \("),
        (
            r"d/\+a<ret>",
            "E866: (NFA regexp) Misplaced +\nE383: Invalid search string: \\+a",
        ),
        (
            r":s/\+a/Z/<ret>",
            "E866: (NFA regexp) Misplaced +\nE476: Invalid command",
        ),
        (
            r":g/\%q/d<ret>",
            "E867: (NFA) Unknown operator '\\%q'\nE476: Invalid command",
        ),
        (
            r":s/\(a/Z/<ret>",
            "E54: Unmatched \\(\nE476: Invalid command",
        ),
        (r":sort /\+a/<ret>", "E866: (NFA regexp) Misplaced +"),
        ("gn", "E35: No previous regular expression"),
        ("/<ret>", "E35: No previous regular expression"),
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("foo #[b|]#ar\n")
            .build()?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                assert_eq!(helix_term::vim::cursor(&app.editor), 4);
                assert_eq!(
                    app.editor.get_status().map(|(msg, _)| msg.as_ref()),
                    Some(expected)
                );
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn literal_prefix_conjunction_in_search_and_substitution() -> anyhow::Result<()> {
    test(("foo #[b|]#ar\n", r"/fo\&foo<ret>", "#[f|]#oo bar\n")).await?;
    test(("foo #[b|]#ar\n", r":s/fo\&foo/X/<ret>", "#[X|]# bar\n")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn incsearch_steps_in_both_directions_and_escape_restores_view() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[x|]# foo foo foo\n")
        .build()?;
    let at = |pos| move |app: &Application| assert_eq!(helix_term::vim::cursor(&app.editor), pos);
    test_key_sequences(
        &mut app,
        vec![
            (Some("/foo"), Some(&at(2))),
            (Some("<C-g>"), Some(&at(6))),
            (Some("<C-t>"), Some(&at(2))),
            (Some("<esc>"), Some(&at(0))),
            (Some("/foo<C-g><ret>"), Some(&at(6))),
            (Some(":set noincsearch<ret>/foo"), Some(&at(6))),
            (Some("<esc>"), Some(&at(6))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn hlsearch_paints_other_matches_and_clears_until_the_next_search() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[x|]# abc abc abc\n")
        .build()?;
    // Test the styles on the actual screen. A character of a match in the
    // middle of the line differs from an adjacent blank only when painted.
    let check = |shown| {
        move |app: &Application| {
            let row = app.screen().remove(0);
            let x = row
                .split_once("x abc abc abc")
                .expect("test buffer on screen")
                .0
                .chars()
                .count() as u16;
            assert_eq!(
                app.screen_style(x + 8, 0).unwrap().bg != app.screen_style(x + 9, 0).unwrap().bg,
                shown,
                "row={row}, status={:?}",
                app.editor.get_status()
            );
        }
    };
    test_key_sequences(
        &mut app,
        vec![
            (Some("/abc<ret>"), Some(&check(true))),
            (Some(":noh<ret>"), Some(&check(false))),
            (Some("N"), Some(&check(true))),
            (Some("<C-l>"), Some(&check(false))),
            (Some("/abc<ret>"), Some(&check(true))),
            (Some(":set nohlsearch<ret>"), Some(&check(false))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_that_wraps_around_says_so() -> anyhow::Result<()> {
    for (keys, cursor, expected) in [
        ("/foo<ret>n", 0, "search hit BOTTOM, continuing at TOP"),
        ("?bar<ret>", 12, "search hit TOP, continuing at BOTTOM"),
        ("/foo<ret>NN", 8, "search hit TOP, continuing at BOTTOM"),
        ("#", 12, "search hit TOP, continuing at BOTTOM"),
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("foo #[b|]#ar foo bar\n")
            .build()?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                assert_eq!(helix_term::vim::cursor(&app.editor), cursor, "{keys}");
                assert_eq!(
                    app.editor.get_status().map(|(msg, _)| msg.as_ref()),
                    Some(expected),
                    "{keys}"
                );
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pattern_sees_no_carriage_return_in_a_crlf_document() -> anyhow::Result<()> {
    // positions: `ab` 0-1, CRLF 2-3, `b` 4, CRLF 5-6, `abc` 7-9, CRLF 10-11
    for (keys, cursor, status) in [
        ("/b$<ret>", 1, None),
        ("/b$<ret>n", 4, None),
        ("/^b<ret>", 4, None),
        (r"/b\nb<ret>", 1, None),
        ("/b.<ret>", 8, None),
        ("/c.<ret>", 0, Some("E486: Pattern not found: c.")),
        (r"/b\S<ret>", 8, None),
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("#[a|]#b\r\nb\r\nabc\r\n")
            .build()?;
        helix_view::doc_mut!(app.editor).line_ending = helix_core::LineEnding::Crlf;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                assert_eq!(helix_term::vim::cursor(&app.editor), cursor, "{keys}");
                if let Some(status) = status {
                    assert_eq!(
                        app.editor.get_status().map(|(msg, _)| msg.as_ref()),
                        Some(status)
                    );
                }
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

/// Ticket 90, item 4. The Oracle, with `fileformat=dos` and the lines
/// `a^Mb c`, `x^M`, `y`: `a.b` matches (1, 1) to (1, 3), `x.` (2, 1) to
/// (2, 2), `\r` (1, 2), `[^a]b` (1, 2) to (1, 3), and `x\_.y` matches nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_lone_carriage_return_in_a_crlf_document_is_a_character_of_its_line() -> anyhow::Result<()>
{
    // positions: `a` 0, CR 1, `b` 2, ` ` 3, `c` 4, CRLF 5-6, `x` 7, CR 8,
    // CRLF 9-10, `y` 11, CRLF 12-13
    for (keys, cursor, status) in [
        ("/a.b<ret>", 0, None),
        ("/x.<ret>", 7, None),
        ("/x.<ret>x", 7, None),
        (r"/\r<ret>", 1, None),
        (r"/\r<ret>n", 8, None),
        ("/[^a]b<ret>", 1, None),
        (r"/x\_.y<ret>", 11, Some(r"E486: Pattern not found: x\_.y")),
        (":s/./X/g<ret>", 11, None),
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("a\rb c\r\nx\r\r\n#[y|]#\r\n")
            .build()?;
        helix_view::doc_mut!(app.editor).line_ending = helix_core::LineEnding::Crlf;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                assert_eq!(helix_term::vim::cursor(&app.editor), cursor, "{keys}");
                if let Some(status) = status {
                    assert_eq!(
                        app.editor.get_status().map(|(msg, _)| msg.as_ref()),
                        Some(status)
                    );
                }
            }),
            false,
        )
        .await?;
    }
    let mut app = AppBuilder::new()
        .with_input_text("#[a|]#\rb c\r\nx\r\r\ny\r\n")
        .build()?;
    helix_view::doc_mut!(app.editor).line_ending = helix_core::LineEnding::Crlf;
    test_key_sequence(
        &mut app,
        Some(":%s/./X/g<ret>"),
        Some(&|app| {
            let doc = helix_view::doc!(app.editor);
            assert_eq!(doc.text(), "XXXXX\r\nXX\r\nX\r\n");
        }),
        false,
    )
    .await
}
