//! Application key tests for the language-server bindings.
use super::*;
use helix_view::current_ref;
use tempfile::NamedTempFile;

const NO_MORE_DIAGNOSTICS: &str = "No more valid diagnostics to move to";
const TEXT: &str = "one\ntwo\ntag\nfour\ntype\nsix\n";

async fn scripted() -> anyhow::Result<(NamedTempFile, Application)> {
    scripted_text(TEXT).await
}

pub(super) async fn scripted_text(text: &str) -> anyhow::Result<(NamedTempFile, Application)> {
    scripted_file(".scripted", text).await
}

/// The application editing a file of `text` whose name ends in `suffix`,
/// which says which stand-in is its language server.
pub(super) async fn scripted_file(
    suffix: &str,
    text: &str,
) -> anyhow::Result<(NamedTempFile, Application)> {
    scripted_with(AppBuilder::new(), suffix, text).await
}

/// [`scripted_file`], for an application that `builder` configures.
pub(super) async fn scripted_with(
    builder: AppBuilder,
    suffix: &str,
    text: &str,
) -> anyhow::Result<(NamedTempFile, Application)> {
    let file = tempfile::Builder::new().suffix(suffix).tempfile()?;
    std::fs::write(file.path(), text)?;
    let mut app = builder
        .with_scripted_server()
        .with_file(file.path(), None)
        .build()?;
    let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut input = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
    // Published diagnostics mean this file's didOpen has reached the peer.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while helix_view::doc!(app.editor).diagnostics().is_empty() {
            assert!(app.event_loop_until_idle(&mut input).await);
        }
    })
    .await?;
    Ok((file, app))
}
fn visible(app: &Application, needle: &str) {
    let screen = app.screen().join("\n");
    assert!(screen.contains(needle), "missing {needle:?} in:\n{screen}");
}
fn hidden(app: &Application, needle: &str) {
    let screen = app.screen().join("\n");
    assert!(
        !screen.contains(needle),
        "{needle:?} is shown in:\n{screen}"
    );
}
fn line(app: &Application) -> usize {
    let (view, doc) = current_ref!(app.editor);
    doc.text().char_to_line(
        doc.selection(view.id)
            .primary()
            .cursor(doc.text().slice(..)),
    )
}
fn status(app: &Application) -> &str {
    app.editor.get_status().map(|s| s.0.as_ref()).unwrap_or("")
}

#[tokio::test(flavor = "multi_thread")]
async fn hover_and_type_definition() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("K"), Some(&|app| visible(app, "Scripted hover"))),
            (Some("<esc>grt"), Some(&|app| assert_eq!(line(app), 4))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn published_diagnostics_and_float() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("]d"), Some(&|app| assert_eq!(line(app), 1))),
            (Some("2]d"), Some(&|app| assert_eq!(line(app), 5))),
            (Some("]d"), Some(&|app| assert_eq!(line(app), 1))),
            (Some("[d"), Some(&|app| assert_eq!(line(app), 5))),
            (Some("2[d"), Some(&|app| assert_eq!(line(app), 1))),
            (Some("]D"), Some(&|app| assert_eq!(line(app), 5))),
            (Some("2[D"), Some(&|app| assert_eq!(line(app), 1))),
            (Some("<C-w>d"), Some(&|app| visible(app, "diagnostic 1"))),
            (
                Some("<esc>[D<C-w><C-d>"),
                Some(&|app| {
                    assert_eq!(line(app), 1);
                    visible(app, "diagnostic 1")
                }),
            ),
            // the float is of the cursor line, wherever the cursor is in it
            (
                Some("<esc>$3<C-w>d"),
                Some(&|app| {
                    visible(app, "Diagnostics:");
                    visible(app, "1. diagnostic 1")
                }),
            ),
            (
                Some("<esc>gg<C-w>d"),
                Some(&|app| hidden(app, "Diagnostics:")),
            ),
            (Some("<C-w><C-d>"), Some(&|app| hidden(app, "Diagnostics:"))),
            // `[D` and `]D` do not wrap: with none beyond the cursor they stay
            (
                Some("[D"),
                Some(&|app| {
                    assert_eq!(line(app), 0);
                    assert_eq!(status(app), NO_MORE_DIAGNOSTICS);
                }),
            ),
            (Some("]D"), Some(&|app| assert_eq!(line(app), 5))),
            (
                Some("$]D"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    assert_eq!(status(app), NO_MORE_DIAGNOSTICS);
                }),
            ),
            (Some("[D"), Some(&|app| assert_eq!(line(app), 1))),
            // a count that goes all the way round ends where it began
            (Some("3]d"), Some(&|app| assert_eq!(line(app), 1))),
            (Some("4[d"), Some(&|app| assert_eq!(line(app), 5))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn tag_stack_and_matches() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("<C-]>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some(":tag tag<ret>"), Some(&|app| assert_eq!(line(app), 3))),
            (
                Some(":tags<ret>"),
                Some(&|app| {
                    visible(app, "one 1");
                    visible(app, "tag 3");
                }),
            ),
            (Some("]t"), Some(&|app| assert_eq!(line(app), 4))),
            (Some("[t"), Some(&|app| assert_eq!(line(app), 3))),
            (Some("2]t"), Some(&|app| assert_eq!(line(app), 5))),
            (
                Some("]t"),
                Some(&|app| assert!(status(app).contains("E428"))),
            ),
            (Some("[T"), Some(&|app| assert_eq!(line(app), 3))),
            (Some("]T"), Some(&|app| assert_eq!(line(app), 5))),
            (Some("2]T"), Some(&|app| assert_eq!(line(app), 4))),
            (
                Some("9[t"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert!(status(app).contains("E425"));
                }),
            ),
            (Some("2[T"), Some(&|app| assert_eq!(line(app), 4))),
            (
                Some("99[T"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    assert!(status(app).contains("E428"));
                }),
            ),
            (Some("2<C-t>"), Some(&|app| assert_eq!(line(app), 0))),
            (
                Some("<C-t>"),
                Some(&|app| assert!(status(app).contains("E555"))),
            ),
            (Some(":tag tag<ret>"), Some(&|app| assert_eq!(line(app), 3))),
            (Some(":pop<ret>"), Some(&|app| assert_eq!(line(app), 0))),
            (
                Some(":tag outside<ret>"),
                Some(&|app| assert_eq!(line(app), 5)),
            ),
            (
                Some(":tag unknown<ret>"),
                Some(&|app| assert_eq!(status(app), "E426: Tag not found: unknown")),
            ),
            (
                Some(":99pop<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 0);
                    assert!(status(app).contains("E555"));
                }),
            ),
            (Some("3G2<C-]>"), Some(&|app| assert_eq!(line(app), 4))),
            // `:tag` with no name goes back up the stack
            (
                Some(":tag<ret>"),
                Some(&|app| assert_eq!(status(app), "E556: At top of tag stack")),
            ),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some(":tag<ret>"), Some(&|app| assert_eq!(line(app), 4))),
            (Some(":pop<ret>"), Some(&|app| assert_eq!(line(app), 2))),
            // a count beyond the matches is the last of them
            (
                Some("9<C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    assert!(!status(app).contains("E427"), "{}", status(app));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn format_range_not_gw() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("gww"),
                Some(&|app| assert_eq!(helix_view::doc!(app.editor).text().to_string(), TEXT)),
            ),
            (
                Some("gqj"),
                Some(&|app| {
                    assert_eq!(
                        helix_view::doc!(app.editor).text().to_string(),
                        "formatted\ntag\nfour\ntype\nsix\n"
                    )
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_without_server() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    let check = |app: &Application| assert_eq!(status(app), "E433: No tags file");
    let keys = [
        "<C-]>",
        "<C-w>]",
        "<C-w><C-]>",
        "g]",
        "g<C-]>",
        "<C-w>g]",
        "<C-w>g<C-]>",
        "<C-t>",
        ":tag one<ret>",
        ":pop<ret>",
        ":tags<ret>",
        ":tjump one<ret>",
        ":tselect one<ret>",
        ":tjump<ret>",
        ":tselect<ret>",
        ":tag<ret>",
        "[t",
        "]t",
        "[T",
        "]T",
    ];
    test_key_sequences(
        &mut app,
        keys.iter()
            .map(|&k| (Some(k), Some(&check as &dyn Fn(&Application))))
            .collect(),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_action_signature_help() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("grn"), Some(&|app| visible(app, "rename-to:"))),
            (
                Some("!<ret>"),
                Some(&|app| {
                    assert!(helix_view::doc!(app.editor)
                        .text()
                        .to_string()
                        .starts_with("one!\n"))
                }),
            ),
            (Some("gra"), Some(&|app| visible(app, "Fix selection"))),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert!(helix_view::doc!(app.editor)
                        .text()
                        .to_string()
                        .contains("fixed"))
                }),
            ),
            (Some("i<C-s>"), Some(&|app| visible(app, "tag(value)"))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn tag_windows_and_selection() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    // A picker is cancellable: only accepting a match pushes the stack or splits.
    let many = |app: &Application| {
        for destination in [".scripted:4", ".scripted:5", ".scripted:6"] {
            visible(app, destination);
        }
    };
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("<C-w>]"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(app.editor.tree.views().count(), 2)
                }),
            ),
            (Some("g]"), Some(&many)),
            (Some("<esc>g<C-]>"), Some(&many)),
            (Some("<esc><C-w>g]"), Some(&many)),
            (Some("<esc><C-w>g<C-]>"), Some(&many)),
            (Some("<esc>:tselect tag<ret>"), Some(&many)),
            (Some("<esc>:tjump tag<ret>"), Some(&many)),
            (Some("<ret>"), Some(&|app| assert_eq!(line(app), 3))),
            (Some(":2pop<ret>"), Some(&|app| assert_eq!(line(app), 0))),
            (
                Some("<C-w>4<C-]>"),
                Some(&|app| {
                    assert_eq!(helix_view::view!(app.editor).inner_height(), 4);
                    assert_eq!(line(app), 2);
                    assert_eq!(app.editor.tree.views().count(), 3)
                }),
            ),
            // one match only: `g CTRL-]` has nothing to choose from, `g]`
            // lists it all the same
            (
                Some("<C-w>oggg<C-]>"),
                Some(&|app| assert_eq!(line(app), 2)),
            ),
            (
                Some("ggg]"),
                Some(&|app| {
                    assert_eq!(line(app), 0);
                    visible(app, ".scripted:3")
                }),
            ),
            (Some("<ret>"), Some(&|app| assert_eq!(line(app), 2))),
            // an accepted match is jumped to, in a new window for `CTRL-W`
            (Some("g<C-]>"), Some(&many)),
            (
                Some("<C-n><ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 4);
                    assert_eq!(app.editor.tree.views().count(), 1)
                }),
            ),
            (Some("3Gg]"), Some(&many)),
            (Some("<ret>"), Some(&|app| assert_eq!(line(app), 3))),
            (Some("3G<C-w>g]"), Some(&many)),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(app.editor.tree.views().count(), 2)
                }),
            ),
            (Some("3G<C-w>g<C-]>"), Some(&many)),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(app.editor.tree.views().count(), 3)
                }),
            ),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 2))),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn selected_symbol_and_action_range() -> anyhow::Result<()> {
    let (_file, mut app) = scripted_text("one alias\ntwo\ntag\nfour\ntype\nsix\n").await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("wveK"),
                Some(&|app| visible(app, "Scripted hover at 0:4")),
            ),
            (
                Some("<esc>0wve<C-]>"),
                Some(&|app| assert_eq!(line(app), 5)),
            ),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 0))),
            (Some("0wvegra"), Some(&|app| visible(app, "Fix selection"))),
            (
                Some("<ret>"),
                Some(&|app| assert_eq!(helix_view::doc!(app.editor).text().line(0), "one fixed\n")),
            ),
        ],
        false,
    )
    .await
}

/// The peer returns line 3 for a definition request from line 5, but the
/// textual declaration is on line 1. Neither motion may consult the server.
#[tokio::test(flavor = "multi_thread")]
async fn textual_declaration_with_server() -> anyhow::Result<()> {
    let (_file, mut app) = scripted_text("one\ntwo\ntag\nfour\none\nsix\n").await?;
    let destinations = std::cell::RefCell::new(Vec::new());
    let record = |app: &Application| destinations.borrow_mut().push(line(app));
    test_key_sequences(
        &mut app,
        vec![(Some("5Ggd"), Some(&record)), (Some("5GgD"), Some(&record))],
        false,
    )
    .await?;
    assert_eq!(
        destinations.into_inner(),
        [0, 0],
        "gd and gD must both find line 1"
    );
    Ok(())
}

/// Oracle probe (Neovim 0.11.5, a `tags` file standing in for the server):
/// `CTRL-]` from line 1 to line 3 leaves the jumplist `[1]`, `CTRL-O` goes
/// back to line 1 and `CTRL-I` on to line 3; `CTRL-T` is a jump as well, so
/// `CTRL-O` after it is at line 3 again. `:tag` and `:pop` do the same.
#[tokio::test(flavor = "multi_thread")]
async fn tag_jumps_are_in_the_jumplist() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    test_key_sequences(
        &mut app,
        vec![
            (Some("<C-]>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some("<C-o>"), Some(&|app| assert_eq!(line(app), 0))),
            (Some("<C-i>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 0))),
            (Some("<C-o>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some(":clearjumps<ret>gg"), None),
            (Some(":tag one<ret>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some("<C-o>"), Some(&|app| assert_eq!(line(app), 0))),
            (Some(":pop<ret>"), Some(&|app| assert_eq!(line(app), 0))),
            (Some("<C-o>"), Some(&|app| assert_eq!(line(app), 2))),
            // the window `CTRL-W ]` opens has the jump too
            (Some(":clearjumps<ret>gg"), None),
            (Some("<C-w>]"), Some(&|app| assert_eq!(line(app), 2))),
            (
                Some("<C-o>"),
                Some(&|app| {
                    assert_eq!(line(app), 0);
                    assert_eq!(app.editor.tree.views().count(), 2)
                }),
            ),
        ],
        false,
    )
    .await
}

/// The origins of the entries of the tag stack of the current window, as
/// lines from 0, their matches, and the depth.
fn stack(app: &Application) -> (Vec<(String, usize, usize)>, usize) {
    let (view, _) = current_ref!(app.editor);
    let entries = view
        .tags
        .entries
        .iter()
        .map(|entry| {
            let doc = app.editor.document(entry.origin.doc_id).unwrap();
            let text = doc.text().slice(..);
            let from = text.char_to_line(entry.origin.selection(doc).primary().cursor(text));
            (entry.name.clone(), from, entry.selected)
        })
        .collect();
    (entries, view.tags.depth)
}
fn entry(name: &str, from: usize, selected: usize) -> (String, usize, usize) {
    (name.into(), from, selected)
}

/// `:tselect` and `:tjump` with no name are of the tag the window is at in
/// its stack, not of the word under the cursor. Oracle probes (Neovim
/// 0.11.5, a `tags` file with `one` at line 3 and `tag` at lines 4, 5 and
/// 6): with an empty stack `E73`; after `:tag one`, `2G:tjump` goes to line
/// 3 and `:tags` still says one entry, from line 1, and `CTRL-O` goes back
/// to line 2; after `CTRL-T` (below every entry) they are of the oldest
/// entry and the window is at it again; after `:tag one`, `:tag tag`,
/// `CTRL-T` they are of `one` and the entry of `tag` stays above; a match
/// chosen becomes the match of the entry (`:tags` column `TO`).
#[tokio::test(flavor = "multi_thread")]
async fn tselect_and_tjump_with_no_name_are_of_the_tag_of_the_stack() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    let one = |app: &Application| {
        visible(app, ".scripted:3");
        hidden(app, ".scripted:4");
    };
    let many = |app: &Application| {
        for destination in [".scripted:4", ".scripted:5", ".scripted:6"] {
            visible(app, destination);
        }
    };
    let empty = |app: &Application| {
        assert_eq!(status(app), "E73: Tag stack empty");
        assert_eq!(line(app), 2);
        assert_eq!(stack(app), (vec![], 0));
    };
    test_key_sequences(
        &mut app,
        vec![
            // nothing in the stack: the word under the cursor is not looked up
            (Some("3G:tselect<ret>"), Some(&empty)),
            (Some(":tjump<ret>"), Some(&empty)),
            (Some(":ts<ret>"), Some(&empty)),
            (Some(":tj<ret>"), Some(&empty)),
            // the one match of the tag the window is at: `:tjump` jumps
            (
                Some("gg:tag one<ret>"),
                Some(&|app| assert_eq!(line(app), 2)),
            ),
            (
                Some("2G:tjump<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
                }),
            ),
            // it is a jump
            (Some("<C-o>"), Some(&|app| assert_eq!(line(app), 1))),
            // `:tselect` lists the one match; leaving the list changes nothing
            (
                Some(":tselect<ret>"),
                Some(&|app| {
                    one(app);
                    assert_eq!(line(app), 1);
                }),
            ),
            (
                Some("<esc>"),
                Some(&|app| {
                    assert_eq!(line(app), 1);
                    assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
                }),
            ),
            (Some(":tselect<ret>"), Some(&one)),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
                }),
            ),
            // below every entry they are of the oldest one, and the window
            // is at it again; where it came from stays
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 0))),
            (
                Some("2G:tjump<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
                }),
            ),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 0))),
            (Some("2G:tselect<ret>"), Some(&one)),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
                }),
            ),
            // an entry above the one the window is at stays
            (Some(":tag tag<ret>"), Some(&|app| assert_eq!(line(app), 3))),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some("5G:tselect<ret>"), Some(&one)),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(
                        stack(app),
                        (vec![entry("one", 0, 0), entry("tag", 2, 0)], 1)
                    );
                }),
            ),
            (
                Some("5G:tjump<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(
                        stack(app),
                        (vec![entry("one", 0, 0), entry("tag", 2, 0)], 1)
                    );
                }),
            ),
            (Some(":tag<ret>"), Some(&|app| assert_eq!(line(app), 3))),
            // several matches: both list them, and the one chosen is the
            // match of the entry from then on
            (
                Some("gg:tselect<ret>"),
                Some(&|app| {
                    many(app);
                    assert_eq!(line(app), 0);
                }),
            ),
            (
                Some("<C-n><ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 4);
                    assert_eq!(
                        stack(app),
                        (vec![entry("one", 0, 0), entry("tag", 2, 1)], 2)
                    );
                }),
            ),
            (Some("]t"), Some(&|app| assert_eq!(line(app), 5))),
            (Some("gg:tjump<ret>"), Some(&many)),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(
                        stack(app),
                        (vec![entry("one", 0, 0), entry("tag", 2, 0)], 2)
                    );
                }),
            ),
            (Some("gg:tjump<ret>"), Some(&many)),
            (
                Some("<esc>"),
                Some(&|app| {
                    assert_eq!(line(app), 0);
                    assert_eq!(
                        stack(app),
                        (vec![entry("one", 0, 0), entry("tag", 2, 0)], 2)
                    );
                }),
            ),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 2))),
        ],
        false,
    )
    .await
}

/// `g]`, `CTRL-W g]` and `:tselect {name}` list the matches when there is
/// one only; `g CTRL-]`, `CTRL-W g CTRL-]` and `:tjump {name}` jump to it.
/// Oracle probes (Neovim 0.11.5, a `tags` file): `g]` on `one` shows the
/// list of one line and the prompt; an empty answer leaves cursor, windows
/// and tag stack as they were, `1` jumps (in a new window for `CTRL-W g]`,
/// which is not made before the answer).
#[tokio::test(flavor = "multi_thread")]
async fn a_single_match_is_listed_by_tselect_and_jumped_to_by_tjump() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    let listed = |app: &Application| {
        visible(app, ".scripted:3");
        hidden(app, ".scripted:4");
        assert_eq!(line(app), 0);
        assert_eq!(app.editor.tree.views().count(), 1);
        assert_eq!(stack(app).1, 0);
    };
    // nothing is put on the stack: what a `CTRL-T` left above stays
    let stacks = std::cell::RefCell::new(Vec::new());
    let left = |app: &Application| {
        hidden(app, ".scripted:3");
        assert_eq!(line(app), 0);
        assert_eq!(app.editor.tree.views().count(), 1);
        assert_eq!(stack(app).1, 0);
        stacks.borrow_mut().push(stack(app).0.len());
    };
    let there = |app: &Application| {
        assert_eq!(line(app), 2);
        assert_eq!(app.editor.tree.views().count(), 1);
        assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
    };
    let split = |app: &Application| {
        assert_eq!(line(app), 2);
        assert_eq!(app.editor.tree.views().count(), 2);
        assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
    };
    // back to one window with an empty stack and the cursor in line 1
    let reset = "<C-t>:only<ret>gg";
    test_key_sequences(
        &mut app,
        vec![
            (Some("g]"), Some(&listed)),
            (Some("<esc>"), Some(&left)),
            (Some("g]"), Some(&listed)),
            (Some("<ret>"), Some(&there)),
            (Some("<C-t>:tselect one<ret>"), Some(&listed)),
            (Some("<esc>"), Some(&left)),
            (Some(":tselect one<ret>"), Some(&listed)),
            (Some("<ret>"), Some(&there)),
            // a count does not choose
            (Some("<C-t>9g]"), Some(&listed)),
            (Some("<esc>"), Some(&left)),
            // the window is made when a match is chosen, not before
            (Some("<C-w>g]"), Some(&listed)),
            (Some("<esc>"), Some(&left)),
            (Some("<C-w>g]"), Some(&listed)),
            (Some("<ret>"), Some(&split)),
            (Some(reset), Some(&|app| assert_eq!(line(app), 0))),
            (Some("4<C-w>g]"), Some(&listed)),
            (
                Some("<ret>"),
                Some(&|app| {
                    split(app);
                    assert_eq!(helix_view::view!(app.editor).inner_height(), 4);
                }),
            ),
            // the keys of `:tjump` go there at once
            (Some(reset), Some(&|app| assert_eq!(line(app), 0))),
            (Some("g<C-]>"), Some(&there)),
            (Some("<C-t>9g<C-]>"), Some(&there)),
            (Some("<C-t>:tjump one<ret>"), Some(&there)),
            (Some("<C-t><C-w>g<C-]>"), Some(&split)),
            (Some(reset), Some(&|app| assert_eq!(line(app), 0))),
            (
                Some("4<C-w>g<C-]>"),
                Some(&|app| {
                    split(app);
                    assert_eq!(helix_view::view!(app.editor).inner_height(), 4);
                }),
            ),
        ],
        false,
    )
    .await?;
    // `g]` and `<Esc>`, then, with one entry left by `CTRL-T`, `:tselect
    // one`, `9g]` and `CTRL-W g]`, each left with `<Esc>`
    assert_eq!(stacks.into_inner(), [0, 1, 1, 1]);
    Ok(())
}

/// A count of `CTRL-]` beyond the matches is the last match, with no
/// error. Oracle probes (Neovim 0.11.5, a `tags` file with `tag` at lines
/// 4, 5 and 6 and `one` at line 3): `3G9CTRL-]` goes to line 6 and `:tags`
/// says match 3, `]t` after it is `E428`, `[t` line 5; `2`, `3` and `4`
/// `CTRL-]` go to lines 5, 6 and 6; `9CTRL-]` on `one` goes to line 3;
/// `ve9CTRL-]` on `tag` to line 6; the count of `CTRL-W CTRL-]` and
/// `CTRL-W ]` is the height of the window and the match is the first.
#[tokio::test(flavor = "multi_thread")]
async fn a_count_beyond_the_matches_is_the_last_match() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    let quiet = |app: &Application| assert!(!status(app).starts_with('E'), "{}", status(app));
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("3G9<C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    assert_eq!(stack(app), (vec![entry("tag", 2, 2)], 1));
                    quiet(app);
                }),
            ),
            (
                Some("]t"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    assert_eq!(status(app), "E428: Cannot go beyond last matching tag");
                }),
            ),
            (Some("[t"), Some(&|app| assert_eq!(line(app), 4))),
            (Some("<C-t>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some("2<C-]>"), Some(&|app| assert_eq!(line(app), 4))),
            (Some("<C-t>3<C-]>"), Some(&|app| assert_eq!(line(app), 5))),
            (
                Some("<C-t>4<C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    quiet(app);
                }),
            ),
            // the only match
            (
                Some("<C-t>gg9<C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 2);
                    assert_eq!(stack(app), (vec![entry("one", 0, 0)], 1));
                    quiet(app);
                }),
            ),
            // Visual mode
            (
                Some("<C-t>3Gve9<C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 5);
                    assert_eq!(stack(app), (vec![entry("tag", 2, 2)], 1));
                    quiet(app);
                }),
            ),
            (
                Some("<C-t>0ve2<C-]>"),
                Some(&|app| assert_eq!(line(app), 4)),
            ),
            // in a new window the count is its height
            (
                Some("<C-t>4<C-w><C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_eq!(helix_view::view!(app.editor).inner_height(), 4);
                }),
            ),
            (
                Some(":only<ret><C-t>5<C-w>]"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(app.editor.tree.views().count(), 2);
                    assert_eq!(helix_view::view!(app.editor).inner_height(), 5);
                }),
            ),
            (
                Some(":only<ret><C-t><C-w>5]"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(helix_view::view!(app.editor).inner_height(), 5);
                }),
            ),
            (
                Some(":only<ret><C-t><C-w><C-]>"),
                Some(&|app| {
                    assert_eq!(line(app), 3);
                    assert_eq!(app.editor.tree.views().count(), 2);
                }),
            ),
        ],
        false,
    )
    .await
}

/// The keys of the matches at the edges. Oracle probes (Neovim 0.11.5, a
/// `tags` file): with an empty stack `]t [t ]T [T` and `CTRL-T` are `E73`;
/// with one match `]t` and a count beyond it are `E427`, `[t` is `E425`,
/// `[T` and `]T` stay with no error.
#[tokio::test(flavor = "multi_thread")]
async fn tag_match_keys_at_the_edges() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    let empty = |app: &Application| {
        assert_eq!(status(app), "E73: Tag stack empty");
        assert_eq!(line(app), 0);
    };
    let only = |app: &Application| {
        assert_eq!(status(app), "E427: There is only one matching tag");
        assert_eq!(line(app), 2);
    };
    let first = |app: &Application| {
        assert_eq!(status(app), "E425: Cannot go before first matching tag");
        assert_eq!(line(app), 2);
    };
    let quiet = |app: &Application| {
        assert!(!status(app).starts_with('E'), "{}", status(app));
        assert_eq!(line(app), 2);
    };
    test_key_sequences(
        &mut app,
        vec![
            (Some("]t"), Some(&empty)),
            (Some("[t"), Some(&empty)),
            (Some("]T"), Some(&empty)),
            (Some("[T"), Some(&empty)),
            (Some("2]t"), Some(&empty)),
            (Some("<C-t>"), Some(&empty)),
            (Some("2<C-t>"), Some(&empty)),
            (Some(":pop<ret>"), Some(&empty)),
            // one match
            (Some("<C-]>"), Some(&|app| assert_eq!(line(app), 2))),
            (Some("]t"), Some(&only)),
            (Some("[t"), Some(&first)),
            (Some("2]t"), Some(&only)),
            (Some("2[t"), Some(&first)),
            (Some("2]T"), Some(&only)),
            (Some("2[T"), Some(&only)),
            (Some(":<esc>]T"), Some(&quiet)),
            (Some("[T"), Some(&quiet)),
        ],
        false,
    )
    .await
}

/// With no keyword at or after the cursor in its line there is nothing to
/// look up.
#[tokio::test(flavor = "multi_thread")]
async fn tag_keys_need_an_identifier() -> anyhow::Result<()> {
    let (_file, mut app) = scripted_text("\none\ntwo\ntag\nfour\ntype\nsix\n").await?;
    let check = |app: &Application| {
        assert_eq!(status(app), "E349: No identifier under cursor");
        assert_eq!(line(app), 0);
        assert_eq!(app.editor.tree.views().count(), 1);
    };
    let keys = [
        "<C-]>",
        "<C-w>]",
        "<C-w><C-]>",
        "g]",
        "g<C-]>",
        "<C-w>g]",
        "<C-w>g<C-]>",
    ];
    test_key_sequences(
        &mut app,
        keys.iter()
            .map(|&k| (Some(k), Some(&check as &dyn Fn(&Application))))
            .collect(),
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn hover_without_server() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    test_key_sequence(
        &mut app,
        Some("K"),
        Some(&|app| {
            assert_eq!(
                app.editor.get_status().unwrap().0,
                "No configured language server supports hover"
            );
        }),
        false,
    )
    .await
}

/// The closed folds of the current window: first and last line, from 0.
fn closed_folds(app: &Application) -> Vec<(usize, usize)> {
    let (view, doc) = current_ref!(app.editor);
    let shown = view.folds_shown(doc);
    doc.folds(view.id)
        .map(|folds| folds.closed(shown))
        .unwrap_or_default()
}

/// Where the cursor is and which folds are closed after `fold` made a
/// fold, `there` jumped to the tag of `one` (line 0), which is in line 2,
/// and `back` jumped back; `tag` says whether `foldopen` has the item
/// `tag`.
async fn after_tag_jump(
    fold: &str,
    there: &str,
    back: Option<&str>,
    tag: bool,
) -> anyhow::Result<(usize, Vec<(usize, usize)>)> {
    let (_file, mut app) = scripted().await?;
    if !tag {
        // the Oracle's value without `tag`
        let items = "block,hor,mark,percent,quickfix,search,undo";
        let value = helix_view::options::Value::String(items.into());
        assert!(app
            .editor
            .options
            .set(helix_view::options::Opt::Foldopen, value));
    }
    let found = std::cell::RefCell::new((0, Vec::new()));
    let check = |app: &Application| *found.borrow_mut() = (line(app), closed_folds(app));
    // the server answers after the key: `<Esc>` gives it the time
    let mut steps: Vec<(Option<&str>, Option<&dyn Fn(&Application)>)> =
        vec![(Some(fold), None), (Some(there), None)];
    match back {
        Some(back) => {
            steps.push((Some("<esc>"), Some(&|app| assert_eq!(line(app), 2))));
            steps.push((Some(back), Some(&check)));
        }
        None => steps.push((Some("<esc>"), Some(&check))),
    }
    test_key_sequences(&mut app, steps, false).await?;
    Ok(found.into_inner())
}

/// With `tag` in `foldopen` (the default) a jump to a tag and a jump back
/// open the closed folds the cursor comes into: `CTRL-]`, `CTRL-T`, `:tag`
/// and `:pop`. Without it the folds stay closed. As probed in the Oracle
/// with a tags file.
#[test]
fn tag_jumps_open_folds_as_foldopen_says() {
    for (fold, there, back, at, closed) in [
        (":2,4fold<ret>gg", "<C-]>", None, 2, (1, 3)),
        (":2,4fold<ret>gg", ":tag one<ret>", None, 2, (1, 3)),
        (":1,2fold<ret>", "<C-]>", Some("<C-t>"), 0, (0, 1)),
        (":1,2fold<ret>", "<C-]>", Some(":pop<ret>"), 0, (0, 1)),
    ] {
        for (tag, folds) in [(true, vec![]), (false, vec![closed])] {
            // an application has its runtime to itself: the answers of the
            // server do not reach a second one in the same runtime
            let found = std::thread::spawn(move || {
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(after_tag_jump(fold, there, back, tag))
            })
            .join()
            .unwrap()
            .unwrap();
            assert_eq!(found, (at, folds), "{fold}{there}{back:?}, tag: {tag}");
        }
    }
}

/// The keys of the language server that are functions in the Oracle
/// (`K`, `grn`, `gra`, `grt`, `CTRL-W d`; `:help lsp-defaults`) do with a
/// count what they do without one, and `]D` and `[D` take none. Each is
/// also shown at an edge: the last line, the place it would go to, a
/// question left with `<Esc>`.
#[tokio::test(flavor = "multi_thread")]
async fn language_server_keys_with_a_count_and_at_the_edges() -> anyhow::Result<()> {
    let (_file, mut app) = scripted().await?;
    let unchanged = |app: &Application| {
        assert_eq!(helix_view::doc!(app.editor).text().to_string(), TEXT);
    };
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("3K"),
                Some(&|app| visible(app, "Scripted hover at 0:0")),
            ),
            (
                Some("<esc>GK"),
                Some(&|app| visible(app, "Scripted hover at 5:0")),
            ),
            (
                Some("<esc>ggve3K"),
                Some(&|app| visible(app, "Scripted hover at 0:0")),
            ),
            (
                Some("<esc><esc>Gve3K"),
                Some(&|app| visible(app, "Scripted hover at 5:0")),
            ),
            (
                Some("<esc><esc>gg2grt"),
                Some(&|app| assert_eq!(line(app), 4)),
            ),
            // on the type itself
            (Some("grt"), Some(&|app| assert_eq!(line(app), 4))),
            (Some("gg2gra"), Some(&|app| visible(app, "Fix selection"))),
            (
                Some("<esc>"),
                Some(&|app| {
                    hidden(app, "Fix selection");
                    unchanged(app);
                }),
            ),
            (Some("Gve2gra"), Some(&|app| visible(app, "Fix selection"))),
            (
                Some("<esc>"),
                Some(&|app| {
                    hidden(app, "Fix selection");
                    unchanged(app);
                }),
            ),
            (Some("<esc>gg2grn"), Some(&|app| visible(app, "rename-to:"))),
            (
                Some("<esc>"),
                Some(&|app| {
                    hidden(app, "rename-to:");
                    unchanged(app);
                }),
            ),
            (Some("Ggrn"), Some(&|app| visible(app, "rename-to:six"))),
            (Some("<esc>"), Some(&unchanged)),
            // `]D` is the last one whatever the count
            (Some("gg2]D"), Some(&|app| assert_eq!(line(app), 5))),
            (Some("9[D"), Some(&|app| assert_eq!(line(app), 1))),
            (
                Some("3<C-w><C-d>"),
                Some(&|app| {
                    visible(app, "Diagnostics:");
                    visible(app, "1. diagnostic 1")
                }),
            ),
            // the last line has a diagnostic, the first has none
            (
                Some("<esc>G<C-w><C-d>"),
                Some(&|app| visible(app, "1. diagnostic 5")),
            ),
            (
                Some("<esc>gg3<C-w><C-d>"),
                Some(&|app| hidden(app, "Diagnostics:")),
            ),
            // Insert mode has no count; at the end of the last line
            (Some("GA<C-s>"), Some(&|app| visible(app, "tag(value)"))),
            (Some("<esc><esc>"), Some(&unchanged)),
        ],
        false,
    )
    .await
}

/// Without a language server its keys say so and change nothing.
#[tokio::test(flavor = "multi_thread")]
async fn language_server_keys_without_server() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne two\ntag\n")
        .build()?;
    let said = std::cell::RefCell::new(Vec::new());
    let record = |app: &Application| {
        assert_eq!(
            helix_view::doc!(app.editor).text().to_string(),
            "one two\ntag\n"
        );
        assert_eq!(line(app), 0);
        assert_eq!(app.editor.tree.views().count(), 1);
        said.borrow_mut().push(status(app).to_string());
    };
    let keys = [
        "K", "3K", "veK", "<esc>grn", "2grn", "gra", "vegra", "<esc>grt", "i<C-s>", "<esc>]d",
        "[d", "]D", "[D", "2]d",
    ];
    test_key_sequences(
        &mut app,
        keys.iter()
            .map(|&k| (Some(k), Some(&record as &dyn Fn(&Application))))
            .collect(),
        false,
    )
    .await?;
    let hover = "No configured language server supports hover";
    let rename = "No configured language server supports symbol renaming";
    let actions = "No configured language server supports code actions";
    assert_eq!(
        said.into_inner(),
        [
            hover,
            hover,
            hover,
            rename,
            rename,
            actions,
            actions,
            "No type definition found.",
            "No configured language server supports signature-help",
            NO_MORE_DIAGNOSTICS,
            NO_MORE_DIAGNOSTICS,
            NO_MORE_DIAGNOSTICS,
            NO_MORE_DIAGNOSTICS,
            NO_MORE_DIAGNOSTICS,
        ]
    );
    Ok(())
}
