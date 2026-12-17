//! Motion conformance is covered at the application key seam by the Oracle
//! cases in `conformance/cases/motions/`. The older selection-first `mm`,
//! multiline `f`/`t` and `<A-.>` tests described a different editing model.

use super::*;

/// `%` remains textual even when a language (and its syntax tree) is present.
/// Rust angles are not in the default matchpairs: skip to the parenthesis.
#[tokio::test(flavor = "multi_thread")]
async fn matchpairs_not_rust_syntax() -> anyhow::Result<()> {
    test_with_config(
        AppBuilder::new().with_file("example.rs", None),
        ("fn f#[<|]#T>(x: T) {}\n", "%", "fn f<T>(x: T#[)|]# {}\n"),
    )
    .await
}
