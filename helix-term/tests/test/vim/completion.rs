//! Hand-written tests of family `completion` (ticket 31): Insert-mode completion.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Here is what a Golden
//! cannot hold. The Golden generator feeds the Oracle all the keys of a case
//! at once, and the Oracle gives up the search for matches when a key waits
//! to be read: it then has no popup menu, and `CTRL-P` after `CTRL-N` finds
//! nothing behind what was typed. The expectations here are what the Oracle
//! (Neovim 0.11.5, `nvim --clean`) does when it has read each key before the
//! next one is typed, as it does for a person.

use super::misc::Session;
use super::*;

const FO: &str = "foo foobar fox\nbar food\n#[x|]#\nfootball fo\n";
const AL: &str = "alpha alpine also\nbeta alto\n#[x|]#\nalbatross alb\n";

#[tokio::test(flavor = "multi_thread")]
async fn include_and_command_completion_use_clean_local_sources() -> anyhow::Result<()> {
    assert_eq!(
        line("alphabet\n#[a|]#l\n", "A<C-x><C-i>").await?,
        "alphabet"
    );
    assert_eq!(
        line("unused\n#[s|]#ubstitu\n", "A<C-x><C-v>").await?,
        "substitute"
    );
    Ok(())
}

/// The line the cursor is in after `keys` are typed in `buffer`.
async fn line(buffer: &str, keys: &str) -> anyhow::Result<String> {
    let mut session = Session::new(buffer).await?;
    session.keys(keys).await?;
    let (view, doc) = helix_view::current_ref!(session.app.editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.line(text.char_to_line(cursor)).to_string();
    session.keys("<esc>").await?;
    session.end().await?;
    Ok(line.trim_end_matches('\n').to_string())
}

/// The line the cursor is in, the register `.` and the mark `.` after
/// `keys` are typed in `buffer`.
async fn repeated(buffer: &str, keys: &str) -> anyhow::Result<(String, String, (usize, usize))> {
    let mut session = Session::new(buffer).await?;
    session.keys(keys).await?;
    let editor = &session.app.editor;
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);
    let cursor = doc.selection(view.id).primary().cursor(text);
    let line = text.line(text.char_to_line(cursor)).to_string();
    let register = editor.registers.first('.', editor).unwrap_or_default();
    let found = (
        line.trim_end_matches('\n').to_string(),
        register.to_string(),
        doc.marks.get('.').unwrap_or_default(),
    );
    session.end().await?;
    Ok(found)
}

/// Where `<BS>` took characters of the typed keyword away while a
/// completion went on, the register `.` holds the keyword as it was typed,
/// a `<BS>` for each of its characters that went, and what came after: the
/// dot command types that. Characters of a match that `<BS>` took away are
/// not in it. The values are the Oracle's, each key read before the next;
/// it holds the key as a key code, vilix as its name.
#[tokio::test(flavor = "multi_thread")]
async fn the_register_of_the_last_insert_holds_the_backspaces_over_the_keyword(
) -> anyhow::Result<()> {
    let found = |line: &str, register: &str, mark| (line.to_string(), register.to_string(), mark);
    for (keys, line, register, mark) in [
        // `<BS>` over the match only
        ("Sal<C-p><backspace><esc>", "alt", "alt", (2, 2)),
        ("Sal<C-p><backspace><backspace><esc>", "al", "al", (2, 2)),
        (
            "Sal<C-n><backspace>x<esc>",
            "albatrosx",
            "albatrosx",
            (2, 8),
        ),
        // into the keyword
        (
            "Sal<C-p><backspace><backspace><backspace><esc>",
            "a",
            "al<BS>",
            (2, 0),
        ),
        ("Sal<C-n><C-p><backspace><esc>", "a", "al<BS>", (2, 0)),
        (
            "Sal<C-n><C-p><backspace>lbatross<esc>",
            "albatross",
            "al<BS>lbatross",
            (2, 8),
        ),
        (
            "Sal<C-n><C-p><backspace>lbatross<esc>j.",
            "albatross",
            "al<BS>lbatross",
            (3, 1),
        ),
        (
            "Sal<C-n><backspace><backspace><backspace><backspace><backspace><backspace>\
             <backspace><backspace>lbatross<esc>",
            "albatross",
            "al<BS>lbatross",
            (2, 8),
        ),
        (
            "Sal<C-n><backspace><backspace><backspace><backspace><backspace><backspace>\
             <backspace><backspace>lbatross<esc>j.",
            "albatross",
            "al<BS>lbatross",
            (3, 1),
        ),
        (
            "Sal<C-n><backspace><backspace><backspace><backspace><backspace><backspace>\
             <backspace><backspace><esc>",
            "a",
            "al<BS>",
            (2, 0),
        ),
        // and over all of it
        (
            "Sal<C-n><backspace><backspace><backspace><backspace><backspace><backspace>\
             <backspace><backspace><backspace><esc>",
            "",
            "al<BS><BS>",
            (2, 0),
        ),
        (
            "Sal<C-n><C-p><backspace><backspace>x<esc>j.",
            "x",
            "al<BS><BS>x",
            (3, 0),
        ),
        // a match that is put in after the keyword went is all there is
        (
            "Sal<C-p><backspace><backspace><C-n><esc>",
            "alpha",
            "alpha",
            (2, 4),
        ),
        (
            "Sal<C-p><backspace><backspace><C-n><esc>j.",
            "alpha",
            "alpha",
            (3, 0),
        ),
    ] {
        assert_eq!(
            repeated(AL, keys).await?,
            found(line, register, mark),
            "{keys}"
        );
    }
    Ok(())
}

/// A completion begun with `CTRL-P`, after `<BS>` took the text back to the
/// keyword the matches were found for or made it shorter: where `CTRL-P`
/// and `CTRL-N` go from there. The values are the Oracle's, each key read
/// before the next.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_p_goes_on_from_the_match_backspace_left_selected() -> anyhow::Result<()> {
    let back = "<backspace><backspace><backspace>";
    for (keys, wanted) in [
        ("<C-p>", "food"),
        ("<C-p><C-p>", "foo"),
        ("<C-p><C-p><C-p>", "foobar"),
        ("<C-p><C-p><C-p><C-p>", "foo"),
        ("<C-p><C-p><C-p><C-p><C-p>", "food"),
        ("<C-n>", "foobar"),
        ("<C-n><C-n>", "foo"),
        ("<C-n><C-n><C-n>", "food"),
        ("<C-n><C-n><C-n><C-n>", "foo"),
        ("<C-y>", "foo"),
        ("<down><C-y>", "foobar"),
        ("<up><C-y>", "food"),
        // shorter than the keyword: looked for again
        ("<backspace><C-p>", "foobar"),
        ("<backspace><C-p><C-p>", "foo"),
        ("<backspace><C-n>", "food"),
    ] {
        let keys = format!("Sfoo<C-p>{back}{keys}");
        assert_eq!(line(FG, &keys).await?, wanted, "{keys}");
    }
    for (keys, wanted) in [
        ("Sfo<C-p><backspace><backspace><backspace><C-p>", "foo"),
        (
            "Sfo<C-p><backspace><backspace><backspace><C-p><C-p>",
            "food",
        ),
        ("Sfo<C-p><backspace><backspace><backspace><C-n>", "foo"),
        ("Sf<C-p><backspace><backspace><C-p>", "foob"),
        ("Sf<C-p><backspace><backspace><C-p><C-p>", "foobar"),
        // begun with `CTRL-N`
        ("Sfoo<C-n><backspace><backspace><backspace><C-p>", "foobar"),
        (
            "Sfoo<C-n><backspace><backspace><backspace><C-p><C-p>",
            "foo",
        ),
        ("Sfoo<C-n><backspace><backspace><backspace><C-n>", "fan"),
        (
            "Sfoo<C-n><backspace><backspace><backspace><backspace><C-p>",
            "foobar",
        ),
        (
            "Sfoo<C-n><backspace><backspace><backspace><backspace><C-n>",
            "fan",
        ),
    ] {
        assert_eq!(line(FG, keys).await?, wanted, "{keys}");
    }
    Ok(())
}

/// With each key consumed before the next, the completion stays active and
/// the change mark stays at the end of `al`. The queued Oracle marks column 1.
#[tokio::test(flavor = "multi_thread")]
async fn backspacing_a_replace_completion_to_its_keyword_keeps_the_interactive_mark(
) -> anyhow::Result<()> {
    use helix_view::editor::ReplaceMode;
    for (enter, mode) in [
        ("R", ReplaceMode::Replace),
        ("gR", ReplaceMode::Virtual),
        ("2R", ReplaceMode::Replace),
    ] {
        let mut session =
            Session::new("alpha alpine also\n#[0|]#123456789abcdef\nalbatross alb\n").await?;
        session.keys(enter).await?;
        for key in ["a", "l", "<C-p>", "<backspace>", "<backspace>"] {
            session.keys(key).await?;
        }
        let editor = &session.app.editor;
        let (view, doc) = helix_view::current_ref!(editor);
        let text = doc.text().slice(..);
        assert_eq!(
            text.to_string(),
            "alpha alpine also\nal23456789abcdef\nalbatross alb\n"
        );
        assert_eq!(
            doc.selection(view.id).primary().cursor(text),
            text.line_to_char(1) + 2
        );
        assert_eq!(doc.marks.get('.'), Some((1, 2)));
        assert_eq!(editor.replace_mode(), Some(mode));
        assert_eq!(
            editor.autoinfo.as_ref().map(|i| i.title.as_ref()),
            Some("Completion")
        );
        session.keys("<esc>").await?;
        session.end().await?;
    }
    Ok(())
}

/// Whole-line, continued and Replace-mode completions put the whole match
/// in the text. A letter typed immediately afterwards ends completion;
/// after narrowing or a selection-only key it can narrow again instead.
/// Expectations were recorded with one Oracle input consumed at a time.
#[tokio::test(flavor = "multi_thread")]
async fn typing_after_a_whole_or_narrowed_match() -> anyhow::Result<()> {
    let lines = "alpha alpine also\nalpha beta\n#[x|]#\nalbatross alb\nalto end\n";
    let words = "one two three four\n#[x|]#\none two five six\n";
    let replace = "alpha alpine also\n#[0|]#123456789abcdef\nalbatross alb\n";
    for (buffer, keys, wanted) in [
        (lines, "Sal<C-x><C-l>z<C-e>", "alpha betazl"),
        (lines, "Sal<C-x><C-l><up>p<C-e>", "alpha betap"),
        (lines, "Sal<C-x><C-l><up>p<C-y>", "alpha alpine also"),
        (lines, "Sal<C-x><C-l><up><C-l>", "alpha betan"),
        (words, "Son<C-x><C-n><C-x><C-n>z<C-e>", "one twozf"),
        (words, "Son<C-x><C-n><C-x><C-n><backspace>w<C-e>", "one tww"),
        (words, "Son<C-x><C-n><C-x><C-n><backspace><C-l>", "one two"),
        (
            words,
            "Son<C-x><C-n><C-x><C-n><backspace>w<C-y>",
            "one two ",
        ),
        (
            replace,
            "Ral<C-n>x<backspace><backspace>",
            "albatros89abcdef",
        ),
        (replace, "Ral<C-n><C-y><backspace>", "albatros89abcdef"),
        (replace, "Ral<C-n><backspace><C-n>", "albatros89abcdef"),
        (replace, "Ral<C-n><down>x<C-y>", "albh456789abcdef"),
    ] {
        assert_eq!(line(buffer, keys).await?, wanted, "{keys}");
    }
    Ok(())
}

const ABOVE: &str = "alpha alpine also\nbeta alto and more text\n#[x|]#\nalbatross alb\n";

/// Typed characters left no match: `CTRL-Y` puts the match in the text that
/// was selected before, if one was, and then copies the character above
/// the cursor, as it does with no completion; `CTRL-E` leaves the text as
/// it is. The values are the Oracle's, each key read before the next.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_y_with_no_match_left_accepts_the_match_selected_before() -> anyhow::Result<()> {
    for (keys, wanted) in [
        ("Sal<C-n><backspace>z", "albatrosz"),
        ("Sal<C-n><backspace>z<C-y>", "albatross "),
        ("Sal<C-n><backspace>z<C-y><C-y>", "albatross a"),
        ("Sal<C-n><backspace>zz<C-y>", "albatross "),
        ("Sal<C-n><backspace>z<C-y>x", "albatross x"),
        ("Sal<C-n><backspace><backspace>z<C-y>", "albatross "),
        ("Sal<C-n><C-n><backspace>z<C-y>", "albatross "),
        ("Sal<C-n><C-n><C-n><backspace><backspace>z<C-y>", "alphaa"),
        ("Sal<C-p><backspace>z<C-y>", "alto "),
        ("Sal<C-x><C-n><backspace>z<C-y>", "albatross "),
        // a match selected and not put in the text
        ("Sal<C-n><down>z<C-y>", "alba"),
        // none selected
        ("Sal<C-n><up>z<C-y>", "albatrossza"),
        ("Sal<C-n><C-p>z<C-y>", "alza"),
        // the other keys
        ("Sal<C-n><backspace>z<C-e>", "albatrosz"),
        ("Sal<C-n><backspace>z<C-n>", "albatrosz"),
        ("Sal<C-n><backspace>z<C-p>", "albatrosz"),
        ("Sal<C-n><backspace>z<C-l>", "albatrosz"),
        ("Sal<C-n><backspace>zq", "albatroszq"),
        ("Sal<C-n><backspace>z<space>", "albatrosz "),
        ("Sal<C-n><backspace>z<backspace>", "albatros"),
        ("Sal<C-n><backspace>z<backspace><C-y>", "albatross"),
    ] {
        assert_eq!(line(ABOVE, keys).await?, wanted, "{keys}");
    }
    // what the dot command repeats: the match, and the character copied
    let (text, register, _) = repeated(ABOVE, "Sal<C-n><backspace>z<C-y><esc>j.").await?;
    assert_eq!(
        (text.as_str(), register.as_str()),
        ("albatross ", "albatross\x16 ")
    );
    Ok(())
}

/// After `<Down>`, `<Up>`, `<PageDown>` or `<PageUp>` selected a match,
/// which is not put in the text, a key that ends the completion leaves the
/// keyword as it was typed in what the dot command and the register `.`
/// repeat, whatever match the text holds. A key of the completion after
/// it makes the text what is repeated again. The values are the Oracle's,
/// each key read before the next: the third and fourth line, the register
/// `.` and the mark `.`.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_match_is_only_selected_the_typed_keyword_is_repeated() -> anyhow::Result<()> {
    for (keys, third, fourth, register, mark) in [
        ("Sal<C-n><down><esc>j.", "albatross", "al", "al", (3, 0)),
        ("Sal<C-n><up><esc>j.", "albatross", "al", "al", (3, 0)),
        (
            "Sal<C-n><down><down><esc>j.",
            "albatross",
            "al",
            "al",
            (3, 0),
        ),
        ("Sal<C-n><pagedown><esc>j.", "albatross", "al", "al", (3, 0)),
        ("Sal<C-n><pageup><esc>j.", "albatross", "al", "al", (3, 0)),
        (
            "Sal<C-n><down><C-l>!<esc>j.",
            "albatross!",
            "al!",
            "al!",
            (3, 0),
        ),
        ("Sal<C-n><down>!<esc>j.", "albatross!", "al!", "al!", (3, 0)),
        (
            "Sal<C-n><down><space>x<esc>j.",
            "albatross x",
            "al x",
            "al x",
            (3, 0),
        ),
        ("Sal<C-n><up>!<esc>j.", "albatross!", "al!", "al!", (3, 0)),
        (
            "Sal<C-n><down><C-l><esc>j.",
            "albatross",
            "al",
            "al",
            (3, 0),
        ),
        (
            "Sal<C-n><up><C-l>!<esc>j.",
            "albatross!",
            "al!",
            "al!",
            (3, 0),
        ),
        ("Sal<C-n><down><up><esc>j.", "albatross", "al", "al", (3, 0)),
        ("Sal<C-n><C-n><down><esc>j.", "alb", "al", "al", (3, 0)),
        ("Sal<C-p><up><esc>j.", "alto", "al", "al", (3, 0)),
        ("Sal<C-p><down><esc>j.", "alto", "al", "al", (3, 0)),
        (
            "Sal<C-x><C-n><down><esc>j.",
            "albatross",
            "al",
            "al",
            (3, 0),
        ),
        (
            "Sal<C-n><down><esc>",
            "albatross",
            "albatross alb",
            "al",
            (2, 8),
        ),
        // a key of the completion after it: the text is what is repeated
        ("Sal<C-n><down><C-y><esc>j.", "alb", "alb", "alb", (3, 0)),
        (
            "Sal<C-n><down><ret>x<esc>",
            "albx",
            "albatross alb",
            "albx",
            (2, 3),
        ),
        ("Sal<C-n><down><C-e><esc>j.", "al", "al", "al", (3, 0)),
        (
            "Sal<C-n><down><C-n><esc>j.",
            "alpha",
            "alpha",
            "alpha",
            (3, 0),
        ),
        (
            "Sal<C-n><down><C-p><esc>j.",
            "albatross",
            "albatross",
            "albatross",
            (3, 0),
        ),
        (
            "Sal<C-n><down><C-n>!<esc>j.",
            "alpha!",
            "alpha!",
            "alpha!",
            (3, 0),
        ),
        (
            "Sal<C-n><down><backspace><esc>j.",
            "albatros",
            "albatros",
            "albatros",
            (3, 0),
        ),
        (
            "Sal<C-n><down><backspace>x<esc>j.",
            "albatrosx",
            "albatrosx",
            "albatrosx",
            (3, 0),
        ),
        (
            "Sal<C-n><backspace><down>!<esc>j.",
            "albatros!",
            "albatros!",
            "albatros!",
            (3, 0),
        ),
        (
            "Sal<C-n><down>p<esc>j.",
            "albatrossp",
            "albatrossp",
            "albatrossp",
            (3, 0),
        ),
        (
            "Sal<C-n><up>p<esc>j.",
            "albatrossp",
            "albatrossp",
            "albatrossp",
            (3, 0),
        ),
    ] {
        let mut session = Session::new(AL).await?;
        session.keys(keys).await?;
        let editor = &session.app.editor;
        let (_, doc) = helix_view::current_ref!(editor);
        let text = doc.text().slice(..);
        let line = |index: usize| text.line(index).to_string().trim_end().to_string();
        let found = (
            line(2),
            line(3),
            editor
                .registers
                .first('.', editor)
                .unwrap_or_default()
                .to_string(),
            doc.marks.get('.').unwrap_or_default(),
        );
        session.end().await?;
        let wanted = (
            third.to_string(),
            fourth.to_string(),
            register.to_string(),
            mark,
        );
        assert_eq!(found, wanted, "{keys}");
    }
    Ok(())
}

/// `CTRL-N` and `CTRL-P` go through one list of matches, whichever of them
/// began: after the last match comes what was typed, then the first match.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_n_and_ctrl_p_go_both_ways_through_the_matches() -> anyhow::Result<()> {
    // football fo foo foobar fox food
    assert_eq!(line(FO, "Sfo<C-n><C-p>").await?, "fo");
    assert_eq!(line(FO, "Sfo<C-n><C-p><C-p>").await?, "food");
    assert_eq!(line(FO, "Sfo<C-n><C-p><C-p><C-p>").await?, "fox");
    assert_eq!(line(FO, "Sfo<C-n><C-n><C-p>").await?, "football");
    assert_eq!(line(FO, "Sfo<C-p><C-n>").await?, "fo");
    assert_eq!(line(FO, "Sfo<C-p><C-n><C-n>").await?, "football");
    // all the way round
    assert_eq!(
        line(FO, "Sfo<C-n><C-n><C-n><C-n><C-n><C-n><C-n><C-n>").await?,
        "football"
    );
    // one match
    assert_eq!(line(FO, "Sfoob<C-n><C-n><C-n>").await?, "foobar");
    Ok(())
}

/// `CTRL-Y` accepts the match `CTRL-P` went to, and what was typed when
/// that is what is selected.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_y_accepts_after_ctrl_p() -> anyhow::Result<()> {
    assert_eq!(line(FO, "Sfo<C-p><C-y>x").await?, "foodx");
    assert_eq!(line(FO, "Sfo<C-n><C-p><C-y>x").await?, "fox");
    // the dot command repeats the text of the match
    test((
        "foo foobar fox\nbar food\n#[x|]#\nfootball fo\n",
        "Sfo<C-p><C-y>!<esc>j.",
        "foo foobar fox\nbar food\nfood!\nfood#[!|]#\n",
    ))
    .await?;
    Ok(())
}

/// `<Up>` and `<Down>` select a match of the popup menu and leave the text
/// as it is; `CTRL-Y` and `<CR>` put the selected match in the text, `CTRL-E`
/// puts back what was typed, `CTRL-N` and `CTRL-P` go on from it.
#[tokio::test(flavor = "multi_thread")]
async fn up_and_down_select_without_inserting() -> anyhow::Result<()> {
    // albatross alb alpha alpine also alto
    assert_eq!(line(AL, "Sal<C-n><down>").await?, "albatross");
    assert_eq!(line(AL, "Sal<C-n><down><C-y>").await?, "alb");
    assert_eq!(line(AL, "Sal<C-n><down><down><C-y>").await?, "alpha");
    assert_eq!(line(AL, "Sal<C-n><up><C-y>").await?, "al");
    assert_eq!(line(AL, "Sal<C-n><up><up><C-y>").await?, "alto");
    assert_eq!(line(AL, "Sal<C-n><down><C-e>").await?, "al");
    // after the last match comes what was typed, then the first match
    assert_eq!(
        line(AL, "Sal<C-n><down><down><down><down><down><down><C-y>").await?,
        "al"
    );
    assert_eq!(
        line(
            AL,
            "Sal<C-n><down><down><down><down><down><down><down><C-y>"
        )
        .await?,
        "albatross"
    );
    assert_eq!(line(AL, "Sal<C-n><down><C-n>").await?, "alpha");
    assert_eq!(line(AL, "Sal<C-n><down><C-p>").await?, "albatross");
    assert_eq!(line(AL, "Sal<C-n><down><down><C-p>").await?, "alb");
    assert_eq!(line(AL, "Sal<C-n><up><C-n>").await?, "albatross");
    assert_eq!(line(AL, "Sal<C-n><up><C-p>").await?, "alto");
    // `<CR>` puts in the selected match and breaks no line
    assert_eq!(line(AL, "Sal<C-n><down><ret>z").await?, "albz");
    assert_eq!(line(AL, "Sal<C-n><up><ret>z").await?, "alz");
    // after `CTRL-N` the match is in the text: `<CR>` breaks the line
    assert_eq!(line(AL, "Sal<C-n><ret>z").await?, "z");
    // another key ends the completion with the text as it is
    assert_eq!(
        line(AL, ":set noet<ret>Sal<C-n><down><tab>").await?,
        "albatross\t"
    );
    // with one match there is no popup menu: the keys move the cursor
    assert_eq!(line(AL, "Salbat<C-n><down>").await?, "albatross alb");
    assert_eq!(line(AL, "Salbat<C-n><up>").await?, "beta alto");
    Ok(())
}

/// `<PageUp>` and `<PageDown>` select a match several entries on, two less
/// than the popup menu shows, and stop at the ends of the list; from an end
/// they go to the other end.
#[tokio::test(flavor = "multi_thread")]
async fn page_keys_select_several_entries_on() -> anyhow::Result<()> {
    assert_eq!(line(AL, "Sal<C-n><pagedown><C-y>").await?, "also");
    assert_eq!(line(AL, "Sal<C-n><pagedown><pagedown><C-y>").await?, "alto");
    assert_eq!(line(AL, "Sal<C-n><C-n><pagedown><C-y>").await?, "alto");
    assert_eq!(line(AL, "Sal<C-n><C-n><C-n><pagedown><C-y>").await?, "alto");
    assert_eq!(line(AL, "Sal<C-n><C-p><pagedown><C-y>").await?, "alpine");
    assert_eq!(line(AL, "Sal<C-n><pageup><C-y>").await?, "al");
    assert_eq!(line(AL, "Sal<C-n><pageup><pageup><C-y>").await?, "alto");
    assert_eq!(line(AL, "Sal<C-n><C-n><C-n><pageup><C-y>").await?, "al");
    assert_eq!(line(AL, "Sal<C-n><C-p><pageup><C-y>").await?, "alto");
    // begun with `CTRL-P`, what was typed is after the last match
    assert_eq!(line(AL, "Sal<C-p><pageup><C-y>").await?, "alb");
    assert_eq!(
        line(AL, "Sal<C-p><pageup><pageup><C-y>").await?,
        "albatross"
    );
    assert_eq!(line(AL, "Sal<C-p><pagedown><C-y>").await?, "al");
    assert_eq!(line(FO, "Sfo<C-n><pagedown><C-y>").await?, "fox");
    Ok(())
}

const FG: &str = "fig foo foobar\n#[x|]#\nfan food\n";

/// `<BS>` and `CTRL-H` delete one character and the completion goes on:
/// the matches that begin with the text that is left are listed, and the
/// text counts as typed. A match that was selected stays selected if it is
/// listed still, without being in the text. Shorter than the keyword the
/// matches were found for, the text is looked for again and no match is
/// selected; with nothing left of it the completion is over.
#[tokio::test(flavor = "multi_thread")]
async fn backspace_narrows_the_matches() -> anyhow::Result<()> {
    // albatross alb alpha alpine also alto
    assert_eq!(line(AL, "Sal<C-n><backspace>").await?, "albatros");
    assert_eq!(line(AL, "Sal<C-n><C-h>").await?, "albatros");
    assert_eq!(line(AL, "Sal<C-n><backspace><C-n>").await?, "albatros");
    assert_eq!(
        line(AL, "Sal<C-n><backspace><C-n><C-n>").await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Sal<C-n><backspace><C-p><C-p>").await?,
        "albatross"
    );
    assert_eq!(line(AL, "Sal<C-n><backspace><C-e>x").await?, "albatrosx");
    assert_eq!(line(AL, "Sal<C-n><backspace><C-y>x").await?, "albatrossx");
    assert_eq!(line(AL, "Sal<C-n><backspace><ret>z").await?, "albatrossz");
    assert_eq!(
        line(AL, "Sal<C-n><backspace><backspace>x").await?,
        "albatrox"
    );
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace><C-n>").await?, "alb");
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace><C-y>").await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><C-n><backspace><C-y>").await?,
        "alpha"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><C-n><backspace><backspace><C-n>").await?,
        "alpine"
    );
    assert_eq!(
        line(
            AL,
            "Sal<C-n><C-n><C-n><C-n><backspace><backspace><backspace><C-y>"
        )
        .await?,
        "alpine"
    );
    assert_eq!(
        line(
            AL,
            "Sal<C-n><C-n><C-n><C-n><backspace><backspace><backspace><backspace><C-y>"
        )
        .await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Sal<C-n><down><backspace><C-y>").await?,
        "albatross"
    );
    assert_eq!(line(AL, "Sal<C-p><backspace><C-p><C-p>").await?, "alto");
    assert_eq!(
        line(AL, "Sal<C-p><backspace><backspace><C-y>").await?,
        "alb"
    );
    assert_eq!(
        line(AL, "Sal<C-p><C-p><backspace><backspace><C-p>").await?,
        "albatross"
    );
    assert_eq!(
        line(
            AL,
            "Sal<C-p><C-p><C-p><backspace><backspace><backspace><C-y>"
        )
        .await?,
        "alpine"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace><backspace><C-n>").await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace><backspace><backspace>").await?,
        ""
    );
    assert_eq!(
        line(
            AL,
            "Sal<C-n><C-n><backspace><backspace><backspace><backspace>x"
        )
        .await?,
        "beta altox"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-p><backspace><C-n>").await?,
        "albatross"
    );
    assert_eq!(
        line(FG, "Sfoo<C-n><backspace><backspace><C-n>").await?,
        "food"
    );
    assert_eq!(
        line(FG, "Sfoo<C-n><backspace><backspace><C-n><C-n>").await?,
        "foo"
    );
    assert_eq!(
        line(FG, "Sfoo<C-n><backspace><backspace><backspace><C-n>").await?,
        "fan"
    );
    assert_eq!(
        line(FG, "Sfoo<C-n><backspace><backspace><backspace><C-p>").await?,
        "foobar"
    );
    assert_eq!(
        line(
            FG,
            "Sfoo<C-n><backspace><backspace><backspace><C-n><C-n><C-n>"
        )
        .await?,
        "fig"
    );
    assert_eq!(
        line(
            FG,
            "Sfoo<C-n><C-p><backspace><C-n><backspace><backspace><backspace><C-n>"
        )
        .await?,
        "fan"
    );
    assert_eq!(line(AL, "Salbat<C-n><backspace><C-n>").await?, "albatros");
    assert_eq!(
        line(AL, "Salbat<C-n><backspace><C-n><C-n>").await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Salbat<C-n><C-n><backspace><C-n>").await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Sal<C-x><C-n><backspace><backspace><C-n>").await?,
        "albatro"
    );
    assert_eq!(
        line(AL, "Sal<C-x><C-n><backspace><backspace><C-n><C-n>").await?,
        "albatross"
    );
    assert_eq!(
        line(AL, "Sal<C-x><C-l><backspace><C-n>").await?,
        "alpha alpine als"
    );
    assert_eq!(
        line(AL, "Sal<C-x><C-l><backspace><C-y>").await?,
        "alpha alpine also"
    );
    assert_eq!(
        line(AL, "Sal<C-x><C-l><backspace><C-e>").await?,
        "alpha alpine als"
    );
    // the dot command repeats the text as it is in the end
    test((
        "alpha alpine also\nbeta alto\n#[x|]#\nalbatross alb\n",
        "Sal<C-n><backspace><backspace>x<esc>j.",
        "alpha alpine also\nbeta alto\nalbatrox\nalbatro#[x|]#\n",
    ))
    .await?;
    test((
        "alpha alpine also\nbeta alto\n#[x|]#\nalbatross alb\n",
        "Sal<C-n><C-n><backspace><backspace>z<esc>j.",
        "alpha alpine also\nbeta alto\naz\na#[z|]#\n",
    ))
    .await?;
    Ok(())
}

/// Where the text is no match that was put in whole (after `<BS>`, after
/// `<Up>` and its like, back at what was typed), `CTRL-L` adds the next
/// character of the match selected, or of the first one listed, and a
/// character of a keyword that is typed is added too: the matches that
/// begin with the text are left. Right after `CTRL-N` put a match in,
/// `CTRL-L` and any character end the completion and are typed.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_l_and_typed_characters_narrow_the_matches() -> anyhow::Result<()> {
    // albatross alb alpha alpine also alto
    assert_eq!(line(AL, "Sal<C-n><C-l>").await?, "albatross\u{c}");
    assert_eq!(line(AL, "Sal<C-n><C-h><C-l><C-y>").await?, "albatross");
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace><C-l>").await?, "alb");
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace><C-l><C-l><C-l>").await?,
        "albat"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace><C-l><C-l><C-l><C-n>").await?,
        "albat"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace><C-l><C-l><C-l><C-n><C-n>").await?,
        "albatross"
    );
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace><C-l><C-n>").await?, "alb");
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace><C-l><C-e>").await?, "alb");
    assert_eq!(line(AL, "Sal<C-n><C-p><C-l>").await?, "alb");
    assert_eq!(
        line(AL, "Sal<C-n><C-p><C-l><C-l><C-l><C-y>").await?,
        "albat"
    );
    assert_eq!(line(AL, "Sal<C-n><C-p><C-l><C-n><C-n>").await?, "alb");
    assert_eq!(line(AL, "Sal<C-n><C-p>p<C-l>").await?, "alph");
    assert_eq!(line(AL, "Sal<C-n><C-p>p<C-l><C-n>").await?, "alpha");
    assert_eq!(line(AL, "Sal<C-n><C-p>p<C-l><C-n><C-n>").await?, "alph");
    assert_eq!(line(AL, "Sal<C-n><down><C-l>").await?, "albatross");
    assert_eq!(
        line(AL, "Sal<C-n><down><down><C-l><C-l><C-y>").await?,
        "alpha"
    );
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace>p").await?, "alp");
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace>p<C-n>").await?, "alpine");
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace>p<C-n><C-n>").await?,
        "alp"
    );
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace>p<C-n><C-n><C-n>").await?,
        "alpha"
    );
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace>p<C-e>").await?, "alp");
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace>p<C-y>").await?, "alpha");
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace>px<C-n>").await?, "alpx");
    assert_eq!(
        line(AL, "Sal<C-n><C-n><backspace>px<C-n><backspace><C-n>").await?,
        "alpha"
    );
    assert_eq!(line(AL, "Sal<C-n><C-p>p<C-p>").await?, "alpine");
    assert_eq!(line(AL, "Sal<C-n><C-p>p<C-p><C-p>").await?, "alpha");
    assert_eq!(line(AL, "Sal<C-n><C-p>p<down><C-y>").await?, "alpha");
    assert_eq!(line(AL, "Sal<C-n><C-p>p<ret>z").await?, "z");
    assert_eq!(
        line(AL, "Sal<C-n><C-p>p<backspace><C-n>").await?,
        "albatross"
    );
    assert_eq!(line(AL, "Sal<C-n><C-p>.<C-n>").await?, "al.albatross");
    assert_eq!(line(AL, "Sal<C-n><C-n><backspace><space>").await?, "al ");
    assert_eq!(line(AL, "Sal<C-n><down>b<C-n>").await?, "albatrossb");
    assert_eq!(line(AL, "Sal<C-n><down>t<C-n>").await?, "albatrosst");
    assert_eq!(line(AL, "Salbat<C-n><C-n>r<C-n>").await?, "albatross");
    assert_eq!(line(AL, "Sxyz<C-n>a").await?, "xyza");
    assert_eq!(
        line(AL, "Sal<C-x><C-l><backspace><C-l>").await?,
        "alpha alpine also"
    );
    assert_eq!(
        line(AL, "Sal<C-x><C-l><backspace><C-l><C-n>").await?,
        "alpha alpine also"
    );
    // the dot command repeats the text as it is in the end
    test((
        "alpha alpine also\nbeta alto\n#[x|]#\nalbatross alb\n",
        "Sal<C-n><C-n><backspace>ph<C-y>!<esc>j.",
        "alpha alpine also\nbeta alto\nalpha!\nalpha#[!|]#\n",
    ))
    .await?;
    test((
        "alpha alpine also\nbeta alto\n#[x|]#\nalbatross alb\n",
        "Sal<C-n><C-p><C-l><C-l><esc>j.",
        "alpha alpine also\nbeta alto\nalba\nalb#[a|]#\n",
    ))
    .await?;
    Ok(())
}

/// The popup menu is there with two matches or more, lists them in the
/// order of the Oracle and marks the selected one; it goes with the
/// completion.
#[tokio::test(flavor = "multi_thread")]
async fn the_popup_menu_lists_the_matches() -> anyhow::Result<()> {
    let menu = |session: &Session| {
        session.app.editor.autoinfo.as_ref().map(|info| {
            info.text
                .lines()
                .map(|line| line.trim_end().to_string())
                .collect::<Vec<_>>()
        })
    };
    let mut session = Session::new(FO).await?;
    session.keys("Sfo<C-n>").await?;
    let all = [
        ">  football",
        "   fo",
        "   foo",
        "   foobar",
        "   fox",
        "   food",
    ];
    assert_eq!(menu(&session).as_deref(), Some(&all.map(String::from)[..]));
    session.keys("<C-n><down>").await?;
    let third = [
        "   football",
        "   fo",
        ">  foo",
        "   foobar",
        "   fox",
        "   food",
    ];
    assert_eq!(
        menu(&session).as_deref(),
        Some(&third.map(String::from)[..])
    );
    session.keys("<C-y>").await?;
    assert_eq!(menu(&session), None);
    // `CTRL-P` lists the same matches and selects the last
    session.keys("<esc>Sfo<C-p>").await?;
    let last = [
        "   football",
        "   fo",
        "   foo",
        "   foobar",
        "   fox",
        ">  food",
    ];
    assert_eq!(menu(&session).as_deref(), Some(&last.map(String::from)[..]));
    session.keys("<C-e>").await?;
    assert_eq!(menu(&session), None);
    session.keys("<C-n>z").await?;
    assert_eq!(menu(&session), None);
    // one match: no popup menu
    session.keys("<esc>Sfoob<C-n>").await?;
    assert_eq!(menu(&session), None);
    session.keys("<esc>").await?;
    session.end().await
}

/// From a buffer in the middle of the buffer list: the current buffer, the
/// buffers of the other windows from the next window on, then the other
/// buffers from the next one on and around the end of the list.
#[tokio::test(flavor = "multi_thread")]
async fn the_other_buffers_follow_from_the_current_one_on() -> anyhow::Result<()> {
    const START: &str = "aa1 aa2\n#[x|]#\naa3\n";
    // three windows on the buffers 5, 2 and 1; the buffers 3 and 4 are hidden
    const BUFFERS: &str = ":new<ret>iaa4 aa5<esc>:new<ret>iaa6 aa7<esc>\
        :enew<ret>iaa8 aa9<esc>:enew<ret>iaaA aaB<esc>:b4<ret>oaa";
    let expected = [
        "aa8", "aa9", "aa4", "aa5", "aa1", "aa2", "aa3", "aaA", "aaB", "aa6", "aa7", "aa",
    ];
    for (presses, expected) in expected.iter().enumerate() {
        let keys = format!("{BUFFERS}{}", "<C-n>".repeat(presses + 1));
        assert_eq!(
            &line(START, &keys).await?,
            expected,
            "{} presses",
            presses + 1
        );
    }
    Ok(())
}

const LINES: &str =
    "alpha one\n\n  alpha two\nalpha two more\n   \nbeta\n#[x|]#\nalpha one\n\tgamma\nal\n";
const WORDS: &str =
    "M&eacute;xico one,  two\n  three (four)\n#[x|]#\nfive one, six\none\n\nseven onetwo oneish\n";

/// The lines of the popup menu.
fn menu(session: &Session) -> Option<Vec<String>> {
    session.app.editor.autoinfo.as_ref().map(|info| {
        info.text
            .lines()
            .map(|line| line.trim_end().to_string())
            .collect::<Vec<_>>()
    })
}

/// The completions `CTRL-X` begins go through their matches as `CTRL-N`
/// and `CTRL-P` do: both ways through one list, with what was typed between
/// the last match and the first, and with the keys of the popup menu.
#[tokio::test(flavor = "multi_thread")]
async fn the_completions_of_ctrl_x_go_both_ways_through_the_matches() -> anyhow::Result<()> {
    // football fo foo foobar fox food
    assert_eq!(line(FO, "Sfo<C-x><C-n><C-p>").await?, "fo");
    assert_eq!(line(FO, "Sfo<C-x><C-n><C-p><C-p>").await?, "food");
    assert_eq!(line(FO, "Sfo<C-x><C-p><C-n>").await?, "fo");
    assert_eq!(line(FO, "Sfo<C-x><C-p><C-n><C-n>").await?, "football");
    assert_eq!(line(FO, "Sfo<C-x><C-n><down><C-y>").await?, "fo");
    assert_eq!(line(FO, "Sfo<C-x><C-p><up><C-y>").await?, "fox");
    // al, alpha one, alpha two, alpha two more: `CTRL-X CTRL-L` begins at
    // the last and `CTRL-L` goes to the one before
    assert_eq!(line(LINES, "Sal<C-x><C-l><C-n>").await?, "al");
    assert_eq!(line(LINES, "Sal<C-x><C-l><C-n><C-n>").await?, "al");
    assert_eq!(line(LINES, "Sal<C-x><C-l><C-n><C-n><C-l>").await?, "al");
    assert_eq!(
        line(LINES, "Sal<C-x><C-l><C-l><C-n>").await?,
        "alpha two more"
    );
    assert_eq!(line(LINES, "Sal<C-x><C-l><down><C-y>").await?, "al");
    assert_eq!(line(LINES, "Sal<C-x><C-l><up><C-y>").await?, "alpha two");
    assert_eq!(
        line(LINES, "Sal<C-x><C-l><up><up><ret>!").await?,
        "alpha one!"
    );
    // going on with the words that follow: one, six and one,  two
    assert_eq!(
        line(WORDS, "Sone<C-x><C-n><C-x><C-n><C-y>!").await?,
        "one, six!"
    );
    assert_eq!(
        line(WORDS, "Sone<C-x><C-n><C-x><C-n><down><C-y>!").await?,
        "one,  two!"
    );
    assert_eq!(line(WORDS, "Sone<C-x><C-p><C-x><C-p><C-n>").await?, "one");

    // the popup menu lists the lines without their indent
    let mut session = Session::new(LINES).await?;
    session.keys("Sal<C-x><C-l>").await?;
    let lines = ["   al", "   alpha one", "   alpha two", ">  alpha two more"];
    assert_eq!(
        menu(&session).as_deref(),
        Some(&lines.map(String::from)[..])
    );
    // the sub-mode of `CTRL-X` is no completion: no popup menu
    session.keys("<C-x>").await?;
    assert_eq!(menu(&session), None);
    session.keys("<C-z><esc>").await?;
    session.end().await
}

/// `CTRL-X CTRL-F` completes the file name in front of the cursor with the
/// names of the files of its directory, in the order of their names; a
/// directory ends with `/`, and a name that begins with `.` is a match only
/// of a name typed so. `CTRL-F` and `CTRL-N` go to the next match, `CTRL-P`
/// to the one before.
///
/// Oracle probe (Neovim 0.11.5): the same files, typed with each key read
/// before the next one.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_x_ctrl_f_completes_file_names() -> anyhow::Result<()> {
    const BUFFER: &str = "#[x|]#\ny\n";
    let dir = tempfile::tempdir()?;
    std::fs::create_dir_all(dir.path().join("sub/deep"))?;
    std::fs::create_dir_all(dir.path().join("src"))?;
    for name in [
        "al",
        "alpha.txt",
        "alpine.md",
        "beta.txt",
        ".hidden",
        "sub/inner.txt",
        "sub/index.md",
        "src/main.rs",
        "with space.txt",
    ] {
        std::fs::write(dir.path().join(name), "")?;
    }
    let d = dir.path().to_str().unwrap().to_string();
    let typed = |keys: &str| keys.replace("D/", &format!("{d}/"));
    let expect = |text: &str| text.replace("D/", &format!("{d}/"));

    for (keys, expected) in [
        ("SD/al<C-x><C-f>", "D/al"),
        ("SD/al<C-x><C-f><C-f>", "D/alpha.txt"),
        ("SD/al<C-x><C-f><C-n><C-n>", "D/alpine.md"),
        ("SD/al<C-x><C-f><C-p>", "D/al"),
        ("SD/al<C-x><C-f><C-p><C-p>", "D/alpine.md"),
        // after the last match what was typed, then the first match
        ("SD/alp<C-x><C-f><C-f><C-f>", "D/alp"),
        ("SD/alp<C-x><C-f><C-f><C-f><C-f>", "D/alpha.txt"),
        ("SD/<C-x><C-f>", "D/al"),
        ("SD/<C-x><C-f><C-p>", "D/"),
        ("SD/su<C-x><C-f>", "D/sub/"),
        ("SD/sub<C-x><C-f>", "D/sub/"),
        ("SD/sub/<C-x><C-f>", "D/sub/deep/"),
        ("SD/sub/i<C-x><C-f>", "D/sub/index.md"),
        ("SD/sub/in<C-x><C-f><C-f>", "D/sub/inner.txt"),
        // again: the files of the directory that was put in
        ("SD/su<C-x><C-f><C-x><C-f>", "D/sub/deep/"),
        ("SD/su<C-x><C-f><C-x><C-f><C-x><C-f>", "D/sub/deep/"),
        ("SD/sr<C-x><C-f>/<C-x><C-f>", "D/src//main.rs"),
        ("SD/sub/../al<C-x><C-f><C-f>", "D/sub/../alpha.txt"),
        ("SD/.<C-x><C-f>", "D/./"),
        ("SD/.<C-x><C-f><C-f>", "D/../"),
        ("SD/.<C-x><C-f><C-f><C-f>", "D/.hidden"),
        ("SD/wi<C-x><C-f>", "D/with space.txt"),
        // the name begins after what is no character of a file name
        ("Sfoo D/sub/in<C-x><C-f>", "foo D/sub/index.md"),
        // Quote the opener for a literal prefix as in the Oracle. With
        // pairing on, completing the name leaves the closer in place.
        ("S<C-v>(D/be<C-x><C-f>", "(D/beta.txt"),
        ("S(D/be<C-x><C-f>", "(D/beta.txt)"),
        // the case of the letters matters, and `=` is of a file name
        ("SD/AL<C-x><C-f>", "D/AL"),
        ("Sfoo=D/al<C-x><C-f>", "foo=D/al"),
        ("SD/zz<C-x><C-f>a", "D/zza"),
        ("SD/al<C-x><C-f><C-f><C-y>!", "D/alpha.txt!"),
        ("SD/al<C-x><C-f><C-f><C-e>!", "D/al!"),
        ("SD/al<C-x><C-f><C-f> ", "D/alpha.txt "),
        // with one match there is no popup menu: `CTRL-Y` is the key of
        // Insert mode
        ("SD/be<C-x><C-f>!", "D/beta.txt!"),
    ] {
        assert_eq!(
            line(BUFFER, &typed(keys)).await?,
            expect(expected),
            "{keys}"
        );
    }

    // the dot command and a count repeat the name
    let mut session = Session::new(BUFFER).await?;
    session.keys(&typed("SD/be<C-x><C-f>!<esc>j.")).await?;
    let text = helix_view::doc!(session.app.editor).text().to_string();
    assert_eq!(text, expect("D/beta.txt!\nD/beta.txt!\n"));
    session
        .keys(&typed("S<esc>2aD/al<C-x><C-f><C-f> <esc>"))
        .await?;
    let text = helix_view::doc!(session.app.editor).text().to_string();
    assert_eq!(text, expect("D/beta.txt!\nD/alpha.txt D/alpha.txt \n"));

    // the popup menu lists the names
    session.keys(&typed("SD/<C-x><C-f>")).await?;
    let all = [
        ">  D/al",
        "   D/alpha.txt",
        "   D/alpine.md",
        "   D/beta.txt",
        "   D/src/",
        "   D/sub/",
        "   D/with space.txt",
    ];
    assert_eq!(menu(&session).as_deref(), Some(&all.map(expect)[..]));
    session.keys("<C-e><esc>").await?;
    session.end().await
}

/// `CTRL-X CTRL-O` completes the keyword in front of the cursor with what
/// the language server offers that begins with it, in the order of the
/// texts the server sorts by; the text put in is the one the server gives
/// for the item. `CTRL-N` and `CTRL-P` go through the matches. A second
/// `CTRL-O` is the key of Insert mode, as it is in the Oracle once its
/// language-server client has listed the matches.
///
/// Oracle probe (Neovim 0.11.5, a server in Lua that offers the same five
/// items, each key read before the next one).
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_x_ctrl_o_completes_with_the_language_server() -> anyhow::Result<()> {
    const TEXT: &str = "one\ntwo\ntag\nfour\ntype\nsix\n";
    async fn first_line(keys: &str) -> anyhow::Result<String> {
        let file = tempfile::Builder::new().suffix(".scripted").tempfile()?;
        std::fs::write(file.path(), TEXT)?;
        let mut app = AppBuilder::new()
            .with_scripted_server()
            .with_file(file.path(), None)
            .build()?;
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut input = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
        // published diagnostics mean the file is open in the server
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while helix_view::doc!(app.editor).diagnostics().is_empty() {
                assert!(app.event_loop_until_idle(&mut input).await);
            }
        })
        .await?;
        let line = std::cell::RefCell::new(String::new());
        test_key_sequences(
            &mut app,
            vec![
                (
                    Some(keys),
                    Some(&|app| {
                        let text = helix_view::doc!(app.editor).text();
                        *line.borrow_mut() = text.line(0).to_string();
                    }),
                ),
                (Some("<esc>:q!<ret>"), None),
            ],
            true,
        )
        .await?;
        let line = line.into_inner();
        Ok(line.trim_end_matches('\n').to_string())
    }
    // table (sorted as `a`), tag, tagged, tapir (the item `tap`); `other`
    // does not begin with what was typed
    for (keys, expected) in [
        ("Sta<C-x><C-o>", "table"),
        ("Sta<C-x><C-o><C-n><C-n>", "tagged"),
        ("Sta<C-x><C-o><C-n><C-n><C-n>", "tapir"),
        ("Sta<C-x><C-o><C-n><C-n><C-n><C-n>", "ta"),
        ("Sta<C-x><C-o><C-n><C-n><C-n><C-n><C-n>", "table"),
        ("Sta<C-x><C-o><C-p>", "ta"),
        ("Sta<C-x><C-o><C-p><C-p>", "tapir"),
        ("S<C-x><C-o>", "table"),
        ("S<C-x><C-o><C-n>", "other"),
        ("Stap<C-x><C-o>", "tapir"),
        ("Sfoo.ta<C-x><C-o>", "foo.table"),
        ("Sz<C-x><C-o>", "z"),
        ("Sz<C-x><C-o>a", "za"),
        ("Sta<C-x><C-o><C-y>!", "table!"),
        ("Sta<C-x><C-o><C-e>", "ta"),
        ("Sta<C-x><C-o><down><C-y>", "tag"),
        ("Sta<C-x><C-o><esc>", "table"),
        ("Sta<C-x><C-o><C-x><C-o>", "table"),
        ("Sta<C-x><C-o><C-o>0!", "!table"),
    ] {
        assert_eq!(first_line(keys).await?, expected, "{keys}");
    }
    // the dot command repeats the text of the match
    assert_eq!(first_line("Sta<C-x><C-o><C-n>!<esc>j.k").await?, "tag!");
    Ok(())
}

// ---------------------------------------------------------------------------
// The automatic popup of what the language server offers
// ---------------------------------------------------------------------------

/// What typing left in a buffer whose language server offers completions.
struct Typed {
    /// The text of the buffer.
    text: String,
    /// The mode in the end.
    mode: helix_view::document::Mode,
    /// Whether the automatic popup was there after each run of keys.
    popup: Vec<bool>,
}

/// Types the runs of `keys` in a buffer of three lines, `one`, `two` and
/// `three`, with the cursor in the second; with `automatic`, the popup of
/// what the language server offers comes by itself, as it does by default.
/// The server offers `tagged`, `tag`, `table`, `other` and `tap`.
///
/// Each call has its own runtime: what the popup is shown by goes to the
/// first application of a runtime only.
fn typed_with_a_server(keys: &[&str], automatic: bool) -> anyhow::Result<Typed> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(typed(keys, automatic))
}

async fn typed(keys: &[&str], automatic: bool) -> anyhow::Result<Typed> {
    let file = tempfile::Builder::new().suffix(".scripted").tempfile()?;
    std::fs::write(file.path(), "one\ntwo\nthree\n")?;
    let mut config = test_config();
    config.editor.auto_completion = automatic;
    config.editor.options.expandtab = false; // compare Tab with the Oracle
    let app = AppBuilder::new()
        .with_config(config)
        .with_scripted_server()
        .with_file(file.path(), None)
        .build()?;
    let mut session = Session::of(app).await?;
    let patience = std::time::Duration::from_secs(10);
    // published diagnostics mean the file is open in the server
    tokio::time::timeout(patience, async {
        while helix_view::doc!(session.app.editor)
            .diagnostics()
            .is_empty()
        {
            session.settle().await;
        }
    })
    .await?;
    session.keys("j").await?;
    let mut popup = Vec::new();
    for (index, keys) in keys.iter().enumerate() {
        session.keys(keys).await?;
        if automatic && index == 0 {
            // the server is asked a while after the last key
            tokio::time::timeout(patience, async {
                while session.app.editor.last_completion.is_none() {
                    session.settle().await;
                }
            })
            .await?;
        }
        popup.push(session.app.editor.last_completion.is_some());
    }
    let text = helix_view::doc!(session.app.editor).text().to_string();
    let mode = session.app.editor.mode();
    session.end().await?;
    Ok(Typed { text, mode, popup })
}

/// The automatic popup never changes what a key does: with it there, the
/// keys that are not `CTRL-N`, `CTRL-P`, `CTRL-Y` and `CTRL-E` leave the
/// text and the mode they leave with no popup, which is what the Oracle
/// does with them (Neovim 0.11.5, `nvim --clean`, the same keys in the same
/// buffer). Nothing is selected in it until `CTRL-N` or `CTRL-P` is typed.
#[test]
fn the_automatic_popup_changes_no_key() -> anyhow::Result<()> {
    use helix_view::document::Mode;
    for (keys, text, mode) in [
        (["Sta", "<ret>x"], "one\nta\nx\nthree\n", Mode::Insert),
        (["Sta", "<tab>x"], "one\nta\tx\nthree\n", Mode::Insert),
        (["Sta", "<esc>"], "one\nta\nthree\n", Mode::Normal),
        (["Sta", "<esc>ix"], "one\ntxa\nthree\n", Mode::Insert),
        (["Sta", "<backspace>x"], "one\ntx\nthree\n", Mode::Insert),
        (["Sta", "<C-h>"], "one\nt\nthree\n", Mode::Insert),
        (["Sta", "g!"], "one\ntag!\nthree\n", Mode::Insert),
        (["Sta", " b"], "one\nta b\nthree\n", Mode::Insert),
        (["Sta", "<down>x"], "one\nta\nthxree\n", Mode::Insert),
        (["Sta", "<up>x"], "onxe\nta\nthree\n", Mode::Insert),
        (["Sta", "<C-w>x"], "one\nx\nthree\n", Mode::Insert),
        (["Sta", "<C-u>x"], "one\nx\nthree\n", Mode::Insert),
        (["Sta", "<C-d>x"], "one\ntax\nthree\n", Mode::Insert),
        (["Sta", "<pagedown>x"], "one\nta\nthxree\n", Mode::Insert),
        (["Sta", "<C-c>"], "one\nta\nthree\n", Mode::Normal),
    ] {
        let hidden = typed_with_a_server(&keys, false)?;
        assert_eq!(hidden.popup, [false, false], "{keys:?}");
        assert_eq!(
            (hidden.text.as_str(), hidden.mode),
            (text, mode),
            "{keys:?}"
        );
        let shown = typed_with_a_server(&keys, true)?;
        // the popup was there when the second run of keys was typed
        assert!(shown.popup[0], "{keys:?}");
        assert_eq!((shown.text.as_str(), shown.mode), (text, mode), "{keys:?}");
    }
    // nothing is selected: `CTRL-Y` takes the popup away and no match
    let typed = typed_with_a_server(&["Sta", "<C-y>", "!"], true)?;
    assert_eq!(typed.popup, [true, false, false]);
    assert_eq!(typed.text, "one\nta!\nthree\n");
    let typed = typed_with_a_server(&["Sta", "<C-e>", "!"], true)?;
    assert_eq!(typed.popup, [true, false, false]);
    assert_eq!(typed.text, "one\nta!\nthree\n");
    Ok(())
}

/// `CTRL-N` and `CTRL-P` move in the automatic popup and put the match they
/// go to in the text; `CTRL-Y` accepts it, `CTRL-E` puts back what was
/// typed, and any other key leaves the match in the text and does what it
/// does. The dot command repeats the text of the match, and the insert is
/// one undo step.
#[test]
fn ctrl_n_and_ctrl_p_move_in_the_automatic_popup() -> anyhow::Result<()> {
    let line = |typed: &Typed, index: usize| typed.text.lines().nth(index).unwrap().to_string();
    // what the server offers for `ta`
    let offered = ["table", "tag", "tagged", "tapir"];
    let first = typed_with_a_server(&["Sta", "<C-n>"], true)?;
    assert_eq!(first.popup, [true, true]);
    let first = line(&first, 1);
    assert!(offered.contains(&first.as_str()), "{first}");
    let second = line(&typed_with_a_server(&["Sta", "<C-n><C-n>"], true)?, 1);
    assert!(
        offered.contains(&second.as_str()) && second != first,
        "{second}"
    );
    let back = typed_with_a_server(&["Sta", "<C-n><C-n>", "<C-p>"], true)?;
    assert_eq!(line(&back, 1), first);
    let last = line(&typed_with_a_server(&["Sta", "<C-p>"], true)?, 1);
    assert!(offered.contains(&last.as_str()) && last != first, "{last}");
    // `CTRL-Y` accepts, `CTRL-E` puts back what was typed
    let accepted = typed_with_a_server(&["Sta", "<C-n>", "<C-y>", "!"], true)?;
    assert_eq!(accepted.popup, [true, true, false, false]);
    assert_eq!(line(&accepted, 1), format!("{first}!"));
    let cancelled = typed_with_a_server(&["Sta", "<C-n>", "<C-e>", "!"], true)?;
    assert_eq!(cancelled.popup, [true, true, false, false]);
    assert_eq!(cancelled.text, "one\nta!\nthree\n");
    // any other key leaves the match in the text and does what it does
    let typed = typed_with_a_server(&["Sta", "<C-n>", "<ret>x"], true)?;
    assert_eq!(typed.text, format!("one\n{first}\nx\nthree\n"));
    let typed = typed_with_a_server(&["Sta", "<C-n>", " x"], true)?;
    assert_eq!(typed.text, format!("one\n{first} x\nthree\n"));
    let typed = typed_with_a_server(&["Sta", "<C-n>", "<esc>"], true)?;
    assert_eq!(typed.text, format!("one\n{first}\nthree\n"));
    assert_eq!(typed.mode, helix_view::document::Mode::Normal);
    // the dot command repeats the text of the match
    let typed = typed_with_a_server(&["Sta", "<C-n>", "<C-y>!<esc>j."], true)?;
    assert_eq!(typed.text, format!("one\n{first}!\n{first}!\n"));
    let typed = typed_with_a_server(&["Sta", "<C-n>", "!<esc>j."], true)?;
    assert_eq!(typed.text, format!("one\n{first}!\n{first}!\n"));
    // the insert is one undo step
    let typed = typed_with_a_server(&["Sta", "<C-n>", "<C-y>!<esc>u"], true)?;
    assert_eq!(typed.text, "one\ntwo\nthree\n");
    // a completion begun with `CTRL-X` takes the place of the popup
    let typed = typed_with_a_server(&["Sth", "<C-x><C-n>"], true)?;
    assert_eq!(typed.popup, [true, false]);
    assert_eq!(typed.text, "one\nthree\nthree\n");
    Ok(())
}

// ---------------------------------------------------------------------------
// [i ]i [I ]I, [ CTRL-I ] CTRL-I, CTRL-W i, [ CTRL-D ] CTRL-D (ticket 62)
// ---------------------------------------------------------------------------

/// A buffer for the searches of the word under the cursor, which is in its
/// third line. Its first and its seventh line look like a comment.
const SEARCHED: &str = "// foo in comment\n  int foo = 1;\nbar f#[o|]#o baz\n#define foo 3\n\
                     foobar foo_x\n   foo(bar)\n/* foo */\nlast Foo\nend foo\n";

/// The message `keys` leave.
async fn said(session: &mut Session, keys: &str) -> anyhow::Result<String> {
    session.app.editor.clear_status();
    session.keys(keys).await?;
    Ok(session
        .app
        .editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default())
}

/// `[i` shows the first line with the word that is no comment, `]i` the
/// first after the line of the cursor; with a count the line of that number
/// among all of them. The messages are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_searches_show_the_line_they_find() -> anyhow::Result<()> {
    let mut session = Session::new(SEARCHED).await?;
    assert_eq!(said(&mut session, "[i").await?, "  int foo = 1;");
    assert_eq!(said(&mut session, "]i").await?, "#define foo 3");
    assert_eq!(said(&mut session, "1[i").await?, "// foo in comment");
    assert_eq!(said(&mut session, "2[i").await?, "  int foo = 1;");
    assert_eq!(said(&mut session, "2]i").await?, "   foo(bar)");
    assert_eq!(said(&mut session, "3]i").await?, "/* foo */");
    // in Visual mode too, which goes on
    assert_eq!(said(&mut session, "v]i").await?, "#define foo 3");
    assert!(session.app.editor.mode.is_visual());
    session.keys("<esc>").await?;
    // what they do not show
    assert_eq!(
        said(&mut session, "3[i").await?,
        "E387: Match is on current line"
    );
    assert_eq!(
        said(&mut session, "8[i").await?,
        "E389: Couldn't find pattern"
    );
    assert_eq!(
        said(&mut session, "5]i").await?,
        "E389: Couldn't find pattern"
    );
    // on `baz`, which is nowhere else
    assert_eq!(
        said(&mut session, "$[i").await?,
        "E387: Match is on current line"
    );
    assert_eq!(
        said(&mut session, "]i").await?,
        "E389: Couldn't find pattern"
    );
    // after the last word of a line
    assert_eq!(
        said(&mut session, "3j$[i").await?,
        "E349: No identifier under cursor"
    );
    session.end().await
}

/// `[I` lists every line with the word, comments too, each with its number
/// in the list and in the buffer; `]I` those after the line of the cursor.
/// The lines are the Oracle's; vilix shows them as it shows a listing, under
/// the name of the buffer.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_searches_list_the_lines_they_find() -> anyhow::Result<()> {
    fn listing(session: &Session) -> Option<String> {
        session.app.editor.autoinfo.as_ref().map(|info| {
            info.text
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
        })
    }
    let mut session = Session::new(SEARCHED).await?;
    session.keys("[I").await?;
    assert_eq!(
        listing(&session).as_deref(),
        Some(
            "  1:    1 // foo in comment\n  2:    2   int foo = 1;\n  3:    3 bar foo baz\n  \
             4:    4 #define foo 3\n  5:    6    foo(bar)\n  6:    7 /* foo */\n  7:    9 end foo"
        )
    );
    assert_eq!(
        session.app.editor.autoinfo.as_ref().unwrap().title,
        helix_view::doc!(session.app.editor).display_name()
    );
    // a count changes nothing
    session.keys("<esc>2]I").await?;
    assert_eq!(
        listing(&session).as_deref(),
        Some("  1:    4 #define foo 3\n  2:    6    foo(bar)\n  3:    7 /* foo */\n  4:    9 end foo")
    );
    // the key typed next is the key it is
    session.keys("x").await?;
    assert_eq!(listing(&session), None);
    assert!(helix_view::doc!(session.app.editor)
        .text()
        .to_string()
        .contains("bar fo baz"));
    // nothing to list
    session.keys("u").await?;
    assert_eq!(
        said(&mut session, "$]I").await?,
        "E389: Couldn't find pattern"
    );
    assert_eq!(listing(&session), None);
    assert_eq!(
        said(&mut session, "3j$[I").await?,
        "E349: No identifier under cursor"
    );
    session.end().await
}

/// `[ CTRL-I`, `] CTRL-I` and `CTRL-W i` say why they do not jump, as the
/// Oracle does, also after an Operator.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_searches_say_why_they_do_not_jump() -> anyhow::Result<()> {
    let mut session = Session::new(SEARCHED).await?;
    for (keys, message) in [
        ("3[<tab>", "E387: Match is on current line"),
        ("8[<tab>", "E389: Couldn't find pattern"),
        ("5]<C-i>", "E389: Couldn't find pattern"),
        ("3<C-w>i", "E387: Match is on current line"),
        ("8<C-w><C-i>", "E389: Couldn't find pattern"),
        ("y8[<tab>", "E389: Couldn't find pattern"),
        ("v3[<tab>", "E387: Match is on current line"),
    ] {
        assert_eq!(said(&mut session, keys).await?, message, "{keys}");
    }
    session.keys("<esc>").await?;
    assert_eq!(session.app.editor.tree.views().count(), 1);
    // a jump says nothing
    assert_eq!(said(&mut session, "[<tab>").await?, "");
    assert_eq!(
        said(&mut session, "<C-w>i").await?,
        "E387: Match is on current line"
    );
    assert_eq!(said(&mut session, "4<C-w>i").await?, "");
    assert_eq!(session.app.editor.tree.views().count(), 2);
    for keys in ["2j$[<tab>", "]<tab>", "<C-w>i", "d[<tab>"] {
        assert_eq!(
            said(&mut session, keys).await?,
            "E349: No identifier under cursor",
            "{keys}"
        );
    }
    session.end().await
}

/// `[ CTRL-D` and `] CTRL-D` find no definition: `define` is empty, as in
/// the Oracle, so no line is one. The messages are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn the_define_searches_find_no_definition() -> anyhow::Result<()> {
    let mut session = Session::new(SEARCHED).await?;
    for keys in ["[<C-d>", "]<C-d>", "2[<C-d>", "j]<C-d>", "y[<C-d>"] {
        assert_eq!(
            said(&mut session, keys).await?,
            "E388: Couldn't find definition",
            "{keys}"
        );
    }
    for keys in ["2j$[<C-d>", "]<C-d>", "d]<C-d>"] {
        assert_eq!(
            said(&mut session, keys).await?,
            "E349: No identifier under cursor",
            "{keys}"
        );
    }
    session.end().await
}

// ----- ticket 98: the known differences ----------------------------------------

/// What `keys` typed in `buffer` leave: the third and the fourth line of
/// the buffer, the matches the popup menu lists if it is there, and the
/// register `.`.
type Left = (String, String, Option<Vec<String>>, String);

async fn left(buffer: &str, keys: &str) -> anyhow::Result<Left> {
    let mut session = Session::new(buffer).await?;
    session.keys(keys).await?;
    let editor = &session.app.editor;
    let (_, doc) = helix_view::current_ref!(editor);
    let line = |index: usize| {
        let line = doc.text().line(index).to_string();
        line.trim_end_matches('\n').to_string()
    };
    let matches = menu(&session).map(|lines| {
        lines
            .iter()
            .map(|line| line.get(3..).unwrap_or_default().to_string())
            .collect()
    });
    let register = editor.registers.first('.', editor).unwrap_or_default();
    let found = (line(2), line(3), matches, register.to_string());
    session.keys("<esc>").await?;
    session.end().await?;
    Ok(found)
}

/// Checks rows of keys, the third and the fourth line they leave, the
/// matches of the popup menu (`None`: no menu) and, where the keys end in
/// Normal mode, the register `.`.
async fn leaves(
    buffer: &str,
    rows: &[(&str, &str, &str, Option<&[&str]>, Option<&str>)],
) -> anyhow::Result<()> {
    for &(keys, third, fourth, matches, register) in rows {
        let found = left(buffer, keys).await?;
        let listed = found
            .2
            .as_ref()
            .map(|m| m.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(
            (found.0.as_str(), found.1.as_str(), listed.as_deref()),
            (third, fourth, matches),
            "{keys}"
        );
        if let Some(register) = register {
            assert_eq!(found.3, register, "the register . after {keys}");
        }
    }
    Ok(())
}

/// Item 1 of ticket 98. `CTRL-N` and `CTRL-P` typed right after a match was
/// accepted (`CTRL-Y`, `<CR>`) or given up (`CTRL-E`) begin a completion
/// anew, of the keyword that is in front of the cursor now: the same word
/// elsewhere is a match of it, and with one match there is no popup menu.
/// (Fed all its keys at once, the Oracle gives up its first search when the
/// next key waits and so seems to go on with the word after the match; read
/// key by key it does not.) The values are the Oracle's, each key read
/// before the next: the third and the fourth line, the matches of the popup
/// menu, the register `.`.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_n_after_an_accepted_match_begins_a_completion_anew() -> anyhow::Result<()> {
    leaves(
        FO,
        &[
            ("Sfo<C-n><C-y><C-n>", "football", "football fo", None, None),
            (
                "Sfo<C-n><C-y><C-n><C-n>",
                "football",
                "football fo",
                None,
                None,
            ),
            ("Sfo<C-n><C-y><C-p>", "football", "football fo", None, None),
            (
                "Sfo<C-n><C-n><C-y><C-n>",
                "football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><C-n><C-y><C-n><C-n>",
                "fo",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            ("Sfo<C-p><C-y><C-p>", "food", "football fo", None, None),
            ("Sfo<C-p><C-y><C-n>", "food", "football fo", None, None),
            ("Sfo<C-p><C-p><C-y><C-p>", "fox", "football fo", None, None),
            (
                "Sfo<C-n><C-y><C-n><C-y><C-n>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-n><C-y><C-x><C-n>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-n><C-n><C-y><C-x><C-n>",
                "football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><C-y><C-x><C-p>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-x><C-n><C-y><C-n>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-x><C-n><C-y><C-x><C-n>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-n><ret><C-n>",
                "football",
                "football",
                Some(&["football", "fo", "foo", "foobar", "fox", "bar", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><down><ret><C-n>",
                "football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><down><C-y><C-n>",
                "football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><C-e><C-n>",
                "football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><C-n><C-e><C-n>",
                "football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><C-y><esc>",
                "football",
                "football fo",
                None,
                Some("football"),
            ),
            (
                "Sfo<C-n><C-y><C-n><esc>",
                "football",
                "football fo",
                None,
                Some("football"),
            ),
            (
                "Sfo<C-n><C-y><C-n><C-n><esc>j.",
                "football",
                "football",
                None,
                Some("football"),
            ),
            (
                "Sfo<C-n><space><C-n>",
                "football football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "bar", "food"][..]),
                None,
            ),
            (
                "Sbar<C-n><C-y><C-n>",
                "bar football",
                "football fo",
                Some(&["football", "fo", "foo", "foobar", "fox", "bar", "food"][..]),
                None,
            ),
            (
                "Sfoo<C-n>",
                "football",
                "football fo",
                Some(&["football", "foo", "foobar", "food"][..]),
                None,
            ),
            (
                "Sfoo<C-p>",
                "food",
                "football fo",
                Some(&["football", "foo", "foobar", "food"][..]),
                None,
            ),
            (
                "Sfoo<C-n><C-n>",
                "foo",
                "football fo",
                Some(&["football", "foo", "foobar", "food"][..]),
                None,
            ),
            (
                "Sfoo<space><C-n><C-y><C-n>",
                "foo football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-n><C-y><C-n><C-y>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-n><C-y><C-n><C-e>",
                "football",
                "football fo",
                None,
                None,
            ),
            (
                "Sfo<C-n><C-n><C-n><C-y><C-n>",
                "football",
                "football fo",
                Some(&["football", "foo", "foobar", "food"][..]),
                None,
            ),
            (
                "Sfo<C-n><C-n><C-n><C-n><C-y><C-n>",
                "foobar",
                "football fo",
                None,
                None,
            ),
            ("Sx<C-n><C-y><C-n>", "xa", "football fo", None, None),
            ("Sfoo<C-n><C-y><C-n>", "football", "football fo", None, None),
            (
                "Sfoo<C-n><C-n><C-y><C-n>",
                "football",
                "football fo",
                Some(&["football", "foo", "foobar", "food"][..]),
                None,
            ),
        ],
    )
    .await
}

/// Item 2 of ticket 98. After `<Up>`, `<Down>` and the page keys only
/// selected a match, `<Esc>` leaves the keyword as it was typed in the
/// register `.`, and a character of a keyword typed then is added to the
/// text and goes on with the completion: what is repeated is the text with
/// it. The values are the Oracle's, each key read before the next.
#[tokio::test(flavor = "multi_thread")]
async fn after_up_and_down_the_keyword_is_repeated_and_a_character_goes_on() -> anyhow::Result<()> {
    leaves(
        AL,
        &[
            (
                "Sal<C-n><down><esc>",
                "albatross",
                "albatross alb",
                None,
                Some("al"),
            ),
            ("Sal<C-n><down><esc>j.", "albatross", "al", None, Some("al")),
            ("Sal<C-n><up><esc>j.", "albatross", "al", None, Some("al")),
            ("Sal<C-p><down><esc>j.", "alto", "al", None, Some("al")),
            (
                "Sal<C-n><down><down><esc>",
                "albatross",
                "albatross alb",
                None,
                Some("al"),
            ),
            ("Sal<C-n><down>p", "albatrossp", "albatross alb", None, None),
            (
                "Sal<C-n><down>p<esc>j.",
                "albatrossp",
                "albatrossp",
                None,
                Some("albatrossp"),
            ),
            ("Sal<C-n><up>t", "albatrosst", "albatross alb", None, None),
            (
                "Sal<C-n><up>to<esc>j.",
                "albatrossto",
                "albatrossto",
                None,
                Some("albatrossto"),
            ),
            ("Sal<C-n><down>b", "albatrossb", "albatross alb", None, None),
            ("Sal<C-n><down>z", "albatrossz", "albatross alb", None, None),
            (
                "Sal<C-n><down>z<esc>j.",
                "albatrossz",
                "albatrossz",
                None,
                Some("albatrossz"),
            ),
            (
                "Sal<C-n><down><space>",
                "albatross ",
                "albatross alb",
                None,
                None,
            ),
            ("Sal<C-n><down>.", "albatross.", "albatross alb", None, None),
            (
                "Sal<C-n><down>p<C-n>",
                "albatrossp",
                "albatross alb",
                None,
                None,
            ),
            (
                "Sal<C-n><down>p<C-y><esc>j.",
                "alba",
                "alba",
                None,
                Some("alba"),
            ),
            ("Sal<C-n><down>p<ret>", "albatrossp", "", None, None),
            ("Sal<C-p><up>p", "altop", "albatross alb", None, None),
            (
                "Sal<C-x><C-n><down>p",
                "albatrossp",
                "albatross alb",
                None,
                None,
            ),
            (
                "Sal<C-n><pagedown>t<esc>j.",
                "albatrosst",
                "albatrosst",
                None,
                Some("albatrosst"),
            ),
            (
                "Sal<C-n><down>p<backspace>",
                "albatross",
                "albatross alb",
                Some(&["albatross"][..]),
                None,
            ),
            (
                "Sal<C-n><down>ph<esc>j.",
                "albatrossph",
                "albatrossph",
                None,
                Some("albatrossph"),
            ),
        ],
    )
    .await
}

/// Item 8 of ticket 98. `<PageUp>` and `<PageDown>` go by the lines the
/// popup menu of the Oracle has on a screen of 24 lines: all the matches if
/// they fit below the line of the cursor, else the lines below it down to
/// the status line, or the lines above it if those are more. They go two
/// matches less than that (all of them with three lines or less), stop at
/// the end of the list, and from the end go to the other end; what was
/// typed is the end before the first match, after the last one where the
/// completion began with `CTRL-P`. Each row: how many matches there are,
/// how many lines are above the line of the cursor, and for keys typed
/// after `Sw` the number of the match they select, 0 for none. The values
/// are the Oracle's, each key read before the next.
#[tokio::test(flavor = "multi_thread")]
async fn page_keys_go_by_the_lines_the_menu_has() -> anyhow::Result<()> {
    type Row = (usize, usize, &'static [(&'static str, usize)]);
    let rows: &[Row] = &[
        (
            40,
            21,
            &[
                ("<C-n><pagedown>", 20),
                ("<C-n><pagedown><pagedown>", 39),
                ("<C-n><pagedown><pagedown><pagedown>", 40),
            ],
        ),
        (
            2,
            0,
            &[
                ("<C-n><pagedown>", 2),
                ("<C-n><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown>", 2),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 2),
                ("<C-n><pageup><pageup><pageup>", 0),
                ("<C-n><pagedown><pageup>", 0),
                ("<C-n><pagedown><pagedown><pageup>", 2),
                ("<C-n><down><down><pagedown>", 2),
                ("<C-n><C-n><C-n><pagedown>", 2),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 2),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 2),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 1),
                ("<C-p><pagedown><pagedown><pagedown>", 0),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 1),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 1),
                ("<C-p><pageup><pageup>", 0),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            3,
            0,
            &[
                ("<C-n><pagedown>", 3),
                ("<C-n><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown>", 3),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 3),
                ("<C-n><pageup><pageup><pageup>", 0),
                ("<C-n><pagedown><pageup>", 0),
                ("<C-n><pagedown><pagedown><pageup>", 3),
                ("<C-n><down><down><pagedown>", 0),
                ("<C-n><C-n><C-n><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 3),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 1),
                ("<C-p><pageup><pageup>", 0),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 3),
                ("<C-p><pagedown><pageup>", 1),
                ("<C-p><pagedown><pagedown><pagedown>", 0),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
            ],
        ),
        (
            4,
            0,
            &[
                ("<C-n><pagedown>", 3),
                ("<C-n><pagedown><pagedown>", 4),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 2),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 4),
                ("<C-n><pageup><pageup><pageup>", 2),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 2),
                ("<C-n><down><down><pagedown>", 4),
                ("<C-n><C-n><C-n><pagedown>", 4),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 2),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 1),
                ("<C-n><down><down><down><pageup>", 2),
                ("<C-p><pagedown><pageup>", 3),
                ("<C-p><pagedown><pagedown><pagedown>", 3),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 4),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 2),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            5,
            0,
            &[
                ("<C-n><pagedown>", 4),
                ("<C-n><pagedown><pagedown>", 5),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 3),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 5),
                ("<C-n><pageup><pageup><pageup>", 2),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 2),
                ("<C-n><down><down><pagedown>", 5),
                ("<C-n><C-n><C-n><pagedown>", 5),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 2),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 1),
                ("<C-p><pagedown><pageup>", 3),
                ("<C-p><pagedown><pagedown><pagedown>", 4),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 2),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            6,
            0,
            &[
                ("<C-n><pagedown>", 5),
                ("<C-n><pagedown><pagedown>", 6),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 4),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 6),
                ("<C-n><pageup><pageup><pageup>", 2),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 2),
                ("<C-n><down><down><pagedown>", 6),
                ("<C-n><C-n><C-n><pagedown>", 6),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 2),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 2),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            11,
            0,
            &[
                ("<C-n><pagedown>", 10),
                ("<C-n><pagedown><pagedown>", 11),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 9),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 11),
                ("<C-n><pageup><pageup><pageup>", 2),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 2),
                ("<C-n><down><down><pagedown>", 11),
                ("<C-n><C-n><C-n><pagedown>", 11),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 2),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 2),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            15,
            0,
            &[
                ("<C-n><pagedown>", 14),
                ("<C-n><pagedown><pagedown>", 15),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 13),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 15),
                ("<C-n><pageup><pageup><pageup>", 2),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 2),
                ("<C-n><down><down><pagedown>", 15),
                ("<C-n><C-n><C-n><pagedown>", 15),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 2),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 2),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            25,
            0,
            &[
                ("<C-n><pagedown>", 21),
                ("<C-n><pagedown><pagedown>", 25),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 20),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 25),
                ("<C-n><pageup><pageup><pageup>", 5),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 5),
                ("<C-n><down><down><pagedown>", 23),
                ("<C-n><C-n><C-n><pagedown>", 23),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 5),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 5),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            40,
            0,
            &[
                ("<C-n><pagedown>", 21),
                ("<C-n><pagedown><pagedown>", 40),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 20),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 40),
                ("<C-n><pageup><pageup><pageup>", 20),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 20),
                ("<C-n><down><down><pagedown>", 23),
                ("<C-n><C-n><C-n><pagedown>", 23),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 20),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 20),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            25,
            10,
            &[
                ("<C-n><pagedown>", 11),
                ("<C-n><pagedown><pagedown>", 21),
                ("<C-n><pagedown><pagedown><pagedown>", 25),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 25),
                ("<C-n><pageup><pageup><pageup>", 15),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 11),
                ("<C-n><down><down><pagedown>", 13),
                ("<C-n><C-n><C-n><pagedown>", 13),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 5),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 16),
                ("<C-p><pagedown><pagedown><pagedown>", 11),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 15),
                ("<C-p><pageup><pageup>", 5),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            40,
            10,
            &[
                ("<C-n><pagedown>", 11),
                ("<C-n><pagedown><pagedown>", 21),
                ("<C-n><pagedown><pagedown><pagedown>", 31),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 40),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 40),
                ("<C-n><pageup><pageup><pageup>", 30),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 11),
                ("<C-n><down><down><pagedown>", 13),
                ("<C-n><C-n><C-n><pagedown>", 13),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 11),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 30),
                ("<C-p><pageup><pageup>", 20),
                ("<C-p><pageup><pageup><pageup>", 10),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            25,
            11,
            &[
                ("<C-n><pagedown>", 10),
                ("<C-n><pagedown><pagedown>", 19),
                ("<C-n><pagedown><pagedown><pagedown>", 25),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 25),
                ("<C-n><pageup><pageup><pageup>", 16),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 10),
                ("<C-n><down><down><pagedown>", 12),
                ("<C-n><C-n><C-n><pagedown>", 12),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 7),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 17),
                ("<C-p><pagedown><pagedown><pagedown>", 10),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 16),
                ("<C-p><pageup><pageup>", 7),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            13,
            12,
            &[
                ("<C-n><pagedown>", 11),
                ("<C-n><pagedown><pagedown>", 13),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 10),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 13),
                ("<C-n><pageup><pageup><pageup>", 3),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 3),
                ("<C-n><down><down><pagedown>", 13),
                ("<C-n><C-n><C-n><pagedown>", 13),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 3),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 4),
                ("<C-p><pagedown><pagedown><pagedown>", 11),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 3),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            25,
            12,
            &[
                ("<C-n><pagedown>", 11),
                ("<C-n><pagedown><pagedown>", 21),
                ("<C-n><pagedown><pagedown><pagedown>", 25),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 25),
                ("<C-n><pageup><pageup><pageup>", 15),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 11),
                ("<C-n><down><down><pagedown>", 13),
                ("<C-n><C-n><C-n><pagedown>", 13),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 5),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 16),
                ("<C-p><pagedown><pagedown><pagedown>", 11),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 15),
                ("<C-p><pageup><pageup>", 5),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            25,
            18,
            &[
                ("<C-n><pagedown>", 17),
                ("<C-n><pagedown><pagedown>", 25),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 16),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 25),
                ("<C-n><pageup><pageup><pageup>", 9),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 9),
                ("<C-n><down><down><pagedown>", 19),
                ("<C-n><C-n><C-n><pagedown>", 19),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 9),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 9),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            30,
            19,
            &[
                ("<C-n><pagedown>", 18),
                ("<C-n><pagedown><pagedown>", 30),
                ("<C-n><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 17),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 30),
                ("<C-n><pageup><pageup><pageup>", 13),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 13),
                ("<C-n><down><down><pagedown>", 20),
                ("<C-n><C-n><C-n><pagedown>", 20),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 13),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 14),
                ("<C-p><pagedown><pagedown><pagedown>", 18),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 13),
                ("<C-p><pageup><pageup>", 1),
                ("<C-p><pageup><pageup><pageup>", 0),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            40,
            20,
            &[
                ("<C-n><pagedown>", 19),
                ("<C-n><pagedown><pagedown>", 37),
                ("<C-n><pagedown><pagedown><pagedown>", 40),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 40),
                ("<C-n><pageup><pageup><pageup>", 22),
                ("<C-n><pagedown><pageup>", 1),
                ("<C-n><pagedown><pagedown><pageup>", 19),
                ("<C-n><down><down><pagedown>", 21),
                ("<C-n><C-n><C-n><pagedown>", 21),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 4),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 0),
                ("<C-p><pagedown><pageup>", 23),
                ("<C-p><pagedown><pagedown><pagedown>", 19),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 22),
                ("<C-p><pageup><pageup>", 4),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
        (
            3,
            21,
            &[
                ("<C-n><pagedown>", 3),
                ("<C-n><pagedown><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown>", 3),
                ("<C-n><pagedown><pagedown><pagedown><pagedown>", 0),
                ("<C-n><pageup>", 0),
                ("<C-n><pageup><pageup>", 3),
                ("<C-n><pageup><pageup><pageup>", 0),
                ("<C-n><pagedown><pageup>", 0),
                ("<C-n><pagedown><pagedown><pageup>", 3),
                ("<C-n><down><down><pagedown>", 0),
                ("<C-n><C-n><C-n><pagedown>", 0),
                ("<C-n><pagedown><pagedown><pagedown><pageup><pageup>", 3),
                ("<C-n><down><pageup>", 0),
                ("<C-n><down><down><pageup>", 0),
                ("<C-n><down><down><down><pageup>", 3),
                ("<C-p><pagedown><pageup>", 1),
                ("<C-p><pagedown><pagedown><pagedown>", 0),
                ("<C-p><up><pagedown>", 0),
                ("<C-p><up><up><pagedown>", 0),
                ("<C-p><pagedown>", 0),
                ("<C-p><pageup>", 1),
                ("<C-p><pageup><pageup>", 0),
                ("<C-p><pageup><pageup><pageup>", 1),
                ("<C-p><pagedown><pagedown>", 1),
            ],
        ),
    ];
    for &(matches, above, selections) in rows {
        let words: Vec<String> = (1..=matches).map(|n| format!("w{n:02}")).collect();
        let buffer = format!("{}#[x|]#\n{}\n", "\n".repeat(above), words.join(" "));
        let mut session = Session::with_zero_scrolloff(&buffer).await?;
        assert_eq!(usize::from(session.cell(0, above + 1, 0).0), above);
        for &(keys, selected) in selections {
            session.keys(&format!("Sw{keys}")).await?;
            let marked = menu(&session)
                .unwrap_or_default()
                .iter()
                .find_map(|line| line.strip_prefix(">  ").map(str::to_string));
            let expected = selected.checked_sub(1).map(|at| words[at].clone());
            assert_eq!(
                marked, expected,
                "{matches} matches, {above} lines above, {keys}"
            );
            session.keys("<esc>").await?;
        }
        session.end().await?;
    }
    Ok(())
}

/// Item 4 of ticket 98. After an Operator `[i` and `]i` show the line they
/// find and `[I` and `]I` list the lines, as they do with no Operator, and
/// the Operator runs on text of no characters: `c` goes to Insert mode.
/// Where the search has only an error message the Operator runs all the
/// same; only with no word under or after the cursor is it given up. The
/// messages and the list are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_searches_show_and_list_after_an_operator() -> anyhow::Result<()> {
    fn listing(session: &Session) -> Option<String> {
        session.app.editor.autoinfo.as_ref().map(|info| {
            info.text
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
        })
    }
    let mut session = Session::new(SEARCHED).await?;
    let before = helix_view::doc!(session.app.editor).text().to_string();
    assert_eq!(said(&mut session, "d[i").await?, "  int foo = 1;");
    assert_eq!(said(&mut session, "d]i").await?, "#define foo 3");
    assert_eq!(said(&mut session, "y[i").await?, "  int foo = 1;");
    assert_eq!(said(&mut session, "g~]i").await?, "#define foo 3");
    assert_eq!(said(&mut session, "d2[i").await?, "  int foo = 1;");
    assert_eq!(said(&mut session, "2d[i").await?, "  int foo = 1;");
    assert_eq!(said(&mut session, "\"ad3]i").await?, "/* foo */");
    assert_eq!(
        said(&mut session, "d3[i").await?,
        "E387: Match is on current line"
    );
    assert_eq!(
        said(&mut session, "d9[i").await?,
        "E389: Couldn't find pattern"
    );
    assert_eq!(
        helix_view::doc!(session.app.editor).text().to_string(),
        before
    );
    // `c` goes to Insert mode with the line shown, also where there is
    // only the error message
    assert_eq!(said(&mut session, "c[i").await?, "  int foo = 1;");
    assert_eq!(session.app.editor.mode, helix_view::document::Mode::Insert);
    session.keys("<esc>").await?;
    assert_eq!(
        said(&mut session, "c9]i").await?,
        "E389: Couldn't find pattern"
    );
    assert_eq!(session.app.editor.mode, helix_view::document::Mode::Insert);
    session.keys("<esc>").await?;
    // the lists
    session.keys("d[I").await?;
    assert_eq!(
        listing(&session).as_deref(),
        Some(
            "  1:    1 // foo in comment\n  2:    2   int foo = 1;\n  3:    3 bar foo baz\n  \
             4:    4 #define foo 3\n  5:    6    foo(bar)\n  6:    7 /* foo */\n  7:    9 end foo"
        )
    );
    session.keys("<esc>y]I").await?;
    assert_eq!(
        listing(&session).as_deref(),
        Some("  1:    4 #define foo 3\n  2:    6    foo(bar)\n  3:    7 /* foo */\n  4:    9 end foo")
    );
    // the next key takes the list away
    session.keys("<esc>").await?;
    assert_eq!(listing(&session), None);
    assert_eq!(
        helix_view::doc!(session.app.editor).text().to_string(),
        before
    );
    // with no word the Operator is given up
    assert_eq!(
        said(&mut session, "6G$c[i").await?,
        "E349: No identifier under cursor"
    );
    assert_eq!(session.app.editor.mode, helix_view::document::Mode::Normal);
    assert_eq!(
        said(&mut session, "d]I").await?,
        "E349: No identifier under cursor"
    );
    assert_eq!(listing(&session), None);
    session.end().await
}

/// Item 7 of ticket 98. A click with the mouse ends the sub-mode of `CTRL-X`
/// and a completion that goes on, with the text as it is: the key typed
/// after it is a key of Insert mode, at the place of the click. The values
/// are the Oracle's (`nvim_input` with `<LeftMouse><2,0>`).
#[tokio::test(flavor = "multi_thread")]
async fn a_click_ends_the_sub_mode_of_ctrl_x() -> anyhow::Result<()> {
    const CLICKED: &str = "fox foo\nfoal bar\nxy f#[o|]#\nlast\n";
    for (before, after, text) in [
        // `CTRL-L` is typed as the character it is, not a line looked for
        ("a<C-x>", "<C-l>", "fo\u{c}x foo\nfoal bar\nxy fo\nlast\n"),
        // `CTRL-E` copies the character below, not a line scrolled
        ("a<C-x>", "<C-e>", "foax foo\nfoal bar\nxy fo\nlast\n"),
        // the match stays, and `CTRL-N` begins a completion at the click
        ("a<C-x><C-n>", "", "fox foo\nfoal bar\nxy fox\nlast\n"),
        ("a<C-x><C-n>", "<C-n>", "foox foo\nfoal bar\nxy fox\nlast\n"),
        ("a<C-n>", "<C-n>", "foox foo\nfoal bar\nxy fox\nlast\n"),
    ] {
        let mut session = Session::new(CLICKED).await?;
        session.keys(before).await?;
        let cell = session.cell(0, 1, 2);
        session.click(cell).await;
        assert_eq!(
            session.app.editor.mode,
            helix_view::document::Mode::Insert,
            "{before}"
        );
        assert_eq!(menu(&session), None, "{before}");
        if !after.is_empty() {
            session.keys(after).await?;
        }
        assert_eq!(
            helix_view::doc!(session.app.editor).text().to_string(),
            text,
            "{before}, a click, {after}"
        );
        session.keys("<esc>").await?;
        session.end().await?;
    }
    Ok(())
}

/// Item 3 of ticket 98. `CTRL-R` with a register that holds nothing puts
/// nothing in and ends neither the sub-mode of `CTRL-X` nor a completion:
/// `CTRL-L` after it looks for a line, `CTRL-E` scrolls. With the text of a
/// register the sub-mode is over, as after any typed text. The rest is in
/// `conformance/cases/completion/ctrl-x-register.toml`; here is what the
/// Oracle does when it reads each key before the next: the text, the
/// register `.`, the first line of the window.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_r_of_a_register_that_holds_nothing_ends_nothing() -> anyhow::Result<()> {
    const TEXT: &str = "#[o|]#ne two three\nonyx line here\nfour once\n";
    for (keys, top) in [
        ("on<C-x><C-r>z<esc>", 0),
        ("on<C-x><C-r>z<C-e><esc>", 1),
        ("on<C-x><C-r>z<C-y><esc>", 0),
        ("on<C-x><C-e><C-r>z<esc>", 1),
        ("on<C-x><C-e><C-r>z<C-e><esc>", 2),
        ("on<C-x><C-e><C-r>z<C-y><esc>", 0),
    ] {
        let mut session = Session::with_zero_scrolloff(TEXT).await?;
        session.keys(&format!("\"ayl\"byiwjo{keys}")).await?;
        let editor = &session.app.editor;
        let (view, doc) = helix_view::current_ref!(editor);
        let text = doc.text().slice(..);
        assert_eq!(
            text.to_string(),
            "one two three\nonyx line here\non\nfour once\n",
            "{keys}"
        );
        let register = editor.registers.first('.', editor).unwrap_or_default();
        assert_eq!(register, "on", "{keys}");
        let first = text.char_to_line(doc.view_offset(view.id).anchor);
        assert_eq!(first, top, "{keys}");
        session.end().await?;
    }
    // the sub-mode is still there: a line is looked for, the window scrolls
    assert_eq!(
        line(TEXT, "\"ayljoon<C-x><C-r>z<C-l>").await?,
        "onyx line here"
    );
    // and it is over after the text of a register
    assert_eq!(line(TEXT, "\"ayljoon<C-x><C-r>a<C-l>").await?, "ono\u{c}");
    Ok(())
}

/// Item 9 of ticket 98 (t98-01/A2). `CTRL-X CTRL-F` takes a `$NAME` the
/// file name begins with for the value of that environment variable, if it
/// is set: the matches have the value in place of it. `CTRL-E` and going
/// past the last match put back what was typed. A variable that is not set
/// and `${NAME}` are not expanded. The register `.` holds the name as it
/// was typed, a `<BS>` for each of its characters, and the match. The values
/// are the Oracle's on the same files, each key read before the next.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_x_ctrl_f_expands_a_variable_the_name_begins_with() -> anyhow::Result<()> {
    const BUFFER: &str = "#[x|]#\ny\n";
    const NAME: &str = "VILIX_T98_COMPLETION_DIR";
    let dir = tempfile::tempdir()?;
    std::fs::create_dir_all(dir.path().join("sub"))?;
    for name in ["alpha.txt", "sub/beta.txt", "sub/bravo.txt"] {
        std::fs::write(dir.path().join(name), "")?;
    }
    let d = dir.path().to_str().unwrap().to_string();
    std::env::set_var(NAME, format!("{d}/sub"));
    let typed = |keys: &str| keys.replace("$V", &format!("${NAME}"));
    let expect = |text: &str| {
        text.replace("$V", &format!("${NAME}"))
            .replace("D/", &format!("{d}/"))
    };
    for (keys, expected) in [
        ("S$V/b<C-x><C-f>", "D/sub/beta.txt"),
        ("S$V/<C-x><C-f>", "D/sub/beta.txt"),
        ("S$V/b<C-x><C-f><C-f>", "D/sub/bravo.txt"),
        ("Sx $V/br<C-x><C-f>", "x D/sub/bravo.txt"),
        // the directory itself
        ("S$V<C-x><C-f>", "D/sub/"),
        // what was typed comes back
        ("S$V/b<C-x><C-f><C-e>", "$V/b"),
        ("S$V/b<C-x><C-f><C-f><C-f>", "$V/b"),
        ("S$V/b<C-x><C-f><C-p>", "$V/b"),
        ("S$V/zz<C-x><C-f>", "$V/zz"),
        // no variable
        ("S$VILIX_T98_NOT_SET/b<C-x><C-f>", "$VILIX_T98_NOT_SET/b"),
        ("S$V_NOT/b<C-x><C-f>", "$V_NOT/b"),
    ] {
        assert_eq!(
            line(BUFFER, &typed(keys)).await?,
            expect(expected),
            "{keys}"
        );
    }
    // `${NAME}` is no variable: the name begins after the `}`
    let braces = format!("S${{{NAME}}}/zz-no-such-file<C-x><C-f>");
    assert_eq!(
        line(BUFFER, &braces).await?,
        format!("${{{NAME}}}/zz-no-such-file")
    );
    // the register of the last insert, and the dot command
    let (found, register, _) = repeated(BUFFER, &typed("S$V/b<C-x><C-f><C-y><esc>")).await?;
    assert_eq!(found, expect("D/sub/beta.txt"));
    let backspaces = "<BS>".repeat(NAME.len() + 3);
    assert_eq!(register, expect(&format!("$V/b{backspaces}D/sub/beta.txt")));
    let (found, _, _) = repeated(BUFFER, &typed("S$V/b<C-x><C-f><esc>j.")).await?;
    assert_eq!(found, expect("D/sub/beta.txt"));
    std::env::remove_var(NAME);
    Ok(())
}
