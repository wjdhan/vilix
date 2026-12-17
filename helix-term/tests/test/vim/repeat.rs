//! Hand-written tests of family `repeat` (ticket 16): the dot command and the undo keys.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::*;

/// `:earlier {N}f` and `:later {N}f` go by the writes of the file: to the
/// text as it was written, to the text before the first change when there
/// is no write that far back, and to the newest text when there is none
/// that far on. No Golden holds a file.
#[tokio::test(flavor = "multi_thread")]
async fn earlier_and_later_go_by_file_writes() -> anyhow::Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    let is = |expected: &'static str| {
        move |app: &Application| {
            assert_eq!(helix_view::doc!(app.editor).text().to_string(), expected);
        }
    };
    let (a, ba, cba, empty) = (is("a\n"), is("ba\n"), is("cba\n"), is(""));
    test_key_sequences(
        &mut AppBuilder::new().with_file(file.path(), None).build()?,
        vec![
            (Some("ia<esc>:w<ret>"), Some(&a)),
            (Some("ib<esc>:w<ret>"), Some(&ba)),
            (Some("ic<esc>"), Some(&cba)),
            // changed since the last write: the text as it was written
            (Some(":earlier 1f<ret>"), Some(&ba)),
            (Some(":earlier 1f<ret>"), Some(&a)),
            (Some(":earlier 1f<ret>"), Some(&empty)),
            (Some(":later 2f<ret>"), Some(&ba)),
            (Some(":later 1f<ret>"), Some(&cba)),
            (Some(":earlier 9f<ret>"), Some(&empty)),
            (Some(":later 1f<ret>"), Some(&a)),
            (Some(":later 9f<ret>"), Some(&cba)),
        ],
        false,
    )
    .await
}
