//! Hand-written tests of family `surround` (ticket 34): surround and tree-sitter Text objects.
//!
//! Both are Inherited features on keys the Oracle leaves unbound, so there
//! is no Golden to compare them with: this family has no Conformance cases.

use super::*;

// ---------------------------------------------------------------------------
// The keys are free in the Oracle
// ---------------------------------------------------------------------------

/// Every `(mode, keys)` of the Conformance matrix, the keys without blanks.
fn matrix_entries() -> Vec<(String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../conformance/matrix");
    let mut entries = Vec::new();
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        let family: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let Some(listed) = family.get("entry").and_then(|entry| entry.as_array()) else {
            continue;
        };
        for entry in listed {
            let field = |name| entry.get(name).and_then(|value| value.as_str()).unwrap();
            entries.push((field("mode").to_owned(), field("keys").replace(' ', "")));
        }
    }
    entries
}

/// No Oracle key changes: the surround keys and the tree-sitter Text objects
/// are on sequences the Conformance matrix does not list.
#[test]
fn the_inherited_keys_are_unbound_in_the_conformance_matrix() {
    let entries = matrix_entries();
    // the matrix is read: these are Oracle bindings
    for known in [("normal", "y{motion}"), ("operator-pending", "aw")] {
        assert!(
            entries
                .iter()
                .any(|(mode, keys)| (&**mode, &**keys) == known),
            "{known:?} is not in the matrix"
        );
    }

    for (mode, keys) in &entries {
        match mode.as_str() {
            "normal" => {
                for surround in ["ys", "ds", "cs"] {
                    assert!(!keys.starts_with(surround), "the Oracle binds `{keys}`");
                }
            }
            // `ys`, `ds` and `cs` are free only while `s` is nothing an
            // Operator can be followed by
            "operator-pending" => assert!(
                !keys.starts_with('s'),
                "the Oracle binds `{keys}` after an Operator"
            ),
            _ => {}
        }
        if matches!(mode.as_str(), "normal" | "operator-pending" | "visual") {
            for object in ["af", "if", "ac", "ic", "aa", "ia"] {
                assert!(
                    !keys.starts_with(object),
                    "the Oracle binds `{keys}` in {mode} mode"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Surround
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn ys_adds_a_pair_around_a_motion_or_text_object() -> anyhow::Result<()> {
    test(("one #[t|]#wo three\n", "ysiw)", "one #[(|]#two) three\n")).await?;
    test(("one t#[w|]#o three\n", "ysiw\"", "one #[\"|]#two\" three\n")).await?;
    test(("one #[t|]#wo three\n", "ysiw*", "one #[*|]#two* three\n")).await?;
    // the blanks a Motion ends in stay outside
    test(("#[o|]#ne two three\n", "ysw)", "#[(|]#one) two three\n")).await?;
    test(("#[o|]#ne two three\n", "ys2w)", "#[(|]#one two) three\n")).await?;
    test(("#[o|]#ne two three\n", "2ysw)", "#[(|]#one two) three\n")).await?;
    test(("one #[t|]#wo three\n", "ys$]", "one #[[|]#two three]\n")).await?;
    // a Motion that takes a character, then the character of the pair
    test(("#[a|]#bxc\n", "ysfx)", "#[(|]#abx)c\n")).await?;
    test(("a (b #[c|]#) d\n", "ysa){", "a #[{|]#(b c)} d\n")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bracket_names_its_pair_from_either_side() -> anyhow::Result<()> {
    for (key, open, close) in [
        ("(", '(', ')'),
        (")", '(', ')'),
        ("[", '[', ']'),
        ("]", '[', ']'),
        ("{", '{', '}'),
        ("}", '{', '}'),
        ("<lt>", '<', '>'),
        ("<gt>", '<', '>'),
    ] {
        test((
            "one #[t|]#wo\n",
            format!("ysiw{key}"),
            format!("one #[{open}|]#two{close}\n"),
        ))
        .await?;
        test((
            "one (t#[w|]#o)\n",
            format!("cs({key}"),
            format!("one {open}t#[w|]#o{close}\n"),
        ))
        .await?;
    }
    for key in ["(", ")"] {
        test(("(a #[b|]# c)\n", format!("ds{key}"), "a #[b|]# c\n")).await?;
        test(("(a #[b|]# c)\n", format!("cs{key}'"), "'a #[b|]# c'\n")).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn yss_adds_a_pair_around_the_text_of_lines() -> anyhow::Result<()> {
    // without the indent and the line break
    test(("  one #[t|]#wo\nx\n", "yss)", "  #[(|]#one two)\nx\n")).await?;
    test(("  one #[t|]#wo  \nx\n", "yss)", "  #[(|]#one two)  \nx\n")).await?;
    test((
        "  #[o|]#ne\n  two\nx\n",
        "2yss}",
        "  #[{|]#one\n  two}\nx\n",
    ))
    .await?;
    // a linewise Motion covers lines the same way
    test(("  #[o|]#ne\n  two\nx\n", "ysj]", "  #[[|]#one\n  two]\nx\n")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ds_deletes_the_nearest_pair() -> anyhow::Result<()> {
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "ds{",
        "(so [many go#[o|]#d text] here)\n",
    ))
    .await?;
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "ds[",
        "(so many {go#[o|]#d} text here)\n",
    ))
    .await?;
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "ds(",
        "so [many {go#[o|]#d} text] here\n",
    ))
    .await?;
    // the nearest of several of the same kind, or the count-th
    test(("((a #[b|]# c))\n", "ds(", "(a #[b|]# c)\n")).await?;
    test(("(x (a #[b|]# c) y)\n", "2ds(", "x (a #[b|]# c) y\n")).await?;
    // a character that pairs with itself
    test(("say \"he#[l|]#lo\" now\n", "ds\"", "say he#[l|]#lo now\n")).await?;
    // `m`: the nearest pair of any kind
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "dsm",
        "(so [many go#[o|]#d text] here)\n",
    ))
    .await?;
    // with the cursor on a character of the pair
    test(("a #[(|]#b) c\n", "ds(", "a #[b|]# c\n")).await?;
    test(("a (b#[)|]# c\n", "ds(", "a b#[ |]#c\n")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn cs_replaces_the_nearest_pair() -> anyhow::Result<()> {
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "cs{(",
        "(so [many (go#[o|]#d) text] here)\n",
    ))
    .await?;
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "cs[<lt>",
        "(so <many {go#[o|]#d} text> here)\n",
    ))
    .await?;
    test(("(x (a #[b|]# c) y)\n", "2cs([", "[x (a #[b|]# c) y]\n")).await?;
    test((
        "say \"he#[l|]#lo\" now\n",
        "cs\"'",
        "say 'he#[l|]#lo' now\n",
    ))
    .await?;
    test((
        "(so [many {go#[o|]#d} text] here)\n",
        "csm\"",
        "(so [many \"go#[o|]#d\" text] here)\n",
    ))
    .await?;
    // over several lines
    test(("{\n  #[a|]#\n}\n", "cs{)", "(\n  #[a|]#\n)\n")).await?;
    Ok(())
}

/// In a buffer with a grammar the nearest pair is the one the syntax tree
/// has: the `)` inside the string is no bracket.
#[tokio::test(flavor = "multi_thread")]
async fn the_nearest_pair_follows_the_syntax_tree() -> anyhow::Result<()> {
    const BUFFER: &str = indoc! {r#"
        fn foo() {
            if let Some(_) = None {
                testing!("f#[o|]#o)");
            }
        }
        "#};
    let with_line = |line: &str| {
        format!("fn foo() {{\n    if let Some(_) = None {{\n        {line}\n    }}\n}}\n")
    };
    test((
        BUFFER,
        ":set ft=rust<ret>csm'",
        with_line("testing!('f#[o|]#o)');"),
    ))
    .await?;
    test((
        BUFFER,
        ":set ft=rust<ret>2csm{",
        with_line(r#"testing!{"f#[o|]#o)"};"#),
    ))
    .await?;
    test((
        BUFFER,
        ":set ft=rust<ret>2dsm",
        with_line(r#"testing!"f#[o|]#o)";"#),
    ))
    .await?;
    test((
        BUFFER,
        ":set ft=rust<ret>3csm[",
        "fn foo() {\n    if let Some(_) = None [\n        testing!(\"f#[o|]#o)\");\n    ]\n}\n",
    ))
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pair_that_is_not_there_changes_nothing() -> anyhow::Result<()> {
    test(("one #[t|]#wo three\n", "ds(", "one #[t|]#wo three\n")).await?;
    test(("one #[t|]#wo three\n", "cs([", "one #[t|]#wo three\n")).await?;
    test(("(one #[t|]#wo three)\n", "2ds(", "(one #[t|]#wo three)\n")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn each_surround_command_is_one_change_that_the_dot_command_repeats() -> anyhow::Result<()> {
    test((
        "#[o|]#ne two three\n",
        "ysiw)W.",
        "(one) #[(|]#two) three\n",
    ))
    .await?;
    test((
        "#[o|]#ne two three\n",
        "ysiw)W.W.",
        "(one) (two) #[(|]#three)\n",
    ))
    .await?;
    test((
        "#[o|]#ne two three four\n",
        "ys2w]$bb.",
        "[one two] #[[|]#three four]\n",
    ))
    .await?;
    test(("#[o|]#ne\ntwo\n", "yss\"j.", "\"one\"\n#[\"|]#two\"\n")).await?;
    test(("((#[a|]#))\n", "ds(.", "#[a|]#\n")).await?;
    test(("(#[a|]#) (b)\n", "cs([W.", "[a] #[[|]#b]\n")).await?;
    // a count replaces the count of the Change
    test(("((x (#[a|]#) y)) (b)\n", "ds(2.", "(x #[a|]# y) (b)\n")).await?;

    // one undo step each, and redo
    test(("one #[t|]#wo three\n", "ysiw)u", "one #[t|]#wo three\n")).await?;
    test(("(a #[b|]# c)\n", "ds(u", "(a #[b|]# c)\n")).await?;
    test(("(a #[b|]# c)\n", "cs([u", "(a #[b|]# c)\n")).await?;
    test(("#[o|]#ne two\n", "ysiw)W.uu", "#[o|]#ne two\n")).await?;
    test((
        "one #[t|]#wo three\n",
        "ysiw)u<C-r>",
        "one #[(|]#two) three\n",
    ))
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_is_no_character_gives_the_surround_command_up() -> anyhow::Result<()> {
    // the next key is a command again, and the dot command repeats that
    test(("#[o|]#ne two\n", "ysiw<esc>x", "#[n|]#e two\n")).await?;
    test(("#[o|]#ne two\n", "ysiw<esc>x.", "#[e|]# two\n")).await?;
    test(("(#[o|]#ne) two\n", "cs(<esc>x", "(#[n|]#e) two\n")).await?;
    test(("(#[o|]#ne) two\n", "ds<esc>x", "(#[n|]#e) two\n")).await?;
    test(("#[o|]#ne two\n", "ys<esc>x", "#[n|]#e two\n")).await?;
    // a surround that was given up is not what the dot command repeats
    test(("#[o|]#ne two\n", "xysiw<esc>.", "#[e|]# two\n")).await?;
    Ok(())
}

/// The added sequences leave the Operators they begin with alone: the
/// doubled forms run on their second key, and `s` is still no Motion.
#[tokio::test(flavor = "multi_thread")]
async fn plain_yank_delete_and_change_are_as_before() -> anyhow::Result<()> {
    test(("#[o|]#ne\ntwo\n", "yyp", "one\n#[o|]#ne\ntwo\n")).await?;
    test(("#[o|]#ne\ntwo\n", "dd", "#[t|]#wo\n")).await?;
    test(("#[o|]#ne\ntwo\n", "ccx<esc>", "#[x|]#\ntwo\n")).await?;
    test(("#[o|]#ne two\n", "dw", "#[t|]#wo\n")).await?;
    test(("#[o|]#ne two\n", "ywP", "one#[ |]#one two\n")).await?;
    test(("#[o|]#ne two\n", "cwx<esc>", "#[x|]# two\n")).await?;
    test(("#[o|]#ne. Two.\n", "das", "#[T|]#wo.\n")).await?;
    // in Visual mode `s` is the Oracle's substitute
    test(("#[o|]#ne two\n", "vesx<esc>", "#[x|]# two\n")).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tree-sitter Text objects
// ---------------------------------------------------------------------------

const RUST: &str = ":set ft=rust<ret>";
const PYTHON: &str = ":set ft=python<ret>";

/// Types `keys` in `buffer` as a buffer of the language `language` sets.
async fn in_language(
    language: &str,
    buffer: &str,
    keys: &str,
    expected: &str,
) -> anyhow::Result<()> {
    test((buffer, format!("{language}{keys}"), expected)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn rust_function_objects() -> anyhow::Result<()> {
    const BUFFER: &str = indoc! {"\
        fn one(a: i32) -> i32 {
            #[a|]# + 1
        }

        fn two() {}
        "};
    in_language(RUST, BUFFER, "daf", "#[\n|]#\nfn two() {}\n").await?;
    in_language(
        RUST,
        BUFFER,
        "dif",
        "fn one(a: i32) -> i32#[ |]#\n\nfn two() {}\n",
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "cifX<esc>",
        "fn one(a: i32) -> i32 #[X|]#\n\nfn two() {}\n",
    )
    .await?;
    // yank leaves the cursor at the start of the object
    in_language(
        RUST,
        BUFFER,
        "yifGp",
        "fn one(a: i32) -> i32 {\n    a + 1\n}\n\nfn two() {}#[{|]#\n    a + 1\n}\n",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn rust_class_objects_are_types() -> anyhow::Result<()> {
    const BUFFER: &str = indoc! {"\
        struct Point {
            #[x|]#: i32,
        }

        impl Point {
            fn x(&self) -> i32 {
                self.x
            }
        }
        "};
    in_language(
        RUST,
        BUFFER,
        "dac",
        "#[\n|]#\nimpl Point {\n    fn x(&self) -> i32 {\n        self.x\n    }\n}\n",
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "dic",
        "struct Point#[ |]#\n\nimpl Point {\n    fn x(&self) -> i32 {\n        self.x\n    }\n}\n",
    )
    .await?;
    // from inside a method: the function, then the `impl` around it
    in_language(
        RUST,
        BUFFER,
        "6Gdaf",
        "struct Point {\n    x: i32,\n}\n\nimpl Point {\n#[}|]#\n",
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "6Gdac",
        "struct Point {\n    x: i32,\n}\n#[\n|]#",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn rust_argument_objects() -> anyhow::Result<()> {
    const BUFFER: &str = "fn add(#[a|]#: i32, b: i32) -> i32 { max(a, b) }\n";
    in_language(
        RUST,
        BUFFER,
        "dia",
        "fn add(#[,|]# b: i32) -> i32 { max(a, b) }\n",
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "daa",
        "fn add(#[ |]#b: i32) -> i32 { max(a, b) }\n",
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "ciax: u8<esc>",
        "fn add(x: u#[8|]#, b: i32) -> i32 { max(a, b) }\n",
    )
    .await?;
    // an argument of a call
    in_language(
        RUST,
        BUFFER,
        "fmf(ldia",
        "fn add(a: i32, b: i32) -> i32 { max(#[,|]# b) }\n",
    )
    .await?;
    // the dot command repeats the Operator with the object
    in_language(
        RUST,
        BUFFER,
        "diafb.",
        "fn add(, #[)|]# -> i32 { max(a, b) }\n",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_count_takes_an_object_further_out() -> anyhow::Result<()> {
    const BUFFER: &str = indoc! {"\
        fn outer() {
            fn inner() {
                #[1|]#;
            }
        }
        "};
    // a delete that leaves only blanks of its first and last line takes the
    // lines, as `d` does with any charwise region
    in_language(RUST, BUFFER, "daf", "fn outer() {\n#[}|]#\n").await?;
    in_language(RUST, BUFFER, "d2af", "#[\n|]#").await?;
    in_language(RUST, BUFFER, "2daf", "#[\n|]#").await?;
    in_language(RUST, BUFFER, "d2if", "fn outer()#[ |]#\n").await?;
    // more than there are: nothing
    in_language(RUST, BUFFER, "d3af", BUFFER).await?;

    in_language(
        RUST,
        "fn f() { g(h(#[a|]#, b), c) }\n",
        "d2ia",
        "fn f() { g(#[,|]# c) }\n",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn tree_sitter_objects_extend_a_visual_region() -> anyhow::Result<()> {
    const BUFFER: &str = indoc! {"\
        fn outer() {
            fn inner(a: i32, b: i32) {
                #[x|]#;
            }
        }
        "};
    let inner = |inner: &str| format!("fn outer() {{\n    {inner}\n}}\n");
    in_language(
        RUST,
        BUFFER,
        "vafU",
        &inner("#[F|]#N INNER(A: I32, B: I32) {\n        X;\n    }"),
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "vifU",
        &inner("fn inner(a: i32, b: i32) #[{|]#\n        X;\n    }"),
    )
    .await?;
    // the cursor is at the end of the object, the other end at its start
    in_language(
        RUST,
        BUFFER,
        "vaf<esc>",
        &inner("fn inner(a: i32, b: i32) {\n        x;\n    #[}|]#"),
    )
    .await?;
    in_language(
        RUST,
        BUFFER,
        "vafo<esc>",
        &inner("#[f|]#n inner(a: i32, b: i32) {\n        x;\n    }"),
    )
    .await?;
    // again: the next one out
    const OUTER: &str = "#[F|]#N OUTER() {\n    FN INNER(A: I32, B: I32) {\n        X;\n    }\n}\n";
    in_language(RUST, BUFFER, "vafafU", OUTER).await?;
    in_language(
        RUST,
        BUFFER,
        "vifafU",
        &inner("#[F|]#N INNER(A: I32, B: I32) {\n        X;\n    }"),
    )
    .await?;
    // with a count
    in_language(RUST, BUFFER, "v2afU", OUTER).await?;
    // from a region that is already there
    in_language(
        RUST,
        BUFFER,
        "kfavliaU",
        &inner("fn inner(#[A|]#: I32, b: i32) {\n        x;\n    }"),
    )
    .await?;
    in_language(
        RUST,
        "struct P {\n    #[x|]#: i32,\n}\n",
        "vacU",
        "#[S|]#TRUCT P {\n    X: I32,\n}\n",
    )
    .await?;
    in_language(
        RUST,
        "struct P {\n    #[x|]#: i32,\n}\n",
        "vicU",
        "struct P #[{|]#\n    X: I32,\n}\n",
    )
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn python_objects() -> anyhow::Result<()> {
    const BUFFER: &str = indoc! {"\
        class Point:
            def scale(self, factor):
                #[r|]#eturn self.x * factor

            def zero(self):
                return 0
        "};
    const ZERO: &str = "\n    def zero(self):\n        return 0\n";
    // whole lines but for their indent: `d` takes the lines
    in_language(
        PYTHON,
        BUFFER,
        "daf",
        &format!("class Point:\n#[\n|]#{}", &ZERO[1..]),
    )
    .await?;
    in_language(
        PYTHON,
        BUFFER,
        "cifpass<esc>",
        &format!("class Point:\n    def scale(self, factor):\n        pas#[s|]#\n{ZERO}"),
    )
    .await?;
    in_language(PYTHON, BUFFER, "cacx = 1<esc>", "x = #[1|]#\n").await?;
    in_language(
        PYTHON,
        BUFFER,
        "cicpass<esc>",
        "class Point:\n    pas#[s|]#\n",
    )
    .await?;
    in_language(
        PYTHON,
        BUFFER,
        "k$hhdia",
        &format!(
            "class Point:\n    def scale(self, #[)|]#:\n        return self.x * factor\n{ZERO}"
        ),
    )
    .await?;
    in_language(
        PYTHON,
        BUFFER,
        "kfsdaa",
        &format!(
            "class Point:\n    def scale(#[ |]#factor):\n        return self.x * factor\n{ZERO}"
        ),
    )
    .await?;
    // an argument of a call
    in_language(PYTHON, "f(a, g(#[b|]#, c))\n", "dia", "f(a, g(#[,|]# c))\n").await?;
    in_language(PYTHON, "f(a, g(#[b|]#, c))\n", "d2ia", "f(a, #[)|]#\n").await?;
    // in Visual mode, growing from the function to the class
    in_language(
        PYTHON,
        BUFFER,
        "vifU",
        &format!("class Point:\n    def scale(self, factor):\n        #[R|]#ETURN SELF.X * FACTOR\n{ZERO}"),
    )
    .await?;
    in_language(
        PYTHON,
        BUFFER,
        "vafU",
        &format!("class Point:\n    #[D|]#EF SCALE(SELF, FACTOR):\n        RETURN SELF.X * FACTOR\n{ZERO}"),
    )
    .await?;
    in_language(
        PYTHON,
        BUFFER,
        "vafacU",
        &format!(
            "#[C|]#LASS POINT:\n    DEF SCALE(SELF, FACTOR):\n        RETURN SELF.X * FACTOR\n{}",
            ZERO.to_uppercase()
        ),
    )
    .await?;
    Ok(())
}

/// With no grammar, or with nothing of the kind around the cursor, the
/// objects fail as a Text object that finds nothing: the Operator is given
/// up and the cursor stays.
#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_is_not_there_gives_the_operator_up() -> anyhow::Result<()> {
    const PLAIN: &str = "fn one(#[a|]#: i32) {}\n";
    for object in ["af", "if", "ac", "ic", "aa", "ia"] {
        test((PLAIN, format!("d{object}"), PLAIN)).await?;
        test((PLAIN, format!("c{object}"), PLAIN)).await?;
    }
    // the same failure as an Oracle Text object where there is none
    test(("one #[t|]#wo\n", "di(", "one #[t|]#wo\n")).await?;

    // a grammar, but no class here and no argument there
    in_language(RUST, PLAIN, "dac", PLAIN).await?;
    in_language(RUST, PLAIN, "dic", PLAIN).await?;
    in_language(
        RUST,
        "fn #[o|]#ne(a: i32) {}\n",
        "dia",
        "fn #[o|]#ne(a: i32) {}\n",
    )
    .await?;
    in_language(PYTHON, "#[x|]# = 1\n", "daf", "#[x|]# = 1\n").await?;

    // in Visual mode the region stays what it was
    test((PLAIN, "vafU", "fn one(#[A|]#: i32) {}\n")).await?;
    Ok(())
}
