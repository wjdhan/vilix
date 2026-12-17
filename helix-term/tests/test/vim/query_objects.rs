//! Hand-written tests of the objects, motions and pickers that ticket 23 of
//! the Helix parity run recovered: the comment, test, entry, element,
//! nearest-pair and change Text objects, the motions to an entry and to an
//! element, what those motions do to a Visual area, the matching bracket of
//! the syntax tree and the symbol pickers that ask the syntax tree only.
//!
//! They are Inherited features on keys the Oracle leaves unbound, so there
//! is no Golden to compare them with. The fixtures that come from the tests
//! of the pinned Helix say so.

use std::time::Duration;

use super::*;
use helix_view::document::Mode;

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

fn message(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

/// What is selected: in Visual mode the Visual area.
fn selected(app: &Application) -> String {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let range = doc.selection(view.id).primary();
    range.fragment(doc.text().slice(..)).into_owned()
}

/// The cursor as line and column, both from 0.
fn cursor(app: &Application) -> (usize, usize) {
    helix_term::vim::marks::cursor_pos(&app.editor)
}

/// Types `keys` in `buffer` as the file `name`, whose extension chooses the
/// language.
async fn in_file(name: &str, buffer: &str, keys: &str, expected: &str) -> anyhow::Result<()> {
    test_with_config(
        AppBuilder::new().with_file(name, None),
        (buffer, keys, expected),
    )
    .await
}

/// An application on `buffer` as the file `name`, the cursor on `line` and
/// `column`, both from 0.
fn on(name: &str, buffer: &str, line: usize, column: usize) -> anyhow::Result<Application> {
    let mut app = AppBuilder::new()
        .with_file(name, None)
        .with_input_text(format!("#[|{buffer}]#"))
        .build()?;
    let (view, doc) = helix_view::current!(app.editor);
    let pos = doc.text().line_to_char(line) + column;
    doc.set_selection(view.id, helix_core::Selection::single(pos, pos + 1));
    Ok(app)
}

// ---------------------------------------------------------------------------
// The keys are free in the Oracle
// ---------------------------------------------------------------------------

/// No Oracle key changes: the objects are on sequences the Conformance
/// matrix does not list.
#[test]
fn the_object_keys_are_unbound_in_the_conformance_matrix() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../conformance/matrix");
    let mut seen = 0;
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
            let (mode, keys) = (field("mode"), field("keys").replace(' ', ""));
            seen += usize::from(mode == "operator-pending" && keys == "it");
            if !matches!(mode, "operator-pending" | "visual") {
                continue;
            }
            for object in [
                "aC", "iC", "aT", "iT", "ae", "ie", "ax", "ix", "am", "im", "ag", "ig",
            ] {
                assert!(
                    !keys.starts_with(object),
                    "the Oracle binds `{keys}` in {mode} mode"
                );
            }
        }
    }
    // the matrix is read: the tag object is an Oracle binding
    assert_eq!(seen, 1);
}

// ---------------------------------------------------------------------------
// Objects of the textobject query
// ---------------------------------------------------------------------------

const MODULE: &str = indoc! {r#"
    // first
    // more
    struct One {
        a: usize,
    }

    fn one(a: usize, b: usize) -> usize {
        a + b
    }

    /// second
    #[test]
    fn two() {
        let v = [1, 22, 333];
    }

    fn three() {}
"#};

/// `MODULE` with `old`, which is in it once, replaced by `new`.
fn module(old: &str, new: &str) -> String {
    assert_eq!(MODULE.matches(old).count(), 1, "{old}");
    MODULE.replace(old, new)
}

/// Types `keys` in `MODULE`, the cursor on the first character of `at`,
/// which is in it once, and compares the text. (`MODULE` has a `#[`, which
/// the notation of the other tests reads as a cursor.)
async fn in_module(at: &str, keys: &str, expected: &str) -> anyhow::Result<()> {
    assert_eq!(MODULE.matches(at).count(), 1, "{at}");
    let before = &MODULE[..MODULE.find(at).unwrap()];
    let line = before.matches('\n').count();
    let column = before.len() - before.rfind('\n').map_or(0, |at| at + 1);
    let mut app = on("foo.rs", MODULE, line, column)?;
    let check = |app: &Application| assert_eq!(text(app), expected, "{keys} on {at}");
    test_key_sequences(&mut app, vec![(Some(keys), Some(&check))], false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn comment_objects() -> anyhow::Result<()> {
    // inside: the comment of the line; around: the comments that follow
    // one another
    in_module("first", "ciCZ<esc>", &module("// first\n", "Z\n")).await?;
    in_module("first", "vaCd", &module("// first\n// more\n", "\n")).await?;
    in_module("more", "vaCd", &module("// first\n// more\n", "\n")).await?;
    // Visual mode selects it
    let mut app = on("foo.rs", MODULE, 1, 4)?;
    test_key_sequences(
        &mut app,
        vec![(
            Some("viC"),
            Some(&|app| {
                assert_eq!(app.editor.mode, Mode::Visual);
                assert_eq!(selected(app), "// more");
            }),
        )],
        false,
    )
    .await?;
    // code is no comment
    in_module("a + b", "diC", MODULE).await
}

#[tokio::test(flavor = "multi_thread")]
async fn test_objects() -> anyhow::Result<()> {
    const TEST: &str = "#[test]\nfn two() {\n    let v = [1, 22, 333];\n}";
    in_module(
        "let v",
        "ciTZ<esc>",
        &module("{\n    let v = [1, 22, 333];\n}", "Z"),
    )
    .await?;
    // with its attribute
    in_module("let v", "vaTd", &module(TEST, "")).await?;
    // a function that is no test
    in_module("a + b", "diT", MODULE).await
}

#[tokio::test(flavor = "multi_thread")]
async fn entry_objects() -> anyhow::Result<()> {
    const JSON: &str = "{\"a\": 1, \"b\": [20, 30]}\n";
    let json = |cursor: &str, keys: &'static str, expected: &'static str| {
        let buffer = JSON.replacen(cursor, &format!("#[{}|]#{}", &cursor[..1], &cursor[1..]), 1);
        async move { in_file("foo.json", &buffer, keys, expected).await }
    };
    // around: the member; inside: its key, or its value
    json("a", "caeZ<esc>", "{#[Z|]#, \"b\": [20, 30]}\n").await?;
    json("a", "cieZ<esc>", "{#[Z|]#: 1, \"b\": [20, 30]}\n").await?;
    json("1", "cieZ<esc>", "{\"a\": #[Z|]#, \"b\": [20, 30]}\n").await?;
    // an element of an array is an entry, and the member around it the
    // next one out
    json("20", "caeZ<esc>", "{\"a\": 1, \"b\": [#[Z|]#, 30]}\n").await?;
    json("20", "c2aeZ<esc>", "{\"a\": 1, #[Z|]#}\n").await?;
    in_module("22", "caeZ<esc>", &module("22", "Z")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn element_objects() -> anyhow::Result<()> {
    const HTML: &str = "<div><p>one <b>t#[w|]#o</b> three</p></div>\n";
    in_file(
        "foo.html",
        HTML,
        "cixZ<esc>",
        "<div><p>one <b>#[Z|]#</b> three</p></div>\n",
    )
    .await?;
    in_file(
        "foo.html",
        HTML,
        "dax",
        "<div><p>one #[ |]#three</p></div>\n",
    )
    .await?;
    // the next one out, by a count and by typing the object again
    in_file("foo.html", HTML, "d2ax", "<div>#[<|]#/div>\n").await?;
    in_file("foo.html", HTML, "vaxaxd", "<div>#[<|]#/div>\n").await?;
    in_file("foo.html", HTML, "c2ixZ<esc>", "<div><p>#[Z|]#</p></div>\n").await?;
    // in a script, the element of the page around it
    in_file(
        "foo.html",
        "<p>x</p><script>let #[y|]# = 1;</script><p>z</p>\n",
        "dax",
        "<p>x</p>#[<|]#p>z</p>\n",
    )
    .await?;
    in_file(
        "foo.html",
        "<p>x</p><script>let #[y|]# = 1;</script>\n",
        "dax",
        "<p>x</p#[>|]#\n",
    )
    .await
}

// ---------------------------------------------------------------------------
// The nearest pair
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_nearest_pair_is_an_object() -> anyhow::Result<()> {
    const BUFFER: &str = "(so [many {go#[o|]#d} text] here)\n";
    test((BUFFER, "cimZ<esc>", "(so [many {#[Z|]#} text] here)\n")).await?;
    test((BUFFER, "dam", "(so [many #[ |]#text] here)\n")).await?;
    // a count takes the pair that many out
    test((BUFFER, "c2imZ<esc>", "(so [#[Z|]#] here)\n")).await?;
    test((BUFFER, "d3am", "#[\n|]#")).await?;
    test((BUFFER, "d4am", BUFFER)).await?;
    // typed again in Visual mode: the next pair out
    test((BUFFER, "vamamd", "(so #[ |]#here)\n")).await?;
    // with no grammar only brackets are pairs, as for `dsm`
    test(("say 'he#[l|]#lo' now\n", "dim", "say 'he#[l|]#lo' now\n")).await?;
    // where no pair is around the cursor
    test(("one #[t|]#wo\n", "dim", "one #[t|]#wo\n")).await?;
    Ok(())
}

/// The fixtures of the pinned `match_around_closest_ts`: with a grammar the
/// pairs are those of the syntax tree, and the `)` in the string is none.
#[tokio::test(flavor = "multi_thread")]
async fn the_nearest_pair_follows_the_syntax_tree() -> anyhow::Result<()> {
    in_file(
        "foo.rs",
        r#"fn main() {testing!{"f#[o|]#o)"};}"#,
        "vamd",
        "fn main() {testing!{#[}|]#;}\n",
    )
    .await?;
    in_file(
        "foo.rs",
        r##"fn main() { let _ = ("#[1|]#23", "123"); } "##,
        "v3amd",
        "fn main() #[ |]#\n",
    )
    .await?;
    // around a Visual area that begins in one string and ends in another
    in_file(
        "foo.rs",
        r##" fn main() { let _ = ("12#[3|]#", "123"); } "##,
        "v6lamd",
        " fn main() { let _ = #[;|]# } \n",
    )
    .await?;
    // typed again: the pair around the pair
    in_file(
        "foo.rs",
        r##" fn main() { let _ = ("12#[3|]#", "123"); } "##,
        "vamamd",
        " fn main() { let _ = #[;|]# } \n",
    )
    .await
}

// ---------------------------------------------------------------------------
// The change against the diff base
// ---------------------------------------------------------------------------

const BASE: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
/// Three changes: line 2 is another, two lines are new after `four`, and
/// `seven` is gone.
const CHANGED: &str = "one\n  TWO\nthree\nfour\nnew a\nnew b\nfive\nsix\neight\n";

/// An application on `CHANGED` whose diff base is `BASE`, once the diff of
/// the two is made.
async fn changed() -> anyhow::Result<Application> {
    let mut app = AppBuilder::new()
        .with_input_text(&format!("#[o|]#{}", &CHANGED[1..]))
        .build()?;
    helix_view::doc_mut!(app.editor).set_diff_base(BASE.as_bytes().to_vec());
    for _ in 0..400 {
        let made = helix_view::doc!(app.editor)
            .diff_handle()
            .is_some_and(|handle| handle.load().len() == 3);
        if made {
            return Ok(app);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    anyhow::bail!("the diff was not made")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_change_object_is_the_lines_of_a_change() -> anyhow::Result<()> {
    let mut app = changed().await?;
    test_key_sequences(
        &mut app,
        vec![
            // from the second of two new lines: both
            (
                Some("5Gdig"),
                Some(&|app| {
                    assert_eq!(text(app), "one\n  TWO\nthree\nfour\nfive\nsix\neight\n");
                    assert_eq!(cursor(app), (4, 0));
                }),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
            // Visual mode selects its lines
            (
                Some("6Gvag"),
                Some(&|app| assert_eq!(app.editor.mode, Mode::VisualLine)),
            ),
            (
                Some("d"),
                Some(&|app| assert_eq!(text(app), "one\n  TWO\nthree\nfour\nfive\nsix\neight\n")),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
            // a line that was changed, yanked and put as a line
            (
                Some("2GyigGp"),
                Some(&|app| assert_eq!(text(app), format!("{CHANGED}  TWO\n"))),
            ),
            (Some("u"), Some(&|app| assert_eq!(text(app), CHANGED))),
            // a line that did not change, and the line after lines that
            // are gone: nothing to take
            (Some("3Gdig"), Some(&|app| assert_eq!(text(app), CHANGED))),
            (Some("Gdig"), Some(&|app| assert_eq!(text(app), CHANGED))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_change_object_needs_a_diff() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne\ntwo\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![(
            Some("dig"),
            Some(&|app| {
                assert_eq!(message(app), "Diff is not available in current buffer");
                assert_eq!(text(app), "one\ntwo\n");
            }),
        )],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Motions to an object, and what they do to a Visual area
// ---------------------------------------------------------------------------

const FUNCTIONS: &str = indoc! {"\
    /// Increments
    fn inc(x: usize) -> usize { x + 1 }
    /// Decrements
    fn dec(x: usize) -> usize { x - 1 }
    /// Identity
    fn ident(x: usize) -> usize { x }
"};
const INC: &str = "fn inc(x: usize) -> usize { x + 1 }";
const DEC: &str = "fn dec(x: usize) -> usize { x - 1 }";
const IDENT: &str = "fn ident(x: usize) -> usize { x }";

/// The fixtures of the pinned `select_mode_tree_sitter_*` tests, as Visual
/// mode has them: the area is the union of the objects gone over, going
/// back unselects the last one, and from one object alone the area goes
/// backwards to the one before it.
#[tokio::test(flavor = "multi_thread")]
async fn a_visual_area_takes_objects_in_and_gives_them_up() -> anyhow::Result<()> {
    let visual = |expected: String| {
        move |app: &Application| {
            assert_eq!(app.editor.mode, Mode::Visual);
            assert_eq!(selected(app), expected);
        }
    };
    let mut app = on("foo.rs", FUNCTIONS, 0, 0)?;
    test_key_sequences(
        &mut app,
        vec![
            // next_function_is_union_of_objects
            (
                Some("\\]fv\\]f"),
                Some(&visual(format!("{INC}\n/// Decrements\n{DEC}"))),
            ),
            (
                Some("\\]f"),
                Some(&visual(format!(
                    "{INC}\n/// Decrements\n{DEC}\n/// Identity\n{IDENT}"
                ))),
            ),
            // prev_function_unselects_object
            (
                Some("\\[f"),
                Some(&visual(format!("{INC}\n/// Decrements\n{DEC}"))),
            ),
            (Some("\\[f"), Some(&visual(INC.to_string()))),
            // there is none before it: the area stays
            (Some("\\[f"), Some(&visual(INC.to_string()))),
            // with a count
            (
                Some("2\\]f"),
                Some(&visual(format!(
                    "{INC}\n/// Decrements\n{DEC}\n/// Identity\n{IDENT}"
                ))),
            ),
            // prev_function_goes_backwards_to_object: Vim's area keeps
            // the character it began on
            (
                Some("<esc>Gvaf\\[f"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), format!("{DEC}\n/// Identity\nf"));
                    assert_eq!(cursor(app), (3, 0));
                }),
            ),
            (
                Some("\\[f"),
                Some(&|app| {
                    assert_eq!(
                        selected(app),
                        format!("{INC}\n/// Decrements\n{DEC}\n/// Identity\nf")
                    );
                    assert_eq!(cursor(app), (1, 0));
                }),
            ),
            // from inside a function, to the end of the next one
            (
                Some("<esc>ggjwv\\]f"),
                Some(&visual(format!(
                    "inc(x: usize) -> usize {{ x + 1 }}\n/// Decrements\n{DEC}"
                ))),
            ),
            // a region of lines stays one
            (
                Some("<esc>ggV\\]f"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::VisualLine);
                    assert_eq!(cursor(app).0, 1);
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn motions_go_to_entries_and_elements() -> anyhow::Result<()> {
    let at = |line: usize, column: usize| {
        move |app: &Application| assert_eq!(cursor(app), (line, column))
    };
    let mut app = on("foo.json", "{\"a\": 1, \"b\": [20, 30]}\n", 0, 0)?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("\\]e"), Some(&at(0, 1))),
            (Some("\\]e"), Some(&at(0, 9))),
            (Some("\\]e"), Some(&at(0, 15))),
            (Some("\\]e"), Some(&at(0, 19))),
            // there is no further one
            (Some("\\]e"), Some(&at(0, 19))),
            (Some("\\[e"), Some(&at(0, 15))),
            (Some("02\\]e"), Some(&at(0, 9))),
            (Some(":goto-previous-entry<ret>"), Some(&at(0, 1))),
            // the dot of the Leader menu goes on
            (Some("\\]e\\."), Some(&at(0, 15))),
        ],
        false,
    )
    .await?;
    let mut app = on("foo.html", "<div><p>one <b>two</b> three</p></div>\n", 0, 0)?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("\\]x"), Some(&at(0, 5))),
            (Some("\\]x"), Some(&at(0, 12))),
            // the element that ends last before the cursor
            (Some("$\\[x"), Some(&at(0, 5))),
            (Some("$Fh\\[x"), Some(&at(0, 12))),
            (Some("0:goto-next-xml-element<ret>"), Some(&at(0, 5))),
            (
                // Visual mode takes the element in
                Some("0v\\]x"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "<div><p>one <b>two</b> three</p>");
                }),
            ),
        ],
        false,
    )
    .await?;
    // a language whose query has no such object: the cursor stays
    let mut app = on("foo.rs", MODULE, 0, 0)?;
    test_key_sequences(&mut app, vec![(Some("\\]x"), Some(&at(0, 0)))], false).await
}

// ---------------------------------------------------------------------------
// The matching bracket of the syntax tree
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn match_brackets_asks_the_syntax_tree() -> anyhow::Result<()> {
    let at = |line: usize, column: usize| {
        move |app: &Application| assert_eq!(cursor(app), (line, column))
    };
    let mut app = on("foo.rs", "fn m() { call(\")\", [1, 2]); }\n", 0, 13)?;
    test_key_sequences(
        &mut app,
        vec![
            // the `)` in the string is not the match
            (Some("\\tm"), Some(&at(0, 25))),
            (Some("\\tm"), Some(&at(0, 13))),
            (Some(":match-brackets<ret>"), Some(&at(0, 25))),
            // the dot of the Leader menu does it again
            (Some("\\."), Some(&at(0, 13))),
            (Some("\\."), Some(&at(0, 25))),
            // from inside a pair: the bracket that closes it
            (Some("0f1\\tm"), Some(&at(0, 24))),
            (Some("\\tm"), Some(&at(0, 19))),
            // Visual mode extends
            (
                Some("0f(;v\\tm"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "(\")\", [1, 2])");
                }),
            ),
        ],
        false,
    )
    .await?;
    // it is a jump
    let mut app = on("foo.rs", "fn m() {\n    call(1);\n}\n", 0, 7)?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("\\tm"), Some(&at(2, 0))),
            (Some("<C-o>"), Some(&at(0, 7))),
        ],
        false,
    )
    .await?;
    // a buffer with no grammar is searched as text
    let mut app = AppBuilder::new()
        .with_input_text("#[(|]#a [b] c)\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("\\tm"), Some(&at(0, 8))),
            (Some("\\tm"), Some(&at(0, 0))),
            // on no bracket there is none to match
            (Some("l\\tm"), Some(&at(0, 1))),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// The symbols of the syntax tree
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_syntax_symbol_picker_lists_what_the_tags_query_finds() -> anyhow::Result<()> {
    let shows = |needles: &'static [&'static str]| {
        move |app: &Application| {
            let screen = app.screen().join("\n");
            for needle in needles {
                assert!(screen.contains(needle), "missing {needle:?} in:\n{screen}");
            }
        }
    };
    let mut app = on("foo.rs", MODULE, 0, 0)?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":syntax-symbol-picker<ret>"),
                Some(&shows(&["One", "one", "two", "three"])),
            ),
            (
                Some("three<ret>"),
                Some(&|app| assert_eq!(cursor(app).0, 16)),
            ),
        ],
        false,
    )
    .await?;
    // a buffer with no syntax tree has none, and says so
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne two\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![(
            Some(":syntax-symbol-picker<ret>"),
            Some(&|app| assert_eq!(message(app), "Syntax tree is not available on this buffer")),
        )],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Surround with line breaks
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn enter_surrounds_with_line_breaks() -> anyhow::Result<()> {
    test((
        "one #[t|]#wo three\n",
        "ysiw<ret>",
        "one \n#[t|]#wo\n three\n",
    ))
    .await
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// The box of the keys that can follow `i` and `a` names the objects. (The
/// screen of the tests has 24 rows, and the box says that two more follow:
/// `t` and `x`.)
#[tokio::test(flavor = "multi_thread")]
async fn the_objects_are_listed_after_i_and_a() -> anyhow::Result<()> {
    let shown = |app: &Application, labels: &[&str]| {
        let screen = app.screen().join("\n");
        for label in labels {
            assert!(screen.contains(label), "missing {label:?} in:\n{screen}");
        }
    };
    let mut s = super::misc::Session::new("#[o|]#ne two\n").await?;
    s.keys("di").await?;
    shown(
        &s.app,
        &[
            "Inner comment",
            "Inner test",
            "Inner entry",
            "Inner nearest pair",
            "Inner change",
        ],
    );
    s.keys("<esc>va").await?;
    shown(
        &s.app,
        &[
            "Around comment",
            "Around test",
            "Around entry",
            "Around nearest pair",
            "Around change",
        ],
    );
    s.keys("<esc><esc>").await?;
    s.end().await
}
