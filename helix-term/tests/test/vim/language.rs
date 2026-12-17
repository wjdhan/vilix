//! Hand-written tests of family `language` (ticket 32): comments and indentation from the language data.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Those of this family
//! run on plain text with no language, where the Oracle and vilix follow the
//! same rule. What a language adds comes from Helix's language data
//! (ADR 0005) and is pinned here. The `gc` rule itself was read off
//! Neovim 0.11.5 started with `nvim --clean`, on the same text and keys.

use super::*;

/// Runs `keys` on `input` in a buffer of language `language`.
async fn lang(language: &str, input: &str, keys: &str, output: &str) -> anyhow::Result<()> {
    test((input, format!(":lang {language}<ret>{keys}"), output)).await
}

// ----- gc -----------------------------------------------------------------------

/// `gc{motion}` comments the lines of the Motion with the comment token of
/// the language, and uncomments them only if every line that is not blank is
/// a comment.
#[tokio::test(flavor = "multi_thread")]
async fn gc_toggles_the_comments_of_the_lines_of_a_motion() -> anyhow::Result<()> {
    // the marker goes where the least indent ends; a blank line gets it too
    lang(
        "rust",
        "#[f|]#n main() {\n    let x = 1;\n\n        let y = 2;\n}\n",
        "jgc2j",
        "fn main() {\n#[ |]#   // let x = 1;\n    //\n    //     let y = 2;\n}\n",
    )
    .await?;
    lang(
        "rust",
        "fn #[m|]#ain() {\n    let x = 1;\n}\n",
        "gcG",
        "// #[f|]#n main() {\n//     let x = 1;\n// }\n",
    )
    .await?;
    // every line that is not blank is a comment: the markers go, with the
    // blank after them if it is there
    lang(
        "rust",
        "    //#[a|]#\n  // b\n\n//c\nd\n",
        "gc2j",
        "    #[a|]#\n  b\n\n//c\nd\n",
    )
    .await?;
    lang(
        "rust",
        "    //#[a|]#\n  // b\n\n//c\nd\n",
        "gcip",
        "#[ |]#   a\n  b\n\n//c\nd\n",
    )
    .await?;
    // one line that is no comment: all of them become comments
    lang(
        "rust",
        "#[a|]#\n// b\nc\nd\n",
        "gcj",
        "#[/|]#/ a\n// // b\nc\nd\n",
    )
    .await?;
    // a comment that is left empty leaves an empty line
    lang(
        "rust",
        "y\n#[ |]#   //\n    // \n    //  x\n",
        "gc2j",
        "y\n#[\n|]#\n\n     x\n",
    )
    .await?;
    // the indent of the line with the fewest blanks is kept as it is
    lang(
        "rust",
        "#[\t|]#a\n    b\n",
        "gcj",
        "#[\t|]#// a\n\t//    b\n",
    )
    .await?;
    // a Motion upward, a Motion within the line, a Text object
    lang(
        "rust",
        "a\nb\n#[c|]#\nd\n",
        "gck",
        "a\n#[/|]#/ b\n// c\nd\n",
    )
    .await?;
    lang("rust", "a#[b|]#c\nb\n", "gc$", "/#[/|]# abc\nb\n").await?;
    lang("rust", "a#[b|]#c d\nb\n", "gciw", "#[/|]#/ abc d\nb\n").await?;
    // a Motion that fails toggles nothing
    lang("rust", "#[a|]#\nb\n", "gck", "#[a|]#\nb\n").await?;
    lang("rust", "a\n#[b|]#\n", "gcj", "a\n#[b|]#\n").await?;
    lang("rust", "#[a|]#\nb\n", "gcfz", "#[a|]#\nb\n").await?;
    // blank lines alone are left alone
    lang("rust", "a\n#[\n|]#  \nb\n", "gcj", "a\n#[\n|]#  \nb\n").await?;
    // the dot command repeats it with its Motion, and `u` undoes it
    lang(
        "rust",
        "#[a|]#\nb\nc\nd\n",
        "gcjjj.",
        "// a\n// b\n#[/|]#/ c\n// d\n",
    )
    .await?;
    lang("rust", "#[a|]#\nb\n", "gcju", "#[a|]#\nb\n").await?;
    Ok(())
}

/// `gcc` toggles the comment of `count` lines from the cursor line.
#[tokio::test(flavor = "multi_thread")]
async fn gcc_toggles_the_comments_of_count_lines() -> anyhow::Result<()> {
    // the cursor goes to the first character that is no blank, as after `gc_`
    lang(
        "rust",
        "fn main() {\n    le#[t|]# x = 1;\n}\n",
        "gcc",
        "fn main() {\n    #[/|]#/ let x = 1;\n}\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() {\n    // le#[t|]# x = 1;\n}\n",
        "gcc",
        "fn main() {\n    #[l|]#et x = 1;\n}\n",
    )
    .await?;
    // with a count the cursor stays in its column
    lang(
        "rust",
        "fn main() {\n    le#[t|]# x = 1;\n\n        let y = 2;\n}\n",
        "3gcc",
        "fn main() {\n    //#[ |]#let x = 1;\n    //\n    //     let y = 2;\n}\n",
    )
    .await?;
    lang(
        "rust",
        "  // ab#[c|]#\n  // b\n",
        "2gcc",
        "  ab#[c|]#\n  b\n",
    )
    .await?;
    // a count over the end of the buffer takes the lines there are, but on
    // the last line it fails
    lang("rust", "#[a|]#\nb\n", "5gcc", "#[/|]#/ a\n// b\n").await?;
    lang("rust", "a\n#[b|]#\n", "3gcc", "a\n#[b|]#\n").await?;
    // a blank line is left alone
    lang("rust", "a\n#[\n|]#b\n", "gcc", "a\n#[\n|]#b\n").await?;
    // the dot command repeats it with its count
    lang(
        "rust",
        "#[a|]#\nb\nc\nd\n",
        "2gccjj.",
        "// a\n// b\n#[/|]#/ c\n// d\n",
    )
    .await?;
    lang("rust", "#[a|]#\nb\n", "gccj.", "// a\n#[/|]#/ b\n").await?;
    // a buffer that takes no change is not changed
    lang("rust", "#[a|]#\n", ":set noma<ret>gcc", "#[a|]#\n").await?;
    // Python and C have their own tokens
    lang(
        "python",
        "#[a|]# = 1\n  b\n",
        "gcj",
        "#[#|]# a = 1\n#   b\n",
    )
    .await?;
    lang("python", "# #[a|]#\n#b\n", "gcj", "#[a|]#\nb\n").await?;
    lang("c", "int #[a|]#;\n", "gcc", "#[/|]#/ int a;\n").await?;
    Ok(())
}

/// Visual `gc` toggles the comments of the lines the selection touches.
#[tokio::test(flavor = "multi_thread")]
async fn visual_gc_toggles_the_comments_of_the_selected_lines() -> anyhow::Result<()> {
    lang(
        "rust",
        "a\n#[b|]#\nc\nd\n",
        "Vjgc",
        "a\n#[/|]#/ b\n// c\nd\n",
    )
    .await?;
    lang(
        "rust",
        "a\nb#[b|]#\ncc\nd\n",
        "vjgc",
        "a\n/#[/|]# bb\n// cc\nd\n",
    )
    .await?;
    lang("rust", "// a\n// #[b|]#\nc\n", "vgc", "// a\n#[b|]#\nc\n").await?;
    lang("rust", "// a\n// #[b|]#\nc\n", "Vkgc", "#[a|]#\nb\nc\n").await?;
    // the cursor goes to where the selection starts
    lang(
        "rust",
        "abc#[d|]#ef\nbcdefg\n",
        "Vjgc",
        "#[/|]#/ abcdef\n// bcdefg\n",
    )
    .await?;
    lang(
        "rust",
        "abcdef\nbcd#[e|]#fg\n",
        "Vkgc",
        "// #[a|]#bcdef\n// bcdefg\n",
    )
    .await?;
    lang(
        "rust",
        "a\nbbbbbbbb\ncccccc#[c|]#c\nd\n",
        "vkhhgc",
        "a\n// b#[b|]#bbbbbb\n// cccccccc\nd\n",
    )
    .await?;
    // blockwise: the lines of the block
    lang(
        "rust",
        "abc\nb#[c|]#d\ncde\n",
        "<C-v>jgc",
        "abc\n/#[/|]# bcd\n// cde\n",
    )
    .await?;
    // the selection is remembered
    lang("rust", "#[a|]#\nb\nc\n", "Vjgcgvd", "#[c|]#\n").await?;
    Ok(())
}

/// After an Operator `gc` is the block of comment lines around the cursor.
#[tokio::test(flavor = "multi_thread")]
async fn gc_text_object_is_the_block_of_comment_lines() -> anyhow::Result<()> {
    lang(
        "rust",
        "x\n    //a\n  // #[b|]#\n\n//c\nd\n",
        "dgc",
        "x\n#[\n|]#//c\nd\n",
    )
    .await?;
    // `gcgc` uncomments the block
    lang(
        "rust",
        "x\n    //a\n  // #[b|]#\n//c\nd\n",
        "gcgc",
        "x\n#[ |]#   a\n  b\nc\nd\n",
    )
    .await?;
    // a blank line and a line of code end the block
    lang(
        "rust",
        "// a\n   \n// #[d|]#\ne\n",
        "dgc",
        "// a\n   \n#[e|]#\n",
    )
    .await?;
    // a count changes nothing
    lang(
        "rust",
        "// #[a|]#\n// b\nc\n// d\n",
        "d2gc",
        "#[c|]#\n// d\n",
    )
    .await?;
    lang("rust", "// a\n// #[b|]#\nc\n", "cgcX<esc>", "#[X|]#\nc\n").await?;
    // on a line that is no comment it is nothing: `d` deletes nothing, `c`
    // changes nothing, and `gc` comments the line
    lang("rust", "#[x|]#\n// a\n", "dgc", "#[x|]#\n// a\n").await?;
    lang("rust", "#[x|]#\n// a\n", "cgcX<esc>", "#[X|]#x\n// a\n").await?;
    lang(
        "rust",
        "#[x|]# // y\n// a\n",
        "gcgc",
        "#[/|]#/ x // y\n// a\n",
    )
    .await?;
    Ok(())
}

/// A buffer with no language has no comment tokens: `gc` changes nothing
/// and says so.
#[tokio::test(flavor = "multi_thread")]
async fn gc_without_a_language_changes_nothing_and_says_so() -> anyhow::Result<()> {
    for keys in ["gcc", "gcj", "Vgc", "gcgc"] {
        let mut app = AppBuilder::new().with_input_text("#[a|]#\nb\n").build()?;
        test_key_sequence(
            &mut app,
            Some(keys),
            Some(&|app| {
                let (message, severity) = app.editor.get_status().expect("a message");
                assert_eq!(*severity, helix_core::diagnostic::Severity::Error);
                assert_eq!(message, "The language of the buffer has no comment tokens");
                assert_eq!(helix_view::doc!(app.editor).text().to_string(), "a\nb\n");
                assert_eq!(app.editor.mode, helix_view::document::Mode::Normal);
            }),
            false,
        )
        .await?;
    }
    Ok(())
}

/// The tokens are those of the language at the cursor, and a language with
/// tokens for block comments only wraps each line in them.
#[tokio::test(flavor = "multi_thread")]
async fn test_toggle_comments_inside_comment_injection() -> anyhow::Result<()> {
    // The text of a `//` comment is injected as the `comment` language, which
    // has no comment tokens of its own: the tokens of Rust are used.
    lang("rust", "// #[a|]#bc\n", "gcc", "#[a|]#bc\n").await?;
    // The text of a `///` comment is injected as markdown, which has no token
    // for a line comment: the whole `///` goes, as Rust says.
    lang("rust", "/// #[a|]#bc\n", "gcc", "#[a|]#bc\n").await?;
    lang("rust", "//! #[a|]#bc\n", "gcc", "#[a|]#bc\n").await?;
    lang("rust", "#[l|]#et x = 5;\n", "gcc", "#[/|]#/ let x = 5;\n").await?;
    // each line is uncommented with the token it has
    lang("rust", "#[/|]#/a\n///b\n//! c\n", "gcG", "#[a|]#\nb\nc\n").await?;
    // block comments: a blank line gets the markers with nothing between
    lang(
        "css",
        "#[a|]# {\n  b: c;\n\n}\n",
        "gcG",
        "#[/|]#* a { */\n/*   b: c; */\n/**/\n/* } */\n",
    )
    .await?;
    lang(
        "css",
        "#[ |]# /*a*/\n  /* b */\n /*  c  */\n",
        "gcG",
        "#[ |]# a\n  b\n  c \n",
    )
    .await?;
    lang(
        "html",
        "#[<|]#a>\n</a>\n",
        "gcj",
        "#[<|]#!-- <a> -->\n<!-- </a> -->\n",
    )
    .await?;
    Ok(())
}

// ----- indentation --------------------------------------------------------------

/// With a language the indent of a line that `o`, `O`, `<CR>`, `cc` or `S`
/// opens comes from the indent query of the language, not from the line
/// the cursor is in.
#[tokio::test(flavor = "multi_thread")]
async fn new_lines_get_the_indent_of_the_language() -> anyhow::Result<()> {
    // Rust
    lang(
        "rust",
        "#[f|]#n main() {\n}\n",
        "olet x = 1;<esc>",
        "fn main() {\n    let x = 1#[;|]#\n}\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() {\n#[}|]#\n",
        "Olet x = 1;<esc>",
        "fn main() {\n    let x = 1#[;|]#\n}\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() {#[l|]#et x = 1;\n}\n",
        "i<ret><esc>",
        "fn main() {\n   #[ |]#let x = 1;\n}\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() {\n#[l|]#et x = 1;\n}\n",
        "ccy<esc>",
        "fn main() {\n    #[y|]#\n}\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() {\n#[l|]#et x = 1;\n    z();\n}\n",
        "Sy<esc>",
        "fn main() {\n    #[y|]#\n    z();\n}\n",
    )
    .await?;
    // Python
    lang(
        "python",
        "#[d|]#ef f():\n",
        "ox<esc>",
        "def f():\n    #[x|]#\n",
    )
    .await?;
    lang(
        "python",
        "def f():\n    if y:\n        w = 1\n#[z|]# = 2\n",
        "Ox<esc>",
        "def f():\n    if y:\n        w = 1\n        #[x|]#\nz = 2\n",
    )
    .await?;
    lang(
        "python",
        "def f():#[p|]#ass\n",
        "i<ret><esc>",
        "def f():\n   #[ |]#pass\n",
    )
    .await?;
    lang(
        "python",
        "def f():\n#[p|]#ass\n",
        "ccx<esc>",
        "def f():\n    #[x|]#\n",
    )
    .await?;
    // C
    lang(
        "c",
        "#[i|]#nt main() {\n}\n",
        "ox;<esc>",
        "int main() {\n  x#[;|]#\n}\n",
    )
    .await?;
    lang(
        "c",
        "int main() {\n  if (x) {\n  #[}|]#\n}\n",
        "Oy;<esc>",
        "int main() {\n  if (x) {\n    y#[;|]#\n  }\n}\n",
    )
    .await?;
    lang(
        "c",
        "int main() {#[r|]#eturn 0;\n}\n",
        "i<ret><esc>",
        "int main() {\n #[ |]#return 0;\n}\n",
    )
    .await?;
    lang(
        "c",
        "int main() {\n#[r|]#eturn 0;\n}\n",
        "Sx;<esc>",
        "int main() {\n  x#[;|]#\n}\n",
    )
    .await?;
    // an indent nothing is typed after does not stay
    lang(
        "rust",
        "#[f|]#n main() {\n}\n",
        "o<esc>",
        "fn main() {\n#[\n|]#}\n",
    )
    .await?;
    // the indent is made of what `expandtab` and `tabstop` say
    lang(
        "rust",
        "#[f|]#n main() {\n    if x {\n    }\n}\n",
        ":set noet ts=8<ret>joy<esc>",
        "fn main() {\n    if x {\n\t#[y|]#\n    }\n}\n",
    )
    .await?;
    Ok(())
}

/// With a language `=` gives each line the indent the indent query of the
/// language gives it.
#[tokio::test(flavor = "multi_thread")]
async fn equal_reindents_with_the_language() -> anyhow::Result<()> {
    // Rust: `={motion}`, `==` with a count, Visual `=`
    const RUST: &str = "fn main() {\nlet x = 1;\nif x {\n    y();\n}\n    }\n";
    lang(
        "rust",
        &format!("#[f|]#{}", &RUST[1..]),
        "=G",
        "#[f|]#n main() {\n    let x = 1;\n    if x {\n        y();\n    }\n}\n",
    )
    .await?;
    lang(
        "rust",
        &format!("#[f|]#{}", &RUST[1..]),
        "j==",
        "fn main() {\n#[ |]#   let x = 1;\nif x {\n    y();\n}\n    }\n",
    )
    .await?;
    lang(
        "rust",
        &format!("#[f|]#{}", &RUST[1..]),
        "j3==",
        "fn main() {\n#[ |]#   let x = 1;\n    if x {\n        y();\n}\n    }\n",
    )
    .await?;
    lang(
        "rust",
        &format!("#[f|]#{}", &RUST[1..]),
        "jjVj=",
        "fn main() {\nlet x = 1;\n#[ |]#   if x {\n        y();\n}\n    }\n",
    )
    .await?;
    lang(
        "rust",
        &format!("#[f|]#{}", &RUST[1..]),
        "Gvk=",
        "fn main() {\nlet x = 1;\nif x {\n    y();\n#[ |]#   }\n}\n",
    )
    .await?;
    // Python: the indent says what the block is, and `=` keeps it
    lang(
        "python",
        "#[d|]#ef f():\n    if y:\n        z = 1\n    return 1\n",
        "=G",
        "#[d|]#ef f():\n    if y:\n        z = 1\n    return 1\n",
    )
    .await?;
    lang(
        "python",
        "def f():\n    if y:\n            #[z|]# = 1\n    return 1\n",
        "==",
        "def f():\n    if y:\n        z = #[1|]#\n    return 1\n",
    )
    .await?;
    // C
    lang(
        "c",
        "#[i|]#nt main() {\nif (x) {\nreturn 0;\n}\n  }\n",
        "=G",
        "#[i|]#nt main() {\n  if (x) {\n    return 0;\n  }\n}\n",
    )
    .await?;
    lang(
        "c",
        "int main() {\n#[i|]#f (x) {\nreturn 0;\n}\n  }\n",
        "=j",
        "int main() {\n#[ |]# if (x) {\n    return 0;\n}\n  }\n",
    )
    .await?;
    // a line of blanks is emptied, an empty one stays
    lang(
        "rust",
        "#[f|]#n main() {\n    \n\nx();\n}\n",
        "=G",
        "#[f|]#n main() {\n\n\n    x();\n}\n",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_insert_with_indent() -> anyhow::Result<()> {
    const INPUT: &str =
        "fn foo() {\n    if let Some(_) = None {\n\n    }\n \n}\n\nfn bar() {\n\n}\n";
    let at = |line: usize| {
        let mut lines: Vec<String> = INPUT.lines().map(String::from).collect();
        lines[line] = match lines[line].as_str() {
            "" => String::from("#[\n|]#"),
            text => format!("#[{}|]#{}\n", &text[..1], &text[1..]),
        };
        let mut text = String::new();
        for (i, l) in lines.iter().enumerate() {
            text.push_str(l);
            if i != line {
                text.push('\n');
            }
        }
        text
    };
    // below the line that opens a block, in the block
    lang(
        "rust",
        &at(1),
        "ox<esc>",
        "fn foo() {\n    if let Some(_) = None {\n        #[x|]#\n\n    }\n \n}\n\nfn bar() {\n\n}\n",
    )
    .await?;
    // on an empty line in the block: `S` and `cc` indent it
    lang(
        "rust",
        &at(2),
        "Sx<esc>",
        "fn foo() {\n    if let Some(_) = None {\n        #[x|]#\n    }\n \n}\n\nfn bar() {\n\n}\n",
    )
    .await?;
    // above the line that closes the block, in the block
    lang(
        "rust",
        &at(3),
        "Ox<esc>",
        "fn foo() {\n    if let Some(_) = None {\n\n        #[x|]#\n    }\n \n}\n\nfn bar() {\n\n}\n",
    )
    .await?;
    // below it, out of the block
    lang(
        "rust",
        &at(3),
        "ox<esc>",
        "fn foo() {\n    if let Some(_) = None {\n\n    }\n    #[x|]#\n \n}\n\nfn bar() {\n\n}\n",
    )
    .await?;
    // between two functions
    lang(
        "rust",
        &at(5),
        "ox<esc>",
        "fn foo() {\n    if let Some(_) = None {\n\n    }\n \n}\n#[x|]#\n\nfn bar() {\n\n}\n",
    )
    .await?;
    lang(
        "rust",
        &at(7),
        "ox<esc>",
        "fn foo() {\n    if let Some(_) = None {\n\n    }\n \n}\n\nfn bar() {\n    #[x|]#\n\n}\n",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn test_open_below_at_block_end_stays_in_block() -> anyhow::Result<()> {
    lang(
        "python",
        "def f():\n    #[y|]# = 1\nz = 2\n",
        "ox<esc>",
        "def f():\n    y = 1\n    #[x|]#\nz = 2\n",
    )
    .await?;
    lang(
        "python",
        "def f():\n    #[y|]# = 1",
        "ox<esc>",
        "def f():\n    y = 1\n    #[x|]#\n",
    )
    .await?;
    // after `return` the block is over
    lang(
        "python",
        "def f():\n    #[r|]#eturn 1",
        "ox<esc>",
        "def f():\n    return 1\n#[x|]#\n",
    )
    .await?;
    lang(
        "yaml",
        "a:\n  #[b|]#: 1",
        "ox<esc>",
        "a:\n  b: 1\n  #[x|]#\n",
    )
    .await?;
    // a node that ends at the cursor
    lang(
        "crystal",
        "if x\n  #[p|]#uts \"a\"\nend",
        "ox<esc>",
        "if x\n  puts \"a\"\n  #[x|]#\nend\n",
    )
    .await?;
    lang(
        "python",
        "def f():\n    #[y|]# = 1  ",
        "ox<esc>",
        "def f():\n    y = 1  \n    #[x|]#\n",
    )
    .await?;
    // a node that closes on the cursor line is not stretched
    lang(
        "just",
        "#[f|]#oo := \"bar\"\nbaz := 1\n",
        "ox<esc>",
        "foo := \"bar\"\n#[x|]#\nbaz := 1\n",
    )
    .await?;

    // A trailing comment is part of the block before it, but a dedented one ends the block.
    let mut config = test_config();
    config.editor.indent_heuristic = helix_core::syntax::config::IndentationHeuristic::TreeSitter;
    test_with_config(
        AppBuilder::new().with_config(config.clone()),
        (
            "a:\n  b: 1\n#[#|]# c\nz: 2\n",
            ":lang yaml<ret>ox<esc>",
            "a:\n  b: 1\n# c\n#[x|]#\nz: 2\n",
        ),
    )
    .await?;
    test_with_config(
        AppBuilder::new().with_config(config.clone()),
        (
            "#[i|]#f (x) // c\n    foo();\n",
            ":lang c<ret>ox<esc>",
            "if (x) // c\n    #[x|]#\n    foo();\n",
        ),
    )
    .await?;
    // with the heuristic `simple` the language is not asked: `autoindent`
    config.editor.indent_heuristic = helix_core::syntax::config::IndentationHeuristic::Simple;
    test_with_config(
        AppBuilder::new().with_config(config),
        (
            "#[f|]#n main() {\n}\n",
            ":lang rust<ret>ox<esc>",
            "fn main() {\n#[x|]#\n}\n",
        ),
    )
    .await?;
    Ok(())
}

/// The options that make the indent come from the language of the file.
#[tokio::test(flavor = "multi_thread")]
async fn test_indent_with_spaces() -> anyhow::Result<()> {
    let tests = vec![
        // `<Tab>` in the indent and in the text
        (
            "SELECT *\n#[F|]#ROM table\n",
            "i<tab><esc>",
            "SELECT *\n   #[ |]#FROM table\n",
        ),
        ("SELECT #[*|]#\n", "i<tab><esc>", "SELECT #[ |]#*\n"),
        // the shift Operators
        (
            "-- comment\n#[S|]#ELECT *\n  FROM table\n WHERE condition\n",
            "<gt>2j",
            "-- comment\n#[ |]#   SELECT *\n      FROM table\n     WHERE condition\n",
        ),
        (
            "fn main() {\n#[x|]#();\n}\n",
            "==",
            "fn main() {\n#[ |]#   x();\n}\n",
        ),
    ];

    for test in tests {
        test_with_config(AppBuilder::new().with_file("foo.rs", None), test).await?;
    }

    Ok(())
}

// ----- comment leaders ----------------------------------------------------------

/// With a language the comment leaders of `J` are its comment tokens.
#[tokio::test(flavor = "multi_thread")]
async fn test_join_selections_comment() -> anyhow::Result<()> {
    lang("rust", "/// #[a|]#bc\n/// def\n", "J", "/// abc#[ |]#def\n").await?;
    // the leader of every line that is joined goes, whichever token it is
    lang(
        "rust",
        "#[/|]#/ a\n// b\n/// c\n/// d\ne\n",
        "4J",
        "// a b c#[ |]#d\ne\n",
    )
    .await?;
    lang(
        "go",
        "#[\t|]#// Join comments\n\t// with indent\n",
        "J",
        "\t// Join comments#[ |]#with indent\n",
    )
    .await?;
    // a token of another language is text
    lang("rust", "#[/|]#/ a\n# b\n", "J", "// a#[ |]## b\n").await?;
    lang("python", "#[#|]# a\n# b\n// c\n", "3J", "# a b#[ |]#// c\n").await?;
    // without the flag `j` of `formatoptions` the leader stays
    lang(
        "rust",
        "#[/|]#/ a\n// b\n",
        ":set fo<minus>=j<ret>J",
        "// a#[ |]#// b\n",
    )
    .await?;
    // `gq` keeps the leader on the lines it makes
    lang(
        "rust",
        "    #[/|]#/ aaa bbb ccc ddd\n",
        ":set tw=16<ret>gqq",
        "    // aaa bbb\n    #[/|]#/ ccc ddd\n",
    )
    .await?;
    lang(
        "python",
        "#[#|]# aaa bbb\n# ccc ddd\n",
        ":set tw=40<ret>gqj",
        "#[#|]# aaa bbb ccc ddd\n",
    )
    .await?;
    Ok(())
}

/// `cc` on a line above a comment: the line that is left gets no leader.
#[tokio::test(flavor = "multi_thread")]
async fn change_line_above_comment() -> anyhow::Result<()> {
    lang(
        "rust",
        "#[f|]#n main() {}\n// a comment\n",
        ":set fo+=ro<ret>ccx<esc>",
        "#[x|]#\n// a comment\n",
    )
    .await?;
    Ok(())
}

/// With the flag `r` of `formatoptions`, `<CR>` in a comment puts the
/// leader of the comment in front of the new line: with a language, a
/// comment token of the language.
#[tokio::test(flavor = "multi_thread")]
async fn insert_newline_continue_line_comment() -> anyhow::Result<()> {
    const R: &str = ":set fo+=r<ret>";
    lang(
        "rust",
        "// Hello world#[!|]#\n",
        &format!("{R}A<ret>x<esc>"),
        "// Hello world!\n// #[x|]#\n",
    )
    .await?;
    // the leader is the token with the blanks after it, as they are
    lang(
        "go",
        "//go:generate echo hell#[o|]#\n",
        &format!("{R}A<ret>x<esc>"),
        "//go:generate echo hello\n//#[x|]#\n",
    )
    .await?;
    // the cursor is before the token: what is left of it is no comment
    lang(
        "rust",
        "// Hello worl#[d|]#\n",
        &format!("{R}I<ret><esc>"),
        "\n#[/|]#/ Hello world\n",
    )
    .await?;
    // a leader nothing is typed after loses its blanks
    lang(
        "rust",
        "// Hello world#[!|]#\n",
        &format!("{R}A<ret><ret>x<esc>"),
        "// Hello world!\n//\n// #[x|]#\n",
    )
    .await?;
    // the longest token that fits is the leader
    lang(
        "rust",
        "    /// Doc#[s|]#\n    pub struct A;\n",
        &format!("{R}A<ret><ret>x<esc>"),
        "    /// Docs\n    ///\n    /// #[x|]#\n    pub struct A;\n",
    )
    .await?;
    lang(
        "python",
        "# #[a|]#\n",
        &format!("{R}A<ret>x<esc>"),
        "# a\n# #[x|]#\n",
    )
    .await?;
    // a block comment of the C kind goes on with its middle part
    lang(
        "c",
        "/* #[a|]#\n */\n",
        &format!("{R}A<ret>x<esc>"),
        "/* a\n * #[x|]#\n */\n",
    )
    .await?;
    // a token of another language is no leader
    lang(
        "rust",
        "# #[a|]#\n",
        &format!("{R}A<ret>x<esc>"),
        "# a\n#[x|]#\n",
    )
    .await?;
    // without the flag there is no leader
    lang("rust", "// #[a|]#\n", "A<ret>x<esc>", "// a\n#[x|]#\n").await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn continue_comment_only_in_comments() -> anyhow::Result<()> {
    // A shebang is no comment.
    lang(
        "bash",
        "#!/bin/s#[h|]#\n",
        ":set fo+=ro<ret>A<ret>x<esc>",
        "#!/bin/sh\n#[x|]#\n",
    )
    .await?;
    lang(
        "bash",
        "#!/bin/s#[h|]#\n",
        ":set fo+=ro<ret>ox<esc>",
        "#!/bin/sh\n#[x|]#\n",
    )
    .await?;
    lang(
        "bash",
        "#!/bin/sh\n# #[a|]#\n",
        ":set fo+=ro<ret>ox<esc>",
        "#!/bin/sh\n# a\n# #[x|]#\n",
    )
    .await?;
    // Nor is a comment token inside a string.
    lang(
        "python",
        "s = \"\"\"\n# Titl#[e|]#\n\"\"\"\n",
        ":set fo+=ro<ret>A<ret>x<esc>",
        "s = \"\"\"\n# Title\n#[x|]#\n\"\"\"\n",
    )
    .await
}

/// With the flag `o` of `formatoptions`, `O` and `o` in a comment put the
/// leader of the comment in front of the new line.
#[tokio::test(flavor = "multi_thread")]
async fn test_open_above_with_comments() -> anyhow::Result<()> {
    const O: &str = ":set fo+=o<ret>";
    lang(
        "rust",
        "// a commen#[t|]#\n",
        &format!("{O}Ox<esc>"),
        "// #[x|]#\n// a comment\n",
    )
    .await?;
    lang(
        "rust",
        "    // a comm#[e|]#nt\n",
        &format!("{O}Ox<esc>"),
        "    // #[x|]#\n    // a comment\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() { }\n// yeetus deletu#[s|]#\n",
        &format!("{O}Ox<esc>"),
        "fn main() { }\n// #[x|]#\n// yeetus deletus\n",
    )
    .await?;
    lang(
        "rust",
        "fn main() {\n    // yeetus deletu#[s|]#\n}\n",
        &format!("{O}ox<esc>"),
        "fn main() {\n    // yeetus deletus\n    // #[x|]#\n}\n",
    )
    .await?;
    // without the flag the new line has the indent of the language only
    lang(
        "rust",
        "fn main() {\n    // yeetus deletu#[s|]#\n}\n",
        "ox<esc>",
        "fn main() {\n    // yeetus deletus\n    #[x|]#\n}\n",
    )
    .await?;
    Ok(())
}

// ----- filetype and `%` ---------------------------------------------------------

/// `:setfiletype` and `:set filetype=` switch the language of the buffer,
/// `:set filetype?` reports it, and a name that is no language leaves a
/// buffer of plain text what it is.
#[tokio::test(flavor = "multi_thread")]
async fn setfiletype_switches_the_language_of_the_buffer() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text("#[a|]#\n").build()?;
    let state = |app: &Application| {
        let message = app
            .editor
            .get_status()
            .map(|(message, _)| message.to_string())
            .unwrap_or_default();
        let language = helix_view::doc!(app.editor)
            .language_name()
            .map(String::from);
        (message, language)
    };
    let is = |message: &'static str, language: Option<&'static str>| {
        move |app: &Application| {
            let (shown, name) = state(app);
            assert_eq!((shown.as_str(), name.as_deref()), (message, language));
        }
    };
    let (plain, rust, python, c, toml) = (
        is("  filetype=", None),
        is("  filetype=rust", Some("rust")),
        is("  filetype=python", Some("python")),
        is("  filetype=c", Some("c")),
        is("  filetype=toml", Some("toml")),
    );
    let unknown = |app: &Application| {
        let (shown, name) = state(app);
        assert!(shown.contains("nosuchlanguage"), "{shown}");
        assert_eq!(name, None);
    };
    let needs_a_name = |app: &Application| {
        assert_eq!(state(app).0, "E471: Argument required");
    };
    let commented = |app: &Application| {
        assert_eq!(helix_view::doc!(app.editor).text().to_string(), "# a\n");
    };
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set filetype?<ret>"),
                Some(&plain as &dyn Fn(&Application)),
            ),
            // a name that is no language: the buffer stays plain text
            (Some(":set filetype=nosuchlanguage<ret>"), Some(&unknown)),
            (Some(":setfiletype nosuchlanguage<ret>"), Some(&unknown)),
            (Some(":set filetype?<ret>"), Some(&plain)),
            (Some(":setfiletype<ret>"), Some(&needs_a_name)),
            (
                Some(":setfiletype rust<ret>:set filetype?<ret>"),
                Some(&rust),
            ),
            (Some(":setf python<ret>:set ft?<ret>"), Some(&python)),
            (Some(":setf FALLBACK c<ret>:set ft?<ret>"), Some(&c)),
            (
                Some(":set filetype=toml<ret>:setlocal filetype?<ret>"),
                Some(&toml),
            ),
            // the keys follow the language
            (Some("gcc"), Some(&commented)),
            (Some(":set ft=<ret>:set ft?<ret>"), Some(&plain)),
        ],
        false,
    )
    .await
}

/// `%` follows vim's built-in rule whatever the language is: brackets, C
/// comments and `#if`. The keyword pairs of a language are no match.
#[tokio::test(flavor = "multi_thread")]
async fn percent_is_the_built_in_rule_with_a_language() -> anyhow::Result<()> {
    lang(
        "rust",
        "fn main() #[{|]#\n    x(1);\n}\n",
        "%",
        "fn main() {\n    x(1);\n#[}|]#\n",
    )
    .await?;
    lang(
        "rust",
        "fn #[m|]#ain(a: (u8, u8)) {}\n",
        "%",
        "fn main(a: (u8, u8)#[)|]# {}\n",
    )
    .await?;
    lang(
        "c",
        "#[#|]#if X\nint a;\n#else\nint b;\n#endif\n",
        "%",
        "#if X\nint a;\n#[#|]#else\nint b;\n#endif\n",
    )
    .await?;
    lang(
        "c",
        "#[/|]#* a\n * b */\nint c;\n",
        "%",
        "/* a\n * b *#[/|]#\nint c;\n",
    )
    .await?;
    // `if` … `fi`, `do` … `end`: no bracket in the line, so `%` fails
    lang(
        "bash",
        "#[i|]#f true; then\n  echo\nfi\n",
        "%",
        "#[i|]#f true; then\n  echo\nfi\n",
    )
    .await?;
    lang(
        "lua",
        "#[w|]#hile x do\n  y = 1\nend\n",
        "%",
        "#[w|]#hile x do\n  y = 1\nend\n",
    )
    .await?;
    lang(
        "ruby",
        "#[d|]#ef f\n  1\nend\n",
        "d%",
        "#[d|]#ef f\n  1\nend\n",
    )
    .await?;
    Ok(())
}
