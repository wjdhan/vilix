//! Join preserves existing whitespace, but `J` and `gJ` handle the next
//! line's indentation differently. The remaining operator tests are Goldens.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn join_across_blank_line() -> anyhow::Result<()> {
    test(("#[a|]#bc\n\n   def\n", "JJ", "abc#[ |]#def\n")).await?;
    test(("#[a|]#bc\n\n   def\n", "gJgJ", "abc#[ |]#  def\n")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn join_preserves_trailing_spaces() -> anyhow::Result<()> {
    test(("#[a|]#bc  \n   def\n", "J", "abc  #[d|]#ef\n")).await?;
    test(("#[a|]#bc  \n   def\n", "gJ", "abc  #[ |]#  def\n")).await
}
