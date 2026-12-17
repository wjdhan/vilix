//! Marks and history behavior that a single-buffer Golden cannot observe.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn global_mark_returns_to_the_file_and_column_it_was_set_in() -> anyhow::Result<()> {
    let first = temp_file_with_contents("first\nmarked here\n")?;
    let other = temp_file_with_contents("other file\n")?;
    let keys = format!("jwmA:open {}<ret>`A", other.path().display());
    let check = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(&app.editor);
        assert_eq!(doc.path(), Some(first.path()));
        assert_eq!(
            doc.selection(view.id)
                .primary()
                .cursor(doc.text().slice(..)),
            13
        );
    };
    test_key_sequence(
        &mut AppBuilder::new().with_file(first.path(), None).build()?,
        Some(&keys),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn global_mark_reopens_a_closed_file() -> anyhow::Result<()> {
    let first = temp_file_with_contents("first\nmarked here\n")?;
    let other = temp_file_with_contents("other\n")?;
    let keys = format!("jwmA:open {}<ret>:bco<ret>`A", other.path().display());
    let check = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(&app.editor);
        assert_eq!(doc.path(), Some(first.path()));
        assert_eq!(
            doc.selection(view.id)
                .primary()
                .cursor(doc.text().slice(..)),
            13
        );
    };
    test_key_sequence(
        &mut AppBuilder::new().with_file(first.path(), None).build()?,
        Some(&keys),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_mark_reports_e20() -> anyhow::Result<()> {
    let check = |app: &Application| {
        assert_eq!(
            app.editor.get_status().unwrap().0.as_ref(),
            "E20: Mark not set"
        );
    };
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some("ma:delmarks a<ret>`a"),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn jumps_lists_the_lines_left_in_order() -> anyhow::Result<()> {
    let file = temp_file_with_contents("alpha\nbeta\ngamma\n")?;
    let check = |app: &Application| {
        let info = app.editor.autoinfo.as_ref().expect("jump listing");
        assert!(info.text.contains("2     1    1 alpha"), "{}", info.text);
        assert!(info.text.contains("1     3    1 gamma"), "{}", info.text);
    };
    test_key_sequence(
        &mut AppBuilder::new().with_file(file.path(), None).build()?,
        Some(":clearjumps<ret>lG2G:jumps<ret>"),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_marks_the_entry_selected_by_g_semicolon() -> anyhow::Result<()> {
    let file = temp_file_with_contents("alpha\nbeta\ngamma\n")?;
    let check = |app: &Application| {
        let info = app.editor.autoinfo.as_ref().expect("change listing");
        assert!(info.text.contains("1     1    0 lpha"), "{}", info.text);
        assert!(info.text.contains(">   0     2    0 eta"), "{}", info.text);
    };
    test_key_sequence(
        &mut AppBuilder::new().with_file(file.path(), None).build()?,
        Some("xjxg;:changes<ret>"),
        Some(&check),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn marks_listing_can_be_filtered_by_name() -> anyhow::Result<()> {
    let check = |app: &Application| {
        let list = &app.editor.autoinfo.as_ref().expect("mark listing").text;
        assert!(list.contains(" a      1"), "{list}");
        assert!(!list.contains(" b      1"), "{list}");
    };
    test_key_sequence(
        &mut AppBuilder::new().build()?,
        Some("mamb:marks a<ret>"),
        Some(&check),
        false,
    )
    .await
}
