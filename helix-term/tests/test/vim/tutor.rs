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
            let practice = line.strip_prefix(" --> ")?;
            let shown = lines[at + 1]
                .strip_prefix("     ")
                .expect("a line to practise on has the line it should be below it");
            Some((practice.to_string(), shown.to_string()))
        })
        .collect()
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

/// The keys the lesson tells to type do what it says they do, exercise by
/// exercise, and change no other line.
#[tokio::test(flavor = "multi_thread")]
async fn the_steps_of_the_lesson_leave_each_line_as_the_lesson_shows_it() -> anyhow::Result<()> {
    // four lines are there to be changed; the one of 1.3 is deleted and
    // brought back
    let todo = exercises(&installed());
    assert_eq!(todo.len(), 5);
    assert_eq!(todo.iter().filter(|(now, shown)| now != shown).count(), 4);

    let mut app = AppBuilder::new().with_tutor().build()?;
    test_key_sequences(
        &mut app,
        vec![
            // 1.1: x, and i
            (
                Some("/Thhe<ret>fhxfoxfpxfnio<esc>"),
                Some(&|app| assert_eq!(practice(app, "The"), "The cow jumped over the moon.")),
            ),
            // 1.2: ciw, and the dot
            (
                Some("/red car<ret>ciwblue<esc>wwww.wwww."),
                Some(&|app| {
                    assert_eq!(
                        practice(app, "The blue"),
                        "The blue car passed the blue bus and the blue bike."
                    )
                }),
            ),
            // 1.3: dd, u, CTRL-R
            (
                Some("/Delete this<ret>dd"),
                Some(&|app| assert_eq!(practice(app, "Delete"), "")),
            ),
            (
                Some("u"),
                Some(&|app| assert_ne!(practice(app, "Delete"), "")),
            ),
            (
                Some("<C-r>"),
                Some(&|app| assert_eq!(practice(app, "Delete"), "")),
            ),
            (
                Some("u"),
                Some(&|app| assert_ne!(practice(app, "Delete"), "")),
            ),
            // 4: a buffer with a grammar, the syntax node, its siblings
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
                Some("<esc>0lv\\mfsiblings<ret>r0<ret>"),
                Some(&|app| {
                    assert_eq!(text(app), "[0, 0, 0]\n");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some(":q!<ret>"),
                Some(&|app| assert_eq!(app.editor.tree.views().count(), 1)),
            ),
            // 5.1: match and replace in the line; one undo for all
            (
                Some("/one cat<ret>V\\mmcat<ret>rdog<ret>"),
                Some(&|app| {
                    assert_eq!(practice(app, "one"), "one dog, two dog, three dog");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some("u"),
                Some(&|app| assert_eq!(practice(app, "one"), "one cat, two cat, three cat")),
            ),
            (
                Some("<C-r>"),
                Some(&|app| assert_eq!(practice(app, "one"), "one dog, two dog, three dog")),
            ),
            // 5.2: split, keep, replace
            (
                Some("/keep,cat<ret>V\\ms,<ret>kcat<ret>rZ<ret>"),
                Some(&|app| assert_eq!(practice(app, "keep"), "keep,Z,dog two,Z,keep")),
            ),
            // 6: pairs for as long as they are asked for
            (
                // the option is in effect once the editor is idle again
                Some(":set-option auto-pairs true<ret>"),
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
