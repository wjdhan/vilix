//! Hand-written tests of family `lsp-lists` (ticket 30): language-server requests that fill the quickfix list.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.
//!
//! No Golden can hold a language server, so every entry of the family is
//! pinned here, on the scripted stand-in
//! (`tests/fixtures/language_server.rs`). What is expected was seen in the
//! Oracle with a language server of canned replies.

use super::files::{buffer, message, steps};
use super::*;
use helix_view::quickfix::{List, Which};

/// The text of `main.scripted`. The stand-in gives a document whose text
/// begins with `rich` diagnostics of every severity and symbols within
/// symbols, and answers the references and the implementations by the line
/// of the cursor: places in two files from line 3, one place from line 5,
/// none from line 6, two places from any other line.
const RICH: &str = "rich one\n  two\ntag\nfour\ntype\nsix\n";
const PLAIN: &str = "one\ntwo\ntag\nfour\ntype\nsix\n";

/// A directory of its own with `main.scripted`, `main.scripted.more` (a
/// file the stand-in has places in), `plain.scripted`, `sym.none.scripted`
/// (a document with no symbol) and `text.txt` (a file of no language
/// server), and the application editing its file `name`, once the
/// diagnostics of that file are there.
async fn editing(name: &str) -> anyhow::Result<(tempfile::TempDir, Application)> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("main.scripted"), RICH)?;
    std::fs::write(dir.path().join("main.scripted.more"), "alpha\nbeta\n")?;
    std::fs::write(dir.path().join("plain.scripted"), PLAIN)?;
    std::fs::write(dir.path().join("sym.none.scripted"), PLAIN)?;
    std::fs::write(dir.path().join("text.txt"), PLAIN)?;
    let mut app = AppBuilder::new()
        .with_scripted_server()
        .with_file(dir.path().join(name), None)
        .build()?;
    if name.ends_with(".scripted") {
        diagnosed(&mut app).await?;
    }
    Ok((dir, app))
}

/// Waits until the current buffer has diagnostics: its `didOpen` has
/// reached the stand-in.
async fn diagnosed(app: &mut Application) -> anyhow::Result<()> {
    let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut input = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while helix_view::doc!(app.editor).diagnostics().is_empty() {
            assert!(app.event_loop_until_idle(&mut input).await);
        }
    })
    .await?;
    Ok(())
}

/// The line and the byte column of the cursor, from 0.
fn cursor(app: &Application) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let pos = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(pos);
    (line, text.char_to_byte(pos) - text.line_to_byte(line))
}

fn shown(list: Option<&List>) -> Vec<String> {
    let Some(list) = list else {
        return Vec::new();
    };
    list.entries
        .iter()
        .map(|entry| {
            let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
            entry.shown(&name)
        })
        .collect()
}

/// The current quickfix list: its title, the number of its current entry
/// from 1, and its entries as the quickfix window lists them, the files by
/// their names only.
fn quickfix(app: &Application) -> (String, usize, Vec<String>) {
    match app.editor.quickfix.stack.list() {
        Some(list) => (list.title.clone(), list.current + 1, shown(Some(list))),
        None => (String::new(), 0, Vec::new()),
    }
}

/// How many quickfix lists there are, and the number of the current one
/// from 1.
fn quickfix_lists(app: &Application) -> (usize, usize) {
    let stack = &app.editor.quickfix.stack;
    let lists = stack.lists().len();
    (lists, if lists == 0 { 0 } else { stack.current() + 1 })
}

/// The location lists of the window `view`: how many there are, and the
/// current one as `quickfix` gives the quickfix list.
fn location_of(app: &Application, view: helix_view::ViewId) -> (usize, String, usize, Vec<String>) {
    let lists = app
        .editor
        .tree
        .get(view)
        .location
        .and_then(|number| app.editor.locations.get(&number));
    match lists.and_then(|lists| Some((lists.stack.lists().len(), lists.stack.list()?))) {
        Some((lists, list)) => (
            lists,
            list.title.clone(),
            list.current + 1,
            shown(Some(list)),
        ),
        None => (0, String::new(), 0, Vec::new()),
    }
}

fn location(app: &Application) -> (usize, String, usize, Vec<String>) {
    location_of(app, app.editor.tree.focus)
}

/// Which lists the current window shows, if it is a window of lists.
fn list_window(app: &Application) -> Option<Which> {
    app.editor.list_window(app.editor.tree.focus)
}

fn windows(app: &Application) -> usize {
    app.editor.tree.traverse().count()
}

/// The lines of the current buffer, which is that of a window of lists,
/// the files by their names only.
fn lines(app: &Application) -> Vec<String> {
    let doc = helix_view::doc!(app.editor);
    doc.text()
        .lines()
        .map(|line| line.to_string().trim_end_matches('\n').to_string())
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (file, rest) = line.split_once('|').unwrap_or(("", &line));
            let name = file.rsplit('/').next().unwrap_or(file);
            format!("{name}|{rest}")
        })
        .collect()
}

fn visible(app: &Application, needle: &str) {
    let screen = app.screen().join("\n");
    assert!(screen.contains(needle), "missing {needle:?} in:\n{screen}");
}

const UNSUPPORTED: &str =
    "is not supported by any of the servers registered for the current buffer";

/// `grr`: the references become a new quickfix list, `References`, also
/// when there is one only; the quickfix window is opened and gets the
/// cursor, and no entry is gone to.
#[tokio::test(flavor = "multi_thread")]
async fn references_fill_the_quickfix_list() -> anyhow::Result<()> {
    let (_dir, mut app) = editing("main.scripted").await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("grr"),
                Some(&|app| {
                    assert_eq!(
                        quickfix(app),
                        (
                            "References".into(),
                            1,
                            vec![
                                "main.scripted|2 col 1-2| two".into(),
                                "main.scripted|4 col 1-2| four".into()
                            ]
                        )
                    );
                    // the cursor is in the quickfix window, in its first line
                    assert_eq!(list_window(app), Some(Which::Quickfix));
                    assert_eq!(windows(app), 2);
                    assert_eq!(cursor(app), (0, 0));
                    assert_eq!(
                        lines(app),
                        [
                            "main.scripted|2 col 1-2| two",
                            "main.scripted|4 col 1-2| four"
                        ]
                    );
                }),
            ),
            // the cursor of the window of the file did not move
            (
                Some("<C-w>p"),
                Some(&|app| {
                    assert_eq!(list_window(app), None);
                    assert_eq!(cursor(app), (0, 0));
                }),
            ),
            // the first entry is the current one: `]q` goes to the second
            (
                Some("]q"),
                Some(&|app| {
                    assert_eq!(list_window(app), None);
                    assert_eq!(cursor(app), (3, 0));
                    assert_eq!(quickfix(app).1, 2);
                    assert_eq!(message(app), "(2 of 2): four");
                }),
            ),
            (
                Some("[q"),
                Some(&|app| {
                    assert_eq!(cursor(app), (1, 0));
                    assert_eq!(quickfix(app).1, 1);
                }),
            ),
            (
                Some("[q"),
                Some(&|app| {
                    assert_eq!(cursor(app), (1, 0));
                    assert_eq!(message(app), "E553: No more items");
                }),
            ),
            // with the quickfix window open: a list more, and the cursor
            // goes to the window. A count changes nothing.
            (
                Some("3grr"),
                Some(&|app| {
                    assert_eq!(quickfix_lists(app), (2, 2));
                    assert_eq!(quickfix(app).1, 1);
                    assert_eq!(list_window(app), Some(Which::Quickfix));
                    assert_eq!(windows(app), 2);
                    assert_eq!(cursor(app), (0, 0));
                }),
            ),
            // `<CR>` in the quickfix window goes to the entry of its line
            (
                Some("j<ret>"),
                Some(&|app| {
                    assert_eq!(list_window(app), None);
                    assert_eq!(cursor(app), (3, 0));
                    assert_eq!(quickfix(app).1, 2);
                }),
            ),
            // one reference is a list of one entry as well
            (
                Some(":cclose<ret>5Ggrr"),
                Some(&|app| {
                    assert_eq!(quickfix_lists(app), (3, 3));
                    assert_eq!(
                        quickfix(app),
                        (
                            "References".into(),
                            1,
                            vec!["main.scripted|6 col 1-2| six".into()]
                        )
                    );
                    assert_eq!(list_window(app), Some(Which::Quickfix));
                }),
            ),
            (
                Some("<ret>"),
                Some(&|app| {
                    assert_eq!(list_window(app), None);
                    assert_eq!(cursor(app), (5, 0));
                }),
            ),
            // no reference: no list is made, and the cursor stays
            (
                Some("grr"),
                Some(&|app| {
                    assert_eq!(message(app), "No references found");
                    assert_eq!(quickfix_lists(app), (3, 3));
                    assert_eq!(list_window(app), None);
                    assert_eq!(cursor(app), (5, 0));
                }),
            ),
            // the places are in the order of their files, lines and
            // columns, whatever order the server gave them in
            (
                Some("3Ggrr"),
                Some(&|app| {
                    assert_eq!(
                        quickfix(app).2,
                        [
                            "main.scripted|2 col 1-2| two",
                            "main.scripted|2 col 3-6| two",
                            "main.scripted|4 col 1-2| four",
                            "main.scripted.more|1 col 1-2| alpha",
                            "main.scripted.more|2 col 1-4| beta",
                        ]
                    );
                    assert_eq!(quickfix_lists(app), (4, 4));
                }),
            ),
            (
                Some("<C-w>p2]q"),
                Some(&|app| {
                    assert_eq!(cursor(app), (3, 0));
                    assert_eq!(quickfix(app).1, 3);
                }),
            ),
            // the entries of another file open it
            (
                Some("]q"),
                Some(&|app| {
                    assert_eq!(buffer(app).0, "main.scripted.more");
                    assert_eq!(cursor(app), (0, 0));
                    assert_eq!(message(app), "(4 of 5): alpha");
                }),
            ),
            (
                Some("]q"),
                Some(&|app| {
                    assert_eq!(cursor(app), (1, 0));
                    assert_eq!(quickfix(app).1, 5);
                }),
            ),
            (
                Some("]q"),
                Some(&|app| {
                    assert_eq!(cursor(app), (1, 0));
                    assert_eq!(message(app), "E553: No more items");
                }),
            ),
            (
                Some("[<C-q>"),
                Some(&|app| {
                    assert_eq!(buffer(app).0, "main.scripted");
                    assert_eq!(quickfix(app).1, 3);
                }),
            ),
            // the lists before are still there
            (
                Some(":colder 3<ret>"),
                Some(&|app| {
                    assert_eq!(quickfix_lists(app), (4, 1));
                    assert_eq!(quickfix(app).2.len(), 2);
                }),
            ),
        ],
        false,
    )
    .await
}

/// `grr`, `gri` and `gO` in a buffer no language server answers for say
/// what the Oracle says, and make no list.
#[tokio::test(flavor = "multi_thread")]
async fn the_lists_need_a_language_server() -> anyhow::Result<()> {
    let (_dir, mut app) = editing("text.txt").await?;
    let nothing = |app: &Application, method: &str| {
        assert_eq!(message(app), format!("method {method} {UNSUPPORTED}"));
        assert_eq!(quickfix_lists(app), (0, 0));
        assert_eq!(location(app).0, 0);
        assert_eq!(windows(app), 1);
        assert_eq!(cursor(app), (0, 0));
    };
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("grr"),
                Some(&|app| nothing(app, "textDocument/references")),
            ),
            (
                Some("gri"),
                Some(&|app| nothing(app, "textDocument/implementation")),
            ),
            (
                Some("gO"),
                Some(&|app| nothing(app, "textDocument/documentSymbol")),
            ),
            // no diagnostics: the list is made, and no window is opened
            (
                Some(":diagnostics<ret>"),
                Some(&|app| {
                    assert_eq!(quickfix(app), ("Diagnostics".into(), 1, vec![]));
                    assert_eq!(windows(app), 1);
                }),
            ),
        ],
        false,
    )
    .await
}

/// `gri`: several implementations become a new quickfix list, `LSP
/// locations`, as the references do; an only one is gone to, as the Oracle
/// goes to it, and no list is made.
#[tokio::test(flavor = "multi_thread")]
async fn implementations_fill_the_quickfix_list_or_are_gone_to() -> anyhow::Result<()> {
    let (_dir, mut app) = editing("main.scripted").await?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("gri"),
                Some(&|app| {
                    assert_eq!(
                        quickfix(app),
                        (
                            "LSP locations".into(),
                            1,
                            vec![
                                "main.scripted|2 col 1-2| two".into(),
                                "main.scripted|4 col 1-2| four".into()
                            ]
                        )
                    );
                    assert_eq!(list_window(app), Some(Which::Quickfix));
                    assert_eq!(windows(app), 2);
                    assert_eq!(cursor(app), (0, 0));
                }),
            ),
            (
                Some("<C-w>p]q"),
                Some(&|app| {
                    assert_eq!(list_window(app), None);
                    assert_eq!(cursor(app), (3, 0));
                }),
            ),
            (Some("[q"), Some(&|app| assert_eq!(cursor(app), (1, 0)))),
            // places in two files, with a count that changes nothing
            (
                Some(":cclose<ret>3G2gri"),
                Some(&|app| {
                    assert_eq!(quickfix_lists(app), (2, 2));
                    assert_eq!(
                        quickfix(app).2,
                        [
                            "main.scripted|2 col 1-2| two",
                            "main.scripted|2 col 3-6| two",
                            "main.scripted|4 col 1-2| four",
                            "main.scripted.more|1 col 1-2| alpha",
                            "main.scripted.more|2 col 1-4| beta",
                        ]
                    );
                    assert_eq!(list_window(app), Some(Which::Quickfix));
                }),
            ),
            (
                Some("<C-w>p]Q"),
                Some(&|app| {
                    assert_eq!(buffer(app).0, "main.scripted.more");
                    assert_eq!(cursor(app), (1, 0));
                }),
            ),
            // an only implementation is gone to: no list, no window
            (
                Some("[Q:cclose<ret>5Gllgri"),
                Some(&|app| {
                    assert_eq!(buffer(app).0, "main.scripted");
                    assert_eq!(cursor(app), (5, 0));
                    assert_eq!(quickfix_lists(app), (2, 2));
                    assert_eq!(windows(app), 1);
                }),
            ),
            // it is a jump, and the tag stack has where it was from
            (Some("<C-o>"), Some(&|app| assert_eq!(cursor(app), (4, 2)))),
            (
                Some("gri:tags<ret>"),
                Some(&|app| {
                    assert_eq!(cursor(app), (5, 0));
                    visible(app, "type 5");
                }),
            ),
            (Some("<C-t>"), Some(&|app| assert_eq!(cursor(app), (4, 2)))),
            // no implementation
            (
                Some("Ggri"),
                Some(&|app| {
                    assert_eq!(message(app), "No locations found");
                    assert_eq!(quickfix_lists(app), (2, 2));
                    assert_eq!(windows(app), 1);
                    assert_eq!(cursor(app), (5, 2));
                }),
            ),
        ],
        false,
    )
    .await
}

/// `gO`: the symbols of the buffer become a new location list of the
/// window, `Symbols in {file}`, in the order the server gave them; the
/// window of the location lists is opened and gets the cursor.
#[tokio::test(flavor = "multi_thread")]
async fn document_symbols_fill_the_location_list() -> anyhow::Result<()> {
    let (dir, mut app) = editing("main.scripted").await?;
    let file = app.editor.tree.focus;
    let title = format!(
        "Symbols in {}",
        helix_stdx::path::get_relative_path(dir.path().canonicalize()?.join("main.scripted"))
            .to_string_lossy()
    );
    let symbols = [
        "main.scripted|1 col 6-9| [Class] outer",
        "main.scripted|2 col 3-6| [Method] inner",
        "main.scripted|3 col 1-4| [Function] tag",
    ];
    steps(
        &mut app,
        dir.path(),
        &[
            ("gO", &|app, _| {
                let (lists, list_title, current, entries) = location_of(app, file);
                assert_eq!((lists, current), (1, 1));
                assert_eq!(list_title, title);
                assert_eq!(entries, symbols);
                // the quickfix list is not touched
                assert_eq!(quickfix_lists(app), (0, 0));
                // the cursor is in the window of the location lists
                assert!(matches!(list_window(app), Some(Which::Location(_))));
                assert_eq!(windows(app), 2);
                assert_eq!(cursor(app), (0, 0));
                assert_eq!(lines(app), symbols);
            }),
            // `<CR>` goes to the symbol of the line, at its name
            ("<ret>", &|app, _| {
                assert_eq!(app.editor.tree.focus, file);
                assert_eq!(cursor(app), (0, 5));
            }),
            ("]l", &|app, _| {
                assert_eq!(cursor(app), (1, 2));
                assert_eq!(message(app), "(2 of 3): [Method] inner");
            }),
            ("2[l", &|app, _| assert_eq!(cursor(app), (0, 5))),
            ("]L", &|app, _| assert_eq!(cursor(app), (2, 0))),
            ("]l", &|app, _| {
                assert_eq!(cursor(app), (2, 0));
                assert_eq!(message(app), "E553: No more items");
            }),
            // again, with a count that changes nothing: a list more
            ("2gO", &|app, _| {
                let (lists, _, current, entries) = location_of(app, file);
                assert_eq!((lists, current), (2, 1));
                assert_eq!(entries, symbols);
                assert!(matches!(list_window(app), Some(Which::Location(_))));
                assert_eq!(windows(app), 2);
            }),
            (":lclose<ret>", &|app, _| {
                assert_eq!(app.editor.tree.focus, file);
                assert_eq!(windows(app), 1);
            }),
            // a document of one symbol
            (":e {d}/plain.scripted<ret>gO", &|app, _| {
                let (lists, _, current, entries) = location_of(app, file);
                assert_eq!((lists, current), (3, 1));
                assert_eq!(entries, ["plain.scripted|3 col 1-4| [Function] tag"]);
                assert!(matches!(list_window(app), Some(Which::Location(_))));
            }),
            ("<ret>", &|app, _| {
                assert_eq!(buffer(app).0, "plain.scripted");
                assert_eq!(cursor(app), (2, 0));
            }),
            // a document with no symbol: no list is made
            (":lclose<ret>:e {d}/sym.none.scripted<ret>gO", &|app, _| {
                assert_eq!(message(app), "No document symbols found");
                assert_eq!(location_of(app, file).0, 3);
                assert_eq!(windows(app), 1);
                assert_eq!(buffer(app).0, "sym.none.scripted");
            }),
        ],
        false,
    )
    .await
}

/// What `:diagnostics` lists of `main.scripted`.
const DIAGNOSTICS: [&str; 5] = [
    "main.scripted|2 col 1-2 info| info 1",
    "main.scripted|2 col 3-6 note| hint 1 more",
    "main.scripted|3 col 2 error| plain 2",
    "main.scripted|4-5 col 2-3 warning| warning 3",
    "main.scripted|6 col 1-3 error| error 5",
];

/// `:diagnostics`: the diagnostics of the workspace become the quickfix
/// list `Diagnostics`, in the order of their buffers, lines and columns,
/// and the quickfix window is opened; severities as arguments leave only
/// the diagnostics of those. The list is made anew in its place.
#[tokio::test(flavor = "multi_thread")]
async fn diagnostics_fill_the_quickfix_list() -> anyhow::Result<()> {
    let (dir, mut app) = editing("main.scripted").await?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":diagnostics<ret>", &|app, _| {
                assert_eq!(
                    quickfix(app),
                    (
                        "Diagnostics".into(),
                        1,
                        DIAGNOSTICS.map(String::from).to_vec()
                    )
                );
                // the quickfix window is opened and gets the cursor
                assert_eq!(list_window(app), Some(Which::Quickfix));
                assert_eq!(windows(app), 2);
                assert_eq!(cursor(app), (0, 0));
                assert_eq!(lines(app), DIAGNOSTICS);
            }),
            // `]q` and `[q` step through them
            ("]q", &|app, _| {
                assert_eq!(list_window(app), None);
                assert_eq!(cursor(app), (1, 2));
                assert_eq!(message(app), "(2 of 5) note: hint 1 more");
            }),
            ("2]q", &|app, _| {
                assert_eq!(cursor(app), (3, 1));
                assert_eq!(message(app), "(4 of 5) warning: warning 3");
            }),
            ("]q", &|app, _| assert_eq!(cursor(app), (5, 0))),
            ("]q", &|app, _| {
                assert_eq!(cursor(app), (5, 0));
                assert_eq!(message(app), "E553: No more items");
            }),
            ("3[q", &|app, _| {
                assert_eq!(cursor(app), (1, 2));
                assert_eq!(quickfix(app).1, 2);
            }),
            ("[q", &|app, _| assert_eq!(cursor(app), (1, 0))),
            ("[q", &|app, _| {
                assert_eq!(cursor(app), (1, 0));
                assert_eq!(message(app), "E553: No more items");
            }),
            // one severity: the list is made anew in its place, and the
            // open window does not get the cursor
            ("]q:diagnostics error<ret>", &|app, _| {
                assert_eq!(quickfix_lists(app), (1, 1));
                assert_eq!(
                    quickfix(app),
                    (
                        "Diagnostics".into(),
                        1,
                        vec![DIAGNOSTICS[2].into(), DIAGNOSTICS[4].into()]
                    )
                );
                assert_eq!(list_window(app), None);
                assert_eq!(windows(app), 2);
                assert_eq!(cursor(app), (1, 2));
            }),
            ("]q", &|app, _| assert_eq!(cursor(app), (5, 0))),
            // the current entry stays the current one if it is still there
            (":diagnostics<ret>", &|app, _| {
                assert_eq!(quickfix(app).1, 5);
                assert_eq!(quickfix(app).2, DIAGNOSTICS);
            }),
            // several severities, by any of their names
            (":diagnostics WARN hint<ret>", &|app, _| {
                assert_eq!(
                    quickfix(app),
                    (
                        "Diagnostics".into(),
                        1,
                        vec![DIAGNOSTICS[1].into(), DIAGNOSTICS[3].into()]
                    )
                );
            }),
            (":diagnostics warning<ret>", &|app, _| {
                assert_eq!(quickfix(app).2, [DIAGNOSTICS[3]]);
            }),
            (":diagnostics information<ret>", &|app, _| {
                assert_eq!(quickfix(app).2, [DIAGNOSTICS[0]]);
            }),
            // a severity that is none
            (":diagnostics loud<ret>", &|app, _| {
                assert_eq!(message(app), "E475: Invalid argument: loud");
                assert_eq!(quickfix(app).2, [DIAGNOSTICS[0]]);
            }),
            // the list keeps its place among the lists, and becomes the
            // current one
            (":vimgrep /tag/ %<ret>:diagnostics info<ret>", &|app, _| {
                assert_eq!(quickfix_lists(app), (2, 1));
                assert_eq!(quickfix(app).2, [DIAGNOSTICS[0]]);
            }),
            (":cnewer<ret>", &|app, _| {
                assert_eq!(quickfix(app).2, ["main.scripted|3 col 1-4| tag"]);
            }),
        ],
        false,
    )
    .await
}

/// Item 6 of ticket 99. What `:cc` says for an entry with a kind is what
/// the Oracle says (Neovim 0.11.5, a list set with the kinds `I`, `N`, `E`
/// and `W` and read with `execute('cc {N}')`): `(2 of 14) warning: warn`,
/// `(4 of 14) info: info`, `(5 of 14) note: note`, `(8 of 14) error:
/// errnonr`; the kind stands between the place and the colon.
#[tokio::test(flavor = "multi_thread")]
async fn cc_says_the_kind_of_an_entry() -> anyhow::Result<()> {
    let (dir, mut app) = editing("main.scripted").await?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":diagnostics<ret>:cc 1<ret>", &|app, _| {
                assert_eq!(message(app), "(1 of 5) info: info 1");
            }),
            (":cc 2<ret>", &|app, _| {
                assert_eq!(message(app), "(2 of 5) note: hint 1 more");
            }),
            (":cc 3<ret>", &|app, _| {
                assert_eq!(message(app), "(3 of 5) error: plain 2");
            }),
            (":cc 4<ret>", &|app, _| {
                assert_eq!(message(app), "(4 of 5) warning: warning 3");
            }),
            (":cc<ret>", &|app, _| {
                assert_eq!(message(app), "(4 of 5) warning: warning 3");
            }),
            (":cfirst<ret>", &|app, _| {
                assert_eq!(message(app), "(1 of 5) info: info 1");
            }),
            (":clast<ret>", &|app, _| {
                assert_eq!(message(app), "(5 of 5) error: error 5");
            }),
            // an entry with no kind
            (":vimgrep /tag/ %<ret>", &|app, _| {
                assert_eq!(message(app), "(1 of 1): tag");
            }),
        ],
        false,
    )
    .await
}

/// `:diagnostics` lists the diagnostics of the workspace: those of every
/// buffer, in the order of the buffers.
#[tokio::test(flavor = "multi_thread")]
async fn the_diagnostics_are_those_of_the_workspace() -> anyhow::Result<()> {
    let (dir, mut app) = editing("main.scripted").await?;
    // a second buffer, which no window shows
    app.editor.open(
        &dir.path().canonicalize()?.join("plain.scripted"),
        helix_view::editor::Action::Load,
    )?;
    {
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut input = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while app.editor.diagnostics.len() < 2 {
                assert!(app.event_loop_until_idle(&mut input).await);
            }
        })
        .await?;
    }
    let plain = [
        "plain.scripted|2 col 1-3 error| diagnostic 1",
        "plain.scripted|4 col 1-3 error| diagnostic 3",
        "plain.scripted|6 col 1-3 error| diagnostic 5",
    ];
    let all: Vec<&str> = DIAGNOSTICS.iter().chain(&plain).copied().collect();
    steps(
        &mut app,
        dir.path(),
        &[
            (":diagnostics<ret>", &|app, _| {
                assert_eq!(quickfix_lists(app), (1, 1));
                assert_eq!(quickfix(app).2, all);
                assert_eq!(list_window(app), Some(Which::Quickfix));
                assert_eq!(windows(app), 2);
                assert_eq!(lines(app), all);
            }),
            ("G<ret>", &|app, _| {
                assert_eq!(buffer(app).0, "plain.scripted");
                assert_eq!(cursor(app), (5, 0));
                assert_eq!(message(app), "(8 of 8) error: diagnostic 5");
            }),
            ("[<C-q>", &|app, _| {
                assert_eq!(buffer(app).0, "main.scripted");
                assert_eq!(cursor(app), (5, 0));
                assert_eq!(quickfix(app).1, 5);
            }),
            ("2]q", &|app, _| {
                assert_eq!(buffer(app).0, "plain.scripted");
                assert_eq!(cursor(app), (3, 0));
            }),
            // the severities are of the whole workspace too
            (":diagnostics error<ret>", &|app, _| {
                let errors: Vec<&str> = [DIAGNOSTICS[2], DIAGNOSTICS[4]]
                    .iter()
                    .chain(&plain)
                    .copied()
                    .collect();
                assert_eq!(quickfix(app).2, errors);
                // the entry the cursor was gone to is still the current one
                assert_eq!(quickfix(app).1, 4);
            }),
            (":diagnostics hint<ret>", &|app, _| {
                assert_eq!(quickfix(app).2, [DIAGNOSTICS[1]]);
                assert_eq!(windows(app), 2);
            }),
        ],
        false,
    )
    .await
}

/// With no diagnostic of the severity asked for the list is empty and the
/// quickfix window is closed.
#[tokio::test(flavor = "multi_thread")]
async fn no_diagnostics_close_the_quickfix_window() -> anyhow::Result<()> {
    let (dir, mut app) = editing("plain.scripted").await?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":diagnostics<ret>", &|app, _| {
                assert_eq!(quickfix(app).2.len(), 3);
                assert_eq!(list_window(app), Some(Which::Quickfix));
                assert_eq!(windows(app), 2);
            }),
            (":diagnostics hint<ret>", &|app, _| {
                assert_eq!(quickfix(app), ("Diagnostics".into(), 1, vec![]));
                assert_eq!(quickfix_lists(app), (1, 1));
                assert_eq!(windows(app), 1);
                assert_eq!(buffer(app).0, "plain.scripted");
            }),
            ("]q", &|app, _| assert_eq!(message(app), "E42: No Errors")),
            // it stays closed while there is none
            (":diagnostics hint info<ret>", &|app, _| {
                assert_eq!(windows(app), 1);
            }),
            (":diagnostics error<ret>", &|app, _| {
                assert_eq!(quickfix(app).2.len(), 3);
                assert_eq!(list_window(app), Some(Which::Quickfix));
            }),
        ],
        false,
    )
    .await
}

/// The pickers of Helix for the same data stay Ex commands, which the
/// Leader menu runs: they list what the lists list, and fill no list.
#[tokio::test(flavor = "multi_thread")]
async fn the_pickers_of_the_same_data_stay_ex_commands() -> anyhow::Result<()> {
    let (dir, mut app) = editing("main.scripted").await?;
    let closed = |app: &Application| {
        assert_eq!(quickfix_lists(app), (0, 0));
        assert_eq!(location(app).0, 0);
        assert_eq!(windows(app), 1);
        assert_eq!(cursor(app), (0, 0));
    };
    steps(
        &mut app,
        dir.path(),
        &[
            (":goto-reference<ret>", &|app, _| {
                visible(app, "main.scripted:2");
                visible(app, "main.scripted:4");
            }),
            ("<esc>", &|app, _| closed(app)),
            (":goto-implementation<ret>", &|app, _| {
                visible(app, "main.scripted:4")
            }),
            ("<esc>", &|app, _| closed(app)),
            (":symbol-picker<ret>", &|app, _| visible(app, "inner")),
            ("<esc>", &|app, _| closed(app)),
            (":diagnostics-picker<ret>", &|app, _| {
                visible(app, "warning 3")
            }),
            ("<esc>", &|app, _| closed(app)),
            (":workspace-diagnostics-picker<ret>", &|app, _| {
                visible(app, "error 5")
            }),
            ("<esc>", &|app, _| closed(app)),
        ],
        false,
    )
    .await
}
