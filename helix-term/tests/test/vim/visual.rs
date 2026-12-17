//! Key-driven coverage for formatting a Visual selection. Oracle cases under
//! `conformance/cases/visual` cover the other operators and selection kinds.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn reflow_selected_lines() -> anyhow::Result<()> {
    test((
        "#[a|]# b c d e\nf g h\n",
        ":set tw=5<ret>Vjgq",
        "a b c\nd e f\n#[g|]# h\n",
    ))
    .await
}

/// `:reflow` wraps the lines of the range it is given at the width it is
/// given, the selected lines after `V`; with no range, the line of the
/// cursor. The lines outside stay as they are.
#[tokio::test(flavor = "multi_thread")]
async fn reflow_takes_a_range_of_lines() -> anyhow::Result<()> {
    const TEXT: &str = "a b c d e\nf g h\n\ni j k l m n\n";
    let text = |s: &misc::Session| helix_view::doc!(s.app.editor).text().to_string();
    let mut s = misc::Session::new(&format!("#[a|]#{}", &TEXT[1..])).await?;
    s.keys("Vj:reflow 5<ret>").await?;
    assert_eq!(text(&s), "a b c\nd e f\ng h\n\ni j k l m n\n");
    assert_eq!(s.app.editor.mode(), helix_view::document::Mode::Normal);
    s.keys("u").await?;
    assert_eq!(text(&s), TEXT);
    s.keys(":4reflow 5<ret>").await?;
    assert_eq!(text(&s), "a b c d e\nf g h\n\ni j k\nl m n\n");
    s.keys("ugg:reflow 5<ret>").await?;
    assert_eq!(text(&s), "a b c\nd e\nf g h\n\ni j k l m n\n");
    s.end().await
}
