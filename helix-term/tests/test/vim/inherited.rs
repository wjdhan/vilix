//! Hand-written tests of the Inherited motions and edits that no Vim key
//! does (parity ticket 17): sub-words, a character found on a later or an
//! earlier line, the search pattern made a whole word, and a date or a time
//! counted on. The Oracle has no command for them, so there is no Golden to
//! compare them with.

use super::*;
use helix_view::document::Mode;

const NAMES: &str = "fooBarBaz one_two HTTPServer\nnext\n";
const LINES: &str = "one two.x three\n  four five\nsix\n";

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

/// The cursor as line and column, both from 0.
fn cursor(app: &Application) -> (usize, usize) {
    helix_term::vim::marks::cursor_pos(&app.editor)
}

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

fn on(text: &str) -> anyhow::Result<Application> {
    let mut first = text.chars();
    let head = first.next().unwrap();
    AppBuilder::new()
        .with_input_text(&format!("#[{head}|]#{}", first.as_str()))
        .build()
}

/// Types each `keys` in turn and expects the cursor where it says, in
/// Normal mode.
async fn goes(text: &str, steps: &[(&'static str, (usize, usize))]) -> anyhow::Result<()> {
    let checks: Vec<_> = steps
        .iter()
        .map(|&(keys, at)| {
            move |app: &Application| {
                assert_eq!(cursor(app), at, "after {keys}");
                assert_eq!(app.editor.mode, Mode::Normal, "after {keys}");
            }
        })
        .collect();
    let mut app = on(text)?;
    test_key_sequences(
        &mut app,
        steps
            .iter()
            .zip(&checks)
            .map(|((keys, _), check)| (Some(*keys), Some(check as &dyn Fn(&Application))))
            .collect(),
        false,
    )
    .await
}

/// Types each `keys` on a new buffer of `text` and expects the text it
/// says.
async fn leaves(text_before: &str, cases: &[(&'static str, &'static str)]) -> anyhow::Result<()> {
    for &(keys, after) in cases {
        let mut app = on(text_before)?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| assert_eq!(text(app), after, "after {keys}")),
            false,
        )
        .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sub-words
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_cursor_goes_by_sub_words() -> anyhow::Result<()> {
    goes(
        NAMES,
        &[
            // a capital after a small letter begins one, and so does what
            // follows an underscore; capitals in a row are one
            ("\\uw", (0, 3)),
            ("\\uw", (0, 6)),
            ("\\uw", (0, 10)),
            ("\\uw", (0, 14)),
            ("\\uw", (0, 18)),
            ("\\uw", (1, 0)),
            // there is none after the last one
            ("\\uw", (1, 0)),
            ("\\ub", (0, 18)),
            ("\\ub", (0, 14)),
            ("3\\ub", (0, 3)),
            ("\\ub", (0, 0)),
            ("\\ub", (0, 0)),
            // the ends: the underscore is no part of a sub-word
            ("\\ue", (0, 2)),
            ("\\ue", (0, 5)),
            ("2\\ue", (0, 12)),
            ("\\ue", (0, 16)),
            ("\\ue", (0, 27)),
            ("\\ue", (1, 3)),
            ("\\ue", (1, 3)),
            ("\\uge", (0, 27)),
            ("\\uge", (0, 16)),
            ("2\\uge", (0, 8)),
            ("9\\uge", (0, 2)),
            // by name
            (":goto-next-sub-word-start<ret>", (0, 3)),
            (":goto-next-sub-word-end<ret>", (0, 5)),
            (":goto-previous-sub-word-start<ret>", (0, 3)),
            (":goto-previous-sub-word-end<ret>", (0, 2)),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_visual_area_reaches_to_a_sub_word() -> anyhow::Result<()> {
    leaves(
        NAMES,
        &[
            ("\\uwv\\ued", "fooBaz one_two HTTPServer\nnext\n"),
            ("v2\\ued", "Baz one_two HTTPServer\nnext\n"),
            ("$v\\ubd", "fooBarBaz one_two \nnext\n"),
            ("$v2\\uged", "fooBarBaz on\nnext\n"),
            // by name the area is the one the line was typed from
            (
                "\\uwv:goto-next-sub-word-end<ret>d",
                "fooBaz one_two HTTPServer\nnext\n",
            ),
            (
                "$v:goto-previous-sub-word-start<ret>d",
                "fooBarBaz one_two \nnext\n",
            ),
            // in a block the corner goes there
            ("<C-v>j\\ued", "arBaz one_two HTTPServer\n\n"),
        ],
    )
    .await
}

// ---------------------------------------------------------------------------
// A character on another line
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_character_is_found_on_a_later_or_an_earlier_line() -> anyhow::Result<()> {
    goes(
        LINES,
        &[
            ("\\aff", (1, 2)),
            // again, and again the other way
            ("\\a;", (1, 7)),
            ("\\a,", (1, 2)),
            ("\\aFt", (0, 10)),
            ("\\a;", (0, 4)),
            ("\\a,", (0, 10)),
            // a count is the how-manieth one
            ("gg02\\afe", (0, 13)),
            ("2\\a;", (1, 10)),
            // before it, and after it backwards
            ("gg0\\atf", (1, 1)),
            // the one it stands before is passed over
            ("\\a;", (1, 6)),
            ("\\a,", (1, 3)),
            // after the last character of a line is its end: in Normal
            // mode the cursor rests on that character
            ("G\\aTe", (1, 10)),
            // none: nothing moves
            ("\\afq", (1, 10)),
            ("\\aFq", (1, 10)),
            // by name
            ("gg0:find-next-char<ret>x", (0, 8)),
            (":till-next-char<ret>x", (2, 1)),
            (":find-previous-char<ret>t", (0, 10)),
            (":till-previous-char<ret>o", (0, 7)),
            (":repeat-find-char<ret>", (0, 1)),
            (":repeat-find-char-reverse<ret>", (0, 5)),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_visual_area_reaches_to_the_character_found() -> anyhow::Result<()> {
    leaves(
        LINES,
        &[
            ("v\\affd", "our five\nsix\n"),
            ("v\\atfd", "four five\nsix\n"),
            ("Gv\\aFfd", "one two.x three\n  four ix\n"),
            ("Gv\\aTfd", "one two.x three\n  four fix\n"),
            ("v:find-next-char<ret>fd", "our five\nsix\n"),
            // a linewise area stays one: the end went back to the first line
            ("Vj:till-previous-char<ret>td", "  four five\nsix\n"),
            // the end of the line is a character to find
            ("v\\af<ret>d", "  four five\nsix\n"),
            ("wv\\at<ret>d", "one \n  four five\nsix\n"),
            ("v\\aff<esc>\\a;D", "one two.x three\n  four \nsix\n"),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_finds_of_one_line_stay_what_they_are() -> anyhow::Result<()> {
    goes(
        LINES,
        &[
            // nothing to repeat yet: neither moves
            ("\\a;", (0, 0)),
            (";", (0, 0)),
            // `f` does not leave its line
            ("ff", (0, 0)),
            ("\\aff", (1, 2)),
            // `;` repeats `ff`, which finds nothing more on this line
            (";", (1, 7)),
            (";", (1, 7)),
            ("0fo", (1, 3)),
            // and `<Leader>a;` repeats the find across lines, not `fo`
            ("\\a;", (1, 7)),
            (",", (1, 3)),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_find_gives_up_on_a_key_that_is_no_character() -> anyhow::Result<()> {
    let mut app = on(LINES)?;
    test_key_sequence(
        &mut app,
        Some("\\af<esc>x"),
        Some(&|app| {
            assert_eq!(text(app), &LINES[1..]);
            assert_eq!(cursor(app), (0, 0));
        }),
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// The search pattern as a whole word
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_search_pattern_is_made_a_whole_word() -> anyhow::Result<()> {
    goes(
        "concat cat catalog cat\ncat a|b a b\n",
        &[
            ("/cat<ret>", (0, 3)),
            ("n", (0, 7)),
            ("gg0:search-word-bounded<ret>n", (0, 7)),
            ("n", (0, 19)),
            ("n", (1, 0)),
            // it is one already
            (":search-word-bounded<ret>n", (0, 7)),
            // what was selected, with `*`
            ("gg03lvll*", (0, 7)),
            ("n", (0, 11)),
            (":search-word-bounded<ret>n", (0, 19)),
            // each branch of a pattern is inside the word
            ("G0/a\\|b<ret>", (1, 1)),
            (":search-word-bounded<ret>n", (1, 4)),
            ("n", (1, 6)),
            ("n", (1, 8)),
            ("n", (1, 10)),
            // a pattern that is very magic to its end
            ("/\\v(cat)<ret>", (0, 3)),
            (":search-word-bounded<ret>n", (0, 7)),
            ("n", (0, 19)),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_whole_word_pattern_is_shown_and_kept_in_the_history() -> anyhow::Result<()> {
    let mut app = on("concat cat\n")?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":search-word-bounded<ret>"),
                Some(&|app| assert_eq!(message(app), "E35: No previous regular expression")),
            ),
            (
                Some("/cat<ret>:search-word-bounded<ret>"),
                Some(&|app| assert_eq!(message(app), "/\\<cat\\>")),
            ),
            // the pattern before is one `<Up>` further
            (
                Some("gg0/<up><ret>"),
                Some(&|app| assert_eq!(cursor(app), (0, 7))),
            ),
            (
                Some("gg0/<up><up><ret>"),
                Some(&|app| assert_eq!(cursor(app), (0, 3))),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Dates and times
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_date_or_a_time_under_the_cursor_is_counted_on() -> anyhow::Result<()> {
    leaves(
        "due 2021-11-30, at 08:59 or 7:21 am, x9 Nov 24, 2021\n",
        &[
            // a day more, into the next month
            (
                "w\\+",
                "due 2021-12-01, at 08:59 or 7:21 am, x9 Nov 24, 2021\n",
            ),
            (
                "wll3\\-",
                "due 2021-11-27, at 08:59 or 7:21 am, x9 Nov 24, 2021\n",
            ),
            // a time goes by minutes
            (
                "faw\\+",
                "due 2021-11-30, at 09:00 or 7:21 am, x9 Nov 24, 2021\n",
            ),
            (
                "f:;40\\-",
                "due 2021-11-30, at 08:59 or 6:41 am, x9 Nov 24, 2021\n",
            ),
            // with the space that is part of it
            (
                "fN\\+",
                "due 2021-11-30, at 08:59 or 7:21 am, x9 Nov 25, 2021\n",
            ),
            // no date and no time: the number, as `CTRL-A` and `CTRL-X`
            (
                "fx5\\+",
                "due 2021-11-30, at 08:59 or 7:21 am, x14 Nov 24, 2021\n",
            ),
            (
                "fx\\-",
                "due 2021-11-30, at 08:59 or 7:21 am, x8 Nov 24, 2021\n",
            ),
            // by name
            (
                "w:increment<ret>",
                "due 2021-12-01, at 08:59 or 7:21 am, x9 Nov 24, 2021\n",
            ),
            (
                "w:decrement<ret>",
                "due 2021-11-29, at 08:59 or 7:21 am, x9 Nov 24, 2021\n",
            ),
            // one undo step
            (
                "w2\\+u",
                "due 2021-11-30, at 08:59 or 7:21 am, x9 Nov 24, 2021\n",
            ),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_selected_is_counted_on() -> anyhow::Result<()> {
    leaves(
        "2021-11-30 23:59 and 0x0f\n",
        &[
            // the date alone, though a time follows it
            ("vE\\+", "2021-12-01 23:59 and 0x0f\n"),
            // date and time are one: a minute on is the next day
            ("vEE\\+", "2021-12-01 00:00 and 0x0f\n"),
            // a number, as Helix writes it
            ("$viw\\+", "2021-11-30 23:59 and 0x10\n"),
            ("$viw2\\-", "2021-11-30 23:59 and 0x0d\n"),
            ("vE:increment<ret>", "2021-12-01 23:59 and 0x0f\n"),
            // lines and blocks: the numbers, as `CTRL-A` in those modes
            ("V2\\+", "2023-11-30 23:59 and 0x0f\n"),
        ],
    )
    .await?;
    // what is neither stays, and says so
    let mut app = on("2021-11-30 word\n")?;
    test_key_sequence(
        &mut app,
        Some("Wviw\\+"),
        Some(&|app| {
            assert_eq!(text(app), "2021-11-30 word\n");
            assert_eq!(message(app), "No date, time or number is selected");
            assert_eq!(app.editor.mode, Mode::Normal);
        }),
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// By name from Visual mode
// ---------------------------------------------------------------------------

/// A command of the Leader menu that has a key in Visual mode works on the
/// area when its name is typed there; one that has none takes no range.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_typed_in_visual_mode_works_on_the_area() -> anyhow::Result<()> {
    let mut app = on(LINES)?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("vj:goto-next-sub-word-start<ret>"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(cursor(app), (1, 2));
                }),
            ),
            (
                Some("<esc>gg0v:search-word-bounded<ret>"),
                Some(&|app| {
                    assert_eq!(message(app), "E481: No range allowed");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            // a range that is not the area is none it takes
            (
                Some(":1,2goto-next-sub-word-start<ret>"),
                Some(&|app| {
                    assert_eq!(message(app), "E481: No range allowed");
                    assert_eq!(cursor(app), (0, 0));
                }),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// The last motion again
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_last_motion_of_the_leader_menu_is_done_again() -> anyhow::Result<()> {
    goes(
        NAMES,
        &[
            // none yet
            ("\\.", (0, 0)),
            ("\\uw", (0, 3)),
            ("\\.", (0, 6)),
            ("2\\.", (0, 14)),
            (":repeat-last-motion<ret>", (0, 18)),
            // a Vim motion between is not what is repeated
            ("b\\.", (0, 14)),
            ("\\uge", (0, 12)),
            ("\\.", (0, 8)),
            // a find: the same character again, not a new one asked for
            ("gg0\\afo", (0, 1)),
            ("\\.", (0, 2)),
            ("2\\.", (0, 16)),
            ("\\a,", (0, 10)),
            // the other way is the last motion now
            ("\\.", (0, 2)),
        ],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_motion_again_moves_the_end_of_a_visual_area() -> anyhow::Result<()> {
    leaves(
        NAMES,
        &[
            ("\\uwv\\ue\\.d", "foo one_two HTTPServer\nnext\n"),
            ("v\\afo2\\.d", "ne_two HTTPServer\nnext\n"),
        ],
    )
    .await
}

// ---------------------------------------------------------------------------
// What stays as it was
// ---------------------------------------------------------------------------

/// The dot command repeats the Change before these commands: a motion of
/// the Leader menu is none, and neither is a date counted on.
#[tokio::test(flavor = "multi_thread")]
async fn the_dot_command_repeats_the_change_made_before() -> anyhow::Result<()> {
    leaves(
        NAMES,
        &[
            ("x\\uw.", "ooarBaz one_two HTTPServer\nnext\n"),
            ("x\\afB.", "ooarBaz one_two HTTPServer\nnext\n"),
            ("x\\afB\\a;.", "ooBaraz one_two HTTPServer\nnext\n"),
            ("x\\uw\\..", "ooBaraz one_two HTTPServer\nnext\n"),
        ],
    )
    .await?;
    leaves("a 2021-11-30 b\n", &[("xw\\+$.", " 2021-12-01 \n")]).await
}
