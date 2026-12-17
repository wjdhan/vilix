//! Hand-written tests of the lesson (parity ticket 18): `:tutor` and
//! `--tutor` show a copy of `runtime/tutor` that is edited as any buffer
//! and is no file. The Oracle has no such command, so there is no Golden.

use super::*;
use helix_view::document::Mode;

/// The lesson as it is installed.
fn installed() -> String {
    std::fs::read_to_string(helix_loader::runtime_file("tutor")).unwrap()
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
    let doc = helix_view::doc!(app.editor);
    assert_eq!(doc.text().to_string(), installed());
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
    let mut app = AppBuilder::new()
        .with_tutor()
        .with_file(file.path(), None)
        .build()?;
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
    let lesson = installed();
    let mut chapter = 1;
    let mut has_exercise = false;
    for line in lesson.lines() {
        if line.starts_with(" --> ") {
            has_exercise = true;
        }
        let heading = line.trim_matches('=').trim();
        if heading.starts_with("CHAPTER ") {
            assert_eq!(heading, format!("CHAPTER {chapter} RECAP"));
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

/// The lesson with every exercise done: each line to practise on reads
/// as the line below it, and no other line differs.
fn done() -> String {
    let lesson = installed();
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

fn back_in_lesson(app: &Application, word: &str) {
    assert_eq!(app.editor.tree.views().count(), 1);
    assert_eq!(app.editor.mode, Mode::Normal);
    assert_eq!(text(app), installed());
    assert_match(app, word);
}

#[tokio::test(flavor = "multi_thread")]
async fn comments_toggle_in_the_scratch_window_only() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_tutor().build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("/COMMENT ONE LINE<ret>:new<ret>:set filetype=python<ret>"),
                Some(&|app| {
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_eq!(text(app), "\n");
                }),
            ),
            (
                Some("ilamp = 1<ret>bell = 0<esc><C-w>p"),
                Some(&|app| assert_match(app, "COMMENT")),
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
                Some(&|app| back_in_lesson(app, "COMMENT")),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn splits_return_to_the_lesson_and_leave_other_work_alone() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text("#[m|]#ine\n").build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("x:tutor<ret>/VISIT AN EMPTY WINDOW<ret><C-w>n"),
                Some(&|app| {
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_eq!(text(app), "\n");
                }),
            ),
            (
                Some("<C-w>j"),
                Some(&|app| {
                    assert_eq!(text(app), installed());
                    assert_match(app, "VISIT");
                }),
            ),
            (Some("<C-w>k"), Some(&|app| assert_eq!(text(app), "\n"))),
            (Some("<C-w>c"), Some(&|app| back_in_lesson(app, "VISIT"))),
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
                Some(&|app| back_in_lesson(app, "Dock")),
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

/// The keys the lesson tells to type do what it says they do, exercise by
/// exercise, and change no other line.
#[tokio::test(flavor = "multi_thread")]
async fn the_steps_of_the_lesson_leave_each_line_as_the_lesson_shows_it() -> anyhow::Result<()> {
    // The deletion exercise is restored; all other pairs change.
    let todo = exercises(&installed());
    assert_eq!(todo.len(), 27);
    assert_eq!(todo.iter().filter(|(now, shown)| now != shown).count(), 26);

    let mut app = AppBuilder::new().with_tutor().build()?;
    test_key_sequences(
        &mut app,
        vec![
            // 1: cancel an Ex line, then fix an extra letter and a gap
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
            // 3: Operator + Motion, change inside a word and repeat,
            // then select the text before deleting it.
            (
                Some("uu/spare plates<ret>dw"),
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
            // 4: even the pair whose answer is identical must be edited
            (
                Some("/Delete this<ret>dd"),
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
                Some(&|app| assert!(text(app).contains("\n    Supplies\n\t    lantern\n"))),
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
                    assert_eq!(text(app), done());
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
                    assert_eq!(text(app), done());
                }),
            ),
            // Options: pairs for as long as they are asked for
            (
                // the option is in effect once the editor is idle again
                Some("/:set-option auto-pairs true<ret>:set-option auto-pairs true<ret>"),
                None,
            ),
            (
                Some("o(<esc>"),
                Some(&|app| {
                    let line = helix_term::vim::marks::cursor_pos(&app.editor).0;
                    assert_eq!(text(app).lines().nth(line).map(str::trim), Some("()"));
                }),
            ),
            (
                Some("u:set-option auto-pairs false<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), done());
                }),
            ),
            (
                Some(":get-option auto-pairs<ret>"),
                Some(&|app| {
                    assert_eq!(message(app), "false");
                    assert_eq!(text(app), done());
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
#[test]
fn the_lesson_writes_keys_and_commands_that_vilix_has() {
    use helix_term::vim::ex::names::{find, Found};

    let lesson = installed();
    assert_eq!(
        lesson
            .lines()
            .filter(|line| line.chars().count() > 72)
            .count(),
        0
    );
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
