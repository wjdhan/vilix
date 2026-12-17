//! Hand-written tests of family `visual-block` (ticket 15): blockwise Visual mode.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. A Golden records the
//! mode and the cursor but not what is highlighted, nor the statusline:
//! those are pinned here.

use super::*;

use helix_view::document::Mode;

/// The line of the screen that is the statusline of the only window.
fn statusline(app: &Application) -> String {
    let screen = app.screen();
    screen[screen.len() - 2].clone()
}

/// Types `keys`, lets the screen be drawn, and hands the application to
/// `check`.
async fn after_keys(buffer: &str, keys: &str, check: &dyn Fn(&Application)) -> anyhow::Result<()> {
    let mut app = AppBuilder::new().with_input_text(buffer).build()?;
    test_key_sequence(&mut app, Some(keys), Some(check), false).await
}

/// Types `keys` and compares the text and what is highlighted with
/// `expected`, where `#[|]#` is the range of the cursor and `#(|)#` are the
/// ranges of the other lines.
async fn highlights(buffer: &str, keys: &str, expected: &str) -> anyhow::Result<()> {
    let (text, selection) = helix_core::test::print(expected);
    after_keys(buffer, keys, &|app| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        assert_eq!(doc.text().to_string(), text, "after the keys {keys}");
        assert_eq!(doc.selection(view.id), &selection, "after the keys {keys}");
        assert_eq!(app.editor.mode(), Mode::VisualBlock);
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_statusline_names_blockwise_visual_mode() -> anyhow::Result<()> {
    after_keys("#[o|]#ne two\nthree\n", "<C-v>", &|app| {
        assert_eq!(app.editor.mode(), Mode::VisualBlock);
        assert!(statusline(app).contains(" V-BLOCK "), "{}", statusline(app));
    })
    .await?;
    // from the other Visual modes and back
    after_keys("#[o|]#ne two\nthree\n", "v<C-v>", &|app| {
        assert!(statusline(app).contains(" V-BLOCK "), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\nthree\n", "<C-v>V", &|app| {
        assert!(statusline(app).contains(" V-LINE "), "{}", statusline(app));
    })
    .await?;
    after_keys("#[o|]#ne two\nthree\n", "<C-v><C-v>", &|app| {
        assert_eq!(app.editor.mode(), Mode::Normal);
        assert!(statusline(app).contains(" NORMAL "), "{}", statusline(app));
    })
    .await
}

/// The block is highlighted as one range per line, and the range of the
/// cursor line ends at the cursor.
#[tokio::test(flavor = "multi_thread")]
async fn a_block_is_highlighted_line_by_line() -> anyhow::Result<()> {
    let buffer = "a#[b|]#cd\nefgh\nijkl\n";
    highlights(buffer, "<C-v>jl", "a#(bc|)#d\ne#[fg|]#h\nijkl\n").await?;
    // the cursor at the left edge
    highlights(buffer, "l<C-v>jh", "a#(bc|)#d\ne#[|fg]#h\nijkl\n").await?;
    // the other corners
    highlights(buffer, "<C-v>jlo", "a#[|bc]#d\ne#(fg|)#h\nijkl\n").await?;
    highlights(buffer, "<C-v>jlO", "a#(bc|)#d\ne#[|fg]#h\nijkl\n").await
}

/// A line that ends before the block has nothing highlighted; after `$`
/// every line is highlighted to its end.
#[tokio::test(flavor = "multi_thread")]
async fn a_block_follows_the_lines_it_crosses() -> anyhow::Result<()> {
    highlights(
        "ab#[c|]#d\ne\nfghi\n",
        "<C-v>jjl",
        "ab#(cd|)#\ne\nfg#[hi|]#\n",
    )
    .await?;
    highlights(
        "a#[b|]#cd\nef\nghijk\n",
        "<C-v>jj$",
        "a#(bcd|)#\ne#(f|)#\ng#[hijk\n|]#",
    )
    .await
}

/// A wide character or a tab the block touches is highlighted whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_block_highlights_the_characters_it_touches() -> anyhow::Result<()> {
    highlights(
        "a#[b|]#cd\n한글\n\tx\n",
        "<C-v>jj",
        "#(abcd|)#\n#(한글|)#\n#[\t|]#x\n",
    )
    .await?;
    highlights("#[a|]#bcd\n漢字\n", "<C-v>j", "#(ab|)#cd\n#[漢|]#字\n").await
}

/// The typed text shows on every line of the block once Insert mode is
/// left, and the whole is one undo step.
#[tokio::test(flavor = "multi_thread")]
async fn block_insert_is_one_change() -> anyhow::Result<()> {
    test((
        "a#[b|]#c\ndef\nghi\n",
        "<C-v>jjIxy<esc>",
        "a#[x|]#ybc\ndxyef\ngxyhi\n",
    ))
    .await?;
    test((
        "a#[b|]#c\ndef\nghi\n",
        "<C-v>jjIxy<esc>u",
        "a#[b|]#c\ndef\nghi\n",
    ))
    .await?;
    test((
        "a#[b|]#c\nd\nghi\n",
        "<C-v>jjAxy<esc>u",
        "ab#[c|]#\nd\nghi\n",
    ))
    .await
}

/// Blockwise `A` where the block cuts a wide character in its first line:
/// the Oracle puts the last byte of that character, which is no text, in
/// front of the appended text in the lines below. vilix puts U+FFFD there
/// (ticket 86, t86-01/A1).
///
/// The Conformance cases of `repeat/dot-block-append-cut.toml` do not
/// compare the byte columns behind it in its line (t86-01/A2). They are
/// pinned here: each is the column of the Golden plus two for the U+FFFD
/// before it in the line, three bytes for the Oracle's one. Lines are
/// counted from 0 here and from 1 in a Golden.
#[tokio::test(flavor = "multi_thread")]
async fn the_byte_that_is_no_text_is_the_replacement_character() -> anyhow::Result<()> {
    const BUFFER: &str = "#[a|]#bcdefghijklmnop\nabcdefghijklmnop\na\tbcdefghi\n\tabcdefghi\n한글한글한글한글\na한글한글한글한글\nab\n\t\n";
    let state = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        let text = doc.text().slice(..);
        let cursor = doc.selection(view.id).primary().cursor(text);
        let line = text.char_to_line(cursor);
        (
            text.line(6).to_string(),
            (line, text.char_to_byte(cursor) - text.line_to_byte(line)),
            doc.change_marks,
            doc.marks.get('.'),
            doc.marks.get('^'),
        )
    };
    // the Golden: cursor (6, 0), `[` (6, 7), `]` (7, 6), `.` (7, 0), `^` (6, 8)
    after_keys(BUFFER, "l<C-v>j3lAX<esc>5j0.", &|app| {
        assert_eq!(
            state(app),
            (
                "ab  \u{fffd}X\n".to_string(),
                (5, 0),
                [Some((5, 7)), Some((6, 8))],
                Some((6, 0)),
                Some((5, 8)),
            )
        );
    })
    .await?;
    // the Golden: cursor (7, 5), `[` (7, 5), `]` (7, 6), `.` (7, 5), `^` (7, 6)
    after_keys(BUFFER, "l<C-v>j3lAX<esc>5j0.j$i!<esc>", &|app| {
        assert_eq!(
            state(app),
            (
                "ab  \u{fffd}!X\n".to_string(),
                (6, 7),
                [Some((6, 7)), Some((6, 8))],
                Some((6, 7)),
                Some((6, 8)),
            )
        );
    })
    .await
}
