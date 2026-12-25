//! Hand-written tests of family `fold` (ticket 27): folding.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

/// The first lines of the screen as drawn after the keys, without the
/// blanks at their ends.
async fn screen_after(buffer: &str, keys: &str, rows: usize) -> anyhow::Result<Vec<String>> {
    // Use absolute numbers to identify which lines the folds leave visible.
    let mut config = helpers::test_config();
    config.editor.options.relativenumber = false;
    let mut app = AppBuilder::new()
        .with_config(config)
        .with_input_text(buffer)
        .build()?;
    let screen = std::sync::Mutex::new(Vec::new());
    test_key_sequence(
        &mut app,
        Some(keys),
        Some(&|app| *screen.lock().unwrap() = app.screen()),
        false,
    )
    .await?;
    let screen = screen.into_inner().unwrap();
    Ok(screen[..rows]
        .iter()
        .map(|row| row.trim_end().to_string())
        .collect())
}

/// A row as the number of its line, a blank and what it shows after the
/// column of line numbers.
fn numbered(row: &str) -> String {
    let row = row.trim_start();
    let text = row.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = &row[..row.len() - text.len()];
    format!("{number} {}", text.trim_start())
        .trim_end()
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_fold_is_drawn_as_one_line_with_the_fold_text() -> anyhow::Result<()> {
    let buffer = "#[o|]#ne\ntwo\nthree\nfour\nfive\nsix\n";
    let drawn = |keys: &'static str| async move {
        let screen = screen_after(buffer, keys, 6).await?;
        anyhow::Ok(screen.iter().map(|row| numbered(row)).collect::<Vec<_>>())
    };

    // no fold: every line has its row
    assert_eq!(
        drawn("<esc>").await?,
        ["1 one", "2 two", "3 three", "4 four", "5 five", "6 six"]
    );
    // a closed fold is one row: how many lines it has, then its first line,
    // under the number of that line; the lines after it follow
    assert_eq!(
        drawn("jzf2j").await?[..4],
        ["1 one", "2 +--  3 lines: two", "5 five", "6 six"]
    );
    // so are two folds, and a fold that ends the buffer
    assert_eq!(
        drawn("zfjGzfk").await?[..4],
        [
            "1 +--  2 lines: one",
            "3 three",
            "4 four",
            "5 +--  2 lines: five"
        ]
    );
    // of the folds in a closed fold nothing is drawn
    assert_eq!(
        drawn(":2,3fold<ret>:1,5fold<ret>").await?[..2],
        ["1 +--  5 lines: one", "6 six"]
    );
    // a fold of one line is drawn as the line it is (`foldminlines` is 1)
    assert_eq!(drawn("zF").await?[..2], ["1 one", "2 two"]);
    // deleted, the lines are drawn again
    assert_eq!(drawn("zfjzd").await?[..3], ["1 one", "2 two", "3 three"]);
    assert_eq!(
        drawn("zfjjzfjzE").await?[..3],
        ["1 one", "2 two", "3 three"]
    );
    // and they are drawn while `foldenable` is off
    assert_eq!(
        drawn("zfj:set nofoldenable<ret>").await?[..3],
        ["1 one", "2 two", "3 three"]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_fold_with_a_long_first_line_is_still_one_line() -> anyhow::Result<()> {
    // longer than the 120 columns of the test screen
    let long = "abcdefgh ".repeat(20);
    let buffer = format!("#[a|]#{}\ntwo\nthree\n", &long[1..]);
    // open, the line takes two rows
    let open = screen_after(&buffer, "<esc>", 3).await?;
    assert!(open[1].contains("fgh abcdefgh"), "{open:?}");
    assert_eq!(numbered(&open[2]), "2 two", "{open:?}");
    // in a closed fold it is cut at the edge of the window
    let closed = screen_after(&buffer, "zfj", 3).await?;
    assert!(
        numbered(&closed[0]).starts_with("1 +--  2 lines: abcdefgh abcdefgh"),
        "{closed:?}"
    );
    assert_eq!(numbered(&closed[1]), "3 three", "{closed:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_fold_commands_say_what_they_refuse() -> anyhow::Result<()> {
    let buffer = "#[o|]#ne\ntwo\nthree\n";
    for (keys, message) in [
        ("zd", "E490: No fold found"),
        ("zD", "E490: No fold found"),
        ("Vjzd", "E490: No fold found"),
        (":fold x<ret>", "E488: Trailing characters: x"),
        (":fold!<ret>", "E477: No ! allowed"),
        (":9fold<ret>", "E16: Invalid range"),
        // `zf` gives up as soon as it is typed: a key after it would be a
        // command of its own
        (
            ":set foldmethod=indent<ret>zf",
            "E350: Cannot create fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>zF",
            "E350: Cannot create fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>:fold<ret>",
            "E350: Cannot create fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>zd",
            "E351: Cannot delete fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>zD",
            "E351: Cannot delete fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>zE",
            "E352: Cannot erase folds with current 'foldmethod'",
        ),
    ] {
        let mut app = AppBuilder::new().with_input_text(buffer).build()?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                let (status, _) = app.editor.get_status().expect("a message");
                assert_eq!(status, message, "{keys}");
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_commands_that_open_and_close_folds_say_what_they_refuse() -> anyhow::Result<()> {
    let buffer = "#[o|]#ne\ntwo\nthree\n";
    for (keys, message) in [
        ("zo", "E490: No fold found"),
        ("zO", "E490: No fold found"),
        ("zc", "E490: No fold found"),
        ("zC", "E490: No fold found"),
        ("za", "E490: No fold found"),
        ("zA", "E490: No fold found"),
        ("Vjzo", "E490: No fold found"),
        ("VjzC", "E490: No fold found"),
        (":foldopen<ret>", "E490: No fold found"),
        (":%foldclose!<ret>", "E490: No fold found"),
        (":2,3fold<ret>:1foldopen<ret>", "E490: No fold found"),
        (":foldopen x<ret>", "E488: Trailing characters: x"),
        (":9foldclose<ret>", "E16: Invalid range"),
        (":folddoopen<ret>", "E471: Argument required"),
        (":folddoclosed<ret>", "E471: Argument required"),
        (":folddoopen! d<ret>", "E477: No ! allowed"),
        (":folddoopen xyz<ret>", "E492: Not an editor command: xyz"),
        (
            ":set foldmethod=indent<ret>zf",
            "E350: Cannot create fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>Vjzf",
            "E350: Cannot create fold with current 'foldmethod'",
        ),
        (
            ":set foldmethod=indent<ret>Vjzd",
            "E351: Cannot delete fold with current 'foldmethod'",
        ),
    ] {
        let mut app = AppBuilder::new().with_input_text(buffer).build()?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                let (status, _) = app.editor.get_status().expect("a message");
                assert_eq!(status, message, "{keys}");
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_folds_of_the_indent_are_drawn_as_they_are_opened_and_closed() -> anyhow::Result<()> {
    let buffer = "#[o|]#ne\n  two\n    three\n  four\nfive\n";
    let drawn = |keys: &'static str| async move {
        let screen = screen_after(buffer, keys, 5).await?;
        anyhow::Ok(screen.iter().map(|row| numbered(row)).collect::<Vec<_>>())
    };
    let folded = |row: &str, start: &str, end: &str| row.starts_with(start) && row.ends_with(end);

    // the lines with an indent are one fold, closed as `foldlevel` 0 says
    let rows = drawn(":set sw=2 fdm=indent<ret>").await?;
    assert_eq!(rows[0], "1 one");
    assert!(folded(&rows[1], "2 +--  3 lines:", "two"), "{rows:?}");
    assert_eq!(rows[2], "5 five");
    // opened, the fold in it is still closed: it is a fold of one line,
    // which `foldminlines` 1 displays open
    assert_eq!(
        drawn(":set sw=2 fdm=indent<ret>jzo").await?,
        ["1 one", "2 two", "3 three", "4 four", "5 five"]
    );
    // every fold open, and closed again at the cursor
    assert_eq!(
        drawn(":set sw=2 fdm=indent<ret>zR").await?,
        ["1 one", "2 two", "3 three", "4 four", "5 five"]
    );
    let rows = drawn(":set sw=2 fdm=indent<ret>zRjzc").await?;
    assert!(folded(&rows[1], "2 +--  3 lines:", "two"), "{rows:?}");
    // a line that loses its indent leaves the fold
    let rows = drawn(":set sw=2 fdm=indent<ret>zR3j<lt><lt>zM").await?;
    assert!(folded(&rows[1], "2 +--  2 lines:", "two"), "{rows:?}");
    assert_eq!(rows[2..4], ["4 four", "5 five"]);
    // with `foldclose=all` a fold closes when the cursor leaves it
    let rows = drawn(":set sw=2 fdm=indent fcl=all<ret>jzogg").await?;
    assert!(folded(&rows[1], "2 +--  3 lines:", "two"), "{rows:?}");
    Ok(())
}

/// Excluded by the spec ("Excluded: `expr`, `marker`, `syntax`, `diff`,
/// user `foldexpr`/`foldtext`, `foldcolumn`, tree-sitter folds"): the fold
/// methods other than `manual` and `indent` are no values of `foldmethod`,
/// and the options of the others are no options. With no diff mode there
/// are no folds of unchanged lines, so no fold key has a diff-mode form.
#[tokio::test(flavor = "multi_thread")]
async fn the_fold_methods_and_options_outside_the_spec_are_refused() -> anyhow::Result<()> {
    let buffer = "#[o|]#ne\n  two\nthree\n";
    for (keys, message) in [
        (
            ":set foldmethod=expr<ret>",
            "E474: Invalid argument: foldmethod=expr",
        ),
        (
            ":set foldmethod=marker<ret>",
            "E474: Invalid argument: foldmethod=marker",
        ),
        (
            ":set foldmethod=syntax<ret>",
            "E474: Invalid argument: foldmethod=syntax",
        ),
        (
            ":set foldmethod=diff<ret>",
            "E474: Invalid argument: foldmethod=diff",
        ),
        (":set foldcolumn<ret>", "E518: Unknown option: foldcolumn"),
        (":set foldtext<ret>", "E518: Unknown option: foldtext"),
        (":set foldexpr<ret>", "E518: Unknown option: foldexpr"),
        (":set foldmarker<ret>", "E518: Unknown option: foldmarker"),
        // the method stays what it was
        (
            ":set foldmethod=marker<ret>:set foldmethod?<ret>",
            "  foldmethod=manual",
        ),
    ] {
        let mut app = AppBuilder::new().with_input_text(buffer).build()?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                let (status, _) = app.editor.get_status().expect("a message");
                assert_eq!(status, message, "{keys}");
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

/// `foldopen`: the fold the cursor comes into opens after the commands
/// the option names, and is drawn open.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_fold_opens_as_foldopen_says_and_is_drawn_open() -> anyhow::Result<()> {
    let buffer = "#[o|]#ne\ntwo\nthree\nfour\nfive\n";
    // `j` comes into the fold and leaves it closed
    let rows = screen_after(buffer, ":2,4fold<ret>j", 3).await?;
    let rows: Vec<String> = rows.iter().map(|row| numbered(row)).collect();
    assert_eq!(rows, ["1 one", "2 +--  3 lines: two", "5 five"]);
    // `l` is a horizontal movement: it opens the fold
    let rows = screen_after(buffer, ":2,4fold<ret>jl", 5).await?;
    let rows: Vec<String> = rows.iter().map(|row| numbered(row)).collect();
    assert_eq!(rows, ["1 one", "2 two", "3 three", "4 four", "5 five"]);
    // not where `foldopen` does not say so
    let rows = screen_after(buffer, ":set foldopen=<ret>:2,4fold<ret>jl", 3).await?;
    let rows: Vec<String> = rows.iter().map(|row| numbered(row)).collect();
    assert_eq!(rows, ["1 one", "2 +--  3 lines: two", "5 five"]);
    Ok(())
}
