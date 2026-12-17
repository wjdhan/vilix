//! Hand-written tests of family `ex` (ticket 20): the Ex line: ranges and line commands.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

const TEXT: &str = "#[o|]#ne\ntwo\nthree\nfour\nfive\n";

fn app() -> anyhow::Result<Application> {
    AppBuilder::new().with_input_text(TEXT).build()
}

/// Types each key sequence in a buffer of five lines and compares the
/// message it leaves with the one expected.
async fn messages(cases: &[(&str, &str)]) -> anyhow::Result<()> {
    for (keys, message) in cases {
        let check = |app: &Application| {
            let status = app
                .editor
                .get_status()
                .map(|(status, _)| status.to_string());
            assert_eq!(status.as_deref().unwrap_or(""), *message, "{keys}");
        };
        test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_command_name_is_e492() -> anyhow::Result<()> {
    messages(&[
        (":foo bar<ret>", "E492: Not an editor command: foo bar"),
        (":1,2foo<ret>", "E492: Not an editor command: 1,2foo"),
        (
            ":substitutee<ret>",
            "E492: Not an editor command: substitutee",
        ),
        (":Set<ret>", "E492: Not an editor command: Set"),
        (":marka<ret>", "E492: Not an editor command: marka"),
        (":<gt><ret>:\\ x<ret>", "E492: Not an editor command: \\ x"),
        // the commands after the one that fails do not run
        (":foo|<gt><ret>", "E492: Not an editor command: foo"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_address_says_what_is_wrong_with_it() -> anyhow::Result<()> {
    messages(&[
        (":9<gt><ret>", "E16: Invalid range"),
        (":2,6<gt><ret>", "E16: Invalid range"),
        (":-2<gt><ret>", "E16: Invalid range"),
        (":-9<ret>", "E16: Invalid range"),
        (":3;+9<gt><ret>", "E16: Invalid range"),
        (":'q<gt><ret>", "E20: Mark not set"),
        (":'<lt>,'<gt><gt><ret>", "E20: Mark not set"),
        (":*<gt><ret>", "E20: Mark not set"),
        (":/zzz/<gt><ret>", "E486: Pattern not found: zzz"),
        (":?zzz?<ret>", "E486: Pattern not found: zzz"),
        (
            ":set nowrapscan<ret>:/one/<gt><ret>",
            "E385: Search hit BOTTOM without match for: one",
        ),
        (
            ":set nowrapscan<ret>:?five?<gt><ret>",
            "E384: Search hit TOP without match for: five",
        ),
        (":\\/<gt><ret>", "E35: No previous regular expression"),
        (":\\?<gt><ret>", "E35: No previous regular expression"),
        (
            ":\\&<gt><ret>",
            "E33: No previous substitute regular expression",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_refuses_what_it_does_not_take() -> anyhow::Result<()> {
    messages(&[
        (":1,2pwd<ret>", "E481: No range allowed"),
        (":2undo<ret>", "E481: No range allowed"),
        (":%character-info<ret>", "E481: No range allowed"),
        (":pwd!<ret>", "E477: No ! allowed"),
        (":mark! a<ret>", "E477: No ! allowed"),
        (":<gt>x<ret>", "E488: Trailing characters: x"),
        (":<gt>0<ret>", "E939: Positive count required"),
        (
            ":set nomodifiable<ret>:<gt><ret>",
            "E21: Cannot make changes, 'modifiable' is off",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backwards_range_asks_on_the_command_line_and_is_an_error_elsewhere() -> anyhow::Result<()>
{
    messages(&[
        (":4,2<gt><ret>", "Backwards range given, OK to swap (y/n)?"),
        // a key that is no answer leaves the question
        (":4,2<gt><ret>x", "Backwards range given, OK to swap (y/n)?"),
        (":4,2<gt><ret>n", ""),
        (":4,2<gt><ret><esc>", ""),
        (":4,2<gt>|foo<ret>y", "E492: Not an editor command: foo"),
    ])
    .await?;

    // a mapping does not ask
    let mut config = helpers::test_config();
    let source = "[nnoremap]\nQ = '<Cmd>4,2><CR>'".to_owned();
    let loaded = Config::load(
        Ok(&source),
        Err(helix_term::config::ConfigLoadError::default()),
    )
    .map_err(|err| anyhow::anyhow!("{err}"))?;
    config.editor.mappings = loaded.editor.mappings;
    let mut app = AppBuilder::new()
        .with_config(config)
        .with_input_text(TEXT)
        .build()?;
    let check = |app: &Application| {
        assert_eq!(
            app.editor.get_status().unwrap().0.as_ref(),
            "E493: Backwards range given"
        );
        assert_eq!(
            app.editor.documents().next().unwrap().text().line(1),
            "two\n"
        );
    };
    test_key_sequence(&mut app, Some("Q"), Some(&check), false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_range_before_a_bar_prints_its_last_line() -> anyhow::Result<()> {
    messages(&[
        (":2|<ret>", "two"),
        (":2,4|<ret>", "four"),
        (":|<ret>", "one"),
        (":3|2<ret>", ""),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn helix_commands_are_called_by_their_names() -> anyhow::Result<()> {
    let line_of = |app: &Application| helix_term::vim::marks::cursor_pos(&app.editor).0;
    test_key_sequences(
        &mut app()?,
        vec![
            (
                Some(":goto 3<ret>"),
                Some(&|app| assert_eq!(line_of(app), 2)),
            ),
            (
                Some(":character-info<ret>"),
                Some(&|app| assert!(app.editor.get_status().unwrap().0.contains("U+0074"))),
            ),
            (
                Some(":char<ret>"),
                Some(&|app| assert!(app.editor.get_status().unwrap().0.contains("U+0074"))),
            ),
            (
                Some(":hsplit-new<ret>"),
                Some(&|app| assert_eq!(app.editor.tree.len(), 2)),
            ),
            (
                Some(":buffer-close!<ret>"),
                Some(&|app| assert_eq!(app.editor.documents().count(), 1)),
            ),
            (
                Some(":set-option mouse false|goto 5<ret>"),
                Some(&|app| {
                    assert!(!app.editor.config().mouse);
                    assert_eq!(line_of(app), 4);
                }),
            ),
            (
                Some(":bc!<ret>"),
                Some(&|app| assert_eq!(app.editor.tree.len(), 1)),
            ),
        ],
        false,
    )
    .await
}

/// Every name and alias of a command inherited from Helix that vim's
/// command names take: the typed name, the command of Helix, and the
/// command of vim that the name runs instead (empty while that is not
/// built: the name is `E492` then).
const COLLISIONS: &[(&str, &str, &str)] = &[
    // `:g[lobal]`; the command of Helix stays `:goto`
    ("g", "goto", "global"),
    // `|` separates commands; the command of Helix stays `:pipe`
    ("|", "pipe", ""),
    // `:m[ove]`; the command of Helix stays `:mv`
    ("move", "move", "m"),
    ("move!", "move!", ""),
];

#[tokio::test(flavor = "multi_thread")]
async fn where_a_name_collides_the_command_of_vim_wins() -> anyhow::Result<()> {
    assert_eq!(helix_term::vim::ex::names::collisions(), COLLISIONS);
    messages(&[
        (
            ":g 3<ret>",
            "E146: Regular expressions can't be delimited by letters",
        ),
        (":| cat<ret>", "E492: Not an editor command: cat"),
        (":move x<ret>", "E16: Invalid range"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bar_is_part_of_a_shell_command_and_of_an_escaped_argument() -> anyhow::Result<()> {
    if cfg!(windows) {
        return Ok(());
    }
    test_key_sequences(
        &mut app()?,
        vec![
            (
                Some(":!printf a | tr a b<ret>"),
                Some(&|app| helpers::assert_status_not_error(&app.editor)),
            ),
            (
                Some(":sh printf a | tr a b<ret>"),
                Some(&|app| helpers::assert_status_not_error(&app.editor)),
            ),
            // `\|` is a `|` of the argument: `Q` is mapped to `3|`
            (
                Some(":nnoremap Q 3\\||2<ret>Q"),
                Some(&|app| {
                    assert_eq!(helix_term::vim::marks::cursor_pos(&app.editor), (1, 2));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_command_says_what_it_refuses() -> anyhow::Result<()> {
    messages(&[
        (":d x y<ret>", "E488: Trailing characters: y"),
        (":d a b<ret>", "E488: Trailing characters: b"),
        (":d :<ret>", "E488: Trailing characters: :"),
        (":d 0<ret>", "E939: Positive count required"),
        (":d!<ret>", "E477: No ! allowed"),
        (":8d<ret>", "E16: Invalid range"),
        (":y 0<ret>", "E939: Positive count required"),
        (":y :<ret>", "E488: Trailing characters: :"),
        (":2,9y<ret>", "E16: Invalid range"),
        (":pu<ret>", "E353: Nothing in register \""),
        (":pu!<ret>", "E353: Nothing in register \""),
        (":pu z<ret>", "E353: Nothing in register z"),
        (":pu a b<ret>", "E488: Trailing characters: b"),
        (":pu ?<ret>", "E488: Trailing characters: ?"),
        (":m<ret>", "E16: Invalid range"),
        (":m x<ret>", "E16: Invalid range"),
        (":m 9<ret>", "E16: Invalid range"),
        (
            ":2,4m 3<ret>",
            "E134: Cannot move a range of lines into itself",
        ),
        (":m! 0<ret>", "E477: No ! allowed"),
        (":t<ret>", "E16: Invalid range"),
        (":co 9<ret>", "E16: Invalid range"),
        (":t! 0<ret>", "E477: No ! allowed"),
        (":j x<ret>", "E488: Trailing characters: x"),
        (":j 0<ret>", "E939: Positive count required"),
        (":k<ret>", "E471: Argument required"),
        (":mark<ret>", "E471: Argument required"),
        (":k \"<ret>", "E471: Argument required"),
        (":k ab<ret>", "E488: Trailing characters: ab"),
        (":=!<ret>", "E477: No ! allowed"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_command_changes_nothing_where_modifiable_is_off() -> anyhow::Result<()> {
    const E21: &str = "E21: Cannot make changes, 'modifiable' is off";
    messages(&[
        (":set noma<ret>:d<ret>", E21),
        (":set noma<ret>:2,4d a<ret>", E21),
        ("yy:set noma<ret>:pu<ret>", E21),
        ("yy:set noma<ret>:pu!<ret>", E21),
        (":set noma<ret>:m 0<ret>", E21),
        (":set noma<ret>:t .<ret>", E21),
        (":set noma<ret>:co 0<ret>", E21),
        (":set noma<ret>:j<ret>", E21),
        (":set noma<ret>:j!<ret>", E21),
        (":set noma<ret>:<gt><ret>", E21),
        (":set noma<ret>:<lt><ret>", E21),
        // what changes no text is done
        (":set noma<ret>:y<ret>", ""),
        (":set noma<ret>:ka<ret>", ""),
        (":set noma<ret>:=<ret>", "5"),
        (":set noma<ret>:3<ret>", ""),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn equals_says_the_number_of_a_line() -> anyhow::Result<()> {
    messages(&[
        // the last line of the buffer, without a range
        (":=<ret>", "5"),
        (":.=<ret>", "1"),
        (":2=<ret>", "2"),
        (":2,4=<ret>", "4"),
        (":%=<ret>", "5"),
        (":$=<ret>", "5"),
        (":0=<ret>", "1"),
    ])
    .await
}

/// Item 5 of ticket 93. Neovim reads what follows `:=` as an expression of
/// Lua (`:=l` prints `nil`, `:=3` prints `3`), which vilix does not have
/// (t93-01/A2): the text is refused, with and without a range.
#[tokio::test(flavor = "multi_thread")]
async fn equals_refuses_text_after_it_as_lua() -> anyhow::Result<()> {
    const LUA: &str = "E15: Invalid expression: text after := is Lua, which vilix does not have";
    messages(&[
        (":=l<ret>", LUA),
        (":=#<ret>", LUA),
        (":=p<ret>", LUA),
        (":=3<ret>", LUA),
        (":= l<ret>", LUA),
        (":2=l<ret>", LUA),
        (":2,4=x<ret>", LUA),
        // without text the number of the line is said as before
        (":2=<ret>", "2"),
        (":2=|3=<ret>", "3"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn sort_a_filter_read_and_retab_say_what_they_refuse() -> anyhow::Result<()> {
    messages(&[
        (":sort z<ret>", "E474: Invalid argument"),
        (":sort nx<ret>", "E474: Invalid argument"),
        (":sort /o<ret>", "E682: Invalid search pattern or delimiter"),
        (":sort 2<ret>", "E682: Invalid search pattern or delimiter"),
        (":sort //<ret>", "E35: No previous regular expression"),
        (":2,9sort<ret>", "E16: Invalid range"),
        (":retab x<ret>", "E475: Invalid argument: x"),
        (":retab 4 5<ret>", "E475: Invalid argument: 4 5"),
        (":retab 10000<ret>", "E475: Invalid argument: 10000"),
        (":retab -1<ret>", "E487: Argument must be positive"),
        (":9retab<ret>", "E16: Invalid range"),
        (":!!<ret>", "E34: No previous command"),
        (":.!!<ret>", "E34: No previous command"),
        (":r !!<ret>", "E34: No previous command"),
        (":9!cat<ret>", "E16: Invalid range"),
        (
            ":!echo %<ret>",
            "E499: Empty file name for '%' or '#', only works with \":p:h\"",
        ),
        (":r<ret>", "E32: No file name"),
        (
            ":r no-such-file-of-vilix<ret>",
            "E484: Can't open file no-such-file-of-vilix",
        ),
        (":9r !true<ret>", "E16: Invalid range"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn sort_a_filter_read_and_retab_change_nothing_where_modifiable_is_off() -> anyhow::Result<()>
{
    const E21: &str = "E21: Cannot make changes, 'modifiable' is off";
    let file = tempfile::NamedTempFile::new()?;
    std::fs::write(file.path(), "read\n")?;
    let read = format!(":set noma<ret>:r {}<ret>", file.path().display());
    for keys in [
        ":set noma<ret>:sort!<ret>",
        ":set noma<ret>:2,4sort<ret>",
        ":set noma<ret>:%!tr a-z A-Z<ret>",
        ":set noma<ret>!!tr a-z A-Z<ret>",
        ":set noma<ret>:r !echo x<ret>",
        ":set noma<ret>:0r !echo x<ret>",
        read.as_str(),
        ":set noma<ret>:retab 4<ret>",
        ":set noma<ret>:retab!<ret>",
    ] {
        let check = |app: &Application| {
            assert_eq!(app.editor.get_status().unwrap().0.as_ref(), E21, "{keys}");
            let text = app.editor.documents().next().unwrap().text().to_string();
            assert_eq!(text, "one\ntwo\nthree\nfour\nfive\n", "{keys}");
        };
        test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await?;
    }
    // a shell command that changes no text runs
    messages(&[(":set noma<ret>:!echo ran<ret>", "ran")]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn read_puts_the_lines_of_a_file_below_the_line() -> anyhow::Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    std::fs::write(file.path(), "  a\nb\n")?;
    let empty = tempfile::NamedTempFile::new()?;
    let path = file.path().display().to_string();
    // the keys, the text, and line and column of the cursor from 0: the
    // first character that is no blank of the first of the lines
    let cases = [
        (
            format!(":r {path}<ret>"),
            "one\n  a\nb\ntwo\nthree\nfour\nfive\n",
            (1, 2),
        ),
        (
            format!(":read {path}<ret>"),
            "one\n  a\nb\ntwo\nthree\nfour\nfive\n",
            (1, 2),
        ),
        (
            format!(":0r {path}<ret>"),
            "  a\nb\none\ntwo\nthree\nfour\nfive\n",
            (0, 2),
        ),
        (
            format!(":$r {path}<ret>"),
            "one\ntwo\nthree\nfour\nfive\n  a\nb\n",
            (5, 2),
        ),
        (
            format!(":2,3r {path}<ret>"),
            "one\ntwo\nthree\n  a\nb\nfour\nfive\n",
            (3, 2),
        ),
        // an undo takes the lines away again
        (
            format!(":3r {path}<ret>u"),
            "one\ntwo\nthree\nfour\nfive\n",
            (2, 0),
        ),
        // a file of nothing: the cursor goes to the line below
        (
            format!(":2r {}<ret>", empty.path().display()),
            "one\ntwo\nthree\nfour\nfive\n",
            (2, 0),
        ),
    ];
    for (keys, text, cursor) in &cases {
        let check = |app: &Application| {
            helpers::assert_status_not_error(&app.editor);
            let actual = app.editor.documents().next().unwrap().text().to_string();
            assert_eq!(&actual, text, "{keys}");
            assert_eq!(
                helix_term::vim::marks::cursor_pos(&app.editor),
                *cursor,
                "{keys}"
            );
        };
        test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_command_says_what_it_wrote_and_how_it_ended() -> anyhow::Result<()> {
    if cfg!(windows) {
        return Ok(());
    }
    messages(&[
        (":!echo hi<ret>", "hi"),
        (":!false<ret>", "shell returned 1"),
        (":!true<ret>", ""),
        // `!` is the command run last, and after a backslash itself
        (":!echo a<ret>:!!<ret>", "a"),
        (":!echo a<ret>:!! b<ret>", "ab"),
        (":!echo a<ret>:!echo \\!<ret>", "!"),
        (":!echo \\%<ret>", "%"),
        // a `|` is the shell's
        (":!echo a | tr a b<ret>", "b"),
        (":.!false<ret>", "shell returned 1"),
        (":2,4!cat<ret>", "3 lines filtered"),
    ])
    .await?;
    // what was written in more lines than one is shown in a box
    let check = |app: &Application| {
        let info = app.editor.autoinfo.as_ref().expect("the output is shown");
        let lines: Vec<&str> = info.text.lines().map(str::trim_end).collect();
        assert_eq!(lines, ["a", "b"]);
    };
    test_key_sequence(
        &mut app()?,
        Some(":!echo a; echo b<ret>"),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_register_of_the_command_line_holds_the_last_ex_line() -> anyhow::Result<()> {
    let colon = |app: &Application| {
        app.editor
            .registers
            .content(Some(':'), &app.editor)
            .map(|content| content.lines().join("\n"))
    };
    test_key_sequences(
        &mut app()?,
        vec![
            (
                Some(":2,3!cat<ret>"),
                Some(&|app| assert_eq!(colon(app).as_deref(), Some("2,3!cat"))),
            ),
            (
                Some(":sort! i|2<ret>"),
                Some(&|app| assert_eq!(colon(app).as_deref(), Some("sort! i|2"))),
            ),
            // a line that fails is the last line all the same
            (
                Some(":retab x<ret>"),
                Some(&|app| assert_eq!(colon(app).as_deref(), Some("retab x"))),
            ),
            // and it is what `<C-r>:` puts on the next one
            (
                Some(":1<ret>:<C-r>:<ret>"),
                Some(&|app| assert_eq!(colon(app).as_deref(), Some("1"))),
            ),
        ],
        false,
    )
    .await
}

/// The lines of the box of command output, or the one line of the status
/// line.
fn shown(app: &Application) -> Vec<String> {
    match app.editor.autoinfo.as_ref() {
        Some(info) => info
            .text
            .lines()
            .map(|line| line.trim_end().to_string())
            .collect(),
        None => app
            .editor
            .get_status()
            .map(|(status, _)| status.to_string())
            .into_iter()
            .collect(),
    }
}

/// Item 8 of ticket 93. What `:!{cmd}` writes to its standard error is
/// shown among what it writes to its standard output, in the order
/// written, as the Oracle shows it (`:!echo a; echo b <gt>&2; echo c` prints
/// `a`, `b`, `c` in Neovim 0.11.5). The box is vilix's own (t93-01/A3).
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_command_shows_its_errors_among_its_output() -> anyhow::Result<()> {
    for (keys, lines) in [
        (":!echo a; echo b <gt>&2; echo c<ret>", vec!["a", "b", "c"]),
        (":!echo b <gt>&2; echo c<ret>", vec!["b", "c"]),
        (":!echo b <gt>&2<ret>", vec!["b"]),
        (
            ":!echo a; echo b <gt>&2; exit 3<ret>",
            vec!["a", "b", "shell returned 3"],
        ),
    ] {
        let check = |app: &Application| assert_eq!(shown(app), lines, "{keys}");
        test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await?;
    }
    Ok(())
}

/// Item 4 of ticket 93. `:[range]w !{cmd}` gives the lines to the command
/// and shows what it writes; the buffer and its file stay as they are.
/// `:w!{cmd}` is `:w!` of a file. Each output is what Neovim 0.11.5 prints.
#[tokio::test(flavor = "multi_thread")]
async fn write_gives_the_lines_to_a_shell_command() -> anyhow::Result<()> {
    for (keys, lines) in [
        (":w !cat<ret>", vec!["one", "two", "three", "four", "five"]),
        (":2,3w !cat<ret>", vec!["two", "three"]),
        (":3w !tr a-z A-Z<ret>", vec!["THREE"]),
        (
            ":w  !  cat<ret>",
            vec!["one", "two", "three", "four", "five"],
        ),
        (":%w !grep -c e<ret>", vec!["3"]),
        (
            ":2w !cat; echo x <gt>&2; exit 2<ret>",
            vec!["two", "x", "shell returned 2"],
        ),
        (":w !cat|echo b<ret>", vec!["b"]),
        (":!echo hi<ret>:w !!<ret>", vec!["hi"]),
        (":w !echo \\%<ret>", vec!["%"]),
        (
            ":w !echo %<ret>",
            vec!["E499: Empty file name for '%' or '#', only works with \":p:h\""],
        ),
        (":w !<ret>", vec![]),
    ] {
        let check = |app: &Application| {
            assert_eq!(shown(app), lines, "{keys}");
            let doc = helix_view::doc!(app.editor);
            assert_eq!(doc.text().to_string(), "one\ntwo\nthree\nfour\nfive\n");
            assert!(doc.path().is_none(), "{keys}");
        };
        test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await?;
    }
    // a `!` right after the name writes a file all the same
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("cat");
    let keys = format!(":2w!{}<ret>", file.display());
    test_key_sequence(&mut app()?, Some(&keys), None, false).await?;
    assert_eq!(std::fs::read_to_string(&file)?, "two\n");
    Ok(())
}

/// Item 3 of ticket 93 (t93-01/A1). The modifiers `:p`, `:~` and `:.` after
/// `%` give paths of the machine, so no Golden holds them: the full path,
/// the path from the home directory and the one from the current directory.
/// A name that is not below the directory stays as it is, as in the Oracle.
#[tokio::test(flavor = "multi_thread")]
async fn the_modifiers_of_a_file_name_that_give_paths_of_the_machine() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let dir = helix_stdx::path::canonicalize(dir.path());
    let file = dir.join("zz.tar.gz");
    let cwd = helix_stdx::env::current_working_dir();
    let lines = |app: &Application| -> Vec<String> {
        let text = helix_view::doc!(app.editor).text().to_string();
        text.lines().skip(1).map(str::to_string).collect()
    };
    // a file that is neither below the current directory nor below home
    let keys = format!(
        ":e {}<ret>:r !echo %:p<ret>:r !echo %:p:h<ret>:r !echo %:.<ret>:r !echo %:p:t:r<ret>:r !echo %:~:p<ret>",
        file.display()
    );
    let check = |app: &Application| {
        let full = file.display().to_string();
        assert_eq!(
            lines(app),
            [
                full.clone(),
                dir.display().to_string(),
                full.clone(),
                "zz.tar".to_string(),
                format!(
                    "{}:p",
                    if dir.starts_with(helix_stdx::path::home_dir().unwrap()) {
                        // not on a machine whose temporary directory is at home
                        return;
                    } else {
                        full
                    }
                ),
            ]
        );
    };
    test_key_sequence(&mut app()?, Some(&keys), Some(&check), false).await?;
    // a file below the current directory
    let keys = ":e zzd/zzrel<ret>:r !echo %:p<ret>:r !echo %:p:.<ret>:r !echo %:p:h:t<ret>";
    let check = |app: &Application| {
        assert_eq!(
            lines(app),
            [
                cwd.join("zzd/zzrel").display().to_string(),
                "zzd/zzrel".to_string(),
                "zzd".to_string(),
            ]
        );
    };
    test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await?;
    // a file below home: the shell reads `~` as the editor wrote it
    let keys = ":e ~/zz-vilix-t93/f.x<ret>:r !echo %:~<ret>:r !echo ~/zz-vilix-t93/f.x<ret>:r !echo %:~:t<ret>";
    let check = |app: &Application| {
        let lines = lines(app);
        assert_eq!(lines[0], lines[1]);
        assert_eq!(lines[2], "f.x");
    };
    test_key_sequence(&mut app()?, Some(keys), Some(&check), false).await
}
