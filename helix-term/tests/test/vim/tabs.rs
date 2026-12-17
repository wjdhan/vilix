//! Tab line, file opening and quitting: effects the Golden cannot show.
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn showtabline_hides_or_shows_pages_and_marks_changed_buffers() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    // The text-only screen helper drops the style that marks the selected page.
    let label_styles = |app: &Application| {
        let row = helix_view::graphics::Rect::new(0, 0, 80, 1);
        let mut surface = tui::buffer::Buffer::empty(row);
        helix_term::ui::EditorView::render_tabline(&app.editor, row, &mut surface);
        [1, 14].map(|x| surface.get(x, 0).unwrap().style())
    };
    let before = std::cell::Cell::new(None);
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set showtabline=2<ret>"),
                Some(&|app| assert!(app.screen()[0].contains("[No Name]"))),
            ),
            (
                Some(":set showtabline=1<ret>"),
                Some(&|app| assert!(!app.screen()[0].contains("[No Name]"))),
            ),
            (
                Some("ix<esc>:tabnew<ret>"),
                Some(&|app| {
                    assert!(app.screen()[0].contains("+ [No Name]  [No Name]"));
                    let styles = label_styles(app);
                    assert_ne!(styles[0], styles[1]);
                    before.set(Some(styles));
                }),
            ),
            (
                Some("gT"),
                Some(&|app| {
                    let [inactive, active] = before.get().unwrap();
                    assert_eq!(label_styles(app), [active, inactive]);
                }),
            ),
            (
                Some(":set showtabline=0<ret>"),
                Some(&|app| assert!(!app.screen()[0].contains("[No Name]"))),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn tabclose_checks_all_windows_before_closing_any() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set nohidden<ret>:tabnew<ret>:vnew<ret>ix<esc><C-w>w:tabclose<ret>"),
                Some(&|app| {
                    assert_eq!(app.editor.tree.tab_count(), 2);
                    assert_eq!(app.editor.tree.len(), 2);
                    assert!(app.editor.get_status().unwrap().0.contains("E445"));
                }),
            ),
            (
                Some(":tabclose!<ret>"),
                Some(&|app| assert_eq!(app.editor.tree.tab_count(), 1)),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn tabedit_opens_file_and_quit_exits_only_on_last_page() -> anyhow::Result<()> {
    let file = helpers::temp_file_with_contents("on disk\n")?;
    let mut app = AppBuilder::new().build()?;
    let edit = format!(":tabedit {}<ret>", file.path().display());
    helpers::test_key_sequences(
        &mut app,
        vec![
            (
                Some(&edit),
                Some(&|app| {
                    assert_eq!(helix_view::doc!(app.editor).text().to_string(), "on disk\n")
                }),
            ),
            (
                Some(":tabs<ret>"),
                Some(&|app| {
                    let screen = app.screen();
                    assert!(screen.iter().any(|line| line.contains("Tab page 1")));
                    assert!(screen.iter().any(|line| line.contains("Tab page 2")));
                }),
            ),
            (
                Some(":q<ret>"),
                Some(&|app| assert_eq!(app.editor.tree.tab_count(), 1)),
            ),
            (Some(":q<ret>"), None),
        ],
        true,
    )
    .await
}
