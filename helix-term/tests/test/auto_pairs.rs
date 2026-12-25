use helix_core::{auto_pairs::DEFAULT_PAIRS, hashmap};

use super::*;

const LINE_END: &str = helix_core::NATIVE_LINE_ENDING.as_str();

fn differing_pairs() -> impl Iterator<Item = &'static (char, char)> {
    DEFAULT_PAIRS.iter().filter(|(open, close)| open != close)
}

fn matching_pairs() -> impl Iterator<Item = &'static (char, char)> {
    DEFAULT_PAIRS.iter().filter(|(open, close)| open == close)
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_basic() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            "#[\n|]#",
            format!("i{}", pair.0),
            format!("{}#[|{}]#", pair.0, pair.1),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typed_pair_can_be_skipped_or_deleted() -> anyhow::Result<()> {
    test(("#[\n|]#", "i()", "()#[|\n]#")).await?;
    test(("#[\n|]#", "i(<backspace>", "#[|\n]#")).await?;
    test(("#[\n|]#", ":inoremap x (<ret>ix", "(#[|)]#")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_whitespace() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("{}#[|{}]#", pair.0, pair.1),
            "i ",
            format!("{} #[| ]#{}", pair.0, pair.1),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_whitespace_no_pair() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        // sanity check - do not insert extra whitespace unless immediately
        // surrounded by a pair
        test((
            format!("{} #[|{}]#", pair.0, pair.1),
            "i ",
            format!("{}  #[|{}]#", pair.0, pair.1),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_whitespace_no_matching_pair() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        // sanity check - verify whitespace does not insert unless both pairs
        // are matches, i.e. no two different openers
        test((
            format!("{}#[|{}]#", pair.0, pair.0),
            "i ",
            format!("{} #[|{}]#", pair.0, pair.0),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_configured_multi_byte_chars() -> anyhow::Result<()> {
    // NOTE: these are multi-byte Unicode characters
    let pairs = hashmap!('„' => '“', '‚' => '‘', '「' => '」');

    let config = Config {
        editor: helix_view::editor::Config {
            auto_pairs: AutoPairConfig::Pairs(pairs.clone()),
            ..Default::default()
        },
        ..Default::default()
    };

    for (open, close) in pairs.iter() {
        test_with_config(
            AppBuilder::new().with_config(config.clone()),
            (
                format!("#[{}|]#", LINE_END),
                format!("i{}", open),
                format!("{}#[|{}]#{}", open, close, LINE_END),
                LineFeedHandling::AsIs,
            ),
        )
        .await?;

        test_with_config(
            AppBuilder::new().with_config(config.clone()),
            (
                format!("{}#[{}|]#{}", open, close, LINE_END),
                format!("i{}", close),
                format!("{}{}#[|{}]#", open, close, LINE_END),
                LineFeedHandling::AsIs,
            ),
        )
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_after_word() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!("foo#[{}|]#", LINE_END),
            format!("i{}", pair.0),
            format!("foo{}#[|{}]#{}", pair.0, pair.1, LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    for pair in matching_pairs() {
        test((
            format!("foo#[{}|]#", LINE_END),
            format!("i{}", pair.0),
            format!("foo{}#[|{}]#", pair.0, LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_before_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("#[f|]#oo{}", LINE_END),
            format!("i{}", pair.0),
            format!("{}#[|f]#oo{}", pair.0, LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_closer_selection_trailing_word() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!("foo{}#[|{} wor]#{}", pair.0, pair.1, LINE_END),
            format!("i{}", pair.1),
            format!("foo{}{}#[| wor]#{}", pair.0, pair.1, LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_before_eol() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("{0}#[{0}|]#", LINE_END),
            format!("i{}", pair.0),
            format!(
                "{eol}{open}#[|{close}]#{eol}",
                eol = LINE_END,
                open = pair.0,
                close = pair.1
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_auto_pairs_disabled() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test_with_config(
            AppBuilder::new().with_config(Config {
                editor: helix_view::editor::Config {
                    auto_pairs: AutoPairConfig::Enable(false),
                    ..Default::default()
                },
                ..Default::default()
            }),
            (
                format!("#[{}|]#", LINE_END),
                format!("i{}", pair.0),
                format!("{}#[|{}]#", pair.0, LINE_END),
                LineFeedHandling::AsIs,
            ),
        )
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_before_multi_code_point_graphemes() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!("hello #[👨‍👩‍👧‍👦|]# goodbye{}", LINE_END),
            format!("i{}", pair.1),
            format!("hello {}#[|👨‍👩‍👧‍👦]# goodbye{}", pair.1, LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_at_end_of_document() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test(TestCase {
            in_text: String::from(LINE_END),
            in_selection: Selection::single(LINE_END.len(), LINE_END.len()),
            in_keys: format!("i{}", pair.0),
            out_text: format!("{}{}{}", LINE_END, pair.0, pair.1),
            out_selection: Selection::single(LINE_END.len() + 1, LINE_END.len() + 2),
            line_feed_handling: LineFeedHandling::AsIs,
        })
        .await?;

        test(TestCase {
            in_text: format!("foo{}", LINE_END),
            in_selection: Selection::single(3 + LINE_END.len(), 3 + LINE_END.len()),
            in_keys: format!("i{}", pair.0),
            out_text: format!("foo{}{}{}", LINE_END, pair.0, pair.1),
            out_selection: Selection::single(LINE_END.len() + 4, LINE_END.len() + 5),
            line_feed_handling: LineFeedHandling::AsIs,
        })
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_close_inside_pair() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "{open}#[{close}|]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            format!("i{}", pair.1),
            format!(
                "{open}{close}#[|{eol}]#",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_nested_open_inside_pair() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!(
                "{open}#[{close}|]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            format!("i{}", pair.0),
            format!(
                "{open}{open}#[|{close}]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn append_basic() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("#[{}|]#", LINE_END),
            format!("a{}", pair.0),
            format!(
                "{open}#[{close}|]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn append_close_inside_pair() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "#[{open}|]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            format!("a{}", pair.1),
            format!(
                "#[{open}{close}{eol}|]#",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn append_end_of_word() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!("fo#[o|]#{}", LINE_END),
            format!("a{}", pair.0),
            format!(
                "fo#[o{open}{close}|]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn append_middle_of_word() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!("#[wo|]#rd{}", LINE_END),
            format!("a{}", pair.1),
            format!("#[wo{}r|]#d{}", pair.1, LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn append_inside_nested_pair() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!(
                "f#[oo{open}|]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            format!("a{}", pair.0),
            format!(
                "f#[oo{open}{open}{close}|]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_basic() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("{}#[|{}]#{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("#[|{}]#", LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_whitespace() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("{} #[| ]#{}", pair.0, pair.1),
            "i<backspace>",
            format!("{}#[|{}]#", pair.0, pair.1),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_whitespace_after_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("foo{} #[| ]#{}", pair.0, pair.1),
            "i<backspace>",
            format!("foo{}#[|{}]#", pair.0, pair.1),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_whitespace_no_pair() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("{}  #[|{}]#", pair.0, pair.1),
            "i<backspace>",
            format!("{} #[|{}]#", pair.0, pair.1),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_whitespace_no_matching_pair() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!("{} #[|{}]#", pair.0, pair.0),
            "i<backspace>",
            format!("{}#[|{}]#", pair.0, pair.0),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_configured_multi_byte_chars() -> anyhow::Result<()> {
    // NOTE: these are multi-byte Unicode characters
    let pairs = hashmap!('„' => '“', '‚' => '‘', '「' => '」');

    let config = Config {
        editor: helix_view::editor::Config {
            auto_pairs: AutoPairConfig::Pairs(pairs.clone()),
            ..Default::default()
        },
        ..Default::default()
    };

    for (open, close) in pairs.iter() {
        test_with_config(
            AppBuilder::new().with_config(config.clone()),
            (
                format!("{}#[|{}]#{}", open, close, LINE_END),
                "i<backspace>",
                format!("#[|{}]#", LINE_END),
                LineFeedHandling::AsIs,
            ),
        )
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_after_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            &format!("foo{}#[|{}]#", pair.0, pair.1),
            "i<backspace>",
            "foo#[|\n]#",
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_then_delete() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            "#[\n|]#\n",
            format!("ifoo{}<backspace>", pair.0),
            "foo#[\n|]#\n",
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn insert_then_delete_whitespace() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            "foo#[\n|]#",
            format!("i{}<space><backspace><backspace>", pair.0),
            "foo#[|\n]#",
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn append_then_delete() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            "fo#[o|]#",
            format!("a{}<space><backspace><backspace>", pair.0),
            "fo#[o\n|]#",
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_before_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        // sanity check unclosed pair delete
        test((
            format!("{}#[|f]#oo{}", pair.0, LINE_END),
            "i<backspace>",
            format!("#[|f]#oo{}", LINE_END),
        ))
        .await?;

        // deleting the closing pair should NOT delete the whole pair
        test((
            format!("{}{}#[|f]#oo{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("{}#[|f]#oo{}", pair.0, LINE_END),
        ))
        .await?;

        // deleting whole pair before word
        test((
            format!("{}#[|{}]#foo{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("#[|f]#oo{}", LINE_END),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_before_word_selection() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        // sanity check unclosed pair delete
        test((
            format!("{}#[|foo]#{}", pair.0, LINE_END),
            "i<backspace>",
            format!("#[|foo]#{}", LINE_END),
        ))
        .await?;

        // deleting the closing pair should NOT delete the whole pair
        test((
            format!("{}{}#[|foo]#{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("{}#[|foo]#{}", pair.0, LINE_END),
        ))
        .await?;

        // deleting whole pair before word
        test((
            format!("{}#[|{}foo]#{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("#[|foo]#{}", LINE_END),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_before_word_selection_trailing_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("foo{}#[|{} wor]#{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("foo#[| wor]#{}", LINE_END),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_before_eol() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "{eol}{open}#[|{close}]#{eol}",
                eol = LINE_END,
                open = pair.0,
                close = pair.1
            ),
            "i<backspace>",
            format!("{0}#[|{0}]#", LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_auto_pairs_disabled() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test_with_config(
            AppBuilder::new().with_config(Config {
                editor: helix_view::editor::Config {
                    auto_pairs: AutoPairConfig::Enable(false),
                    ..Default::default()
                },
                ..Default::default()
            }),
            (
                format!("{}#[|{}]#{}", pair.0, pair.1, LINE_END),
                "i<backspace>",
                format!("#[|{}]#{}", pair.1, LINE_END),
            ),
        )
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_before_multi_code_point_graphemes() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!("hello {}#[|👨‍👩‍👧‍👦]# goodbye{}", pair.1, LINE_END),
            "i<backspace>",
            format!("hello #[|👨‍👩‍👧‍👦]# goodbye{}", LINE_END),
        ))
        .await?;

        test((
            format!("hello {}{}#[|👨‍👩‍👧‍👦]# goodbye{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("hello {}#[|👨‍👩‍👧‍👦]# goodbye{}", pair.0, LINE_END),
        ))
        .await?;

        test((
            format!("hello {}#[|{}]#👨‍👩‍👧‍👦 goodbye{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("hello #[|👨‍👩‍👧‍👦]# goodbye{}", LINE_END),
        ))
        .await?;

        test((
            format!("hello {}#[|{}👨‍👩‍👧‍👦]# goodbye{}", pair.0, pair.1, LINE_END),
            "i<backspace>",
            format!("hello #[|👨‍👩‍👧‍👦]# goodbye{}", LINE_END),
        ))
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_at_end_of_document() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test(TestCase {
            in_text: format!("{}{}{}", LINE_END, pair.0, pair.1),
            in_selection: Selection::single(LINE_END.len() + 1, LINE_END.len() + 2),
            in_keys: String::from("i<backspace>"),
            out_text: String::from(LINE_END),
            out_selection: Selection::single(LINE_END.len(), LINE_END.len()),
            line_feed_handling: LineFeedHandling::AsIs,
        })
        .await?;

        test(TestCase {
            in_text: format!("foo{}{}{}", LINE_END, pair.0, pair.1),
            in_selection: Selection::single(LINE_END.len() + 4, LINE_END.len() + 5),
            in_keys: String::from("i<backspace>"),
            out_text: format!("foo{}", LINE_END),
            out_selection: Selection::single(3 + LINE_END.len(), 3 + LINE_END.len()),
            line_feed_handling: LineFeedHandling::AsIs,
        })
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_nested_open_inside_pair() -> anyhow::Result<()> {
    for pair in differing_pairs() {
        test((
            format!(
                "{open}{open}#[|{close}]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            "i<backspace>",
            format!(
                "{open}#[|{close}]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_append_basic() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "#[{eol}{open}|]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            "a<backspace>",
            format!("#[{eol}{eol}|]#", eol = LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_append_end_of_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "fo#[o{open}|]#{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            "a<backspace>",
            format!("fo#[o{}|]#", LINE_END),
            LineFeedHandling::AsIs,
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_append_inside_nested_pair() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "f#[oo{open}{open}|]#{close}{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            "a<backspace>",
            format!(
                "f#[oo{open}{close}|]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
        ))
        .await?;
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_append_middle_of_word() -> anyhow::Result<()> {
    for pair in DEFAULT_PAIRS {
        test((
            format!(
                "f#[oo{open}{open}|]#{close}{close}{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
            "a<backspace>",
            format!(
                "f#[oo{open}{close}|]#{eol}",
                open = pair.0,
                close = pair.1,
                eol = LINE_END
            ),
        ))
        .await?;
    }

    Ok(())
}

// ----- what a pair leaves to the rest of Insert mode ----------------------------
//
// A pair is made, skipped and deleted only for a key that is typed, mapped
// or executed. Text the editor inserts itself is inserted as it is.

/// The dot command, a count and `CTRL-A` insert again what the insert left,
/// also where typing the same keys would pair differently.
#[tokio::test(flavor = "multi_thread")]
async fn a_repeat_inserts_what_the_pair_left() -> anyhow::Result<()> {
    // in front of a word no pair is made for a typed `(`
    test(("#[\n|]#word\n", "i(x<esc>j.", "(x)\nw(#[x|]#)ord\n")).await?;
    // the closer that was typed over is not doubled
    test(("#[\n|]#-\n", "i(x)y<esc>j.", "(x)y\n(x)#[y|]#-\n")).await?;
    // the pair that was deleted again
    test(("#[\n|]#ab\n", "i(<backspace>z<esc>j.", "z\n#[z|]#ab\n")).await?;
    test(("#[\n|]#", "3i(<esc>", "((#[(|]#)))\n")).await?;
    test(("#[\n|]#", "i(x<esc>o<C-a><esc>", "(x)\n(#[x|]#)\n")).await?;
    Ok(())
}

/// `CTRL-R` inserts the text of a register, which nobody types.
#[tokio::test(flavor = "multi_thread")]
async fn a_register_is_inserted_as_it_is() -> anyhow::Result<()> {
    test(("#[f|]#(x\n", "yiWo<C-r>\"<esc>", "f(x\nf(#[x|]#\n")).await?;
    test(("#[f|]#(x\n", "yyo<C-r>0<esc>", "f(x\nf(x\n#[\n|]#")).await?;
    Ok(())
}

/// `CTRL-V` types one character and nothing with it; `CTRL-Y` copies one.
#[tokio::test(flavor = "multi_thread")]
async fn a_character_typed_literally_makes_no_pair() -> anyhow::Result<()> {
    test(("#[\n|]#", "i<C-v>(x<esc>", "(#[x|]#\n")).await?;
    test(("(\n#[\n|]#", "i<C-y><esc>", "(\n#[(|]#\n")).await?;
    Ok(())
}

/// `<CR>` between an opener and its closer puts the closer on a line of its
/// own and the cursor on a line between the two, one `shiftwidth` deeper as
/// `CTRL-T` counts it.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_break_opens_a_pair() -> anyhow::Result<()> {
    test((
        "#[\n|]#",
        ":set noet ts=8 sw=8<ret>i{<ret>x<esc>",
        "{\n\t#[x|]#\n}\n",
    ))
    .await?;
    // the closer keeps the indent of the line of its opener
    test((
        "    #[f|]#\n",
        ":set sw=4 et<ret>a(<ret>x<esc>",
        "    f(\n        #[x|]#\n    )\n",
    ))
    .await?;
    // not between the two
    test(("#[\n|]#", "i(x<ret>y<esc>", "(x\n#[y|]#)\n")).await?;
    // it is one change to undo, and one to repeat
    test(("#[\n|]#", "i{<ret>x<esc>u", "#[\n|]#")).await?;
    test((
        "#[\n|]#-\n",
        ":set noet ts=8 sw=8<ret>i{<ret>x<esc>G.",
        "{\n\tx\n}\n{\n\t#[x|]#\n}-\n",
    ))
    .await?;
    // the line break of a register is no key
    test(("#[(|]#\n)\n", "yyji<C-r>0<esc>", "(\n(\n#[)|]#\n")).await?;
    // with no auto-pairs a line break is a line break
    let mut config = helpers::test_config();
    config.editor.auto_pairs = AutoPairConfig::Enable(false);
    test_with_config(
        AppBuilder::new().with_config(config),
        ("(#[)|]#\n", "i<ret>x<esc>", "(\n#[x|]#)\n"),
    )
    .await?;
    Ok(())
}

// ----- the pairs of a language --------------------------------------------------

/// Merge overrides as for a user's `languages.toml`.
fn with_languages(languages: &str) -> AppBuilder {
    AppBuilder::new().with_lang_loader(helpers::test_syntax_loader(Some(languages.into())))
}

/// A language with pairs of its own has those and not the ones of the
/// editor; another language keeps the ones of the editor.
#[tokio::test(flavor = "multi_thread")]
async fn a_language_has_pairs_of_its_own() -> anyhow::Result<()> {
    let custom = "[[language]]\nname = \"json\"\n[language.auto-pairs]\n'<' = '>'\n";
    test_with_config(
        with_languages(custom),
        ("#[\n|]#", ":lang json<ret>i<lt>(<esc>", "<#[(|]#>\n"),
    )
    .await?;
    test_with_config(
        with_languages(custom),
        ("#[\n|]#", ":lang toml<ret>i<lt>(<esc>", "<#[(|]#)\n"),
    )
    .await?;
    // a language that has no grammar
    let plain =
        "[[language]]\nname = \"plain\"\nscope = \"text.plain\"\nfile-types = [\"plain\"]\n\
                 [language.auto-pairs]\n'<' = '>'\n";
    test_with_config(
        with_languages(plain),
        ("#[\n|]#", ":lang plain<ret>i<lt>(<esc>", "<#[(|]#>\n"),
    )
    .await?;
    Ok(())
}

/// A language replaces even a custom editor table, but cannot opt back
/// in when the editor setting is false.
#[tokio::test(flavor = "multi_thread")]
async fn a_language_overrides_a_custom_table_but_not_global_false() -> anyhow::Result<()> {
    let json = "[[language]]\nname = 'json'\n[language.auto-pairs]\n'<' = '>'\n";
    let custom = "[editor.auto-pairs]\n'«' = '»'\n";
    for (editor, keys, expected) in [
        (custom, "i<lt>«<esc>", "<#[«|]#»\n"),
        (custom, ":lang json<ret>i<lt>«<esc>", "<#[«|]#>\n"),
        (
            "[editor]\nauto-pairs = false\n",
            ":lang json<ret>i<lt>«<esc>",
            "<#[«|]#\n",
        ),
    ] {
        let parsed = Config::load(Ok(&editor.to_owned()), Err(Default::default())).unwrap();
        let mut config = helpers::test_config();
        config.editor.auto_pairs = parsed.editor.auto_pairs;
        test_with_config(
            with_languages(json).with_config(config),
            ("#[\n|]#", keys, expected),
        )
        .await?;
    }
    Ok(())
}

/// `auto-pairs = false` for a language: no pairs there, with the pairs of
/// the editor on.
#[tokio::test(flavor = "multi_thread")]
async fn a_language_turns_pairs_off() -> anyhow::Result<()> {
    let off = "[[language]]\nname = \"json\"\nauto-pairs = false\n";
    test_with_config(
        with_languages(off),
        ("#[\n|]#", ":lang json<ret>i(<esc>", "#[(|]#\n"),
    )
    .await?;
    // `<BS>` takes one character
    test_with_config(
        with_languages(off),
        ("(#[)|]#\n", ":lang json<ret>i<backspace><esc>", "#[)|]#\n"),
    )
    .await?;
    test_with_config(
        with_languages(off),
        ("#[\n|]#", ":lang toml<ret>i(<esc>", "#[(|]#)\n"),
    )
    .await?;
    Ok(())
}
