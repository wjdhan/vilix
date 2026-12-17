//! Settings of `[editor]` that have an effect of their own: the line of
//! buffers, the `register` element of the statusline, the names of the
//! Visual modes, `:set-option`, and the order of the files of `--vsplit`.
use super::*;

use helix_view::editor::{BufferLine, Config as EditorConfig, StatusLineElement, WhitespaceRender};
use helix_view::tree::Layout;

fn with_editor(change: impl FnOnce(&mut EditorConfig)) -> AppBuilder {
    let mut editor = test_editor_config();
    change(&mut editor);
    AppBuilder::new().with_config(Config {
        editor,
        ..Default::default()
    })
}

/// The line of the screen that is the statusline of the only window.
fn statusline(app: &Application) -> String {
    let screen = app.screen();
    screen[screen.len() - 2].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn bufferline_lists_the_buffers_where_the_tab_line_is_not_shown() -> anyhow::Result<()> {
    let mut app = with_editor(|editor| editor.bufferline = BufferLine::Always).build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                None,
                Some(&|app| {
                    assert!(
                        app.screen()[0].starts_with(" [No Name] "),
                        "{:?}",
                        app.screen()[0]
                    )
                }),
            ),
            (
                Some("ix<esc>"),
                Some(&|app| assert!(app.screen()[0].starts_with(" [No Name][+] "))),
            ),
            (
                Some(":new<ret>"),
                Some(&|app| assert!(app.screen()[0].starts_with(" [No Name][+]  [No Name] "))),
            ),
            // the tab line of more than one page comes first
            (
                Some(":tabnew<ret>"),
                Some(&|app| assert!(!app.screen()[0].contains("[+]"), "{:?}", app.screen()[0])),
            ),
            (
                Some(":tabclose<ret>"),
                Some(&|app| assert!(app.screen()[0].contains("[No Name][+]"))),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn bufferline_multiple_waits_for_a_second_buffer() -> anyhow::Result<()> {
    let mut app = with_editor(|editor| editor.bufferline = BufferLine::Multiple).build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                None,
                Some(&|app| assert!(!app.screen()[0].contains("[No Name]"))),
            ),
            (
                Some(":new<ret>"),
                Some(&|app| assert!(app.screen()[0].starts_with(" [No Name]  [No Name] "))),
            ),
        ],
        false,
    )
    .await?;
    // and with no setting there is no such line
    let mut app = AppBuilder::new().build()?;
    test_key_sequence(
        &mut app,
        Some(":new<ret>"),
        Some(&|app| assert!(!app.screen()[0].contains("[No Name]  [No Name]"))),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_register_element_shows_the_register_of_the_command_being_typed() -> anyhow::Result<()>
{
    let mut app = with_editor(|editor| {
        editor.statusline.right = vec![StatusLineElement::Register];
    })
    .with_input_text("#[o|]#ne\n")
    .build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                None,
                Some(&|app| assert!(!statusline(app).contains("reg="))),
            ),
            (
                Some("\"a"),
                Some(&|app| assert!(statusline(app).contains(" reg=a "), "{}", statusline(app))),
            ),
            (
                Some("yy"),
                Some(&|app| assert!(!statusline(app).contains("reg="))),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_visual_modes_have_the_configured_names() -> anyhow::Result<()> {
    let mut app = with_editor(|editor| {
        editor.statusline.mode.visual = "PICK".into();
        editor.statusline.mode.visual_block = "COLUMNS".into();
    })
    .with_input_text("#[o|]#ne\n")
    .build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some("v"),
                Some(&|app| assert!(statusline(app).contains(" PICK "), "{}", statusline(app))),
            ),
            (
                Some("V"),
                Some(&|app| assert!(statusline(app).contains(" V-LINE "))),
            ),
            (
                Some("<C-v>"),
                Some(&|app| assert!(statusline(app).contains(" COLUMNS "))),
            ),
        ],
        false,
    )
    .await
}

/// A setting that is a table by default takes a bare word too; a word it
/// has no use for is still refused.
#[tokio::test(flavor = "multi_thread")]
async fn set_option_takes_a_word_where_the_default_is_a_table() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set-option whitespace.render all<ret>"),
                Some(&|app| {
                    let render = app.editor.config().whitespace.render.clone();
                    assert_eq!(
                        render,
                        WhitespaceRender::Basic(helix_view::editor::WhitespaceRenderValue::All)
                    );
                }),
            ),
            (
                Some(":set-option whitespace.render sometimes<ret>"),
                Some(&|app| {
                    assert!(app.editor.is_err());
                    let render = app.editor.config().whitespace.render.clone();
                    assert_eq!(
                        render,
                        WhitespaceRender::Basic(helix_view::editor::WhitespaceRenderValue::All)
                    );
                }),
            ),
        ],
        false,
    )
    .await
}

/// `--vsplit a b`: `a` is the left window and `b` the right one, as with
/// `vim -O`, whatever `splitright` says.
#[tokio::test(flavor = "multi_thread")]
async fn the_files_of_a_split_are_laid_out_in_the_order_given() -> anyhow::Result<()> {
    let first = helpers::temp_file_with_contents("FIRST\n")?;
    let second = helpers::temp_file_with_contents("SECOND\n")?;
    let mut app = AppBuilder::new()
        .with_file(first.path(), None)
        .with_file(second.path(), None)
        .with_split(Layout::Vertical)
        .build()?;
    test_key_sequence(
        &mut app,
        None,
        Some(&|app| {
            let row = &app.screen()[0];
            let (left, right) = (row.find("FIRST"), row.find("SECOND"));
            assert!(left.is_some() && left < right, "{row:?}");
        }),
        false,
    )
    .await?;
    let mut app = AppBuilder::new()
        .with_file(first.path(), None)
        .with_file(second.path(), None)
        .with_split(Layout::Horizontal)
        .build()?;
    test_key_sequence(
        &mut app,
        None,
        Some(&|app| {
            let screen = app.screen();
            let row = |text| screen.iter().position(|line| line.contains(text));
            assert!(
                row("FIRST").is_some() && row("FIRST") < row("SECOND"),
                "{screen:?}"
            );
        }),
        false,
    )
    .await
}
