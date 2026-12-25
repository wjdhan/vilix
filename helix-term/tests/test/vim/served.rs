//! What a language server gives while text is typed and formatted: the
//! items of its completion menu with their edits, the placeholders of a
//! snippet, and the formatting of the targets of a range session.
//!
//! The server is the stand-in of the application tests. A document whose
//! text begins with `snip` is offered `zeta_edit` (it replaces the line up
//! to the cursor with `REPLACED.zeta` and adds the line `ADDED` above the
//! document), `zeta_snip` (the snippet `call(${1:first}, ${2:second})$0`)
//! and `zeta_plain`.

use super::misc::Session;
use super::*;
use helix_view::document::Mode;

const TEXT: &str = "snip\n\nend\n";

/// What a run of keys left.
struct Left {
    text: String,
    mode: Mode,
    screen: String,
    /// Whether the menu of the language server is there.
    menu: bool,
    /// Line and column of the cursor, from 0.
    cursor: (usize, usize),
}

/// What a step of [`served`] waits for after its keys.
#[derive(Clone, Copy, PartialEq)]
enum Wait {
    Nothing,
    /// The menu of the language server.
    Menu,
}

/// Types the runs of `keys` in a document of `text` that the stand-in
/// serves, and tells what each left. With `automatic` the menu comes by
/// itself, as it does by default.
///
/// Each call has its own runtime: what the menu is shown by goes to the
/// first application of a runtime only.
fn served(text: &str, automatic: bool, keys: &[(&str, Wait)]) -> anyhow::Result<Vec<Left>> {
    let mut config = test_config();
    config.editor.auto_completion = automatic;
    // Outside a snippet these tests expect a literal tab.
    config.editor.options.expandtab = false;
    served_with(config, text, keys)
}

/// [`served`] by an editor with the configuration `config`.
fn served_with(config: Config, text: &str, keys: &[(&str, Wait)]) -> anyhow::Result<Vec<Left>> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let builder = AppBuilder::new().with_config(config);
            let (_file, app) = super::lsp::scripted_with(builder, ".scripted", text).await?;
            let mut session = Session::of(app).await?;
            let patience = std::time::Duration::from_secs(10);
            let mut left = Vec::new();
            for &(keys, wait) in keys {
                session.keys(keys).await?;
                if wait == Wait::Menu {
                    tokio::time::timeout(patience, async {
                        while session.app.editor.last_completion.is_none() {
                            session.settle().await;
                        }
                    })
                    .await?;
                }
                let (view, doc) = helix_view::current_ref!(session.app.editor);
                let text = doc.text();
                let cursor = doc.selection(view.id).primary().cursor(text.slice(..));
                let line = text.char_to_line(cursor);
                left.push(Left {
                    text: text.to_string(),
                    mode: session.app.editor.mode(),
                    screen: session.app.screen().join("\n"),
                    menu: session.app.editor.last_completion.is_some(),
                    cursor: (line, cursor - text.line_to_char(line)),
                });
            }
            session.end().await?;
            Ok(left)
        })
}

/// `CTRL-X CTRL-U` opens the menu of the language server where it does not
/// come by itself. Its items are the server's: one replaces the range the
/// server names and edits another place, where `CTRL-X CTRL-O` completes
/// the keyword with words only. The documentation of the selected item is
/// shown; `CTRL-E` puts back what was typed and `CTRL-Y` accepts.
#[test]
fn ctrl_x_ctrl_u_opens_the_menu_of_the_language_server() -> anyhow::Result<()> {
    use Wait::*;
    let left = served(
        TEXT,
        false,
        &[
            ("jSze", Nothing),
            ("<C-x><C-u>", Menu),
            ("<C-n>", Nothing),
            ("<C-e>", Nothing),
            ("<C-x><C-u>", Menu),
            ("<C-n>", Nothing),
            ("<C-y>", Nothing),
            ("!<esc>", Nothing),
            ("u", Nothing),
        ],
    )?;
    // nothing comes by itself
    assert!(!left[0].menu);
    assert_eq!(left[0].text, "snip\nze\nend\n");
    // the menu lists what the server offers and selects nothing
    assert!(left[1].menu);
    for label in ["zeta_edit", "zeta_snip", "zeta_plain"] {
        assert!(left[1].screen.contains(label), "{}", left[1].screen);
    }
    assert_eq!(left[1].text, "snip\nze\nend\n");
    // the selected item is in the text, with what the server says of it;
    // the edit it makes elsewhere waits until it is accepted
    assert_eq!(left[2].text, "snip\nREPLACED.zeta\nend\n");
    assert!(left[2].screen.contains("DOC-EDIT replaces the line"));
    // rejected: the text is what was typed
    assert!(!left[3].menu);
    assert_eq!(
        (left[3].text.as_str(), left[3].mode),
        ("snip\nze\nend\n", Mode::Insert)
    );
    // accepted: the text stays, and typing goes on behind it
    assert!(!left[6].menu);
    assert_eq!(left[7].text, "ADDED\nsnip\nREPLACED.zeta!\nend\n");
    assert_eq!(left[7].mode, Mode::Normal);
    // the insert is one undo step
    assert_eq!(left[8].text, TEXT);
    Ok(())
}

/// With no language server `CTRL-X CTRL-U` says what the Oracle says with
/// no function to complete with (Neovim 0.11.5, `nvim --clean`) and puts
/// nothing in the text; the key after it is a key of Insert mode.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_x_ctrl_u_needs_a_language_server() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne\n").await?;
    session.keys("A ze<C-x><C-u>").await?;
    let screen = session.app.screen().join("\n");
    assert!(
        screen.contains("E764: Option 'completefunc' is not set"),
        "{screen}"
    );
    session.keys("x<esc>").await?;
    assert_eq!(
        helix_view::doc!(session.app.editor).text().to_string(),
        "one zex\n"
    );
    session.end().await
}

/// The placeholders of an accepted snippet: the first is selected, and a
/// character typed there takes its place. `<Tab>` goes to the next one and
/// `<S-Tab>` back, to a placeholder as it was left: text typed there stays
/// and is added to. After the last one the snippet is over and `<Tab>` is
/// the key it is.
#[test]
fn tab_goes_through_the_placeholders_of_a_snippet() -> anyhow::Result<()> {
    use Wait::*;
    let left = served(
        TEXT,
        false,
        &[
            ("jSze<C-x><C-u>", Menu),
            ("<C-p>", Nothing),
            ("<C-y>", Nothing),
            ("<tab>", Nothing),
            ("<S-tab>", Nothing),
            ("A", Nothing),
            ("<tab>B", Nothing),
            ("<S-tab>C", Nothing),
            ("<tab><tab>", Nothing),
            ("D<tab>E<esc>", Nothing),
            ("u", Nothing),
        ],
    )?;
    let snippet = "snip\ncall(first, second)\nend\n";
    // the last item of the menu is the snippet
    assert_eq!(left[1].text, snippet);
    assert!(left[1].screen.contains("DOC-SNIP has placeholders"));
    // accepted: the cursor is on the end of the first placeholder
    assert_eq!((left[2].mode, left[2].cursor), (Mode::Insert, (1, 9)));
    // the second placeholder, with no tab in the text, and the first again
    assert_eq!((left[3].text.as_str(), left[3].cursor), (snippet, (1, 17)));
    assert_eq!((left[4].text.as_str(), left[4].cursor), (snippet, (1, 9)));
    assert_eq!(left[5].text, "snip\ncall(A, second)\nend\n");
    assert_eq!(left[6].text, "snip\ncall(A, B)\nend\n");
    assert_eq!(left[7].text, "snip\ncall(AC, B)\nend\n");
    // the second, then the end of the snippet
    assert_eq!(left[8].text, "snip\ncall(AC, B)\nend\n");
    assert_eq!(left[8].cursor, (1, 11));
    // the snippet is over: a tab is a tab
    assert_eq!(left[9].text, "snip\ncall(AC, B)D\tE\nend\n");
    assert_eq!(left[9].mode, Mode::Normal);
    assert_eq!(left[10].text, TEXT);
    Ok(())
}

/// With no snippet `<Tab>` and `<S-Tab>` are the keys they are, also while
/// the menu is there.
#[test]
fn tab_is_a_tab_with_no_snippet() -> anyhow::Result<()> {
    use Wait::*;
    let left = served(
        TEXT,
        false,
        &[
            ("jSze<C-x><C-u>", Menu),
            ("<tab>x", Nothing),
            (" ze<C-x><C-u>", Menu),
            ("<C-n><C-n>", Nothing),
            ("<tab>y<S-tab>z<esc>", Nothing),
        ],
    )?;
    assert_eq!(left[1].text, "snip\nze\tx\nend\n");
    // the plain word that was selected stays, and the tab follows it;
    // `<S-Tab>` puts nothing in the text
    assert_eq!(left[4].text, "snip\nze\tx zeta_plain\tyz\nend\n");
    Ok(())
}

// ---------------------------------------------------------------------------
// The `format` operation of a range session
// ---------------------------------------------------------------------------

/// The stand-in formats a range by the line it starts on: lines 0 and 1
/// get `<start-end>` in place of the range, line 2 has nothing to change,
/// the answer for line 3 edits line 0, line 4 is refused and line 5 is
/// never answered.
const FORMATTED: &str = "snip one two\nalpha beta\nnull\noutside\nerror\nlate\n";

/// The session, and the file it edits for as long as it is held.
async fn formatting() -> anyhow::Result<(tempfile::NamedTempFile, Session)> {
    let (file, app) = super::lsp::scripted_text(FORMATTED).await?;
    Ok((file, Session::of(app).await?))
}

fn buffer(session: &Session) -> String {
    helix_view::doc!(session.app.editor).text().to_string()
}

fn shown(session: &Session, text: &str) -> bool {
    session.app.screen().join("\n").contains(text)
}

/// Each target is sent as its own range and only the targets change: one
/// Apply, one undo step. Typing the name of the operation asks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn range_format_asks_for_each_target_and_changes_only_those() -> anyhow::Result<()> {
    let (_file, mut s) = formatting().await?;
    s.keys(":ranges<ret>mone|beta<ret>oformat").await?;
    assert!(shown(&s, "Ranges 1/2 forward"), "{:?}", s.app.screen());
    assert!(shown(&s, "format asks the language server"));
    assert_eq!(buffer(&s), FORMATTED);
    s.keys("<ret>").await?;
    let formatted = "snip <5-8> two\nalpha <6-10>\nnull\noutside\nerror\nlate\n";
    assert_eq!(buffer(&s), formatted);
    assert_eq!(s.app.editor.mode(), Mode::Normal);
    assert!(!shown(&s, "Ranges "));
    let (view, doc) = helix_view::current_ref!(s.app.editor);
    let cursor = doc
        .selection(view.id)
        .primary()
        .cursor(doc.text().slice(..));
    assert_eq!(cursor, 5);
    s.keys("u").await?;
    assert_eq!(buffer(&s), FORMATTED);
    s.keys("<C-r>").await?;
    assert_eq!(buffer(&s), formatted);
    s.end().await
}

/// A target the server has nothing to change in is left as it is, and
/// with nothing to change at all the session ends with no undo step.
#[tokio::test(flavor = "multi_thread")]
async fn range_format_with_nothing_to_change() -> anyhow::Result<()> {
    let (_file, mut s) = formatting().await?;
    s.keys(":ranges<ret>mtwo|null<ret>oformat<ret>").await?;
    assert_eq!(
        buffer(&s),
        "snip one <9-12>\nalpha beta\nnull\noutside\nerror\nlate\n"
    );
    s.keys("u").await?;
    assert_eq!(buffer(&s), FORMATTED);
    s.keys(":ranges<ret>mnull<ret>oformat<ret>").await?;
    assert!(
        shown(&s, "Targets are formatted already"),
        "{:?}",
        s.app.screen()
    );
    assert!(!shown(&s, "Ranges "));
    assert_eq!(buffer(&s), FORMATTED);
    // nothing was changed: the undo step before is the one undone
    s.keys("u").await?;
    assert_eq!(buffer(&s), FORMATTED);
    s.end().await
}

/// An answer that edits text outside its target, a refusal and no answer
/// in time each change nothing, also in the targets that were answered
/// well; the session stays for another operation.
#[tokio::test(flavor = "multi_thread")]
async fn range_format_fails_as_a_whole() -> anyhow::Result<()> {
    for (pattern, message) in [
        (
            "one|outside",
            "Target 2: the language server edits text outside it",
        ),
        ("one|error", "Target 2: formatting failed"),
        (
            "one|late",
            "Range format expired: the language server did not answer",
        ),
    ] {
        let (_file, mut s) = formatting().await?;
        s.keys(&format!(":ranges<ret>m{pattern}<ret>oformat<ret>"))
            .await?;
        assert!(shown(&s, message), "{:?}", s.app.screen());
        assert!(shown(&s, "Ranges 1/2 forward"));
        assert_eq!(buffer(&s), FORMATTED);
        s.keys("<esc>rZ<ret>").await?;
        assert_ne!(buffer(&s), FORMATTED);
        s.keys("u").await?;
        assert_eq!(buffer(&s), FORMATTED);
        s.end().await?;
    }
    Ok(())
}

/// With no server that formats ranges the operation says so, and a
/// register that is executed asks no server.
#[tokio::test(flavor = "multi_thread")]
async fn range_format_needs_a_provider_and_is_not_replayed() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at cat\n").await?;
    s.keys(":ranges<ret>mcat<ret>oformat<ret>").await?;
    assert!(
        shown(&s, "No language server of this buffer formats ranges"),
        "{:?}",
        s.app.screen()
    );
    assert_eq!(buffer(&s), "cat cat\n");
    s.keys("<esc><esc>").await?;
    s.end().await?;

    let (_file, mut s) = formatting().await?;
    s.keys("qa:ranges<ret>mone<ret>oformat<ret>q").await?;
    assert_eq!(
        buffer(&s),
        "snip <5-8> two\nalpha beta\nnull\noutside\nerror\nlate\n"
    );
    s.keys("u@a").await?;
    assert!(
        shown(
            &s,
            "Range format is not replayed: it asks the language server"
        ),
        "{:?}",
        s.app.screen()
    );
    assert_eq!(buffer(&s), FORMATTED);
    s.end().await
}

/// A snippet lasts while the cursor stays in it, through Normal mode too:
/// `<Tab>` in a later insert still goes to its next placeholder. It is over
/// once the cursor is put outside it, and `<Tab>` is a tab then.
#[test]
fn the_snippet_ends_where_the_cursor_leaves_it() -> anyhow::Result<()> {
    use Wait::*;
    let accepted = [("jSze<C-x><C-u>", Menu), ("<C-p><C-y>", Nothing)];
    let inside = [accepted[0], accepted[1], ("<esc>i<tab>X<esc>", Nothing)];
    let left = served(TEXT, false, &inside)?;
    assert_eq!(left[2].text, "snip\ncall(first, X)\nend\n");
    let outside = [
        accepted[0],
        accepted[1],
        ("<esc>A<tab>x<esc>", Nothing),
        ("0i<tab>y<esc>", Nothing),
    ];
    let left = served(TEXT, false, &outside)?;
    assert_eq!(left[2].text, "snip\ncall(first, second)\tx\nend\n");
    assert_eq!(left[3].text, "snip\n\tycall(first, second)\tx\nend\n");
    Ok(())
}

/// The keys `CTRL-X` lists name the menu where a language server is there.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_x_lists_the_menu_of_the_language_server() -> anyhow::Result<()> {
    // the signature the stand-in gives everywhere would be shown instead
    let mut config = test_config();
    config.editor.lsp.auto_signature_help = false;
    let builder = AppBuilder::new().with_config(config);
    let (_file, app) = super::lsp::scripted_with(builder, ".scripted", TEXT).await?;
    let mut s = Session::of(app).await?;
    s.keys("A<C-x>").await?;
    assert!(
        shown(&s, "Language server menu"),
        "{}",
        s.app.screen().join("\n")
    );
    s.keys("<C-z><esc>").await?;
    s.end().await?;
    let mut s = Session::new("#[o|]#ne\n").await?;
    s.keys("A<C-x>").await?;
    assert!(shown(&s, "File names"));
    assert!(!shown(&s, "Language server menu"));
    s.keys("<C-z><esc>").await?;
    s.end().await
}

/// With auto-pairs and `smart-tab` on, a snippet is what it is with them
/// off: its own brackets get no closer, since nobody typed them, and
/// `<Tab>` goes to its next placeholder and not behind a syntax node. An
/// opener typed on a placeholder takes its place and brings its closer.
#[test]
fn a_snippet_keeps_its_brackets_and_its_tab() -> anyhow::Result<()> {
    use Wait::*;
    let mut config = test_config();
    config.editor.auto_completion = false;
    config.editor.auto_pairs = helix_core::syntax::config::AutoPairConfig::Enable(true);
    config.editor.smart_tab = Some(helix_view::editor::SmartTabConfig {
        enable: true,
        supersede_menu: false,
    });
    let left = served_with(
        config,
        TEXT,
        &[
            ("jSze<C-x><C-u>", Menu),
            ("<C-p>", Nothing),
            ("<C-y>", Nothing),
            ("(", Nothing),
            ("A)", Nothing),
            ("<tab>B", Nothing),
            ("<tab>", Nothing),
            ("!<esc>", Nothing),
        ],
    )?;
    assert_eq!(left[2].text, "snip\ncall(first, second)\nend\n");
    assert_eq!(left[3].text, "snip\ncall((), second)\nend\n");
    assert_eq!(left[4].text, "snip\ncall((A), second)\nend\n");
    assert_eq!(left[5].text, "snip\ncall((A), B)\nend\n");
    assert_eq!(left[7].text, "snip\ncall((A), B)!\nend\n");
    Ok(())
}
