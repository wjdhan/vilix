//! Hand-written tests of family `misc` (ticket 36): the Normal-mode keys no other family owns.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Here is what a Golden
//! cannot hold: the messages of `ga`, `g8`, `CTRL-G`, `g CTRL-G` and
//! `CTRL-C`, what `gx`, `CTRL-Z` and `CTRL-L` do outside the editor, the
//! time `gs` takes, and the mouse. The expected messages are the Oracle's.

use std::time::{Duration, Instant};

use super::*;

use helix_term::vim::misc::{effects, Effect};
use helix_view::input::{MouseButton, MouseEventKind};
use tokio_stream::wrappers::UnboundedReceiverStream;

#[cfg(windows)]
use crossterm::event::Event;
#[cfg(not(windows))]
use termina::event::Event;

pub(super) fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

/// Line, from 1, and character column, from 0, of the cursor.
pub(super) fn cursor(app: &Application) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let pos = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(pos);
    (line + 1, pos - text.line_to_char(line))
}

/// The first line the current window shows, from 1.
pub(super) fn topline(app: &Application) -> usize {
    let (view, doc) = helix_view::current_ref!(app.editor);
    doc.text().char_to_line(doc.view_offset(view.id).anchor) + 1
}

/// Types `keys` on `text`, in which `#[x|]#` marks the character under the
/// cursor, and compares the message they leave.
async fn expect_message(text: &str, keys: &str, expected: &str) -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().with_input_text(text).build()?,
        Some(keys),
        Some(&|app| assert_eq!(message(app), expected, "{keys} on {text:?}")),
        false,
    )
    .await
}

/// An application that takes keys and mouse events in turns, on a screen of
/// 80 columns and 24 lines unless it is [`Session::on_its_screen`].
pub(super) struct Session {
    pub(super) app: Application,
    tx: tokio::sync::mpsc::UnboundedSender<std::io::Result<Event>>,
    rx: UnboundedReceiverStream<std::io::Result<Event>>,
}

/// The key held while a mouse button goes down.
#[derive(Clone, Copy)]
enum Held {
    Nothing,
    Shift,
    Ctrl,
}

#[cfg(not(windows))]
fn resize_event(cols: u16, rows: u16) -> Event {
    Event::WindowResized(termina::WindowSize {
        cols,
        rows,
        pixel_width: None,
        pixel_height: None,
    })
}

#[cfg(windows)]
fn resize_event(cols: u16, rows: u16) -> Event {
    Event::Resize(cols, rows)
}

#[cfg(not(windows))]
fn mouse_event(kind: MouseEventKind, row: u16, column: u16, held: Held) -> Event {
    use termina::event::{MouseButton as Button, MouseEvent, MouseEventKind as Kind};
    let button = |button| match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
    };
    let kind = match kind {
        MouseEventKind::Down(b) => Kind::Down(button(b)),
        MouseEventKind::Up(b) => Kind::Up(button(b)),
        MouseEventKind::Drag(b) => Kind::Drag(button(b)),
        MouseEventKind::Moved => Kind::Moved,
        MouseEventKind::ScrollDown => Kind::ScrollDown,
        MouseEventKind::ScrollUp => Kind::ScrollUp,
        MouseEventKind::ScrollLeft => Kind::ScrollLeft,
        MouseEventKind::ScrollRight => Kind::ScrollRight,
    };
    let modifiers = match held {
        Held::Nothing => termina::event::Modifiers::NONE,
        Held::Shift => termina::event::Modifiers::SHIFT,
        Held::Ctrl => termina::event::Modifiers::CONTROL,
    };
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers,
    })
}

#[cfg(windows)]
fn mouse_event(kind: MouseEventKind, row: u16, column: u16, held: Held) -> Event {
    use crossterm::event::{MouseButton as Button, MouseEvent, MouseEventKind as Kind};
    let button = |button| match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
    };
    let kind = match kind {
        MouseEventKind::Down(b) => Kind::Down(button(b)),
        MouseEventKind::Up(b) => Kind::Up(button(b)),
        MouseEventKind::Drag(b) => Kind::Drag(button(b)),
        MouseEventKind::Moved => Kind::Moved,
        MouseEventKind::ScrollDown => Kind::ScrollDown,
        MouseEventKind::ScrollUp => Kind::ScrollUp,
        MouseEventKind::ScrollLeft => Kind::ScrollLeft,
        MouseEventKind::ScrollRight => Kind::ScrollRight,
    };
    let modifiers = match held {
        Held::Nothing => crossterm::event::KeyModifiers::NONE,
        Held::Shift => crossterm::event::KeyModifiers::SHIFT,
        Held::Ctrl => crossterm::event::KeyModifiers::CONTROL,
    };
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers,
    })
}

impl Session {
    pub(super) async fn new(text: &str) -> anyhow::Result<Session> {
        Session::of(AppBuilder::new().with_input_text(text).build()?).await
    }

    /// Match the Oracle's margin before the first screen is drawn.
    pub(super) async fn with_zero_scrolloff(text: &str) -> anyhow::Result<Session> {
        let mut config = helpers::test_config();
        config.editor.options.scrolloff = 0;
        Session::of(
            AppBuilder::new()
                .with_config(config)
                .with_input_text(text)
                .build()?,
        )
        .await
    }

    /// A session of `app`.
    pub(super) async fn of(app: Application) -> anyhow::Result<Session> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut session = Session {
            app,
            tx,
            rx: UnboundedReceiverStream::new(rx),
        };
        session.resize(80, 24).await?;
        Ok(session)
    }

    pub(super) async fn resize(&mut self, cols: u16, rows: u16) -> anyhow::Result<()> {
        self.tx.send(Ok(resize_event(cols, rows)))?;
        self.settle().await;
        Ok(())
    }

    /// A session of `app` on the screen it has.
    pub(super) fn on_its_screen(app: Application) -> Session {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        Session {
            app,
            tx,
            rx: UnboundedReceiverStream::new(rx),
        }
    }

    /// Lets the application go on until `there` says that what was asked
    /// for is there, as a user waits for the list of a picker or the answer
    /// of a language server: it comes when it comes, on a busy machine
    /// later than the application is idle for the first time. A minute at
    /// most; says whether it came.
    pub(super) async fn wait_for(&mut self, there: impl Fn(&Application) -> bool) -> bool {
        let waiting = async {
            while !there(&self.app) {
                assert!(self.app.event_loop_until_idle(&mut self.rx).await);
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), waiting)
            .await
            .is_ok()
    }

    pub(super) async fn settle(&mut self) {
        assert!(self.app.event_loop_until_idle(&mut self.rx).await);
    }

    pub(super) async fn keys(&mut self, keys: &str) -> anyhow::Result<()> {
        for key in helix_view::input::parse_macro(keys)? {
            self.tx.send(Ok(helpers::terminal_key(key)))?;
        }
        self.settle().await;
        Ok(())
    }

    pub(super) async fn paste(&mut self, text: &str) -> anyhow::Result<()> {
        self.tx.send(Ok(Event::Paste(text.to_owned())))?;
        self.settle().await;
        Ok(())
    }

    pub(super) async fn focus(&mut self, focused: bool) -> anyhow::Result<()> {
        #[cfg(not(windows))]
        let event = if focused {
            Event::FocusIn
        } else {
            Event::FocusOut
        };
        #[cfg(windows)]
        let event = if focused {
            Event::FocusGained
        } else {
            Event::FocusLost
        };
        self.tx.send(Ok(event))?;
        self.settle().await;
        Ok(())
    }

    /// The screen cell, as row and column, that shows character `column` of
    /// line `line` (from 1) in the window with the index `window`.
    pub(super) fn cell(&self, window: usize, line: usize, column: usize) -> (u16, u16) {
        let editor = &self.app.editor;
        let (view, _) = editor.tree.views().nth(window).unwrap();
        let doc = &editor.documents[&view.doc];
        let pos = doc.text().line_to_char(line - 1) + column;
        let area = view.area;
        for row in area.top()..area.bottom() {
            for column in area.left()..area.right() {
                if view.pos_at_screen_coords(doc, row, column, true) == Some(pos) {
                    return (row, column);
                }
            }
        }
        panic!("line {line}, column {column} is not on the screen");
    }

    async fn mouse(&mut self, kind: MouseEventKind, cell: (u16, u16), shift: bool) {
        let held = if shift { Held::Shift } else { Held::Nothing };
        self.mouse_held(kind, cell, held).await;
    }

    async fn mouse_held(&mut self, kind: MouseEventKind, (row, column): (u16, u16), held: Held) {
        self.tx
            .send(Ok(mouse_event(kind, row, column, held)))
            .unwrap();
        self.settle().await;
    }

    /// `button` goes down and comes up on `cell` with `held`.
    async fn press(&mut self, button: MouseButton, cell: (u16, u16), held: Held) {
        self.mouse_held(MouseEventKind::Down(button), cell, held)
            .await;
        self.mouse_held(MouseEventKind::Up(button), cell, held)
            .await;
    }

    pub(super) async fn click(&mut self, cell: (u16, u16)) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), cell, false)
            .await;
        self.mouse(MouseEventKind::Up(MouseButton::Left), cell, false)
            .await;
    }

    pub(super) async fn end(mut self) -> anyhow::Result<()> {
        helpers::quit(&mut self.app, &self.tx, &mut self.rx).await?;
        helpers::close(&mut self.app).await
    }
}

// ---------------------------------------------------------------------------
// ga, g8
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn ga_prints_the_value_of_the_character_under_the_cursor() -> anyhow::Result<()> {
    expect_message("#[h|]#ello\n", "ga", "<h>  104,  Hex 68,  Octal 150").await?;
    expect_message("#[한|]#글\n", "ga", "<한> 54620, Hex d55c, Octal 152534").await?;
    // a count changes nothing
    expect_message("#[h|]#ello\n", "3ga", "<h>  104,  Hex 68,  Octal 150").await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ga_in_an_empty_line_prints_nul() -> anyhow::Result<()> {
    expect_message("one\n#[\n|]#two\n", "ga", "NUL").await
}

#[tokio::test(flavor = "multi_thread")]
async fn ga_prints_every_code_point_of_a_composed_character() -> anyhow::Result<()> {
    expect_message(
        "#[e\u{301}|]#x\n",
        "ga",
        "<e>  101,  Hex 65,  Octal 145 < \u{301}> 769, Hex 0301, Octal 1401",
    )
    .await?;
    expect_message(
        "#[👨\u{200d}👩\u{200d}👧|]# x\n",
        "ga",
        "<👨> 128104, Hex 0001f468, Octal 372150 < \u{200d}> 8205, Hex 200d, Octal 20015 \
         <👩> 128105, Hex 0001f469, Octal 372151 < \u{200d}> 8205, Hex 200d, Octal 20015 \
         <👧> 128103, Hex 0001f467, Octal 372147",
    )
    .await?;
    expect_message(
        "#[🇰🇷|]# x\n",
        "ga",
        "<🇰> 127472, Hex 0001f1f0, Octal 370760 <🇷> 127479, Hex 0001f1f7, Octal 370767",
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ga_names_the_digraph_of_the_character() -> anyhow::Result<()> {
    expect_message("a#[\t|]#b\n", "ga", "<^I>  9,  Hex 09,  Oct 011, Digr HT").await?;
    expect_message("w#[ö|]#rld\n", "ga", "<ö> 246, Hex 00f6, Oct 366, Digr o:").await
}

#[tokio::test(flavor = "multi_thread")]
async fn g8_prints_the_bytes_of_the_character_under_the_cursor() -> anyhow::Result<()> {
    expect_message("#[h|]#ello\n", "g8", "68 ").await?;
    expect_message("w#[ö|]#rld\n", "g8", "c3 b6 ").await?;
    expect_message("#[한|]#글\n", "g8", "ed 95 9c ").await?;
    expect_message("one\n#[\n|]#two\n", "g8", "NUL").await?;
    expect_message("#[e\u{301}|]#x\n", "g8", "65 + cc 81 ").await?;
    expect_message(
        "#[👨\u{200d}👩\u{200d}👧|]# x\n",
        "g8",
        "f0 9f 91 a8 + e2 80 8d + f0 9f 91 a9 + e2 80 8d + f0 9f 91 a7 ",
    )
    .await?;
    // a count other than 8 changes nothing
    expect_message("#[h|]#ello\n", "3g8", "68 ").await
}

#[tokio::test(flavor = "multi_thread")]
async fn count_8_g8_finds_no_illegal_byte_sequence() -> anyhow::Result<()> {
    // text in a buffer is UTF-8: there is nothing to find, as in the Oracle
    // on a buffer of legal text
    test_key_sequence(
        &mut AppBuilder::new()
            .with_input_text("a#[b|]#c 한글\nd\n")
            .build()?,
        Some("8g8"),
        Some(&|app| {
            assert_eq!(message(app), "");
            assert_eq!(cursor(app), (1, 1));
        }),
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// CTRL-G
// ---------------------------------------------------------------------------

const FIVE_LINES: &str =
    "hello wörld\n한글 a\tb\n\ne\u{301}x 👨\u{200d}👩\u{200d}👧 🇰🇷\nlast line here\n";

/// `FIVE_LINES` with the cursor on character `column` of line `line`.
fn five_lines_at(line: usize, column: usize) -> String {
    let mut out = String::new();
    for (index, content) in FIVE_LINES.split_inclusive('\n').enumerate() {
        if index + 1 != line {
            out.push_str(content);
            continue;
        }
        use helix_core::unicode::segmentation::UnicodeSegmentation;
        for (at, character) in content.graphemes(true).enumerate() {
            if at == column {
                out.push_str(&format!("#[{character}|]#"));
            } else {
                out.push_str(character);
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_g_prints_the_file_name_and_the_position() -> anyhow::Result<()> {
    let modified = |percent| format!("\"[No Name]\" [Modified] 5 lines --{percent}%--");
    expect_message(&five_lines_at(1, 0), "<C-g>", &modified(20)).await?;
    expect_message(&five_lines_at(2, 0), "<C-g>", &modified(40)).await?;
    expect_message(&five_lines_at(5, 3), "<C-g>", &modified(100)).await?;
    expect_message(
        "#[o|]#ne\n",
        "ix<esc><C-g>",
        "\"[No Name]\" [Modified] 1 line --100%--",
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_g_in_an_empty_buffer_says_so() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some("<C-g>"),
        Some(&|app| assert_eq!(message(app), "\"[No Name]\" --No lines in buffer--")),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_g_with_a_count_prints_the_full_path_and_the_buffer_number() -> anyhow::Result<()> {
    // a file below the current directory has a short name
    let mut file = tempfile::Builder::new()
        .prefix("ctrl-g-")
        .suffix(".txt")
        .tempfile_in(".")?;
    use std::io::Write;
    file.write_all(b"a\nb\nc\n")?;
    file.flush()?;
    let name = file
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let full = helix_stdx::path::fold_home_dir(helix_stdx::path::canonicalize(file.path()))
        .to_string_lossy()
        .into_owned();
    assert_ne!(name, full);

    let mut app = AppBuilder::new().with_file(file.path(), None).build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("<C-g>"),
                Some(&|app| assert_eq!(message(app), format!("\"{name}\" 3 lines --33%--"))),
            ),
            (
                Some("j1<C-g>"),
                Some(&|app| assert_eq!(message(app), format!("\"{full}\" 3 lines --66%--"))),
            ),
            (
                Some("j2<C-g>"),
                Some(&|app| {
                    let number = helix_view::doc!(app.editor).id();
                    assert_eq!(
                        message(app),
                        format!("buf {number}: \"{full}\" 3 lines --100%--")
                    )
                }),
            ),
            (
                Some("x<C-g>"),
                Some(&|app| {
                    assert_eq!(
                        message(app),
                        format!("\"{name}\" [Modified] 3 lines --100%--")
                    )
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_g_marks_a_readonly_and_a_new_file() -> anyhow::Result<()> {
    let mut file = helpers::new_readonly_tempfile()?;
    let name = |path: &std::path::Path| {
        let path = helix_stdx::path::canonicalize(path);
        let path = helix_stdx::path::get_relative_path(path);
        helix_stdx::path::fold_home_dir(path)
            .to_string_lossy()
            .into_owned()
    };
    let readonly = name(file.path());
    test_key_sequences(
        &mut AppBuilder::new().with_file(file.path(), None).build()?,
        vec![
            (
                Some("<C-g>"),
                Some(&|app| {
                    assert_eq!(
                        message(app),
                        format!("\"{readonly}\" [readonly] --No lines in buffer--")
                    )
                }),
            ),
            (
                Some("ix<esc><C-g>"),
                Some(&|app| {
                    assert_eq!(
                        message(app),
                        format!("\"{readonly}\" [Modified][readonly] 1 line --100%--")
                    )
                }),
            ),
        ],
        false,
    )
    .await?;
    helpers::reload_file(&mut file).ok();

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("not-yet.txt");
    let new = name(&path);
    test_key_sequences(
        &mut AppBuilder::new().with_file(&path, None).build()?,
        vec![
            (
                Some("<C-g>"),
                Some(&|app| {
                    assert_eq!(
                        message(app),
                        format!("\"{new}\" [New] --No lines in buffer--")
                    )
                }),
            ),
            (
                Some("ix<esc><C-g>"),
                Some(&|app| {
                    assert_eq!(
                        message(app),
                        format!("\"{new}\" [Modified][New] 1 line --100%--")
                    )
                }),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// g CTRL-G
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn g_ctrl_g_prints_column_line_word_character_and_byte() -> anyhow::Result<()> {
    for (line, column, expected) in [
        (
            1,
            0,
            "Col 1 of 12-11; Line 1 of 5; Word 1 of 11; Char 1 of 42; Byte 1 of 73",
        ),
        // on a tab: the cursor is in its last screen column
        (
            2,
            4,
            "Col 9-8 of 10-9; Line 2 of 5; Word 4 of 11; Char 17 of 42; Byte 22 of 73",
        ),
        // an empty line: its line ending is the character and the byte
        (
            3,
            0,
            "Col 1 of 0; Line 3 of 5; Word 5 of 11; Char 20 of 42; Byte 25 of 73",
        ),
        // a composed and a wide character before the cursor
        (
            4,
            3,
            "Col 6-4 of 32-8; Line 4 of 5; Word 7 of 11; Char 24 of 42; Byte 48 of 73",
        ),
        (
            5,
            13,
            "Col 14 of 14; Line 5 of 5; Word 11 of 11; Char 41 of 42; Byte 72 of 73",
        ),
    ] {
        expect_message(&five_lines_at(line, column), "g<C-g>", expected).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn g_ctrl_g_leaves_characters_out_when_they_are_the_bytes() -> anyhow::Result<()> {
    expect_message(
        "one two\nth#[r|]#ee\n",
        "g<C-g>",
        "Col 3 of 5; Line 2 of 2; Word 3 of 3; Byte 11 of 14",
    )
    .await?;
    expect_message(
        "one#[ |]#two\nthree\n",
        "g<C-g>",
        "Col 4 of 7; Line 1 of 2; Word 1 of 3; Byte 4 of 14",
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn g_ctrl_g_in_an_empty_buffer_says_so() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some("g<C-g>"),
        Some(&|app| assert_eq!(message(app), "--No lines in buffer--")),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn g_ctrl_g_in_visual_mode_prints_what_is_selected() -> anyhow::Result<()> {
    for (line, column, keys, expected) in [
        (
            1,
            0,
            "vjg<C-g>",
            "Selected 2 of 5 Lines; 3 of 11 Words; 13 of 42 Chars; 16 of 73 Bytes",
        ),
        (
            1,
            0,
            "Vjg<C-g>",
            "Selected 2 of 5 Lines; 5 of 11 Words; 19 of 42 Chars; 24 of 73 Bytes",
        ),
        (
            1,
            2,
            "vg<C-g>",
            "Selected 1 of 5 Lines; 1 of 11 Words; 1 of 42 Chars; 1 of 73 Bytes",
        ),
        // an empty line: its line ending is what is selected
        (
            3,
            0,
            "vg<C-g>",
            "Selected 1 of 5 Lines; 0 of 11 Words; 1 of 42 Chars; 1 of 73 Bytes",
        ),
        (
            2,
            0,
            "vlg<C-g>",
            "Selected 1 of 5 Lines; 1 of 11 Words; 2 of 42 Chars; 6 of 73 Bytes",
        ),
        (
            1,
            6,
            "vjjg<C-g>",
            "Selected 3 of 5 Lines; 4 of 11 Words; 14 of 42 Chars; 19 of 73 Bytes",
        ),
    ] {
        test_key_sequence(
            &mut AppBuilder::new()
                .with_input_text(five_lines_at(line, column))
                .build()?,
            Some(keys),
            Some(&|app| {
                assert_eq!(message(app), expected, "{keys} in line {line}");
                // Visual mode goes on
                assert!(app.editor.mode().is_visual(), "{keys}");
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn g_ctrl_g_in_visual_mode_counts_from_either_end() -> anyhow::Result<()> {
    for (text, keys, expected) in [
        (
            "one #[t|]#wo\nthree\n",
            "vjg<C-g>",
            "Selected 2 of 2 Lines; 2 of 3 Words; 9 of 14 Bytes",
        ),
        (
            "one two\nth#[r|]#ee\n",
            "vkg<C-g>",
            "Selected 2 of 2 Lines; 3 of 3 Words; 9 of 14 Bytes",
        ),
        (
            "one two\nth#[r|]#ee\n",
            "Vg<C-g>",
            "Selected 1 of 2 Lines; 1 of 3 Words; 6 of 14 Bytes",
        ),
        // with the line ending
        (
            "one #[t|]#wo\nthree\n",
            "v$g<C-g>",
            "Selected 1 of 2 Lines; 1 of 3 Words; 4 of 14 Bytes",
        ),
        // `selection=exclusive`: without the character under the cursor
        (
            "#[o|]#ne two\nthree\n",
            ":set selection=exclusive<ret>vllg<C-g>",
            "Selected 1 of 2 Lines; 1 of 3 Words; 2 of 14 Bytes",
        ),
        (
            "one #[t|]#wo\nthree\n",
            ":set selection=exclusive<ret>vj0g<C-g>",
            "Selected 2 of 2 Lines; 2 of 3 Words; 5 of 14 Bytes",
        ),
    ] {
        expect_message(text, keys, expected).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// gx
// ---------------------------------------------------------------------------

/// Types `gx` on `text` and compares what the system opener was given.
async fn expect_opened(text: &str, expected: &[&str]) -> anyhow::Result<()> {
    expect_opened_by(text, "gx", expected).await
}

async fn expect_opened_by(text: &str, keys: &str, expected: &[&str]) -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().with_input_text(text).build()?,
        Some(keys),
        Some(&|app| {
            let opened: Vec<String> = effects()
                .into_iter()
                .filter_map(|effect| match effect {
                    Effect::Open(target) => Some(target),
                    _ => None,
                })
                .collect();
            assert_eq!(opened, expected, "{keys} on {text:?}");
            helpers::assert_status_not_error(&app.editor);
            assert_eq!(app.editor.mode(), helix_view::document::Mode::Normal);
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_opens_the_url_under_the_cursor() -> anyhow::Result<()> {
    let url = "https://example.com:8080/a?b=1&c=2";
    expect_opened(
        &format!("at <#[h|]#ttps://example.com:8080/a?b=1&c=2>.\n"),
        &[url],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_opens_the_url_when_the_cursor_is_inside_it() -> anyhow::Result<()> {
    expect_opened("go to file:///t#[m|]#p/x.\n", &["file:///tmp/x"]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_opens_the_path_under_the_cursor() -> anyhow::Result<()> {
    // punctuation after the name is not part of it
    expect_opened("see src/#[m|]#ain.rs, line 3\n", &["src/main.rs"]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_takes_the_next_name_when_the_cursor_is_on_none() -> anyhow::Result<()> {
    expect_opened("see #[ |]# src/main.rs\n", &["src/main.rs"]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_stops_a_name_at_a_colon_without_a_scheme() -> anyhow::Result<()> {
    expect_opened("#[m|]#ain.rs:12:3\n", &["main.rs"]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_expands_the_home_directory_of_a_path() -> anyhow::Result<()> {
    let home = helix_stdx::path::expand_tilde(std::path::Path::new("~/notes.txt"))
        .to_string_lossy()
        .into_owned();
    assert_ne!(home, "~/notes.txt");
    expect_opened("(#[~|]#/notes.txt)\n", &[&home]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_in_visual_mode_opens_what_is_selected() -> anyhow::Result<()> {
    // not the name under the cursor, which would end at the blank
    expect_opened_by("open #[m|]#y file.txt now\n", "v2Egx", &["my file.txt"]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_in_visual_mode_puts_the_selected_lines_together() -> anyhow::Result<()> {
    // without the blanks around them
    expect_opened_by(
        "#[ |]# https://example.com/a/\n    b/c.html  \nend\n",
        "Vjgx",
        &["https://example.com/a/b/c.html"],
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn gx_with_no_name_in_the_rest_of_the_line_is_an_error() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new()
            .with_input_text("name #[(|]#) \"\"\n")
            .build()?,
        Some("gx"),
        Some(&|app| {
            assert_eq!(message(app), "E446: No file name under cursor");
            assert_eq!(effects(), []);
        }),
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// CTRL-Z, CTRL-L, CTRL-C, gs
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_z_suspends_the_editor() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().with_input_text("#[o|]#ne\n").build()?,
        Some("<C-z>x"),
        Some(&|app| {
            assert_eq!(effects(), [Effect::Suspend]);
            // back from the shell, the editor goes on
            assert_eq!(text(app), "ne\n");
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_l_draws_the_screen_again() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new()
            .with_input_text("#[o|]#ne two\n")
            .build()?,
        Some("3<C-l>x"),
        Some(&|app| {
            assert_eq!(effects(), [Effect::Redraw]);
            // the count went with the key
            assert_eq!(text(app), "ne two\n");
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_with_nothing_to_interrupt_says_how_to_leave() -> anyhow::Result<()> {
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some("<C-c>"),
        Some(&|app| assert_eq!(message(app), "Type  :qa  and press <Enter> to exit Vilix")),
        false,
    )
    .await?;
    expect_message(
        "#[o|]#ne\n",
        "<C-c>",
        "Type  :qa!  and press <Enter> to abandon all changes and exit Vilix",
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_gives_up_the_command_being_typed() -> anyhow::Result<()> {
    for keys in ["d<C-c>x", "3<C-c>x", "\"a<C-c>x", "2d<C-c>x", "g<C-c>x"] {
        test_key_sequence(
            &mut AppBuilder::new()
                .with_input_text("#[o|]#ne two three\n")
                .build()?,
            Some(keys),
            Some(&|app| {
                assert_eq!(text(app), "ne two three\n", "{keys}");
                assert_eq!(app.editor.mode(), helix_view::document::Mode::Normal);
            }),
            false,
        )
        .await?;
    }
    // with a command to give up there is nothing to say
    expect_message("#[o|]#ne\n", "3<C-c>", "").await
}

#[tokio::test(flavor = "multi_thread")]
async fn gs_sleeps_for_a_second() -> anyhow::Result<()> {
    let started = Instant::now();
    test_key_sequence(
        &mut AppBuilder::new()
            .with_input_text("#[o|]#ne two\n")
            .build()?,
        Some("gsx"),
        Some(&|app| {
            // what was typed during the sleep is read after it
            assert_eq!(text(app), "ne two\n");
            assert!(started.elapsed() >= Duration::from_secs(1));
        }),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_ends_the_sleep_of_gs() -> anyhow::Result<()> {
    let started = Instant::now();
    test_key_sequence(
        &mut AppBuilder::new()
            .with_input_text("#[o|]#ne\ntwo\nthree\n")
            .build()?,
        // the count is the seconds; what waited when the interrupt came is
        // dropped with it
        Some("30gsdd<C-c>x"),
        Some(&|app| {
            assert_eq!(text(app), "ne\ntwo\nthree\n");
            assert!(started.elapsed() < Duration::from_secs(20));
        }),
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// The mouse
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_click_puts_the_cursor_on_the_character() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\nfive\n").await?;
    let cell = session.cell(0, 2, 6);
    session.click(cell).await;
    assert_eq!(cursor(&session.app), (2, 6));
    session.keys("x").await?;
    assert_eq!(text(&session.app), "one two\nthree our\nfive\n");

    // after the end of a line the cursor is on its last character
    let (row, column) = session.cell(0, 3, 3);
    session.click((row, column + 10)).await;
    assert_eq!(cursor(&session.app), (3, 3));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_gives_up_the_command_being_typed() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    session.keys("3d").await?;
    let cell = session.cell(0, 2, 6);
    session.click(cell).await;
    session.keys("x").await?;
    assert_eq!(text(&session.app), "one two\nthree our\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_in_insert_mode_puts_the_cursor_before_the_character() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    session.keys("ia").await?;
    let cell = session.cell(0, 2, 6);
    session.click(cell).await;
    assert_eq!(
        session.app.editor.mode(),
        helix_view::document::Mode::Insert
    );
    session.keys("b").await?;
    assert_eq!(text(&session.app), "aone two\nthree bfour\n");

    // after the end of a line the cursor is after its last character
    let (row, column) = session.cell(0, 1, 7);
    session.click((row, column + 10)).await;
    session.keys("c<esc>").await?;
    assert_eq!(text(&session.app), "aone twoc\nthree bfour\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drag_selects_in_visual_mode() -> anyhow::Result<()> {
    use helix_view::document::Mode;
    let mut session = Session::new("#[o|]#ne two\nthree four\nfive\n").await?;
    let (from, to) = (session.cell(0, 1, 4), session.cell(0, 2, 2));
    session
        .mouse(MouseEventKind::Down(MouseButton::Left), from, false)
        .await;
    // the button alone starts nothing
    assert_eq!(session.app.editor.mode(), Mode::Normal);
    session
        .mouse(MouseEventKind::Drag(MouseButton::Left), from, false)
        .await;
    assert_eq!(session.app.editor.mode(), Mode::Normal);
    session
        .mouse(MouseEventKind::Drag(MouseButton::Left), to, false)
        .await;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    session
        .mouse(MouseEventKind::Up(MouseButton::Left), to, false)
        .await;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    assert_eq!(cursor(&session.app), (2, 2));
    // from the character the button went down on to the one it came up on
    session.keys("d").await?;
    assert_eq!(text(&session.app), "one ee four\nfive\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drag_backwards_selects_up_to_where_it_began() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\nfive\n").await?;
    let (from, to) = (session.cell(0, 2, 2), session.cell(0, 1, 4));
    session
        .mouse(MouseEventKind::Down(MouseButton::Left), from, false)
        .await;
    session
        .mouse(MouseEventKind::Drag(MouseButton::Left), to, false)
        .await;
    session
        .mouse(MouseEventKind::Up(MouseButton::Left), to, false)
        .await;
    assert_eq!(cursor(&session.app), (1, 4));
    session.keys("d").await?;
    assert_eq!(text(&session.app), "one ee four\nfive\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_ends_visual_mode() -> anyhow::Result<()> {
    use helix_view::document::Mode;
    let mut session = Session::new("#[o|]#ne two\nthree four\nfive\n").await?;
    session.keys("vj").await?;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    let cell = session.cell(0, 3, 1);
    session.click(cell).await;
    assert_eq!(session.app.editor.mode(), Mode::Normal);
    assert_eq!(cursor(&session.app), (3, 1));
    session.keys("x").await?;
    assert_eq!(text(&session.app), "one two\nthree four\nfve\n");
    // the selection that ended is the one `gv` brings back
    session.keys("gvd").await?;
    assert_eq!(text(&session.app), "hree four\nfve\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_takes_the_end_of_the_selection_along() -> anyhow::Result<()> {
    let mut session = Session::with_zero_scrolloff(&sixty_lines()).await?;
    session.keys("jvj").await?;
    let cell = session.cell(0, 5, 0);
    session.mouse(MouseEventKind::ScrollDown, cell, false).await;
    session.mouse(MouseEventKind::ScrollDown, cell, false).await;
    assert!(session.app.editor.mode().is_visual());
    assert_eq!((topline(&session.app), cursor(&session.app)), (7, (7, 0)));
    // from line 2, where Visual mode began, to the cursor
    session.keys("rx").await?;
    let text = text(&session.app);
    assert!(text.starts_with("1\nx\nx\nx\nx\nx\nx\n8\n"), "{text:?}");
    session.end().await
}

/// Sixty numbered lines, the cursor in the first.
pub(super) fn sixty_lines() -> String {
    let mut text = String::from("#[1|]#\n");
    for line in 2..=60 {
        text.push_str(&format!("{line}\n"));
    }
    text
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_scrolls_three_lines() -> anyhow::Result<()> {
    let mut session = Session::with_zero_scrolloff(&sixty_lines()).await?;
    let cell = session.cell(0, 5, 0);
    session.mouse(MouseEventKind::ScrollDown, cell, false).await;
    // the cursor stays in the window
    assert_eq!((topline(&session.app), cursor(&session.app)), (4, (4, 0)));
    session.mouse(MouseEventKind::ScrollDown, cell, false).await;
    assert_eq!((topline(&session.app), cursor(&session.app)), (7, (7, 0)));
    session.mouse(MouseEventKind::ScrollUp, cell, false).await;
    assert_eq!((topline(&session.app), cursor(&session.app)), (4, (7, 0)));
    // at the top the wheel does nothing more
    session.mouse(MouseEventKind::ScrollUp, cell, false).await;
    session.mouse(MouseEventKind::ScrollUp, cell, false).await;
    assert_eq!((topline(&session.app), cursor(&session.app)), (1, (7, 0)));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_with_shift_scrolls_a_page() -> anyhow::Result<()> {
    let mut session = Session::with_zero_scrolloff(&sixty_lines()).await?;
    let cell = session.cell(0, 5, 0);
    // 22 lines of text on a screen of 24: a page is two lines less
    session.mouse(MouseEventKind::ScrollDown, cell, true).await;
    assert_eq!((topline(&session.app), cursor(&session.app)), (21, (21, 0)));
    session.mouse(MouseEventKind::ScrollUp, cell, true).await;
    assert_eq!((topline(&session.app), cursor(&session.app)), (1, (22, 0)));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_scrolls_in_insert_mode() -> anyhow::Result<()> {
    let mut session = Session::with_zero_scrolloff(&sixty_lines()).await?;
    session.keys("a").await?;
    let cell = session.cell(0, 5, 0);
    // nothing to scroll: the cursor stays after the last character
    session.mouse(MouseEventKind::ScrollUp, cell, false).await;
    session.keys("x").await?;
    // the line of the cursor leaves the window: the cursor goes to the
    // first line that is left, in its column
    session.mouse(MouseEventKind::ScrollDown, cell, false).await;
    assert_eq!(topline(&session.app), 4);
    assert_eq!(
        session.app.editor.mode(),
        helix_view::document::Mode::Insert
    );
    session.keys("y").await?;
    // with Shift a page, and the cursor goes to the first line of it, in
    // its column
    session.mouse(MouseEventKind::ScrollDown, cell, true).await;
    assert_eq!(topline(&session.app), 24);
    session.keys("z<esc>").await?;
    let text = text(&session.app);
    assert!(text.starts_with("1x\n2\n3\n4y\n"), "{text:?}");
    assert!(text.contains("\n23\n24z\n"), "{text:?}");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_scrolls_sideways_in_insert_mode() -> anyhow::Result<()> {
    let long: String = ('a'..='z').cycle().take(200).collect();
    let mut session = Session::new(&format!("#[x|]#{long}\nshort\n")).await?;
    let left = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        doc.view_offset(view.id).horizontal_offset
    };
    let width = {
        let (view, doc) = helix_view::current_ref!(session.app.editor);
        usize::from(view.inner_width(doc))
    };
    session.keys(":set nowrap<ret>i").await?;
    let cell = session.cell(0, 2, 0);
    session
        .mouse(MouseEventKind::ScrollRight, cell, false)
        .await;
    assert_eq!(left(&session.app), 6);
    session.mouse(MouseEventKind::ScrollRight, cell, true).await;
    assert_eq!(left(&session.app), 6 + width);
    session.mouse(MouseEventKind::ScrollLeft, cell, true).await;
    assert_eq!(left(&session.app), 6);
    session.mouse(MouseEventKind::ScrollLeft, cell, false).await;
    assert_eq!(left(&session.app), 0);
    // the cursor was taken along to stay in the window, and came back no
    // further than it had to
    assert_eq!(
        session.app.editor.mode(),
        helix_view::document::Mode::Insert
    );
    session.keys("!<esc>").await?;
    let text = text(&session.app);
    assert_eq!(text.matches('!').count(), 1);
    assert!(text.ends_with("\nshort\n"), "{text:?}");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_scrolls_the_window_under_the_pointer() -> anyhow::Result<()> {
    let mut session = Session::new(&sixty_lines()).await?;
    // a window above the current one, on the same buffer
    session
        .keys(":set nosplitbelow<ret>:split<ret><C-w>j")
        .await?;
    let tops = |app: &Application| -> Vec<usize> {
        app.editor
            .tree
            .views()
            .map(|(view, _)| {
                let doc = &app.editor.documents[&view.doc];
                doc.text().char_to_line(doc.view_offset(view.id).anchor) + 1
            })
            .collect()
    };
    let focused = |app: &Application| app.editor.tree.views().position(|(_, focus)| focus);
    let current = focused(&session.app).unwrap();
    let other = 1 - current;
    let cell = session.cell(other, 2, 0);
    session.mouse(MouseEventKind::ScrollDown, cell, false).await;
    let mut expected = vec![1, 1];
    expected[other] = 4;
    assert_eq!(tops(&session.app), expected);
    assert_eq!(focused(&session.app), Some(current));
    assert_eq!(cursor(&session.app), (1, 0));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheel_scrolls_six_columns_sideways() -> anyhow::Result<()> {
    let long: String = ('a'..='z').cycle().take(200).collect();
    let mut session = Session::new(&format!("#[x|]#{long}\nshort\n")).await?;
    let left = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        doc.view_offset(view.id).horizontal_offset
    };
    let cell = session.cell(0, 2, 0);
    // a wrapped line has nothing to the side
    session
        .mouse(MouseEventKind::ScrollRight, cell, false)
        .await;
    assert_eq!(left(&session.app), 0);

    session.keys(":set nowrap<ret>").await?;
    session
        .mouse(MouseEventKind::ScrollRight, cell, false)
        .await;
    assert_eq!((left(&session.app), cursor(&session.app)), (6, (1, 6)));
    session
        .mouse(MouseEventKind::ScrollRight, cell, false)
        .await;
    assert_eq!(left(&session.app), 12);
    session.mouse(MouseEventKind::ScrollLeft, cell, false).await;
    assert_eq!(left(&session.app), 6);
    // with Shift: the width of the window
    let width = {
        let (view, doc) = helix_view::current_ref!(session.app.editor);
        usize::from(view.inner_width(doc))
    };
    session.mouse(MouseEventKind::ScrollRight, cell, true).await;
    assert_eq!(left(&session.app), 6 + width);
    session.mouse(MouseEventKind::ScrollLeft, cell, true).await;
    assert_eq!(left(&session.app), 6);
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_middle_button_puts_before_the_character() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    session.keys("\"*yiw").await?;
    let cell = session.cell(0, 2, 6);
    session
        .mouse(MouseEventKind::Up(MouseButton::Middle), cell, false)
        .await;
    assert_eq!(text(&session.app), "one two\nthree onefour\n");
    // the cursor is after the text, as after `gP`
    assert_eq!(cursor(&session.app), (2, 9));
    session.keys("u").await?;
    assert_eq!(text(&session.app), "one two\nthree four\n");
    session.end().await
}

// ---------------------------------------------------------------------------
// The mouse chords: a button with CTRL or Shift held, or after `g`, `[`, `]`
// ---------------------------------------------------------------------------

/// A session on the file of the scripted language server, whose definition
/// of what is in line 3 is in line 4 and of anything else in line 3.
async fn tagged() -> anyhow::Result<(tempfile::NamedTempFile, Session)> {
    let (file, app) = super::lsp::scripted_text("one\ntwo\ntag\nfour\ntype\nsix\n").await?;
    Ok((file, Session::of(app).await?))
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_click_jumps_to_the_definition_of_the_word_clicked() -> anyhow::Result<()> {
    let (_file, mut session) = tagged().await?;
    // `CTRL-]` where the cursor is, in line 1, would go to line 3
    let cell = session.cell(0, 3, 1);
    session.press(MouseButton::Left, cell, Held::Ctrl).await;
    assert_eq!(cursor(&session.app).0, 4);
    // the jump was made from the click: that is where `CTRL-T` goes back to
    session.keys("<C-t>").await?;
    assert_eq!(cursor(&session.app), (3, 1));

    // a count goes to the key, and after the end of a line the word is the
    // one the line ends with
    session.keys("gg2").await?;
    let (row, column) = session.cell(0, 3, 2);
    session
        .press(MouseButton::Left, (row, column + 10), Held::Ctrl)
        .await;
    assert_eq!(cursor(&session.app).0, 5);
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_click_without_a_definition_leaves_the_cursor_at_the_click() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    let cell = session.cell(0, 2, 6);
    session.press(MouseButton::Left, cell, Held::Ctrl).await;
    assert_eq!(message(&session.app), "E433: No tags file");
    assert_eq!(cursor(&session.app), (2, 6));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn g_and_a_click_jump_to_the_definition_of_the_word_clicked() -> anyhow::Result<()> {
    let (_file, mut session) = tagged().await?;
    session.keys("g").await?;
    let cell = session.cell(0, 3, 1);
    session.press(MouseButton::Left, cell, Held::Nothing).await;
    assert_eq!(cursor(&session.app).0, 4);
    // the `g` went with the button: `x` is a command of its own
    session.keys("x").await?;
    assert_eq!(text(&session.app), "one\ntwo\ntag\nour\ntype\nsix\n");

    // with a count: the second definition
    session.keys("u<C-t>2g").await?;
    let cell = session.cell(0, 3, 1);
    session.press(MouseButton::Left, cell, Held::Nothing).await;
    assert_eq!(cursor(&session.app).0, 5);
    // on the last character of the last line
    session.keys("g").await?;
    let cell = session.cell(0, 6, 2);
    session.press(MouseButton::Left, cell, Held::Nothing).await;
    assert_eq!(cursor(&session.app).0, 3);
    session.keys("<C-t>").await?;
    assert_eq!(cursor(&session.app), (6, 2));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_right_click_goes_back_in_the_tag_stack() -> anyhow::Result<()> {
    let (_file, mut session) = tagged().await?;
    session.keys("<C-]>").await?;
    session.keys("<C-]>").await?;
    assert_eq!(cursor(&session.app).0, 4);
    // the cursor does not go to the click
    let cell = session.cell(0, 6, 2);
    session.press(MouseButton::Right, cell, Held::Ctrl).await;
    assert_eq!(cursor(&session.app).0, 3);
    session.keys("<C-]>").await?;
    session.keys("2").await?;
    session.press(MouseButton::Right, cell, Held::Ctrl).await;
    assert_eq!(cursor(&session.app), (1, 0));
    // at the bottom of the stack
    session.press(MouseButton::Right, cell, Held::Ctrl).await;
    assert_eq!(message(&session.app), "E555: At bottom of tag stack");
    assert_eq!(cursor(&session.app), (1, 0));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn g_and_a_right_click_go_back_in_the_tag_stack() -> anyhow::Result<()> {
    let (_file, mut session) = tagged().await?;
    session.keys("<C-]>").await?;
    session.keys("<C-]>").await?;
    session.keys("g").await?;
    let cell = session.cell(0, 6, 2);
    session.press(MouseButton::Right, cell, Held::Nothing).await;
    assert_eq!(cursor(&session.app).0, 3);
    session.keys("<C-]>").await?;
    session.keys("2g").await?;
    session.press(MouseButton::Right, cell, Held::Nothing).await;
    assert_eq!(cursor(&session.app), (1, 0));
    session.keys("g").await?;
    session.press(MouseButton::Right, cell, Held::Nothing).await;
    assert_eq!(message(&session.app), "E555: At bottom of tag stack");
    // the `g` went with the button
    session.keys("x").await?;
    assert_eq!(text(&session.app), "ne\ntwo\ntag\nfour\ntype\nsix\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn shift_click_selects_from_the_cursor_to_the_click() -> anyhow::Result<()> {
    use helix_view::document::Mode;
    let mut session = Session::new("#[o|]#ne two three\nfour five two\nsix two\n").await?;
    let cell = session.cell(0, 2, 10);
    session.press(MouseButton::Left, cell, Held::Shift).await;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    assert_eq!(cursor(&session.app), (2, 10));
    // in Visual mode the cursor end goes to the click
    let cell = session.cell(0, 1, 4);
    session.press(MouseButton::Left, cell, Held::Shift).await;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    assert_eq!(cursor(&session.app), (1, 4));
    session.keys("d").await?;
    assert_eq!(text(&session.app), "wo three\nfour five two\nsix two\n");

    // on the character of the cursor Visual mode begins all the same, and
    // linewise Visual mode stays linewise
    let cell = session.cell(0, 1, 0);
    session.press(MouseButton::Left, cell, Held::Shift).await;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    session.keys("V").await?;
    let (row, column) = session.cell(0, 2, 12);
    session
        .press(MouseButton::Left, (row, column + 10), Held::Shift)
        .await;
    assert_eq!(session.app.editor.mode(), Mode::VisualLine);
    assert_eq!(cursor(&session.app), (2, 12));
    session.keys("d").await?;
    assert_eq!(text(&session.app), "six two\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn shift_click_is_where_a_waiting_operator_reaches_to() -> anyhow::Result<()> {
    let buffer = "one #[t|]#wo three\nfour five two\nsix two\n";
    // from the cursor to the click, with both characters
    let mut session = Session::new(buffer).await?;
    session.keys("\"ad").await?;
    let cell = session.cell(0, 2, 10);
    session.press(MouseButton::Left, cell, Held::Shift).await;
    assert_eq!(text(&session.app), "one wo\nsix two\n");
    assert_eq!(cursor(&session.app), (1, 4));
    assert_eq!(
        session.app.editor.mode(),
        helix_view::document::Mode::Normal
    );
    session.keys("\"aP").await?;
    assert_eq!(
        text(&session.app),
        "one two three\nfour five two\nsix two\n"
    );

    // backwards, and the count of the Operator is of no Motion
    session.keys("j2gU").await?;
    let cell = session.cell(0, 1, 2);
    session.press(MouseButton::Left, cell, Held::Shift).await;
    assert_eq!(
        text(&session.app),
        "onE TWO THREE\nFOUR five two\nsix two\n"
    );
    assert_eq!(cursor(&session.app), (1, 2));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn shift_click_in_insert_mode_selects_and_insert_mode_goes_on() -> anyhow::Result<()> {
    use helix_view::document::Mode;
    let mut session = Session::new("one #[t|]#wo three\nfour five two\nsix two\n").await?;
    session.keys("i").await?;
    let cell = session.cell(0, 2, 10);
    session.press(MouseButton::Left, cell, Held::Shift).await;
    assert_eq!(session.app.editor.mode(), Mode::Visual);
    session.keys("d").await?;
    assert_eq!(session.app.editor.mode(), Mode::Insert);
    session.keys("X").await?;
    assert_eq!(text(&session.app), "one Xwo\nsix two\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn shift_right_click_searches_backward_for_the_word_clicked() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two three\nfour five two\nsix two\n").await?;
    let cell = session.cell(0, 2, 10);
    session.press(MouseButton::Right, cell, Held::Shift).await;
    assert_eq!(cursor(&session.app), (1, 4));
    // as after `#`: `n` goes on backward, around the begin of the buffer
    session.keys("n").await?;
    assert_eq!(cursor(&session.app), (3, 4));

    // a count is left out, and after the end of a line the word is the one
    // the line ends with
    session.keys("gg3").await?;
    let (row, column) = session.cell(0, 2, 12);
    session
        .press(MouseButton::Right, (row, column + 10), Held::Shift)
        .await;
    assert_eq!(cursor(&session.app), (1, 4));

    // on a line with no word the cursor stays at the click
    let mut session = Session::new("#[o|]#ne\n\nthree\n").await?;
    let cell = session.cell(0, 2, 0);
    session.press(MouseButton::Right, cell, Held::Shift).await;
    assert_eq!(cursor(&session.app), (2, 0));
    assert_eq!(message(&session.app), "E348: No string under cursor");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn g_and_the_middle_button_put_nothing() -> anyhow::Result<()> {
    let before = "one two\n    three four\n";
    let mut session = Session::new("#[o|]#ne two\n    three four\n").await?;
    session.keys("\"*yiwg").await?;
    let cell = session.cell(0, 2, 6);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(text(&session.app), before);
    assert_eq!(cursor(&session.app), (1, 0));
    // with a count and a register
    session.keys("3\"*g").await?;
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(text(&session.app), before);
    // after an Operator, which is given up
    session.keys("dg").await?;
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(text(&session.app), before);
    assert_eq!(cursor(&session.app), (1, 0));
    // the `g` went with the button: `x` is a command of its own
    session.keys("x").await?;
    assert_eq!(text(&session.app), "ne two\n    three four\n");
    session.end().await
}

/// A buffer whose first line is in the register `*`, linewise if `lines`.
async fn with_register(lines: bool) -> anyhow::Result<Session> {
    let mut session = Session::new("#[o|]#ne two\n    three four\nfive\n\n").await?;
    session.keys(if lines { "\"*yy" } else { "\"*yiw" }).await?;
    Ok(session)
}

#[tokio::test(flavor = "multi_thread")]
async fn open_bracket_and_the_middle_button_put_before_with_the_indent() -> anyhow::Result<()> {
    // lines, as `[p` puts them, and the cursor after them as after `gP`
    let mut session = with_register(true).await?;
    session.keys("[").await?;
    let cell = session.cell(0, 2, 6);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(
        text(&session.app),
        "one two\n    one two\n    three four\nfive\n\n"
    );
    assert_eq!(cursor(&session.app), (3, 0));
    session.keys("u").await?;
    assert_eq!(text(&session.app), "one two\n    three four\nfive\n\n");

    // with a count
    session.keys("3[").await?;
    let cell = session.cell(0, 2, 6);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(
        text(&session.app),
        "one two\n    one two\n    one two\n    one two\n    three four\nfive\n\n"
    );
    assert_eq!(cursor(&session.app), (5, 0));

    // characters, before the one clicked, from the register typed
    let mut session = with_register(false).await?;
    session.keys("w\"ayiw\"a[").await?;
    let cell = session.cell(0, 2, 6);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(text(&session.app), "one two\n    thtworee four\nfive\n\n");
    assert_eq!(cursor(&session.app), (2, 9));
    // in an empty line
    session.keys("[").await?;
    let cell = session.cell(0, 4, 0);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(
        text(&session.app),
        "one two\n    thtworee four\nfive\none\n"
    );
    assert_eq!(cursor(&session.app), (4, 2));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn close_bracket_and_the_middle_button_put_after_with_the_indent() -> anyhow::Result<()> {
    // lines, as `]p` puts them, and the cursor after them as after `gp`
    let mut session = with_register(true).await?;
    session.keys("]").await?;
    let cell = session.cell(0, 2, 6);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(
        text(&session.app),
        "one two\n    three four\n    one two\nfive\n\n"
    );
    assert_eq!(cursor(&session.app), (4, 0));
    session.keys("u").await?;
    assert_eq!(text(&session.app), "one two\n    three four\nfive\n\n");

    // characters, after the one clicked, with a count
    let mut session = with_register(false).await?;
    session.keys("3]").await?;
    let cell = session.cell(0, 2, 6);
    session
        .press(MouseButton::Middle, cell, Held::Nothing)
        .await;
    assert_eq!(
        text(&session.app),
        "one two\n    throneoneoneee four\nfive\n\n"
    );
    assert_eq!(cursor(&session.app), (2, 16));
    // after the end of a line: after its last character, and the cursor
    // stays on the last character of the line
    session.keys("]").await?;
    let (row, column) = session.cell(0, 3, 3);
    session
        .press(MouseButton::Middle, (row, column + 10), Held::Nothing)
        .await;
    assert_eq!(
        text(&session.app),
        "one two\n    throneoneoneee four\nfiveone\n\n"
    );
    assert_eq!(cursor(&session.app), (3, 6));
    session.end().await
}

// ---------------------------------------------------------------------------
// g<
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn g_lt_shows_the_last_output_of_several_lines_again() -> anyhow::Result<()> {
    let shown = |app: &Application| {
        app.editor
            .autoinfo
            .as_ref()
            .map(|info| (info.title.to_string(), info.text.clone()))
    };
    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    // with no output to show it does nothing
    session.keys("g<lt>").await?;
    assert_eq!(shown(&session.app), None);
    assert_eq!(message(&session.app), "");
    session.keys("x").await?;
    assert_eq!(text(&session.app), "ne two\nthree four\n");

    // output in the info box: the next key takes it away, `g<` shows it again
    session.keys("yy:registers<ret>").await?;
    let registers = shown(&session.app).expect("the registers");
    assert!(registers.1.contains("ne two"), "{registers:?}");
    session.keys("j").await?;
    assert_eq!(shown(&session.app), None);
    session.keys("g<lt>").await?;
    assert_eq!(shown(&session.app), Some(registers.clone()));
    // a message of one line is not what it shows, and a count changes nothing
    session.keys("k<C-g>").await?;
    assert_eq!(shown(&session.app), None);
    session.keys("3g<lt>").await?;
    assert_eq!(shown(&session.app), Some(registers.clone()));
    // in Visual mode, which goes on
    session.keys("vlg<lt>").await?;
    assert_eq!(shown(&session.app), Some(registers));
    session.keys("d").await?;
    assert_eq!(text(&session.app), " two\nthree four\n");

    // output that was a message of several lines is that message again
    session.keys(":tabnew<ret>:tabs<ret>").await?;
    let tabs = message(&session.app);
    assert!(tabs.lines().count() > 1, "{tabs:?}");
    session.keys("j").await?;
    assert_eq!(message(&session.app), "");
    session.keys("g<lt>").await?;
    assert_eq!(message(&session.app), tabs);
    assert_eq!(shown(&session.app), None);
    session.end().await
}
