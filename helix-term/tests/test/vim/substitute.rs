//! Hand-written tests of family `substitute` (ticket 22): `:s`, `:g` and their relatives.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

const TEXT: &str = "#[o|]#ne two one\nthree One one\nfour\n";

/// Types each key sequence in a buffer of three lines and compares the
/// message it leaves, and the text, with the ones expected.
async fn messages(cases: &[(&str, &str, &str)]) -> anyhow::Result<()> {
    for (keys, message, text) in cases {
        let check = |app: &Application| {
            let status = app
                .editor
                .get_status()
                .map(|(status, _)| status.to_string());
            assert_eq!(status.as_deref().unwrap_or(""), *message, "{keys}");
            let doc = helix_view::doc!(app.editor);
            assert_eq!(doc.text().to_string(), *text, "{keys}");
        };
        let mut app = AppBuilder::new().with_input_text(TEXT).build()?;
        test_key_sequence(&mut app, Some(keys), Some(&check), false).await?;
    }
    Ok(())
}

const SAME: &str = "one two one\nthree One one\nfour\n";

#[tokio::test(flavor = "multi_thread")]
async fn substitute_says_what_it_did_not_find_unless_e_is_given() -> anyhow::Result<()> {
    messages(&[
        (":s/zzz/X/<ret>", "E486: Pattern not found: zzz", SAME),
        (":%s/zzz/X/g<ret>", "E486: Pattern not found: zzz", SAME),
        (":s/zzz/X/e<ret>", "", SAME),
        (":%s/zzz/X/ge<ret>", "", SAME),
        (":s/zzz/X/n<ret>", "E486: Pattern not found: zzz", SAME),
        (":s/zzz/X/ne<ret>", "", SAME),
        // the commands after it do not run, and with `e` they do
        (
            ":s/zzz/X/|s/one/Y/<ret>",
            "E486: Pattern not found: zzz",
            SAME,
        ),
        (
            ":s/zzz/X/e|s/one/Y/<ret>",
            "",
            "Y two one\nthree One one\nfour\n",
        ),
        (
            ":s/one/X/<ret>:3&&<ret>",
            "E486: Pattern not found: one",
            "X two one\nthree One one\nfour\n",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn substitute_with_n_says_the_number_of_matches_and_changes_nothing() -> anyhow::Result<()> {
    messages(&[
        (":s/one/X/n<ret>", "1 match on 1 line", SAME),
        (":s/one/X/gn<ret>", "2 matches on 1 line", SAME),
        (":%s/one/X/gn<ret>", "3 matches on 2 lines", SAME),
        (":%s/one//n<ret>", "2 matches on 2 lines", SAME),
        (":%s/one/X/gin<ret>", "4 matches on 2 lines", SAME),
        // where `modifiable` is off as well
        (
            ":set noma<ret>:%s/one/X/gn<ret>",
            "3 matches on 2 lines",
            SAME,
        ),
        (":s/one/X/gn<ret>j:&&<ret>", "1 match on 1 line", SAME),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn substitute_says_how_many_substitutions_it_made_above_two() -> anyhow::Result<()> {
    messages(&[
        (":s/one/X/g<ret>", "", "X two X\nthree One one\nfour\n"),
        (
            ":%s/one/X/g<ret>",
            "3 substitutions on 2 lines",
            "X two X\nthree One X\nfour\n",
        ),
        (
            ":%s/o/0/g<ret>",
            "5 substitutions on 3 lines",
            "0ne tw0 0ne\nthree One 0ne\nf0ur\n",
        ),
        (
            ":s/[a-z]/x/g<ret>",
            "9 substitutions on 1 line",
            "xxx xxx xxx\nthree One one\nfour\n",
        ),
        // `p`, `#` and `l` show the line of the last substitution
        (
            ":%s/one/X/gp<ret>",
            "three One X",
            "X two X\nthree One X\nfour\n",
        ),
        (
            ":%s/one/X/g#<ret>",
            "  2 three One X",
            "X two X\nthree One X\nfour\n",
        ),
        // `l` shows it as `:list` does, with no `$` under the `listchars`
        // of the Oracle
        (
            ":s/one/X/l<ret>",
            "X two one",
            "X two one\nthree One one\nfour\n",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn substitute_says_what_is_wrong_with_its_arguments() -> anyhow::Result<()> {
    messages(&[
        (
            ":s x<ret>",
            "E146: Regular expressions can't be delimited by letters",
            SAME,
        ),
        (
            ":s\\one\\X\\<ret>",
            "E10: \\ should be followed by /, ? or &",
            SAME,
        ),
        (":s/one/X/x<ret>", "E488: Trailing characters: x", SAME),
        (":s/one/X/ g<ret>", "E488: Trailing characters: g", SAME),
        (":s/one/X/ 0<ret>", "E939: Positive count required", SAME),
        (":sx<ret>", "E492: Not an editor command: sx", SAME),
        // the Oracle's two lines (ticket 90)
        (
            ":s/\\(one/X/<ret>",
            "E54: Unmatched \\(\nE476: Invalid command",
            SAME,
        ),
        (":s/one\\@=/X/<ret>", "unsupported pattern: \\@=", SAME),
        (
            ":s<ret>",
            "E33: No previous substitute regular expression",
            SAME,
        ),
        (
            ":&<ret>",
            "E33: No previous substitute regular expression",
            SAME,
        ),
        (
            ":&&<ret>",
            "E33: No previous substitute regular expression",
            SAME,
        ),
        (
            ":~<ret>",
            "E33: No previous substitute regular expression",
            SAME,
        ),
        ("&", "E33: No previous substitute regular expression", SAME),
        (":s//X/<ret>", "E35: No previous regular expression", SAME),
        ("g&", "E35: No previous regular expression", SAME),
        (":9s/one/X/<ret>", "E16: Invalid range", SAME),
        (
            ":s/one/X/<ret>9&",
            "E16: Invalid range",
            "X two one\nthree One one\nfour\n",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn substitute_refuses_an_expression_as_its_string() -> anyhow::Result<()> {
    // `\=` is Vimscript, which is Excluded
    let refused =
        "E15: Invalid expression: \\= in a substitute string is Vimscript, which vilix does not have";
    messages(&[
        (":s/one/\\=1+1/<ret>", refused, SAME),
        (":%s/one/\\=submatch(0)/g<ret>", refused, SAME),
        // and it is not the last substitute string then
        (
            ":s/one/\\=1+1/<ret>:s<ret>",
            "E33: No previous substitute regular expression",
            SAME,
        ),
        // after a backslash, or later in the string, `\=` is text
        (
            ":s/one/a\\=b/<ret>",
            "",
            "a=b two one\nthree One one\nfour\n",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn substitute_changes_nothing_where_modifiable_is_off() -> anyhow::Result<()> {
    let e21 = "E21: Cannot make changes, 'modifiable' is off";
    messages(&[
        (":set noma<ret>:s/one/X/<ret>", e21, SAME),
        (":set noma<ret>:%s/one/X/g<ret>", e21, SAME),
        // also where the pattern would not be found
        (":set noma<ret>:s/zzz/X/<ret>", e21, SAME),
        (":set noma<ret>:s/zzz/X/e<ret>", e21, SAME),
        (
            ":s/one/X/<ret>:set noma<ret>:&&<ret>",
            e21,
            "X two one\nthree One one\nfour\n",
        ),
        (
            ":s/one/X/<ret>:set noma<ret>&",
            e21,
            "X two one\nthree One one\nfour\n",
        ),
        (
            ":s/one/X/<ret>:set noma<ret>g&",
            e21,
            "X two one\nthree One one\nfour\n",
        ),
        // the pattern is not the last search pattern then
        (
            ":set noma<ret>:s/two/X/<ret>:set ma<ret>:s//Y/<ret>",
            "E35: No previous regular expression",
            SAME,
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_substitute_string_and_flags_are_remembered() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(TEXT).build()?;
    let first = |app: &Application| {
        let last = &app.editor.ex.substitute;
        assert_eq!(
            last.pattern.as_ref().map(|last| last.pattern.as_str()),
            Some("one")
        );
        assert_eq!(
            last.replacement.as_ref().map(|string| string.as_str()),
            Some("[&]")
        );
        assert!(last.flags.all);
        assert_eq!(last.flags.ignore_case, Some(true));
        assert!(!last.flags.confirm && !last.flags.count && !last.flags.quiet);
    };
    // `~` is the string before: the string remembered has it in its place
    let second = |app: &Application| {
        let last = &app.editor.ex.substitute;
        assert_eq!(
            last.replacement.as_ref().map(|string| string.as_str()),
            Some("<[&]>")
        );
        assert!(last.flags.confirm && !last.flags.all);
        assert_eq!(last.flags.ignore_case, None);
        let doc = helix_view::doc!(app.editor);
        assert_eq!(
            doc.text().to_string(),
            "[one] two [one]\n<[three]> One one\nfour\n"
        );
    };
    test_key_sequences(
        &mut app,
        vec![
            (Some(":s/one/[&]~/gi<ret>"), Some(&first)),
            (Some("j:s/three/<lt>~<gt>/c<ret>y"), Some(&second)),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_that_is_none_and_a_percent_are_read_as_vim_reads_them() -> anyhow::Result<()> {
    messages(&[(
        ":s/\\%(one\\) \\(two\\)/\\1/<ret>",
        "",
        "two one\nthree One one\nfour\n",
    )])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_flag_c_asks_about_each_match_and_takes_the_answers() -> anyhow::Result<()> {
    let question = "replace with X (y/n/a/q/l/^E/^Y)?";
    messages(&[
        // it asks, and changes nothing before the answer
        (":s/one/X/c<ret>", question, SAME),
        (":%s/one/X/gc<ret>", question, SAME),
        // `y` makes the substitution and it asks about the next match
        (
            ":%s/one/X/gc<ret>y",
            question,
            "X two one\nthree One one\nfour\n",
        ),
        // `n` does not
        (":%s/one/X/gc<ret>n", question, SAME),
        // a key that is no answer is not taken for one
        (":%s/one/X/gc<ret>z", question, SAME),
        // `CTRL-E` and `CTRL-Y` scroll, and the question stays
        (":%s/one/X/gc<ret><C-e><C-y>", question, SAME),
        // after the last match the question is gone
        (":%s/one/X/gc<ret>yny", "", "X two one\nthree One X\nfour\n"),
        // `a` makes this substitution and all that follow
        (":%s/one/X/gc<ret>na", "", "one two X\nthree One X\nfour\n"),
        // `l` makes this one and no more
        (
            ":%s/one/X/gc<ret>nl",
            "",
            "one two X\nthree One one\nfour\n",
        ),
        // `q` and `<Esc>` make no more
        (
            ":%s/one/X/gc<ret>yq",
            "",
            "X two one\nthree One one\nfour\n",
        ),
        (
            ":%s/one/X/gc<ret>y<esc>",
            "",
            "X two one\nthree One one\nfour\n",
        ),
        // the string of the question is the one that was typed
        (
            ":s/o\\(n\\)e/\\1&/c<ret>",
            "replace with \\1& (y/n/a/q/l/^E/^Y)?",
            SAME,
        ),
        // with `n` the matches are counted and nothing is asked
        (":%s/one/X/gcn<ret>", "3 matches on 2 lines", SAME),
        (":s/zzz/X/c<ret>", "E486: Pattern not found: zzz", SAME),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn global_shows_the_lines_and_says_what_it_did_not_find() -> anyhow::Result<()> {
    messages(&[
        (":g/zzz/d<ret>", "Pattern not found: zzz", SAME),
        (":v/./d<ret>", "Pattern found in every line: .", SAME),
        // one line is shown as a message
        (":g/four/<ret>", "four", SAME),
        (":g/four/p<ret>", "four", SAME),
        (":g/four/#<ret>", "  3 four", SAME),
        (":g/four/l<ret>", "four$", SAME),
        (":v/one/<ret>", "four", SAME),
        (":g<ret>", "E35: No previous regular expression", SAME),
        (":g//d<ret>", "E35: No previous regular expression", SAME),
        (
            ":g\\&d<ret>",
            "E33: No previous substitute regular expression",
            SAME,
        ),
        (
            ":g\\xd<ret>",
            "E10: \\ should be followed by /, ? or &",
            SAME,
        ),
        (
            ":g xonexd<ret>",
            "E146: Regular expressions can't be delimited by letters",
            SAME,
        ),
        // an error of the command ends it at the first line
        (":g/one/foo<ret>", "E492: Not an editor command: foo", SAME),
        (
            ":g/one/1,2g/two/d<ret>",
            "E147: Cannot do :global recursive with a range",
            SAME,
        ),
        // that a substitute finds no match is no error there
        (":g/o/s/four/X/<ret>", "", "one two one\nthree One one\nX\n"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn global_shows_several_lines_in_the_box_of_command_output() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(TEXT).build()?;
    let check = |app: &Application| {
        let info = app.editor.autoinfo.as_ref().expect("the lines are shown");
        let shown: Vec<&str> = info.text.lines().map(str::trim_end).collect();
        assert_eq!(shown, ["one two one", "three One one"]);
        let doc = helix_view::doc!(app.editor);
        assert_eq!(doc.text().to_string(), SAME);
    };
    test_key_sequence(&mut app, Some(":g/one/<ret>"), Some(&check), false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn global_changes_nothing_where_modifiable_is_off() -> anyhow::Result<()> {
    let e21 = "E21: Cannot make changes, 'modifiable' is off";
    messages(&[
        (":set noma<ret>:g/one/d<ret>", e21, SAME),
        (":set noma<ret>:v/one/d<ret>", e21, SAME),
        (":set noma<ret>:g/one/s/one/X/<ret>", e21, SAME),
        (":set noma<ret>:g/one/normal x<ret>", e21, SAME),
        // a command that changes nothing runs
        (":set noma<ret>:g/four/<ret>", "four", SAME),
        (
            ":set noma<ret>:g/zzz/d<ret>",
            "Pattern not found: zzz",
            SAME,
        ),
    ])
    .await
}

/// Item 7 of ticket 93. The flag `l` shows the line as `:list` does under
/// the `listchars` of `nvim --clean`, `tab:> ,trail:-,nbsp:+`. Each message
/// is what Neovim 0.11.5 prints for the command in this buffer.
#[tokio::test(flavor = "multi_thread")]
async fn the_flag_l_shows_the_line_as_list_does() -> anyhow::Result<()> {
    const LISTED: &str = "#[o|]#ne two\n\tthree\tfour \nfive\u{1}six\n  seven\u{a0}eight  \nlast\n";
    for (keys, message) in [
        (":set ts=8<ret>:2s/t/T/l<ret>", ">       Three>  four-"),
        (":2s/t/T/p<ret>", "\tThree\tfour "),
        (":3s/f/F/l<ret>", "Five^Asix"),
        (":4s/s/S/l<ret>", "  Seven+eight--"),
        (":4s/s/S/#l<ret>", "  4   Seven+eight--"),
        (":4s/s/S/pl<ret>", "  Seven+eight--"),
        (":5s/a/A/l<ret>", "lAst"),
    ] {
        let mut app = AppBuilder::new().with_input_text(LISTED).build()?;
        let check = |app: &Application| {
            let status = app
                .editor
                .get_status()
                .map(|(status, _)| status.to_string());
            assert_eq!(status.as_deref().unwrap_or(""), message, "{keys}");
        };
        test_key_sequence(&mut app, Some(keys), Some(&check), false).await?;
    }
    Ok(())
}
