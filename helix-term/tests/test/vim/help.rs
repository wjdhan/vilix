//! Hand-written tests of family `help` (ticket 38): `:help`.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Here is what a Golden
//! cannot hold: the reference is vilix's own, so its text is not the
//! Oracle's.

use super::*;

use helix_view::options::{Opt, Value};
use tokio_stream::wrappers::UnboundedReceiverStream;

#[cfg(not(windows))]
fn resize_event(cols: u16, rows: u16) -> termina::event::Event {
    termina::event::Event::WindowResized(termina::WindowSize {
        cols,
        rows,
        pixel_width: None,
        pixel_height: None,
    })
}

#[cfg(windows)]
fn resize_event(cols: u16, rows: u16) -> crossterm::event::Event {
    crossterm::event::Event::Resize(cols, rows)
}

/// Types the keys of each step into an application that shows `text` on a
/// screen of 80 columns and 24 lines, the screen of the Oracle, and checks
/// what holds after them.
async fn steps(text: &str, steps: &[(&str, &dyn Fn(&Application))]) -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(text).build()?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx_stream = UnboundedReceiverStream::new(rx);
    tx.send(Ok(resize_event(80, 24)))?;
    for (keys, check) in steps {
        for key in helix_view::input::parse_macro(keys)? {
            tx.send(Ok(helpers::terminal_key(key)))?;
        }
        assert!(app.event_loop_until_idle(&mut rx_stream).await);
        check(&app);
    }
    helpers::quit(&mut app, &tx, &mut rx_stream).await?;
    helpers::close(&mut app).await
}

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

/// Whether a buffer is one of the reference: it begins as the reference
/// does, takes no change and is read-only.
fn is_help(doc: &helix_view::Document) -> bool {
    doc.text().line(0).to_string().contains("*help.txt*")
        && doc.option(Opt::Modifiable) == Value::Bool(false)
        && doc.option(Opt::Readonly) == Value::Bool(true)
}

/// The windows from the top: the `[row, column, width, height]` of the text
/// of each, whether it shows the reference, and whether it is the current
/// one.
fn windows(app: &Application) -> Vec<([u16; 4], bool, bool)> {
    let mut windows: Vec<_> = app
        .editor
        .tree
        .views()
        .map(|(view, focused)| {
            let area = view.area.clip_bottom(1);
            let help = is_help(app.editor.document(view.doc).unwrap());
            ([area.y, area.x, area.width, area.height], help, focused)
        })
        .collect();
    windows.sort();
    windows
}

/// The line of the cursor, without its line end, and the byte column of the
/// cursor in it.
fn cursor_line(app: &Application) -> (String, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let pos = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(pos);
    (
        text.line(line).to_string().trim_end().to_string(),
        text.char_to_byte(pos) - text.line_to_byte(line),
    )
}

/// The current window shows the reference, with the cursor on the `*` of
/// the tag `tag`.
fn at_tag(app: &Application, tag: &str) {
    assert!(
        is_help(helix_view::doc!(app.editor)),
        "not in the reference"
    );
    let (line, column) = cursor_line(app);
    let starred = format!("*{tag}*");
    assert!(
        line[column..].starts_with(&starred),
        "the cursor is not on {starred}: column {column} of {line:?}"
    );
}

/// The current window shows the reference from its first line, with the
/// cursor there.
fn at_top(app: &Application) {
    assert!(
        is_help(helix_view::doc!(app.editor)),
        "not in the reference"
    );
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    assert_eq!(doc.selection(view.id).primary().cursor(text), 0);
    assert_eq!(doc.view_offset(view.id).anchor, 0);
}

/// The reference is open above the one other window, 20 lines high, and has
/// the focus, in Normal mode.
fn help_is_open(app: &Application) {
    assert_eq!(
        windows(app),
        [([0, 0, 80, 20], true, true), ([21, 0, 80, 1], false, false)]
    );
    assert_eq!(app.editor.mode, helix_view::document::Mode::Normal);
}

/// One window, on the buffer `text`.
fn help_is_closed(app: &Application, text: &str) {
    assert_eq!(windows(app), [([0, 0, 80, 22], false, true)]);
    assert_eq!(helix_view::doc!(app.editor).text().to_string(), text);
    assert_eq!(app.editor.documents().count(), 1, "the buffer is gone too");
}

/// `:help` shows the first page of the reference in a window above, on a
/// buffer that takes no change, is read-only and is in no buffer list.
/// `:q` closes it.
#[tokio::test(flavor = "multi_thread")]
async fn help_opens_the_overview_in_a_split_that_takes_no_change() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            (":help<ret>", &|app| {
                help_is_open(app);
                at_top(app);
                assert_eq!(message(app), "");
            }),
            ("ix<esc>dd", &|app| {
                assert_eq!(
                    message(app),
                    "E21: Cannot make changes, 'modifiable' is off"
                );
                help_is_open(app);
                at_top(app);
                assert!(!helix_view::doc!(app.editor).is_modified());
            }),
            (":w<ret>", &|app| {
                assert!(message(app).starts_with("E"), "{}", message(app));
            }),
            (":ls<ret>", &|app| {
                let listed = message(app);
                assert_eq!(listed.lines().count(), 1, "{listed}");
            }),
            // writing every buffer leaves it alone
            (":wa<ret>", &|app| {
                assert!(!helix_view::doc!(app.editor).is_modified());
                help_is_open(app);
            }),
            (":q<ret>", &|app| help_is_closed(app, "one\n")),
            // `:h` is the same command
            (":h<ret>", &help_is_open),
            (":q<ret>", &|app| help_is_closed(app, "one\n")),
        ],
    )
    .await
}

/// `:help {topic}` goes to the tag of the topic, written as vim writes it.
#[tokio::test(flavor = "multi_thread")]
async fn help_with_a_topic_goes_to_its_tag() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            (":help i_CTRL-R<ret>", &|app| {
                help_is_open(app);
                at_tag(app, "i_CTRL-R");
                assert!(cursor_line(app).0.starts_with("CTRL-R {register}"));
            }),
            (":help v_o<ret>", &|app| at_tag(app, "v_o")),
            (":help c_CTRL-R<ret>", &|app| at_tag(app, "c_CTRL-R")),
            (":help 'scrolloff'<ret>", &|app| at_tag(app, "'scrolloff'")),
            (":help :s<ret>", &|app| {
                at_tag(app, ":s");
                assert!(cursor_line(app).0.starts_with(":substitute"));
            }),
            (":help CTRL-W_s<ret>", &|app| {
                at_tag(app, "CTRL-W_s");
                assert!(cursor_line(app).0.starts_with("CTRL-W s "));
                help_is_open(app);
            }),
            // an Operator with a Motion is the Operator
            (":help dw<ret>", &|app| {
                at_tag(app, "d");
                assert!(cursor_line(app).0.starts_with("d{motion}"));
            }),
            // the short name of an option; the quotes and the colon may be
            // left off
            (":help 'so'<ret>", &|app| at_tag(app, "'so'")),
            (":help scrolloff<ret>", &|app| at_tag(app, "'scrolloff'")),
            (":help helpclose<ret>", &|app| at_tag(app, ":helpclose")),
            // every entry says whether it is Supported or Excluded
            (":help i_CTRL-X_CTRL-D<ret>jj", &|app| {
                assert!(cursor_line(app).0.trim().starts_with("Excluded: "));
            }),
            (":help dd<ret>jj", &|app| {
                assert_eq!(cursor_line(app).0.trim(), "Supported");
            }),
            // `:help` alone is the first page again
            (":help<ret>", &|app| {
                at_top(app);
                help_is_open(app);
            }),
        ],
    )
    .await
}

/// A topic that is no tag of the reference is `E149`, and opens nothing.
/// vim's own help files are not part of the reference.
#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_topic_is_e149() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            (":help nosuchtopic<ret>", &|app| {
                assert_eq!(message(app), "E149: Sorry, no help for nosuchtopic");
                help_is_closed(app, "one\n");
            }),
            // tags of vim's help files
            (":help quickref<ret>", &|app| {
                assert_eq!(message(app), "E149: Sorry, no help for quickref");
                help_is_closed(app, "one\n");
            }),
            (":help usr_01.txt<ret>", &|app| {
                assert_eq!(message(app), "E149: Sorry, no help for usr_01.txt");
            }),
            // with the reference open, the cursor stays
            (":help 'so'<ret>:help nosuchtopic<ret>", &|app| {
                assert_eq!(message(app), "E149: Sorry, no help for nosuchtopic");
                at_tag(app, "'so'");
            }),
        ],
    )
    .await
}

/// `<F1>` and `<Help>` in Normal mode open the reference.
#[tokio::test(flavor = "multi_thread")]
async fn f1_and_help_open_the_reference_in_normal_mode() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            ("<F1>", &|app| {
                help_is_open(app);
                at_top(app);
            }),
            (":q<ret>", &|app| help_is_closed(app, "one\n")),
            ("<help>", &|app| {
                help_is_open(app);
                at_top(app);
            }),
            (":q<ret>", &|app| help_is_closed(app, "one\n")),
        ],
    )
    .await
}

/// `<F1>` and `<Help>` in Insert mode leave it, without the repeats of a
/// count, and open the reference.
#[tokio::test(flavor = "multi_thread")]
async fn f1_and_help_leave_insert_mode_and_open_the_reference() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            ("3ifoo<F1>", &|app| {
                help_is_open(app);
                at_top(app);
            }),
            (":q<ret>", &|app| {
                help_is_closed(app, "fooone\n");
                assert_eq!(cursor_line(app).1, 2);
            }),
            ("A bar<help>", &help_is_open),
            (":q<ret>", &|app| {
                help_is_closed(app, "fooone bar\n");
                assert_eq!(cursor_line(app).1, 9);
            }),
        ],
    )
    .await
}

/// A help window that is open is used again, from any window, and
/// `:helpclose` closes it from any window.
#[tokio::test(flavor = "multi_thread")]
async fn the_help_window_is_used_again_and_helpclose_closes_it() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            (":help<ret><C-w>j", &|app| {
                assert_eq!(
                    windows(app),
                    [([0, 0, 80, 20], true, false), ([21, 0, 80, 1], false, true)]
                );
            }),
            (":help 'so'<ret>", &|app| {
                help_is_open(app);
                at_tag(app, "'so'");
            }),
            ("<C-w>j:helpclose<ret>", &|app| {
                help_is_closed(app, "one\n");
                assert_eq!(message(app), "");
            }),
            // nothing to close is no error
            (":helpclose<ret>", &|app| {
                help_is_closed(app, "one\n");
                assert_eq!(message(app), "");
            }),
            (":help<ret>:helpc<ret>", &|app| help_is_closed(app, "one\n")),
        ],
    )
    .await
}

/// There is one help window: `:help` in another tab page moves it there.
#[tokio::test(flavor = "multi_thread")]
async fn the_help_window_moves_to_the_tab_page_that_asks_for_it() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            (":help<ret>:tabnew<ret>:help 'so'<ret>", &|app| {
                at_tag(app, "'so'");
                let windows = windows(app);
                assert_eq!(windows.len(), 2);
                assert!(windows[0].1 && windows[0].2 && !windows[1].1);
                assert_eq!(app.editor.tree.tab_count(), 2);
            }),
            (":q<ret>gt", &|app| {
                // the first tab page has its one window again
                assert_eq!(windows(app).len(), 1);
                assert!(!windows(app)[0].1);
                assert_eq!(app.editor.tree.tab_count(), 2);
            }),
        ],
    )
    .await
}

/// Beside a window that is not as wide as the screen, the help window opens
/// at the very top, as wide as the screen.
#[tokio::test(flavor = "multi_thread")]
async fn the_help_window_is_as_wide_as_the_screen() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[(":vsplit<ret>:help<ret>", &|app| {
            let windows = windows(app);
            assert_eq!(windows.len(), 3);
            assert_eq!(windows[0], ([0, 0, 80, 20], true, true));
            assert!(windows[1..]
                .iter()
                .all(|(area, help, _)| area[0] == 21 && !help));
        })],
    )
    .await
}

/// `CTRL-]` on a tag in the help window goes to it, with no language server,
/// and `CTRL-T` goes back.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_right_bracket_follows_a_tag_and_ctrl_t_returns() -> anyhow::Result<()> {
    steps(
        "#[|o]#ne\n",
        &[
            (":help<ret>/|options.txt|<ret>", &|app| {
                let (line, column) = cursor_line(app);
                assert!(line[column..].starts_with("|options.txt|"), "{line}");
            }),
            ("<C-]>", &|app| {
                assert_eq!(message(app), "");
                at_tag(app, "options.txt");
            }),
            // a link in a line of the next page, with the cursor inside it
            ("/'scrolloff' 'so'<ret>ll<C-]>", &|app| {
                at_tag(app, "'scrolloff'");
            }),
            ("<C-t>", &|app| {
                let (line, column) = cursor_line(app);
                assert!(line.starts_with("'scrolloff' 'so'"), "{line}");
                assert_eq!(column, 2);
            }),
            ("<C-t>", &|app| {
                let (line, column) = cursor_line(app);
                assert!(line[column..].starts_with("|options.txt|"), "{line}");
                assert_eq!(message(app), "");
            }),
            ("<C-t>", &|app| {
                assert_eq!(message(app), "E555: At bottom of tag stack");
            }),
            // `:tag` and `:pop` use the same stack
            (":tag<ret>", &|app| at_tag(app, "options.txt")),
            (":tag v_o<ret>", &|app| at_tag(app, "v_o")),
            (":pop<ret>", &|app| at_tag(app, "options.txt")),
            (":pop<ret>", &|app| {
                let (line, column) = cursor_line(app);
                assert!(line[column..].starts_with("|options.txt|"), "{line}");
                assert_eq!(message(app), "");
            }),
            // a word that is no tag
            ("gg0<C-]>", &|app| {
                assert_eq!(message(app), "E426: Tag not found: vilix");
                assert_eq!(cursor_line(app).1, 0);
            }),
        ],
    )
    .await
}

/// `K` is language-server hover in the help window too: it does not look
/// the word up in the reference.
#[tokio::test(flavor = "multi_thread")]
async fn k_does_not_consult_the_reference() -> anyhow::Result<()> {
    steps(
        "#[|s]#crolloff\n",
        &[
            ("K", &|app| {
                assert_eq!(message(app), "No configured language server supports hover");
                help_is_closed(app, "scrolloff\n");
            }),
            (":help<ret>/|options.txt|<ret>K", &|app| {
                assert_eq!(message(app), "No configured language server supports hover");
                let (line, column) = cursor_line(app);
                assert!(line[column..].starts_with("|options.txt|"), "{line}");
            }),
        ],
    )
    .await
}
