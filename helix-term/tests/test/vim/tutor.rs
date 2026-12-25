//! Hand-written tests of the Tutor (parity ticket 18). Both editions
//! are editable copies, not files. The Oracle has no such command, so
//! there is no Golden.

use super::*;
use helix_view::document::Mode;

/// The lesson as it is installed.
fn installed() -> String {
    std::fs::read_to_string(helix_loader::runtime_file("tutor")).unwrap()
}

fn korean() -> String {
    std::fs::read_to_string(helix_loader::runtime_file("tutor-ko")).unwrap()
}

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

/// The current buffer is the lesson as it is installed: it has no name
/// and no change.
fn is_fresh_lesson(app: &Application) {
    assert_fresh_copy(app, &installed());
}

fn assert_fresh_copy(app: &Application, lesson: &str) {
    let doc = helix_view::doc!(app.editor);
    assert_eq!(doc.text().to_string(), lesson);
    assert_eq!(doc.path(), None);
    assert!(!doc.is_modified());
    assert_eq!(app.editor.mode, Mode::Normal);
    assert_eq!(helix_term::vim::marks::cursor_pos(&app.editor), (0, 0));
}

/// The texts of all buffers but the current one.
fn others(app: &Application) -> Vec<String> {
    let current = helix_view::doc!(app.editor).id();
    app.editor
        .documents()
        .filter(|doc| doc.id() != current)
        .map(|doc| doc.text().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn ex_tutor_shows_the_lesson_and_keeps_the_buffer_it_was_typed_in() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text("#[m|]#ine\n").build()?;
    test_key_sequences(
        &mut app,
        vec![
            // a change that is not written must not be in the way
            (
                Some("x:tutor<ret>"),
                Some(&|app| {
                    assert_eq!(message(app), "");
                    is_fresh_lesson(app);
                    assert_eq!(others(app), ["ine\n"]);
                }),
            ),
            // leaving the lesson goes back to where it was typed
            (
                Some(":q!<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), "ine\n");
                    assert_eq!(app.editor.tree.views().count(), 1);
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_to_the_lesson_is_undone_and_the_next_lesson_is_fresh() -> anyhow::Result<()> {
    let before = installed();
    let mut app = AppBuilder::new().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":tutor<ret>ddrX"),
                Some(&|app| {
                    assert_ne!(text(app), installed());
                    assert!(helix_view::doc!(app.editor).is_modified());
                }),
            ),
            // undo leaves the lesson, not an empty buffer
            (
                Some("uuuuu"),
                Some(&|app| assert_eq!(text(app), installed())),
            ),
            // it is no file: a write needs a name
            (
                Some("dd:w<ret>"),
                Some(&|app| assert_eq!(message(app), "E32: No file name")),
            ),
            (
                Some(":tutor<ret>"),
                Some(&|app| {
                    is_fresh_lesson(app);
                    // the copy that was changed is still there, as it was left
                    assert_eq!(others(app).len(), 2);
                    assert!(others(app).iter().all(|text| *text != installed()));
                }),
            ),
        ],
        false,
    )
    .await?;
    assert_eq!(installed(), before);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_flag_starts_on_the_lesson_alone() -> anyhow::Result<()> {
    let file = helpers::temp_file_with_contents("mine\n")?;
    let mut app =
        AppBuilder::from_args(&["vx", "--tutor", file.path().to_str().unwrap()])?.build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                None,
                Some(&|app| {
                    is_fresh_lesson(app);
                    // the files named besides are not opened, as in Helix
                    assert_eq!(app.editor.documents().count(), 1);
                    assert_eq!(app.editor.tree.views().count(), 1);
                }),
            ),
            (Some("ddu"), Some(&|app| assert_eq!(text(app), installed()))),
        ],
        false,
    )
    .await?;
    assert_eq!(std::fs::read_to_string(file.path())?, "mine\n");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_tutor_flag_before_the_terminator_wins() -> anyhow::Result<()> {
    let mut app =
        AppBuilder::from_args(&["vx", "--tutor-ko", "--tutor", "--tutor", "--", "--tutor-ko"])?
            .build()?;
    test_key_sequence(&mut app, None, Some(&is_fresh_lesson), false).await?;

    // With no earlier choice, the flag after -- is just a file name.
    let mut app = AppBuilder::from_args(&["vx", "--", "--tutor-ko"])?.build()?;
    test_key_sequence(
        &mut app,
        None,
        Some(&|app| {
            assert!(helix_view::doc!(app.editor)
                .path()
                .unwrap()
                .ends_with("--tutor-ko"));
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_korean_tutor_is_a_disposable_copy_and_ex_still_opens_english() -> anyhow::Result<()> {
    let file = helpers::temp_file_with_contents("mine\n")?;
    let mut app = AppBuilder::from_args(&[
        "vx",
        "--tutor",
        file.path().to_str().unwrap(),
        "--tutor-ko",
        "--tutor-ko",
        "--",
        "--tutor",
    ])?
    .build()?;
    let before = korean();
    let edited = before.split_once('\n').unwrap().1;
    test_key_sequences(
        &mut app,
        vec![
            (
                None,
                Some(&|app| {
                    assert_fresh_copy(app, &before);
                    assert_eq!(app.editor.documents().count(), 1);
                    assert_eq!(app.editor.tree.views().count(), 1);
                    assert_eq!(app.editor.tree.tab_count(), 1);
                }),
            ),
            (
                Some("dd"),
                Some(&|app| {
                    assert_eq!(text(app), edited);
                    assert!(helix_view::doc!(app.editor).is_modified());
                }),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), before))),
            (
                Some("dd:w<ret>"),
                Some(&|app| assert_eq!(message(app), "E32: No file name")),
            ),
            (
                Some(":tutor<ret>"),
                Some(&|app| {
                    is_fresh_lesson(app);
                    assert_eq!(app.editor.tree.tab_count(), 2);
                    assert_eq!(others(app), [edited]);
                }),
            ),
            (
                Some(":q!<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), edited);
                    assert!(helix_view::doc!(app.editor).is_modified());
                }),
            ),
            (Some(":q!<ret>"), None),
        ],
        true,
    )
    .await?;
    assert_eq!(korean(), before);
    assert_eq!(std::fs::read_to_string(file.path())?, "mine\n");
    let mut fresh = AppBuilder::from_args(&["vx", "--tutor-ko"])?.build()?;
    test_key_sequence(
        &mut fresh,
        None,
        Some(&|app| assert_fresh_copy(app, &before)),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn unreadable_korean_tutor_reports_its_path_instead_of_opening_english() -> anyhow::Result<()>
{
    const CHILD: &str = "VILIX_TEST_TUTOR_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(installed(), "English\n");
        let err = AppBuilder::from_args(&["vx", "--tutor-ko"])?
            .build()
            .err()
            .expect("an unreadable Tutor must fail startup");
        eprintln!("{err}");
        return Ok(());
    }

    // Cargo's sibling runtime precedes even VILIX_RUNTIME. Redirect it
    // in a fresh process, before the first runtime lookup.
    let dir = tempfile::tempdir()?;
    let runtime = dir.path().join("runtime");
    std::fs::create_dir(&runtime)?;
    std::fs::write(runtime.join("tutor"), "English\n")?;
    let path = runtime.join("tutor-ko");
    std::fs::write(&path, [0xff])?; // invalid UTF-8, even when run as root
    let child = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "test::vim::tutor::unreadable_korean_tutor_reports_its_path_instead_of_opening_english",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("CARGO_MANIFEST_DIR", dir.path().join("helix-term"))
        .output()?;
    assert!(child.status.success(), "{child:?}");
    let expected = format!("E484: Can't open file {}:", path.display());
    assert!(
        String::from_utf8_lossy(&child.stderr).contains(&expected),
        "{child:?}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ex_tutor_takes_no_range_and_no_argument() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text("#[m|]#ine\n").build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":1tutor<ret>"),
                Some(&|app| {
                    assert_eq!(message(app), "E481: No range allowed");
                    assert_eq!(text(app), "mine\n");
                }),
            ),
            (
                Some(":tutor x<ret>"),
                Some(&|app| {
                    assert!(app.editor.is_err());
                    assert_eq!(text(app), "mine\n");
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn tutor_help_distinguishes_the_english_and_korean_startup_commands() -> anyhow::Result<()> {
    let mut app = AppBuilder::from_args(&["vx", "--tutor-ko"])?.build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":help :tutor<ret>"),
                Some(&|app| {
                    let row = helix_term::vim::marks::cursor_pos(&app.editor).0;
                    let help = text(app);
                    let mut lines = help.lines().skip(row);
                    assert!(lines.next().unwrap().contains("*:tutor*"));
                    let entry = lines
                        .take_while(|line| !line.is_empty())
                        .flat_map(str::split_whitespace)
                        .collect::<Vec<_>>()
                        .join(" ");
                    for term in [
                        "English Tutor",
                        "`vx --tutor` for English",
                        "`vx --tutor-ko` for Korean",
                    ] {
                        assert!(entry.contains(term), "missing {term} in {entry}");
                    }
                }),
            ),
            (
                Some(":q<ret>"),
                Some(&|app| assert_fresh_copy(app, &korean())),
            ),
        ],
        false,
    )
    .await
}

/// The exercises of a lesson text: each line to practise on with the line
/// below it, which shows what it should be. Both without their margin.
fn exercises(lesson: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = lesson.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| {
            if !line.trim_start().starts_with("-->") {
                return None;
            }
            let practice = line.strip_prefix(" --> ").expect("wrong practice margin");
            let shown = lines[at + 1]
                .strip_prefix("     ")
                .expect("a line to practise on has the line it should be below it");
            for content in [practice, shown] {
                assert!(
                    !content.is_empty() && !content.starts_with(char::is_whitespace),
                    "expected text after exactly five columns on line pair at {}",
                    at + 1
                );
            }
            Some((practice.to_string(), shown.to_string()))
        })
        .collect()
}

#[test]
fn each_chapter_ends_with_a_recap_after_its_exercises() {
    check_recaps(&installed(), |n| format!("CHAPTER {n} RECAP"));
    check_recaps(&korean(), |n| format!("{n}장 복습"));
}

fn check_recaps(lesson: &str, expected: impl Fn(usize) -> String) {
    let mut chapter = 1;
    let mut has_exercise = false;
    for line in lesson.lines() {
        if line.starts_with(" --> ") {
            has_exercise = true;
        }
        let heading = line.trim_matches('=').trim();
        if heading.starts_with("CHAPTER ") || heading.ends_with("장 복습") {
            assert_eq!(heading, expected(chapter));
            assert_eq!(
                has_exercise,
                matches!(chapter, 1..=10 | 12),
                "unexpected practice pair coverage in chapter {chapter}"
            );
            chapter += 1;
            has_exercise = false;
        }
    }
    assert_eq!(chapter - 1, 13);
    assert!(!has_exercise, "exercise after the last recap");
}

/// Section numbers and chapter recaps in reading order.
fn outline(lesson: &str) -> Vec<&str> {
    lesson
        .lines()
        .filter(|line| line.starts_with("= "))
        .filter_map(|line| {
            let title = line.trim_matches('=').trim();
            if let Some(number) = title
                .strip_prefix("CHAPTER ")
                .and_then(|s| s.strip_suffix(" RECAP"))
            {
                return Some(number);
            }
            if let Some(number) = title.strip_suffix("장 복습") {
                return Some(number);
            }
            title
                .split_whitespace()
                .next()
                .filter(|s| s.starts_with(|c: char| c.is_ascii_digit()))
        })
        .collect()
}

#[test]
fn the_korean_lesson_preserves_the_route_and_drills() {
    let english = installed();
    let lesson = korean();
    let route = outline(&lesson);
    assert_eq!(route, outline(&english));
    assert_eq!(route.iter().filter(|id| id.contains('.')).count(), 56);
    assert_eq!(exercises(&lesson), exercises(&english));
    // The logo, diagram and plain rows also have meaningful spacing.
    assert_eq!(
        lesson.lines().take(5).collect::<Vec<_>>(),
        english.lines().take(5).collect::<Vec<_>>()
    );
    for block in [
        "             k\n         h   *   l\n             j",
        "    Noon",
        "    Midday",
        "    lake-side trail",
        "    NW  NE\n    SW  SE",
        "    START HERE\n    finch-A    finch-B    finch-C\n    STOP HERE",
        "    red:blue:green:gold",
        "    Turn left\n    at dusk.",
        "    Supplies\n    lantern",
        "    fern-A    ferns    fern-B",
        "    Quay\n       ~ ~ ~ ~ ~\n                 island",
        "    Jetty\n                 lighthouse",
        "    nest((egg))!",
        "    Dock",
    ] {
        let rows = format!("\n{block}\n");
        assert!(english.contains(&rows) && lesson.contains(&rows), "{block}");
    }
    // Outside the Korean directions, keep only rows from the original.
    for line in lesson
        .lines()
        .filter(|s| !s.chars().any(|c| ('가'..='힣').contains(&c)))
    {
        assert!(
            english.lines().any(|row| row == line),
            "unexpected row: {line}"
        );
    }
    let (keys, commands) = check_keys_and_commands(&lesson);
    let (original_keys, original_commands) = check_keys_and_commands(&english);
    for key in original_keys {
        assert!(keys.contains(&key), "{key} is not in the Korean lesson");
    }
    for command in original_commands {
        assert!(
            commands.contains(&command),
            "{command} is not in the Korean lesson"
        );
    }
}

/// The lesson with every exercise done: each line to practise on reads
/// as the line below it, and no other line differs.
fn done(lesson: &str) -> String {
    let lines: Vec<&str> = lesson.lines().collect();
    let mut done = String::new();
    for (at, line) in lines.iter().enumerate() {
        match line.strip_prefix(" --> ") {
            Some(_) => {
                done.push_str(" --> ");
                done.push_str(&lines[at + 1][5..]);
            }
            None => done.push_str(line),
        }
        done.push('\n');
    }
    done
}

fn selected(app: &Application) -> String {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let range = doc.selection(view.id).primary();
    range.fragment(doc.text().slice(..)).into_owned()
}

/// The line to practise on that begins with `start`, without its margin.
fn practice(app: &Application, start: &str) -> String {
    text(app)
        .lines()
        .filter_map(|line| line.strip_prefix(" --> "))
        .find(|line| line.starts_with(start))
        .unwrap_or_default()
        .to_string()
}

fn assert_match(app: &Application, expected: &str) {
    let (row, column) = helix_term::vim::marks::cursor_pos(&app.editor);
    let lesson = text(app);
    let line = lesson.lines().nth(row).unwrap();
    assert_eq!(line[column..].split_whitespace().next(), Some(expected));
}

fn back_in_lesson(app: &Application, lesson: &str, word: &str) {
    assert_eq!(app.editor.tree.views().count(), 1);
    assert_eq!(app.editor.mode, Mode::Normal);
    assert_eq!(text(app), lesson);
    assert_match(app, word);
}

#[tokio::test(flavor = "multi_thread")]
async fn comments_toggle_in_the_scratch_window_only() -> anyhow::Result<()> {
    toggle_comments("--tutor", &installed()).await?;
    toggle_comments("--tutor-ko", &korean()).await
}

async fn toggle_comments(flag: &str, lesson: &str) -> anyhow::Result<()> {
    let mut app = AppBuilder::from_args(&["vx", flag])?.build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("/11.1<ret>:new<ret>:set filetype=python<ret>"),
                Some(&|app| {
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_eq!(text(app), "\n");
                }),
            ),
            (
                Some("ilamp = 1<ret>bell = 0<esc><C-w>p"),
                Some(&|app| assert_match(app, "11.1")),
            ),
            (
                Some("<C-w>pgcc"),
                Some(&|app| assert_eq!(text(app), "lamp = 1\n# bell = 0\n")),
            ),
            (
                Some("gcc"),
                Some(&|app| assert_eq!(text(app), "lamp = 1\nbell = 0\n")),
            ),
            (
                Some("kVjgc"),
                Some(&|app| assert_eq!(text(app), "# lamp = 1\n# bell = 0\n")),
            ),
            (
                Some("Vjgc"),
                Some(&|app| assert_eq!(text(app), "lamp = 1\nbell = 0\n")),
            ),
            (
                Some(":q!<ret>"),
                Some(&|app| back_in_lesson(app, lesson, "11.1")),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn splits_return_to_the_lesson_and_leave_other_work_alone() -> anyhow::Result<()> {
    let mut app = AppBuilder::from_args(&["vx"])?
        .with_input_text("#[m|]#ine\n")
        .build()?;
    split_windows(&mut app, "x:tutor<ret>", &installed()).await?;

    // Korean opens at startup, so create the other tab afterwards.
    let mut app = AppBuilder::from_args(&["vx", "--tutor-ko"])?.build()?;
    split_windows(&mut app, ":tabnew<ret>imine<esc>0xgT", &korean()).await
}

async fn split_windows(app: &mut Application, setup: &str, lesson: &str) -> anyhow::Result<()> {
    test_key_sequences(
        app,
        vec![
            (
                Some(&format!("{setup}/13.1<ret><C-w>n")),
                Some(&|app| {
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_eq!(text(app), "\n");
                }),
            ),
            (
                Some("<C-w>j"),
                Some(&|app| {
                    assert_eq!(text(app), lesson);
                    assert_match(app, "13.1");
                }),
            ),
            (Some("<C-w>k"), Some(&|app| assert_eq!(text(app), "\n"))),
            (
                Some("<C-w>c"),
                Some(&|app| back_in_lesson(app, lesson, "13.1")),
            ),
            // A split of this buffer shows the same edit in both windows.
            (
                Some("/Dock<ret><C-w>srR"),
                Some(&|app| {
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_match(app, "Rock");
                }),
            ),
            (Some("<C-w>j"), Some(&|app| assert_match(app, "Rock"))),
            (
                Some("<C-w>ku<C-w>c"),
                Some(&|app| back_in_lesson(app, lesson, "Dock")),
            ),
            (
                Some(":q!<ret>"),
                Some(&|app| assert_eq!(text(app), "ine\n")),
            ),
        ],
        false,
    )
    .await
}

fn assert_opened_line(app: &Application, expected: &str) {
    let line = helix_term::vim::marks::cursor_pos(&app.editor).0;
    assert_eq!(text(app).lines().nth(line).map(str::trim), Some(expected));
}

/// The same keystrokes leave only the practice rows changed in each edition.
#[tokio::test(flavor = "multi_thread")]
async fn the_korean_steps_leave_only_the_exercises_changed() -> anyhow::Result<()> {
    walk_lesson("--tutor-ko", &korean()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_steps_of_the_lesson_leave_each_line_as_the_lesson_shows_it() -> anyhow::Result<()> {
    walk_lesson("--tutor", &installed()).await
}

async fn walk_lesson(flag: &str, lesson: &str) -> anyhow::Result<()> {
    // The deletion exercise is restored; all other pairs change.
    let todo = exercises(lesson);
    assert_eq!(todo.len(), 27);
    assert_eq!(todo.iter().filter(|(now, shown)| now != shown).count(), 26);
    // The printed steps must also turn pairing off before restoring it.
    let mut remaining = lesson;
    for command in [
        ":get-option auto-pairs",
        ":set-option auto-pairs false",
        ":set-option auto-pairs true",
        ":get-option auto-pairs",
    ] {
        remaining = remaining.split_once(command).expect(command).1;
    }
    let expected = done(lesson);
    let mut app = AppBuilder::from_args(&["vx", flag])?.build()?;
    test_key_sequences(
        &mut app,
        vec![
            // 1: follow the diagram, cancel an Ex line, then fix a letter and a gap.
            (
                Some("/h   \\*<ret>013lj"),
                Some(&|app| assert_match(app, "j")),
            ),
            (Some("k4l"), Some(&|app| assert_match(app, "l"))),
            (Some("4h"), Some(&|app| assert_match(app, "*"))),
            (
                Some(":q!<esc>/bassket<ret>llx"),
                Some(&|app| {
                    assert_eq!(practice(app, "Pack"), "Pack the basket.");
                    assert!(helix_view::doc!(app.editor).is_modified());
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some("/brad<ret>lli"),
                Some(&|app| assert_eq!(app.editor.mode, Mode::Insert)),
            ),
            (
                Some("e<esc>"),
                Some(&|app| {
                    assert_eq!(practice(app, "Bring"), "Bring the bread.");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            // 2: append after one letter, then at the end of a line
            (
                Some("/two cup<ret>wllas<esc>"),
                Some(&|app| assert_eq!(practice(app, "Set"), "Set two cups.")),
            ),
            (
                Some("/Pass the<ret>A jam.<esc>"),
                Some(&|app| assert_eq!(practice(app, "Pass"), "Pass the jam.")),
            ),
            // Use the plain line, not an answer, and undo these trials.
            (
                Some("/Noon<ret>llIAt <esc>"),
                Some(&|app| assert!(text(app).contains("\n    At Noon\n"))),
            ),
            (
                Some("u/Midday<ret>oDusk<esc>"),
                Some(&|app| assert!(text(app).contains("\n    Midday\n    Dusk\n"))),
            ),
            (
                Some("kODawn<esc>"),
                Some(&|app| assert!(text(app).contains("\n    Dawn\n    Midday\n    Dusk\n"))),
            ),
            // 3: word and WORD Motions on the sign, then combine with Operators.
            (
                Some("uu/lake-side<ret>ebw"),
                Some(&|app| assert_match(app, "-side")),
            ),
            (Some("w"), Some(&|app| assert_match(app, "side"))),
            (Some("bb2w"), Some(&|app| assert_match(app, "side"))),
            (Some("bbEBW"), Some(&|app| assert_match(app, "trail"))),
            (
                Some("/spare plates<ret>dw"),
                Some(&|app| assert_eq!(practice(app, "Stack"), "Stack the plates.")),
            ),
            (
                Some("/ripe pears<ret>ciwfresh<esc>3w."),
                Some(&|app| {
                    assert_eq!(
                        practice(app, "We need"),
                        "We need fresh pears and fresh plums."
                    )
                }),
            ),
            (
                Some("/old map<ret>vel"),
                Some(&|app| assert_eq!(selected(app), "old ")),
            ),
            (
                Some("d"),
                Some(&|app| assert_eq!(practice(app, "Fold"), "Fold the map.")),
            ),
            // Look at both rows, then just the left column. Don't edit the table.
            (
                Some("/NW  NE<ret>Vj"),
                Some(&|app| assert_eq!(app.editor.mode, Mode::VisualLine)),
            ),
            (
                Some("<esc>k^<C-v>jl"),
                Some(&|app| {
                    let (view, doc) = helix_view::current_ref!(app.editor);
                    let column: Vec<_> = doc
                        .selection(view.id)
                        .fragments(doc.text().slice(..))
                        .collect();
                    assert_eq!(column, ["NW", "SW"]);
                    assert_eq!(app.editor.mode, Mode::VisualBlock);
                }),
            ),
            // 4: even the pair whose answer is identical must be edited
            (
                Some("<esc>/Delete this<ret>dd"),
                Some(&|app| assert_eq!(practice(app, "Delete"), "")),
            ),
            (
                Some("u"),
                Some(&|app| assert_eq!(practice(app, "Delete"), "Delete this note.")),
            ),
            (
                Some("<C-r>"),
                Some(&|app| assert_eq!(practice(app, "Delete"), "")),
            ),
            (
                Some("u"),
                Some(&|app| assert_eq!(practice(app, "Delete"), "Delete this note.")),
            ),
            (
                Some("/ha!<ret>yiwep"),
                Some(&|app| assert_eq!(practice(app, "Echo"), "Echo: haha!")),
            ),
            (
                Some("bP"),
                Some(&|app| assert_eq!(practice(app, "Echo"), "Echo: hahaha!")),
            ),
            // n follows the original search direction, N reverses it.
            (
                Some("/START HERE<ret>/finch<ret>n"),
                Some(&|app| assert_match(app, "finch-B")),
            ),
            (Some("N"), Some(&|app| assert_match(app, "finch-A"))),
            (
                Some("/STOP HERE<ret>?finch<ret>n"),
                Some(&|app| assert_match(app, "finch-B")),
            ),
            (Some("N"), Some(&|app| assert_match(app, "finch-C"))),
            (Some("j"), None),
            // 5: preview, cancel back to the Visual line, then re-enter
            (
                Some("/red kite<ret>V\\mmred"),
                Some(&|app| assert!(app.screen().join("\n").contains("Ranges 1/3 forward"))),
            ),
            (
                Some("<esc><esc>"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::VisualLine);
                    assert_eq!(practice(app, "red"), "red kite, red hat, red boat");
                }),
            ),
            (
                Some("<esc>V\\mmred<ret>rgold<ret>"),
                Some(&|app| {
                    assert_eq!(practice(app, "gold"), "gold kite, gold hat, gold boat");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some("u"),
                Some(&|app| assert_eq!(practice(app, "red"), "red kite, red hat, red boat")),
            ),
            (
                Some("<C-r>"),
                Some(&|app| assert_eq!(practice(app, "gold"), "gold kite, gold hat, gold boat")),
            ),
            // Split on commas, keep two entire fields, replace them.
            (
                Some("/north,closed<ret>V\\ms,<ret>kclosed<ret>"),
                Some(&|app| assert!(app.screen().join("\n").contains("Ranges 1/2 forward"))),
            ),
            (
                Some("rdetour<ret>"),
                Some(&|app| assert_eq!(practice(app, "north"), "north,detour,market,detour,south")),
            ),
            // 6: find, repeat, reverse and stop short of the separator.
            (
                Some("/red:blue<ret>f:;"),
                Some(&|app| assert_match(app, ":green:gold")),
            ),
            (
                Some(","),
                Some(&|app| assert_match(app, ":blue:green:gold")),
            ),
            (Some("t:"), Some(&|app| assert_match(app, "e:green:gold"))),
            (
                Some("f:T:"),
                Some(&|app| assert_match(app, "blue:green:gold")),
            ),
            (
                Some("F:"),
                Some(&|app| assert_match(app, ":blue:green:gold")),
            ),
            (
                Some("/Gate X<ret>wrB"),
                Some(&|app| {
                    assert_eq!(practice(app, "Meet"), "Meet at Gate B.");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some("/OLD trail<ret>R"),
                Some(&|app| assert!(app.screen().join("\n").contains("REPLACE"))),
            ),
            (
                Some("NEW<esc>"),
                Some(&|app| assert_eq!(practice(app, "Map"), "Map: NEW trail")),
            ),
            (
                Some("/home; To<ret>ct;camp<esc>"),
                Some(&|app| assert_eq!(practice(app, "From"), "From: camp; To: town;")),
            ),
            (
                Some("f:w."),
                Some(&|app| assert_eq!(practice(app, "From"), "From: camp; To: camp;")),
            ),
            // 7: put over a Visual word, then join and indent plain lines.
            (
                Some("/Hull: blue<ret>2wyiw3wviw"),
                Some(&|app| assert_eq!(selected(app), "white")),
            ),
            (
                Some("p"),
                Some(&|app| assert_eq!(practice(app, "Hull"), "Hull: blue Sail: blue")),
            ),
            (
                Some("/Turn left<ret>J"),
                Some(&|app| assert!(text(app).contains("\n    Turn left at dusk.\n"))),
            ),
            (
                Some("u/lantern<ret><gt><gt>"),
                Some(&|app| assert!(text(app).contains("\n    Supplies\n        lantern\n"))),
            ),
            (
                Some("u/Seated: 8<ret>2w<C-a>"),
                Some(&|app| assert_eq!(practice(app, "Seated"), "Seated: 9 Waiting: 2")),
            ),
            (
                Some("3w<C-x>"),
                Some(&|app| assert_eq!(practice(app, "Seated"), "Seated: 9 Waiting: 1")),
            ),
            (
                Some("/2026-04-30<ret>\\+"),
                Some(&|app| assert_eq!(practice(app, "Depart"), "Depart 2026-05-01 at 12:00")),
            ),
            (
                Some("faw\\-"),
                Some(&|app| assert_eq!(practice(app, "Depart"), "Depart 2026-05-01 at 11:59")),
            ),
            // 8: keep a word across another yank, then record keys separately.
            (
                Some("/tap clap<ret>\"ayiwwyiw"),
                Some(&|app| assert_eq!(practice(app, "Beat"), "Beat: tap clap !")),
            ),
            (
                Some("f!\"aP"),
                Some(&|app| assert_eq!(practice(app, "Beat"), "Beat: tap clap tap!")),
            ),
            (
                Some("/Carton<ret>f[qblrXq"),
                Some(&|app| assert_eq!(practice(app, "Carton"), "Carton: [X] tea  [ ] milk")),
            ),
            (
                Some("f[@b"),
                Some(&|app| assert_eq!(practice(app, "Carton"), "Carton: [X] tea  [X] milk")),
            ),
            // 9: whole words, then a fresh search for the phrase to select.
            (
                Some("/fern-A<ret>*"),
                Some(&|app| assert_match(app, "fern-B")),
            ),
            (Some("#"), Some(&|app| assert_match(app, "fern-A"))),
            (
                Some("/Watch:<ret>/grey fox<ret>gn"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "grey fox");
                }),
            ),
            (
                Some("cred kite<esc>"),
                Some(&|app| assert_eq!(practice(app, "Watch"), "Watch: red kite at dawn")),
            ),
            (
                Some("/Quay<ret>/island<ret>"),
                Some(&|app| assert_match(app, "island")),
            ),
            (Some("<C-o>"), Some(&|app| assert_match(app, "Quay"))),
            (Some("<C-i>"), Some(&|app| assert_match(app, "island"))),
            (
                Some("/Jetty<ret>zz"),
                Some(&|app| assert!(app.screen().join("\n").contains("lighthouse"))),
            ),
            // The first label, aa, covers the first two letters of lighthouse.
            (
                Some("\\l"),
                Some(&|app| {
                    let screen = app.screen().join("\n");
                    assert!(screen.contains("aaghthouse"), "{screen}");
                }),
            ),
            (Some("aa"), Some(&|app| assert_match(app, "lighthouse"))),
            (Some("<C-o>"), Some(&|app| assert_match(app, "Jetty"))),
            // 10: change the case of one word without touching its neighbours.
            (
                Some("/Radio: sos<ret>2wgUiw"),
                Some(&|app| assert_eq!(practice(app, "Radio"), "Radio: SOS!")),
            ),
            (
                Some("/Stay CALM<ret>wguiw"),
                Some(&|app| assert_eq!(practice(app, "Stay"), "Stay calm.")),
            ),
            // The same Leader keys mean different things in the two modes.
            (
                Some(":nmap <lt>Leader<gt>s<ret>"),
                Some(&|app| assert!(message(app).contains("symbol-picker"))),
            ),
            (
                Some(":vmap <lt>Leader<gt>s<ret>"),
                Some(&|app| assert!(message(app).contains("surround-add"))),
            ),
            (
                Some("\\?tutor"),
                Some(&|app| assert!(app.screen().join("\n").contains(":tutor"))),
            ),
            (
                Some("<esc>\\'"),
                Some(&|app| assert!(app.screen().join("\n").contains(":tutor"))),
            ),
            (
                Some("<esc>\\b"),
                Some(&|app| assert!(app.screen().join("\n").contains("+*"))),
            ),
            (
                Some("<esc>"),
                Some(&|app| assert_eq!(app.editor.mode, Mode::Normal)),
            ),
            // 11 has its own scratch window test. 12 starts in plain text.
            (Some("/nest(<ret>f(%"), Some(&|app| assert_match(app, ")!"))),
            (Some("%"), Some(&|app| assert_match(app, "((egg))!"))),
            (
                Some("/slow mail<ret>ci(air<esc>"),
                Some(&|app| assert_eq!(practice(app, "Send"), "Send(air)")),
            ),
            (
                Some("/draft copy<ret>da("),
                Some(&|app| assert_eq!(practice(app, "Letter"), "Letter ready.")),
            ),
            (
                Some("/fragile<ret>ysiw]"),
                Some(&|app| assert_eq!(practice(app, "Tag"), "Tag: [fragile]")),
            ),
            (
                Some("/express<ret>cs(["),
                Some(&|app| assert_eq!(practice(app, "Route"), "Route: [express]")),
            ),
            (
                Some("/parcels<ret>ds["),
                Some(&|app| {
                    assert_eq!(practice(app, "Six"), "Six parcels.");
                    assert_eq!(text(app), expected);
                }),
            ),
            // Syntax: a buffer with a grammar, the syntax node, its siblings
            (
                Some(":new<ret>:set filetype=json<ret>i[10, 222, 34]<esc>F2\\to"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "222");
                }),
            ),
            (
                Some("\\to"),
                Some(&|app| assert_eq!(selected(app), "[10, 222, 34]")),
            ),
            (Some("\\ti"), Some(&|app| assert_eq!(selected(app), "222"))),
            (
                Some("<esc>0lv\\mfsiblings<ret>"),
                Some(&|app| assert!(app.screen().join("\n").contains("Ranges 1/3"))),
            ),
            (
                Some("r0<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), "[0, 0, 0]\n");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some(":q!<ret>"),
                Some(&|app| {
                    assert_eq!(app.editor.tree.views().count(), 1);
                    assert_eq!(text(app), expected);
                }),
            ),
            // Options: try the default, turn it off and restore it.
            (
                Some("/:get-option auto-pairs<ret>:get-option auto-pairs<ret>"),
                Some(&|app| assert_eq!(message(app), "true")),
            ),
            (Some("o(<esc>"), Some(&|app| assert_opened_line(app, "()"))),
            (
                Some("u:set-option auto-pairs false<ret>"),
                Some(&|app| assert_eq!(text(app), expected)),
            ),
            (Some("o(<esc>"), Some(&|app| assert_opened_line(app, "("))),
            (Some("u:set-option auto-pairs true<ret>"), None),
            (Some("o(<esc>"), Some(&|app| assert_opened_line(app, "()"))),
            (
                Some("u:get-option auto-pairs<ret>"),
                Some(&|app| {
                    assert_eq!(message(app), "true");
                    assert_eq!(text(app), expected);
                    let shown = exercises(&text(app));
                    assert!(shown.iter().all(|(now, shown)| now == shown));
                }),
            ),
        ],
        false,
    )
    .await
}

/// What the lesson writes is there to type: every key after the Leader
/// key is a mapping of the Leader menu or the start of some, and every Ex
/// command is one. The lesson fits a terminal of 80 columns beside the
/// line numbers.
fn check_keys_and_commands(lesson: &str) -> (Vec<&str>, Vec<&str>) {
    use helix_core::unicode::width::UnicodeWidthStr;
    use helix_term::vim::ex::names::{find, Found};

    for (i, line) in lesson.lines().enumerate() {
        assert!(
            line.width() <= 72,
            "line {} is {} cells: {line}",
            i + 1,
            line.width()
        );
    }
    let menu: Vec<String> = helix_view::mappings::LEADER_MENU
        .iter()
        .map(|(keys, ..)| format!("\\{keys}"))
        .collect();
    let (mut keys, mut commands) = (Vec::new(), Vec::new());
    for word in lesson.split_whitespace() {
        if word.len() > 1 && word.starts_with('\\') {
            // what ends the word may end the sentence instead
            let mut typed = word;
            while !menu.iter().any(|lhs| lhs.starts_with(typed)) {
                typed = typed
                    .strip_suffix(['.', ',', ':', ';', ')'])
                    .unwrap_or_else(|| panic!("{word} is no key of the Leader menu"));
            }
            assert!(typed.len() > 1, "{word} is no key of the Leader menu");
            keys.push(typed);
        }
        if let Some(name) = word.strip_prefix(':') {
            let end = name
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .unwrap_or(name.len());
            let (name, rest) = name.split_at(end);
            if name.is_empty() {
                continue;
            }
            assert!(
                matches!(find(name, rest.starts_with('!')), Found::Command { .. }),
                "{word} is no Ex command"
            );
            commands.push(name);
        }
    }
    (keys, commands)
}

#[test]
fn the_lesson_writes_keys_and_commands_that_vilix_has() {
    let lesson = installed();
    assert!(lesson.lines().all(|line| line.chars().count() <= 72));
    let (keys, commands) = check_keys_and_commands(&lesson);
    // the routes the lesson is there to teach are among them
    for key in ["\\?", "\\f", "\\/", "\\'", "\\to", "\\ti", "\\m", "\\]f"] {
        assert!(keys.contains(&key), "{key} is not in the lesson");
    }
    for command in ["tutor", "ranges", "command-palette", "nmap", "help"] {
        assert!(
            commands.contains(&command),
            "{command} is not in the lesson"
        );
    }
}
