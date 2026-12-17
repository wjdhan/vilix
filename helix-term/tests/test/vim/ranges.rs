use super::misc::Session;
use helix_view::document::Mode;

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ranges_shell_pipe_confirms_each_input_once() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("log");
    let command = format!(
        "pipe printf '[' >> '{0}'; tee -a '{0}' | tr a-z A-Z; printf ']' >> '{0}'",
        log.display()
    );
    let mut s = Session::new("#[a|]#é\nq skip bé\nq\n").await?;
    let entry = "\\mm[a-z]é\\nq<ret>x";
    s.keys(entry).await?;
    s.paste(&command).await?;
    assert!(!log.exists());
    s.keys("<esc><esc>qa").await?;
    assert!(!log.exists());
    s.keys(entry).await?;
    s.paste(&command).await?;
    s.keys("<ret>q").await?;
    assert_eq!(text(&s), "Aé\nQ skip Bé\nQ\n");
    s.keys("u@a").await?;
    visible(&s, "Shell disabled during range replay");
    assert_eq!(text(&s), "aé\nq skip bé\nq\n");
    assert_eq!(std::fs::read_to_string(log)?, "[aé\nq][bé\nq]");
    s.end().await
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ranges_shell_failure_leaves_prior_undo_and_warns_about_effects() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("calls");
    let mut s = Session::new("#[x|]# a b c\n").await?;
    s.keys("rX\\mm[a-c]<ret>x").await?;
    s.paste(&format!("pipe value=$(cat); echo \"$value\" >> '{}'; echo changed; echo diagnostic >&2; test \"$value\" != b", log.display())).await?;
    s.keys("<ret>").await?;
    visible(&s, "external effects cannot be undone");
    assert_eq!(text(&s), "X a b c\n");
    assert_eq!(std::fs::read_to_string(log)?, "a\nb\n");
    s.keys("<esc><esc>u").await?;
    assert_eq!(text(&s), "x a b c\n");
    s.end().await
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ranges_shell_readonly_and_expired_edits_spawn_nothing() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("calls");
    let command = format!("pipe tee '{}'", log.display());
    let mut s = Session::new("#[a|]# b\n").await?;
    s.keys(":set readonly<ret>\\mx").await?;
    s.paste(&command).await?;
    s.keys("<ret>").await?;
    visible(&s, "read-only");
    assert!(!log.exists());
    s.keys("<esc><esc>:set noreadonly<ret>\\mx").await?;
    s.paste(&command).await?;
    let (view, doc) = helix_view::current!(s.app.editor);
    let tx = helix_core::Transaction::change(doc.text(), [(0, 0, Some("new ".into()))].into_iter());
    doc.apply(&tx, view.id);
    s.keys("<ret>").await?;
    visible(&s, "expired");
    assert!(!log.exists());
    assert_eq!(text(&s), "new a b\n");
    s.end().await
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ranges_shell_keep_then_place_stdout() -> anyhow::Result<()> {
    for (op, expected) in [("before", "a Bb Cc\n"), ("after", "a bB cC\n")] {
        let mut s = Session::new("#[a|]# b c\n").await?;
        s.keys("\\mm[a-z]<ret>xkeep grep -qv a<ret>").await?;
        visible(&s, "Ranges 1/2");
        s.keys("x").await?;
        s.paste(&format!("{op} tr a-z A-Z; echo diagnostic >&2"))
            .await?;
        s.keys("<ret>").await?;
        assert_eq!(text(&s), expected);
        s.keys("u").await?;
        assert_eq!(text(&s), "a b c\n");
        s.end().await?;
    }
    Ok(())
}

fn text(s: &Session) -> String {
    helix_view::doc!(s.app.editor).text().to_string()
}
fn visible(s: &Session, label: &str) {
    let screen = s.app.screen().join("\n");
    assert!(screen.contains(label), "missing {label} in {screen}");
}
#[tokio::test(flavor = "multi_thread")]
async fn ranges_record_and_replay_at_current_matches() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at bee cat\n").await?;
    s.keys("qa:ranges<ret>mcat<ret>rZ<ret>q").await?;
    assert_eq!(text(&s), "Z bee Z\n");
    s.keys("A cat<esc>qb@aq").await?;
    assert_eq!(text(&s), "Z bee Z Z\n");
    assert_eq!(cursor(&s), 8);
    s.keys("u").await?;
    assert_eq!(text(&s), "Z bee Z cat\n");
    s.keys("<C-r>A cat<esc>@b").await?;
    assert_eq!(text(&s), "Z bee Z Z Z\n");
    // Replaying again has no matches: stop the macro, release the session.
    s.keys("@a").await?;
    visible(&s, "No matches");
    s.keys("A!<esc>").await?;
    assert_eq!(text(&s), "Z bee Z Z Z!\n");
    s.end().await
}

/// A recipe that is refused on replay leaves none of its keys on the
/// statusline as keys that are still waited for.
#[tokio::test(flavor = "multi_thread")]
async fn ranges_refused_replay_shows_no_pending_keys() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at bee cat\n").await?;
    s.keys("qa\\mmcat<ret>rZ<ret>q").await?;
    assert_eq!(text(&s), "Z bee Z\n");
    assert_eq!(s.app.editor.pending_keys, "");
    // the recipe has no match now
    s.keys("@a").await?;
    visible(&s, "No matches");
    assert_eq!(s.app.editor.pending_keys, "");
    assert_eq!(text(&s), "Z bee Z\n");
    // one that runs leaves none either
    s.keys("u@a").await?;
    assert_eq!(text(&s), "Z bee Z\n");
    assert_eq!(s.app.editor.pending_keys, "");
    // nor does an external step that a replay refuses
    s.keys("qb\\mmZ<ret>xpipe cat<ret>q@b").await?;
    visible(&s, "Shell disabled during range replay");
    assert_eq!(s.app.editor.pending_keys, "");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_replay_keeps_pasted_prompt_arguments_literal() -> anyhow::Result<()> {
    let mut s = Session::new("#[x|]# x\n").await?;
    s.keys("qa\\mmx<ret>r").await?;
    s.paste("q\n\t:Z").await?;
    s.keys("<ret>qu@a").await?;
    assert_eq!(text(&s), "q\n\t:Z q\n\t:Z\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_replay_uses_corrected_argument_not_rejected_confirmation() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at dog fox\n").await?;
    s.keys("w\"cyiwqa\\mmcat<ret>treplace b<ret><backspace>c<ret>qu")
        .await?;
    s.keys("$\"byiw@a").await?;
    assert_eq!(text(&s), "dog dog fox\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_cancelled_transfer_never_applies_later_available_register() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at dog\n").await?;
    s.keys("qa\\mmcat<ret>treplace b<ret><esc><esc>q").await?;
    s.keys("w\"byiw@a").await?;
    assert_eq!(text(&s), "cat dog\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_expired_recording_cannot_apply_on_replay() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at\n").await?;
    s.keys("qa\\mmcat<ret>rZ").await?;
    let (view, doc) = helix_view::current!(s.app.editor);
    let tx =
        helix_core::Transaction::change(doc.text(), [(0, 0, Some("before ".into()))].into_iter());
    doc.apply(&tx, view.id);
    s.keys("<ret>").await?;
    visible(&s, "expired");
    s.keys("q@a").await?;
    assert_eq!(text(&s), "before cat\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_replayed_yank_and_cancel_preserve_vim_change() -> anyhow::Result<()> {
    use helix_view::register::{Content, RegisterKind::Charwise};
    let mut s = Session::new("#[a|]# bee cat cat\n").await?;
    s.keys("rXqa\\mmcat<ret>tjoin b ,<ret>q2@a.").await?;
    assert_eq!(text(&s), "X bee Xat cat\n");
    assert_eq!(
        s.app.editor.registers.content(Some('b'), &s.app.editor),
        Some(Content::new("cat,cat", Charwise))
    );
    s.keys("0qc:ranges<ret>mbee<ret>rdiscard<esc><esc>qw@c.")
        .await?;
    assert_eq!(text(&s), "X Xee Xat cat\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_transfer_fragments_across_sessions() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]# bee: X X X\n").await?;
    s.keys("\\mma|bee<ret>tstore<ret>\\mmX<ret>treplace fragments<ret>")
        .await?;
    assert_eq!(text(&s), "a bee: a bee bee\n");
    s.keys("u").await?;
    assert_eq!(text(&s), "a bee: X X X\n");
    // One target uses only the first saved value. Reuse the same store again.
    s.keys("\\mmX<ret>fonly<ret>tbefore fragments<ret>").await?;
    assert_eq!(text(&s), "a bee: aX X X\n");
    s.keys("u\\mma|bee<ret>tafter fragments<ret>").await?;
    assert_eq!(text(&s), "aa beebee: X X X\n");
    s.end().await
}

/// What the registers `#` and `.` of the pinned editor gave a put on
/// several selections, as sources that are no register: Vim's `#` and `.`
/// are other things.
#[tokio::test(flavor = "multi_thread")]
async fn ranges_put_the_numbers_and_the_text_of_the_targets() -> anyhow::Result<()> {
    use helix_view::register::{Content, RegisterKind::Charwise};
    let mut s = Session::new("#[a|]# bee: X X X\n").await?;
    // a yank of Vim's and a store of the session, which no source below writes
    s.keys("yl\\mma|bee<ret>tstore<ret>").await?;
    for (transfer, expected) in [
        ("replace indices", "a bee: 1 2 3\n"),
        ("before indices", "a bee: 1X 2X 3X\n"),
        ("after indices", "a bee: X1 X2 X3\n"),
    ] {
        s.keys(&format!("\\mmX<ret>t{transfer}")).await?;
        // nothing is changed before Enter
        assert_eq!(text(&s), "a bee: X X X\n");
        s.keys("<ret>").await?;
        assert_eq!(text(&s), expected);
        s.keys("u").await?;
        assert_eq!(text(&s), "a bee: X X X\n");
    }
    // the numbers are those of the targets that are left, in their order
    s.keys("\\mmX<ret>fdrop<ret>treplace indices<ret>").await?;
    assert_eq!(text(&s), "a bee: X 1 2\n");
    s.keys("u").await?;
    for transfer in ["after targets", "before targets"] {
        s.keys(&format!("\\mma|bee<ret>t{transfer}<ret>")).await?;
        assert_eq!(text(&s), "aa beebee: X X X\n");
        s.keys("u").await?;
    }
    s.keys("\\mmX<ret>treplace targets<ret>").await?;
    visible(&s, "Use before|after targets");
    s.keys("<esc><esc>").await?;
    assert_eq!(text(&s), "a bee: X X X\n");
    // whole lines go above and below their lines
    s.keys("V\\mtafter targets<ret>").await?;
    assert_eq!(text(&s), "a bee: X X X\na bee: X X X\n");
    s.keys("u").await?;
    // a recorded register numbers the matches of the text it is run in
    s.keys("qq\\mmX<ret>tafter indices<ret>qu:s/bee/X/<ret>@q")
        .await?;
    assert_eq!(text(&s), "a X1: X2 X3 X4\n");
    let held = |s: &Session, n| s.app.editor.registers.content(n, &s.app.editor);
    assert_eq!(held(&s, None), Some(Content::new("a", Charwise)));
    assert_eq!(s.app.editor.range_fragments, ["a", "bee"]);
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_transfer_typed_registers_and_history() -> anyhow::Result<()> {
    use helix_view::register::{
        Content,
        RegisterKind::{Charwise, Linewise},
    };
    let mut s = Session::new("#[q|]#\na bee\nX X\n").await?;
    s.keys("yy\"bylrK\\mma|bee<ret>flast<ret>tmain a<ret>")
        .await?;
    let held = |s: &Session, n| s.app.editor.registers.content(Some(n), &s.app.editor);
    assert_eq!(held(&s, 'a'), Some(Content::new("bee", Charwise)));
    s.keys("\\mma|bee<ret>tjoin c<ret>\\mma|bee<ret>tjoin d ,<ret>")
        .await?;
    assert_eq!(held(&s, 'c'), Some(Content::new("a\nbee", Charwise)));
    assert_eq!(held(&s, 'd'), Some(Content::new("a,bee", Charwise)));
    s.keys("u").await?; // undo rK, not a yank
    assert_eq!(text(&s), "q\na bee\nX X\n");
    s.keys("ggV\\mtmain e<ret>\\mmX<ret>tbefore e<ret>").await?;
    assert_eq!(held(&s, 'e'), Some(Content::new("q\n", Linewise)));
    assert_eq!(text(&s), "q\na bee\nq\nq\nX X\n");
    s.keys("u\\mmX<ret>tmain a<esc>tafter z<ret>").await?;
    visible(&s, "Empty register z");
    s.keys("<esc><esc>").await?;
    assert_eq!(held(&s, 'a'), Some(Content::new("bee", Charwise)));
    assert_eq!(held(&s, 'b'), Some(Content::new("q", Charwise)));
    assert_eq!(held(&s, '\"'), held(&s, 'b'));
    assert_eq!(held(&s, '0'), Some(Content::new("q\n", Linewise)));
    assert_eq!(held(&s, '1'), None);
    s.end().await
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ranges_replay_refuses_external_transfer_and_stops_trailing_keys() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let log = temp.path().join("published");
    let mut config = super::test_config();
    config.editor.clipboard_provider = serde_json::from_value(serde_json::json!({"custom":{
        "paste":{"command":"tee", "args":["-a", log]}, "yank":{"command":"false"}
    }}))?;
    let mut s = Session::of(
        super::AppBuilder::new()
            .with_config(config)
            .with_input_text("#[c|]#at cat\n")
            .build()?,
    )
    .await?;
    s.keys("qa\\mmcat<ret>tjoin + ,<ret>lxq").await?;
    assert_eq!(std::fs::read_to_string(&log)?, "cat,cat");
    s.keys("u@a").await?;
    visible(&s, "External clipboard disabled during range replay");
    assert_eq!(std::fs::read_to_string(&log)?, "cat,cat");
    assert_eq!(text(&s), "cat cat\n");
    s.end().await
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ranges_transfer_failed_publish_keeps_fragments_and_registers() -> anyhow::Result<()> {
    let mut config = super::test_config();
    config.editor.clipboard_provider = serde_json::from_value(serde_json::json!({"custom":{
        "yank":{"command":"false"},
        // Exercise command failure, not a scheduling race with a closed stdin.
        "paste":{"command":"sh", "args":["-c", "cat >/dev/null; exit 1"]}
    }}))?;
    let mut s = Session::of(
        super::AppBuilder::new()
            .with_config(config)
            .with_input_text("#[a|]# bee X\n")
            .build()?,
    )
    .await?;
    s.keys("\\mma|bee<ret>tstore<ret>\\mmX<ret>tstore *<ret>")
        .await?;
    visible(&s, "endpoint unavailable");
    s.keys("<esc>tjoin +<ret>").await?;
    visible(&s, "provider command failed");
    s.keys("<esc>treplace +<ret>").await?;
    visible(&s, "provider command failed");
    assert_eq!(text(&s), "a bee X\n");
    for name in ['+', '*', '0', '1'] {
        assert!(s.app.editor.registers.stored(name).is_none());
    }
    s.keys("<esc>treplace fragments<ret>").await?;
    assert_eq!(text(&s), "a bee a\n");
    s.end().await
}

fn cursor(s: &Session) -> usize {
    let (view, doc) = helix_view::current_ref!(s.app.editor);
    doc.selection(view.id)
        .primary()
        .cursor(doc.text().slice(..))
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_rotate_unequal_payload_tracks_primary() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]# bee\ncatnap\n").await?;
    s.keys("\\mm\\w+<ret>fnext<ret>oright").await?;
    visible(&s, "catnap | a | bee");
    assert_eq!(text(&s), "a bee\ncatnap\n");
    s.keys("<ret>").await?;
    assert_eq!(text(&s), "catnap a\nbee\n");
    assert_eq!(cursor(&s), 9);
    s.keys("u").await?;
    assert_eq!(text(&s), "a bee\ncatnap\n");
    s.keys("<C-r>").await?;
    assert_eq!(text(&s), "catnap a\nbee\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_align_each_head_column_and_follow_padded_primary() -> anyhow::Result<()> {
    let mut s = Session::new("#[I|]#    I  II I\nIIIIIIIII\nIIIII\nIIIIIIIII\n").await?;
    s.keys("\\mmI<ret>orubbish<ret>").await?;
    visible(&s, "Choose a named operation");
    s.keys("<esc>oalign<ret>").await?;
    assert_eq!(
        text(&s),
        "I    I  II I\nI    I  II IIIII\nI    I  II I\nI    I  II IIIII\n"
    );
    s.end().await?;
    let mut s = Session::new("#[a|]# b\n界界 long\n").await?;
    s.keys("\\mmb|long<ret>oalign<ret>").await?;
    assert_eq!(text(&s), "a       b\n界界 long\n");
    assert_eq!(cursor(&s), 8);
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_align_accounts_for_tabs_after_earlier_padding() -> anyhow::Result<()> {
    // After aligning the first X, the tab on row one shrinks by two cells.
    // Treating the original tab width as fixed would misalign the second X.
    let mut s = Session::new("#[X|]#\tX\n  X  X\n").await?;
    s.keys(":set tabstop=4<ret>\\mmX<ret>oalign<ret>").await?;
    assert_eq!(text(&s), "  X\t X\n  X  X\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_named_transforms_on_fragments() -> anyhow::Result<()> {
    for (operation, expected, primary) in [
        ("left", "BEE,cat aa", 8),
        ("left 2", "cat,aa BEE", 4),
        ("right 2", "BEE,cat aa", 8),
        ("reverse", "cat,BEE aa", 8),
        ("reverse 2", "aa,BEE cat", 0),
        ("sort", "BEE,aa cat", 0),
        ("sort fold", "aa,BEE cat", 0),
        ("sort fold-desc", "cat,BEE aa", 0),
        ("sort desc", "cat,aa BEE", 0),
        ("toggle", "AA,bee CAT", 0),
        ("upper", "AA,BEE CAT", 0),
        ("lower", "aa,bee cat", 0),
        ("fill Q", "QQ,QQQ QQQ", 0),
        ("surround (", "(aa),(BEE) (cat)", 0),
        ("surround ]", "[aa],[BEE] [cat]", 0),
        ("surround '", "'aa','BEE' 'cat'", 0),
    ] {
        let mut s = Session::new("#[a|]#a,BEE cat\n").await?;
        s.keys(&format!("\\mm\\w+<ret>o{operation}<ret>")).await?;
        assert_eq!(text(&s), format!("{expected}\n"), "{operation}");
        assert_eq!(cursor(&s), primary, "{operation}");
        s.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_repeated_rotation_and_identity_do_not_mask_undo() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]# b c d e\n").await?;
    s.keys("\\mm\\w<ret>oright<ret>\\mm\\w<ret>oright<ret>")
        .await?;
    assert_eq!(text(&s), "d e a b c\n");
    s.keys("\\mm\\w<ret>oleft<ret>\\mm\\w<ret>oreverse 2<ret>u")
        .await?;
    assert_eq!(text(&s), "d e a b c\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_explicit_append_and_case_preserve_register_and_change() -> anyhow::Result<()> {
    let mut s = Session::new("#[q|]# ß! é!\n").await?;
    s.keys("ylrX\\mmß|é<ret>flast<ret>a?").await?;
    visible(&s, "? | ?");
    s.keys("<ret>").await?;
    assert_eq!(text(&s), "X ß?! é?!\n");
    assert_eq!(cursor(&s), 6);
    s.keys("u\\mmß|é<ret>flast<ret>oupper<ret>").await?;
    assert_eq!(text(&s), "X SS! É!\n");
    assert_eq!(cursor(&s), 6);
    s.keys(".p").await?;
    assert_eq!(text(&s), "X SS! Xq!\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_split_filter_scoped_edit() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#1,b2 outside\na3,c4 outside\n").await?;
    s.keys("<C-v>4lj:ranges<ret>m.+<ret>s,<ret>").await?;
    visible(&s, "Ranges 3/4");
    s.keys("k[<ret>").await?;
    visible(&s, "Ranges 3/4");
    visible(&s, "Invalid regex");
    s.keys("<esc>kabsent<ret>rZ<ret>").await?;
    visible(&s, "Ranges 3/4");
    visible(&s, "No matches");
    assert_eq!(text(&s), "a1,b2 outside\na3,c4 outside\n");
    s.keys("<esc>k[ab]<ret>d^b<ret>rZ<ret>").await?;
    assert_eq!(text(&s), "Z,b2 outside\nZ,c4 outside\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_preview_apply_undo_redo() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at bee cat\ndog cat\n").await?;
    s.keys(":ranges<ret>mcat<ret>").await?;
    visible(&s, "Ranges 1/3");
    for (y, line, hits, plain) in [
        (0, "cat bee cat", vec![1, 9], 5),
        (1, "dog cat", vec![5], 1),
    ] {
        let row = &s.app.screen()[y];
        let x = row.split_once(line).unwrap().0.chars().count() as u16;
        let style = |col| s.app.screen_style(x + col, y as u16).unwrap();
        for hit in hits {
            assert_ne!(style(hit), style(plain), "unpainted match in {row}");
        }
    }
    assert_eq!(text(&s), "cat bee cat\ndog cat\n");
    s.keys("rZ<ret>").await?;
    assert_eq!(text(&s), "Z bee Z\ndog Z\n");
    assert_eq!(cursor(&s), 0);
    assert_eq!(s.app.editor.mode, Mode::Normal);
    s.keys("u").await?;
    assert_eq!(text(&s), "cat bee cat\ndog cat\n");
    s.keys("<C-r>").await?;
    assert_eq!(text(&s), "Z bee Z\ndog Z\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_block_cancel_and_match_only_actual_slices() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at cat\ncat cat\n").await?;
    s.keys("<C-v>llj:ranges<ret>mcat<ret>").await?;
    visible(&s, "Ranges 2/2");
    s.keys("mnomatch<ret>").await?;
    visible(&s, "No matches");
    s.keys("<esc>m[<ret>").await?;
    visible(&s, "Invalid regex");
    s.keys("<esc>rwrong<esc>").await?;
    visible(&s, "Ranges 2/2");
    s.keys("<esc>").await?;
    assert_eq!(s.app.editor.mode, Mode::VisualBlock);
    assert_eq!(cursor(&s), 10);
    s.keys("\\mmcat<ret>r").await?;
    s.paste("X\nY").await?;
    s.keys("<ret>").await?;
    assert_eq!(text(&s), "X\nY cat\nX\nY cat\n");
    assert_eq!(cursor(&s), 8);
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_visual_scopes_and_overlapping_unicode_matches() -> anyhow::Result<()> {
    for (entry, expected) in [
        ("vll\\m", "Z cat\ncat cat\n"),
        ("V:ranges<ret>", "Z Z\ncat cat\n"),
    ] {
        let mut s = Session::new("#[c|]#at cat\ncat cat\n").await?;
        s.keys(&format!("{entry}mcat<ret>rZ<ret>")).await?;
        assert_eq!(text(&s), expected);
        s.end().await?;
    }
    // Two codepoints in the first grapheme round onto one span; the next
    // grapheme stays a separate, adjacent target. Empty sites do not eat text.
    let mut s = Session::new("#[é|]#a\n").await?;
    s.keys(":ranges<ret>m.<ret>").await?;
    visible(&s, "Ranges 1/2");
    s.keys("rQ<ret>").await?;
    assert_eq!(text(&s), "QQ\n");
    s.keys("u:ranges<ret>m^<ret>i!<ret>").await?;
    assert_eq!(text(&s), "!éa\n");
    s.keys("uvl\\mm<ret>i!<ret>").await?;
    assert_eq!(text(&s), "!é!a!\n");
    s.keys(":ranges<ret>m!<ret>r<ret>").await?;
    assert_eq!(text(&s), "éa\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_adjacent_targets_share_one_boundary_site() -> anyhow::Result<()> {
    let mut s = Session::new("#[é|]#字\n").await?;
    s.keys("vl\\mm.<ret>fflip<ret>").await?;
    visible(&s, "Ranges 1/2 backward");
    s.keys("m<ret>").await?;
    visible(&s, "Ranges 1/3");
    s.keys("i!<ret>").await?;
    assert_eq!(text(&s), "!é!字!\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_split_discards_overlapping_rounded_delimiters() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#éxb tail\n").await?;
    s.keys("v4l\\mse|́x<ret>").await?;
    visible(&s, "Ranges 1/2");
    s.keys("rQ<ret>").await?;
    assert_eq!(text(&s), "QéxQtail\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_refine_line_fragments() -> anyhow::Result<()> {
    let mut s = Session::new("#[ |]# a \n   \n é \nuntouched\n").await?;
    s.keys("Vjj\\mflines<ret>").await?;
    visible(&s, "Ranges 1/3");
    s.keys("ftrim<ret>").await?;
    visible(&s, "Ranges 1/2");
    s.keys("rQ<ret>").await?;
    assert_eq!(text(&s), "  Q \n   \n Q \nuntouched\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_merge_line_bounds_and_choose_primary() -> anyhow::Result<()> {
    // Same three words: merging across gaps differs from merging only touching spans.
    for (op, count, expected) in [
        ("merge", "1/1", "Q\n"),
        ("consecutive", "1/2", "Q Q\n"),
        ("last", "3/3", "QQ Q\n"),
    ] {
        let mut s = Session::new("#[a|]#b c\n").await?;
        s.keys(&format!(":ranges<ret>m\\w<ret>f{op}<ret>")).await?;
        visible(&s, &format!("Ranges {count}"));
        s.keys("rQ<ret>").await?;
        assert_eq!(text(&s), expected);
        if op == "last" {
            assert_eq!(cursor(&s), 3);
        }
        s.end().await?;
    }
    for (op, expected) in [("extend", "Qend\n"), ("shrink", "ab\nQcd\nend\n")] {
        let mut s = Session::new("a#[b|]#\nmiddle\ncd\nend\n").await?;
        s.keys(&format!("vjj0\\mf{op}<ret>rQ<ret>")).await?;
        assert_eq!(text(&s), expected);
        s.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_primary_and_direction_do_not_rotate_text() -> anyhow::Result<()> {
    let mut s = Session::new("#[é|]#a βb 字c\n").await?;
    s.keys(":ranges<ret>m\\S+<ret>fprev<ret>").await?;
    visible(&s, "Ranges 3/3 forward");
    s.keys("ffirst<ret>fnext<ret>fflip<ret>").await?;
    visible(&s, "Ranges 2/3 backward");
    s.keys("fdrop<ret>").await?;
    visible(&s, "Ranges 2/2 backward");
    s.keys("fonly<ret>fdrop<ret>").await?;
    visible(&s, "No targets");
    s.keys("<esc>fforward<ret>fcollapse<ret>i!<ret>").await?;
    assert_eq!(text(&s), "éa βb 字!c\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_copy_visual_columns_and_skip_short_rows() -> anyhow::Result<()> {
    for (entry, op, count) in [("vl", "below", "2/2"), ("G0lvh", "above", "1/2")] {
        let mut s = Session::new("#[é|]#a!\n\nβb?\n").await?;
        s.keys(&format!("{entry}\\mf{op}<ret>")).await?;
        visible(
            &s,
            &format!(
                "Ranges {count} {}",
                if op == "above" { "backward" } else { "forward" }
            ),
        );
        s.keys("rQ<ret>").await?;
        assert_eq!(text(&s), "Q!\n\nQ?\n");
        s.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_duplicate_twice_preserves_order() -> anyhow::Result<()> {
    // Frozen test_selection_duplication, using a backwards first word slice.
    let mut s = Session::new("l#[o|]#rem\nipsum\ndolor\n").await?;
    s.keys("vh\\mfbelow<ret>fbelow<ret>").await?;
    visible(&s, "Ranges 3/3 backward");
    s.keys("rQ<ret>").await?;
    assert_eq!(text(&s), "Qrem\nQsum\nQlor\n");
    assert_eq!(cursor(&s), 10);
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_preserve_dot_register_and_refuse_readonly() -> anyhow::Result<()> {
    let mut s = Session::new("#[x|]# cat cat\n").await?;
    s.keys("ylrA:ranges<ret>mcat<ret>rZ<ret>.").await?;
    assert_eq!(text(&s), "A A Z\n");
    s.keys("p:set readonly<ret>:ranges<ret>mrubbish<esc>rBAD<ret>")
        .await?;
    assert_eq!(text(&s), "A Ax Z\n");
    visible(&s, "read-only");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_follow_effective_leader_and_respect_a_shadow() -> anyhow::Result<()> {
    let config = "mapleader=',,'\n[editor]\ntimeout=false\n";
    let mut s = Session::of(
        super::leader::configured(config)?
            .with_input_text("#[c|]#at\n")
            .build()?,
    )
    .await?;
    s.keys(",,").await?;
    visible(&s, "Inspect and edit ranges");
    s.keys("m").await?;
    visible(&s, "Ranges 1/1");
    s.keys("<esc>:nnoremap ,,m <lt>Nop<gt><ret>,,m").await?;
    assert!(!s.app.screen().join("\n").contains("Ranges 1/1"));
    s.keys(":nunmap ,,m<ret>,,").await?;
    assert!(!s
        .app
        .screen()
        .join("\n")
        .contains("Inspect and edit ranges"));
    s.keys("<esc>:range<tab><ret>").await?;
    visible(&s, "Ranges 1/1");
    s.keys("<esc>,,?ranges<ret>").await?;
    visible(&s, "Ranges 1/1");
    s.keys("<esc>:help :ranges<ret>").await?;
    let doc = helix_view::doc!(s.app.editor);
    let line = doc.text().char_to_line(cursor(&s));
    assert!(doc.text().line(line).to_string().starts_with(":ranges "));
    s.keys(":helpclose<ret>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_backwards_area_cancel_retains_the_moving_head() -> anyhow::Result<()> {
    let mut s = Session::new("ca#[t|]# bee\n").await?;
    s.keys("vhh\\mmcat<ret>").await?;
    visible(&s, "Ranges 1/1 backward");
    s.keys("<esc>l").await?;
    assert_eq!(cursor(&s), 1);
    assert_eq!(s.app.editor.mode, Mode::Visual);
    s.keys("d").await?;
    assert_eq!(text(&s), "c bee\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_expire_on_an_external_edit() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at cat\n").await?;
    s.keys(":ranges<ret>mcat<ret>rZ").await?;
    // Simulate a document edit arriving while this layer owns the keyboard.
    let (view, doc) = helix_view::current!(s.app.editor);
    let tx =
        helix_core::Transaction::change(doc.text(), [(0, 0, Some("before ".into()))].into_iter());
    doc.apply(&tx, view.id);
    s.keys("<ret>").await?;
    assert_eq!(text(&s), "before cat cat\n");
    visible(&s, "expired");
    s.end().await
}

const SERVED: &str = "one\ntwo\ntag\nfour\ntype\nsix\n";

fn buffer(app: &helix_term::application::Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}
fn shown(app: &helix_term::application::Application, label: &str) -> bool {
    app.screen().join("\n").contains(label)
}

/// The references the server gives are places of two files, in no order.
/// Those of this document are the targets; the list `grr` makes is not.
#[tokio::test(flavor = "multi_thread")]
async fn reference_ranges_edit_only_this_document() -> anyhow::Result<()> {
    let (_file, mut app) = super::lsp::scripted_text(SERVED).await?;
    super::test_key_sequences(
        &mut app,
        vec![
            (
                Some("jj:reference-ranges<ret>"),
                Some(&|app| {
                    assert!(shown(app, "Ranges 1/3 forward"), "{:?}", app.screen());
                    assert_eq!(app.editor.tree.views().count(), 1);
                    assert_eq!(buffer(app), SERVED);
                }),
            ),
            (
                Some("rZ<ret>"),
                Some(&|app| {
                    assert_eq!(buffer(app), "one\nZwZ\ntag\nZour\ntype\nsix\n");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (Some("u"), Some(&|app| assert_eq!(buffer(app), SERVED))),
            (
                Some("<C-r>"),
                Some(&|app| assert_eq!(buffer(app), "one\nZwZ\ntag\nZour\ntype\nsix\n")),
            ),
        ],
        false,
    )
    .await
}

/// A server of document highlights is asked for those, and the target the
/// cursor is in is the primary one. Escape leaves the text and the cursor.
#[tokio::test(flavor = "multi_thread")]
async fn reference_ranges_are_highlights_around_the_cursor() -> anyhow::Result<()> {
    let (_file, mut app) = super::lsp::scripted_file(".highlighted", SERVED).await?;
    super::test_key_sequences(
        &mut app,
        vec![
            (
                Some("jjl\\h"),
                Some(&|app| assert!(shown(app, "Ranges 2/3 forward"), "{:?}", app.screen())),
            ),
            (
                Some("<esc>"),
                Some(&|app| {
                    assert!(!shown(app, "Ranges "));
                    assert_eq!(buffer(app), SERVED);
                    let (view, doc) = helix_view::current_ref!(app.editor);
                    assert_eq!(
                        doc.selection(view.id)
                            .primary()
                            .cursor(doc.text().slice(..)),
                        9
                    );
                }),
            ),
            (
                // the keys typed ahead of the answer are of the session
                Some("\\hrZ<ret>"),
                Some(&|app| assert_eq!(buffer(app), "one\ntwZ\nZ\nZour\ntype\nsix\n")),
            ),
            (Some("u"), Some(&|app| assert_eq!(buffer(app), SERVED))),
        ],
        false,
    )
    .await
}

/// An answer that does not come in time opens no session, also when it
/// comes later: what is typed then is of Normal mode.
#[tokio::test(flavor = "multi_thread")]
async fn late_reference_ranges_open_nothing() -> anyhow::Result<()> {
    let (_file, mut app) = super::lsp::scripted_file(".highlighted", SERVED).await?;
    super::test_key_sequences(
        &mut app,
        vec![
            (
                Some("4j:reference-ranges<ret>"),
                Some(&|app| {
                    assert!(shown(app, "Reference ranges expired"), "{:?}", app.screen());
                    assert!(!shown(app, "Ranges "));
                }),
            ),
            // the change releases the answer the stand-in withheld
            (
                Some("x"),
                Some(&|app| {
                    assert!(!shown(app, "Ranges "), "{:?}", app.screen());
                    assert_eq!(buffer(app), "one\ntwo\ntag\nfour\nype\nsix\n");
                }),
            ),
        ],
        false,
    )
    .await
}

/// Neither kind of place is given: the request says so and edits nothing.
/// A register that is executed asks no server.
#[tokio::test(flavor = "multi_thread")]
async fn reference_ranges_need_a_provider_and_are_not_replayed() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at cat\n").await?;
    s.keys(":reference-ranges<ret>").await?;
    visible(
        &s,
        "No language server of this buffer gives references or highlights",
    );
    assert_eq!(text(&s), "cat cat\n");
    s.end().await?;

    let (_file, mut app) = super::lsp::scripted_text(SERVED).await?;
    super::test_key_sequences(
        &mut app,
        vec![
            // the symbol is the one under the cursor, not a Visual area
            (
                Some(":xnoremap Q <lt>Cmd<gt>reference-ranges<lt>CR<gt><ret>vQ"),
                Some(&|app| {
                    assert!(shown(app, "in Normal mode"), "{:?}", app.screen());
                    assert!(!shown(app, "Ranges "));
                }),
            ),
            (
                Some("<esc>jjqa:reference-ranges<ret>"),
                Some(&|app| assert!(shown(app, "Ranges 1/3"))),
            ),
            (Some("rZ<ret>q"), None),
            (
                Some("ujj@a"),
                Some(&|app| {
                    assert!(
                        shown(app, "Reference ranges are not replayed"),
                        "{:?}",
                        app.screen()
                    );
                    assert_eq!(buffer(app), SERVED);
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn reference_ranges_follow_effective_leader_and_respect_a_shadow() -> anyhow::Result<()> {
    let config = "mapleader=',,'\n[editor]\ntimeout=false\n";
    let builder = super::leader::configured(config)?;
    let (_file, mut app) = super::lsp::scripted_with(builder, ".scripted", SERVED).await?;
    const OPEN: &str = "Ranges 1/3";
    const HINT: &str = "Inspect and edit the references";
    super::test_key_sequences(
        &mut app,
        vec![
            (Some("jj,,"), Some(&|app| assert!(shown(app, HINT)))),
            (Some("h"), Some(&|app| assert!(shown(app, OPEN)))),
            (
                Some("<esc>:nnoremap ,,h <lt>Nop<gt><ret>,,h"),
                Some(&|app| assert!(!shown(app, OPEN))),
            ),
            (
                Some(":nunmap ,,h<ret>,,"),
                Some(&|app| assert!(!shown(app, HINT))),
            ),
            (
                Some("<esc>:reference-r<tab><ret>"),
                Some(&|app| assert!(shown(app, OPEN))),
            ),
            (
                Some("<esc>,,?reference-ranges<ret>"),
                Some(&|app| assert!(shown(app, OPEN))),
            ),
            (
                Some("<esc>:help :reference-ranges<ret>"),
                Some(&|app| {
                    let (view, doc) = helix_view::current_ref!(app.editor);
                    let text = doc.text().slice(..);
                    let line = text.char_to_line(doc.selection(view.id).primary().cursor(text));
                    assert!(text
                        .line(line)
                        .to_string()
                        .starts_with(":reference-ranges "));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_join_the_lines_of_each_target() -> anyhow::Result<()> {
    // A target in one line takes the next line; a line with no text adds
    // no space; the register and the last Change stay Vim's.
    let mut s = Session::new("#[a|]#1\n  b1\nc\na2\n\n b2\nz\n").await?;
    s.keys("ylrX\\mm[Xa]\\d<ret>fnext<ret>ojoin").await?;
    visible(&s, "Output: X1 b1 | a2");
    assert_eq!(text(&s), "X1\n  b1\nc\na2\n\n b2\nz\n");
    s.keys("<ret>").await?;
    assert_eq!(text(&s), "X1 b1\nc\na2\n b2\nz\n");
    assert_eq!(cursor(&s), 8);
    assert_eq!(s.app.editor.mode, Mode::Normal);
    s.keys("u").await?;
    assert_eq!(text(&s), "X1\n  b1\nc\na2\n\n b2\nz\n");
    s.keys("<C-r>").await?;
    assert_eq!(text(&s), "X1 b1\nc\na2\n b2\nz\n");
    s.keys("3G0.p").await?;
    assert_eq!(text(&s), "X1 b1\nc\nXa2\n b2\nz\n");
    s.end().await?;

    for (input, keys, expected) in [
        // every line of a target, and not the line after it
        (
            "#[o|]#ne\n  two\nthree\nfour\n",
            "Vjj\\mojoin<ret>",
            "one two three\nfour\n",
        ),
        // two targets in one line join it once
        ("#[a|]# a\nb\nc\n", "\\mma<ret>ojoin<ret>", "a a b\nc\n"),
        // the comment token of the line before goes with the line break
        (
            "#[/|]#// abc\n/// def\n",
            ":lang rust<ret>\\mmabc<ret>ojoin<ret>",
            "/// abc def\n",
        ),
    ] {
        let mut s = Session::new(input).await?;
        s.keys(keys).await?;
        assert_eq!(text(&s), expected, "{keys}");
        s.end().await?;
    }

    let mut s = Session::new("#[a|]#\n").await?;
    s.keys("\\mma<ret>ojoin all<ret>").await?;
    visible(&s, "Use join [select]");
    s.keys("<esc>ojoin<ret>").await?;
    visible(&s, "No line to join");
    s.keys("<esc><esc>Ob<esc>:set readonly<ret>\\mmb<ret>ojoin<ret>")
        .await?;
    visible(&s, "read-only");
    assert_eq!(text(&s), "b\na\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_join_then_edit_the_spaces_that_join() -> anyhow::Result<()> {
    let mut s = Session::new("#[o|]#ne\ntwo\n\n  three\nfour\n").await?;
    s.keys("ylrXVjjj\\mojoin select").await?;
    visible(&s, "then 2 spaces are the targets");
    assert_eq!(text(&s), "Xne\ntwo\n\n  three\nfour\n");
    s.keys("<ret>").await?;
    // The join is made; its spaces are what the session shows now.
    assert_eq!(text(&s), "Xne two three\nfour\n");
    visible(&s, "Ranges 1/2");
    assert_eq!(s.app.editor.mode, Mode::Normal);
    assert_eq!(cursor(&s), 3);
    s.keys("r-<ret>").await?;
    assert_eq!(text(&s), "Xne-two-three\nfour\n");
    assert_eq!(cursor(&s), 3);
    // Two explicit operations are two undo steps.
    s.keys("u").await?;
    assert_eq!(text(&s), "Xne two three\nfour\n");
    s.keys("u").await?;
    assert_eq!(text(&s), "Xne\ntwo\n\n  three\nfour\n");
    s.keys("<C-r><C-r>gg0.p").await?;
    assert_eq!(text(&s), "Xone-two-three\nfour\n");
    s.end().await?;

    // Escape keeps the join and gives the spaces up.
    let mut s = Session::new("#[a|]#\nb\n\nc\n").await?;
    s.keys("\\mma<ret>ojoin select<ret><esc>").await?;
    assert_eq!(text(&s), "a b\n\nc\n");
    assert!(!s.app.screen().join("\n").contains("Ranges"));
    // No space was put in: there is nothing to go on with.
    s.keys("\\mmb<ret>ojoin select<ret>").await?;
    assert_eq!(text(&s), "a b\nc\n");
    assert!(!s.app.screen().join("\n").contains("Ranges"));
    s.keys("x").await?;
    assert_eq!(text(&s), "a \nc\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_replay_join_and_the_edit_of_its_spaces() -> anyhow::Result<()> {
    let mut s = Session::new("#[o|]#ne\ntwo\none\nthree\n").await?;
    s.keys("qa\\mmone<ret>ojoin select<ret>r-<ret>q").await?;
    assert_eq!(text(&s), "one-two\none-three\n");
    s.keys("uuGoone<ret>four<esc>@a").await?;
    assert_eq!(text(&s), "one-two\none-three\none-four\n");
    s.end().await?;

    // A changed recipe can join to a blank line now. Never interpret the
    // later replacement as Vim `r` on the character under the cursor.
    let mut s = Session::new("#[a|]#\nb\n").await?;
    s.keys("qa\\mma<ret>ojoin select<ret>r-<ret>quuggo<esc>@a")
        .await?;
    visible(&s, "No join spaces on replay");
    assert_eq!(text(&s), "a\n\nb\n");
    s.end().await?;

    // The join that was made stays in the register when the edit of its
    // spaces is given up: the text changed under the session.
    let mut s = Session::new("#[o|]#ne\ntwo\none\nthree\n").await?;
    s.keys("qa\\mmone<ret>ojoin select<ret>r-").await?;
    let (view, doc) = helix_view::current!(s.app.editor);
    let tx = helix_core::Transaction::change(doc.text(), [(0, 0, Some("X".into()))].into_iter());
    doc.apply(&tx, view.id);
    s.keys("<ret>").await?;
    visible(&s, "expired");
    assert_eq!(text(&s), "Xone two\none three\n");
    s.keys("qGoone<ret>four<esc>@a").await?;
    // every line has a match now and takes the next; no space is edited
    assert_eq!(text(&s), "Xone two one three one four\n");
    assert!(!s.app.screen().join("\n").contains("Ranges"));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ranges_toggle_comments_with_the_tokens_of_the_language() -> anyhow::Result<()> {
    const RUST: &str = "let a = 1;\nlet b = 2;\n  let c = 3;\n";
    const TARGETS: &str = "\\mm(/\\* )?[ac] = \\d( \\*/)?<ret>";
    for (keys, expected, at) in [
        // Rust has both kinds: the tokens of a line are the automatic ones.
        (
            "ocomment<ret>",
            "// let a = 1;\nlet b = 2;\n//   let c = 3;\n",
            7,
        ),
        (
            "ocomment line<ret>",
            "// let a = 1;\nlet b = 2;\n//   let c = 3;\n",
            7,
        ),
        // The tokens of a block go around each target alone.
        (
            "ocomment block<ret>",
            "let /* a = 1 */;\nlet b = 2;\n  let /* c = 3 */;\n",
            4,
        ),
    ] {
        let mut s = Session::new(&format!("#[l|]#{}", &RUST[1..])).await?;
        s.keys(&format!(":lang rust<ret>ylrX{TARGETS}{keys}"))
            .await?;
        let changed = expected.replacen('l', "X", 1);
        assert_eq!(text(&s), changed, "{keys}");
        assert_eq!(cursor(&s), at, "{keys}");
        assert_eq!(s.app.editor.mode, Mode::Normal);
        // The same operation takes the comments away again; automatic
        // finds which kind they are.
        for back in [keys, "ocomment<ret>"] {
            s.keys(&format!("{TARGETS}{back}")).await?;
            assert_eq!(text(&s), RUST.replacen('l', "X", 1), "{keys} {back}");
            s.keys("u").await?;
            assert_eq!(text(&s), changed, "{keys} {back}");
        }
        s.keys("uu").await?;
        assert_eq!(text(&s), RUST, "{keys}");
        s.keys("<C-r><C-r>gg0.p").await?;
        assert_eq!(text(&s), format!("Xl{}", &changed[1..]), "{keys}");
        s.end().await?;
    }

    let mut s = Session::new(&format!("#[l|]#{}", &RUST[1..])).await?;
    s.keys(&format!(":lang rust<ret>{TARGETS}ocomment block"))
        .await?;
    visible(&s, "Output: let /* a = 1 */; |   let /* c = 3 */;");
    assert_eq!(text(&s), RUST);
    s.keys("<esc>ocomment both<ret>").await?;
    visible(&s, "Use comment [line|block]");
    s.keys("<esc><esc>").await?;
    assert_eq!(text(&s), RUST);
    s.end().await?;

    for (lang, input, keys, expected) in [
        // CSS has block tokens only: each line of a target gets them,
        // whichever kind is asked for, except around the target itself.
        (
            "css",
            "#[a|]# { }\nb { }\n",
            "ocomment",
            "/* a { } */\nb { }\n",
        ),
        (
            "css",
            "#[a|]# { }\nb { }\n",
            "ocomment line",
            "/* a { } */\nb { }\n",
        ),
        (
            "css",
            "#[a|]# { }\nb { }\n",
            "ocomment block",
            "/* a */ { }\nb { }\n",
        ),
        // Python has line tokens only: also where a block is asked for.
        (
            "python",
            "#[a|]# = 1\nb = 2\n",
            "ocomment block",
            "# a = 1\nb = 2\n",
        ),
        // In a comment the text is a language of its own with no tokens:
        // those of the language around it count.
        ("rust", "#[/|]#// a = 1\n", "ocomment", "a = 1\n"),
    ] {
        let mut s = Session::new(input).await?;
        s.keys(&format!(":lang {lang}<ret>\\mma<ret>{keys}<ret>"))
            .await?;
        assert_eq!(text(&s), expected, "{lang} {keys}");
        s.end().await?;
    }

    // A buffer of no language: `#` for a line, `/*` and `*/` for a block.
    for (keys, expected) in [
        ("ocomment", "# a b\n"),
        ("ocomment line", "# a b\n"),
        ("ocomment block", "/* a */ b\n"),
    ] {
        let mut s = Session::new("#[a|]# b\n").await?;
        s.keys(&format!("\\mma<ret>{keys}<ret>")).await?;
        assert_eq!(text(&s), expected, "{keys}");
        s.end().await?;
    }
    Ok(())
}

const CATS: &str = "#[c|]#at bee cat\ndog cat\n";

/// The targets a session shows, as (anchor, head), and which is primary.
fn targets(s: &Session) -> Option<(Vec<(usize, usize)>, usize)> {
    let (_, targets) = s.app.editor.range_preview.as_ref()?;
    let ranges = targets.iter().map(|r| (r.anchor, r.head)).collect();
    Some((ranges, targets.primary_index()))
}

/// A saved set comes back as it was: the same targets in their order,
/// each with its direction, the same one primary. The edit made then is
/// of exactly those, one undo step, and the set is of no other text.
#[tokio::test(flavor = "multi_thread")]
async fn saved_ranges_come_back_ordered_directed_with_their_primary() -> anyhow::Result<()> {
    let mut s = Session::new(CATS).await?;
    s.keys(":ranges<ret>mcat<ret>fnext<ret>fflip<ret>fsave")
        .await?;
    // nothing is saved before Enter
    assert!(s.app.editor.range_history.is_empty());
    s.keys("<ret>").await?;
    visible(&s, "Ranges 2/3 backward");
    visible(&s, "Saved 3 targets");
    let saved = Some((vec![(3, 0), (11, 8), (19, 16)], 1));
    assert_eq!(targets(&s), saved);
    // the session goes on with them; left, nothing of it remains
    s.keys("<esc>").await?;
    assert_eq!(targets(&s), None);
    assert_eq!((text(&s), cursor(&s)), ("cat bee cat\ndog cat\n".into(), 0));
    assert_eq!(s.app.editor.mode, Mode::Normal);
    s.keys("G\\M").await?;
    visible(&s, "Ranges 2/3 backward");
    assert_eq!(targets(&s), saved);
    s.keys("rZ<ret>").await?;
    assert_eq!((text(&s), cursor(&s)), ("Z bee Z\ndog Z\n".into(), 6));
    s.keys("u").await?;
    assert_eq!(text(&s), "cat bee cat\ndog cat\n");
    s.end().await
}

/// Which target is primary and which way each goes are what the edit
/// after the restore goes by.
#[tokio::test(flavor = "multi_thread")]
async fn saved_ranges_keep_the_primary_and_the_directions_for_the_edit() -> anyhow::Result<()> {
    for (refine, edit, expected) in [
        ("flast<ret>", "fonly<ret>rY<ret>", "cat bee cat\ndog Y\n"),
        ("", "fcollapse<ret>i!<ret>", "ca!t bee ca!t\ndog ca!t\n"),
        (
            "fflip<ret>",
            "fcollapse<ret>i!<ret>",
            "!cat bee !cat\ndog !cat\n",
        ),
    ] {
        let mut s = Session::new(CATS).await?;
        s.keys(&format!(
            ":ranges<ret>mcat<ret>{refine}fsave<ret><esc>:saved-ranges<ret>{edit}"
        ))
        .await?;
        assert_eq!(text(&s), expected, "{refine}");
        s.end().await?;
    }
    // a Visual area is a set of one target, saved from its session
    let mut s = Session::new(CATS).await?;
    s.keys("wve\\mfsave<ret><esc>").await?;
    assert_eq!(s.app.editor.mode, Mode::Visual);
    s.keys("<esc>gg\\M").await?;
    assert_eq!(targets(&s), Some((vec![(4, 7)], 0)));
    s.keys("rZ<ret>").await?;
    assert_eq!(text(&s), "cat Z cat\ndog cat\n");
    s.end().await
}

/// Each save is a set of its own, the newest first; one that is the
/// newest already is not saved again. A count, or a number after `saved`
/// in a session, goes back that many. A number there is no set for is
/// refused and leaves the targets of the session as they are.
#[tokio::test(flavor = "multi_thread")]
async fn saved_ranges_are_a_history_of_sets() -> anyhow::Result<()> {
    let mut s = Session::new(CATS).await?;
    s.keys(":ranges<ret>mcat<ret>fsave<ret>fsave<ret><esc>")
        .await?;
    s.keys(":ranges<ret>mbee|dog<ret>fsave<ret><esc>").await?;
    assert_eq!(s.app.editor.range_history.len(), 2);
    s.keys(":saved-ranges<ret>").await?;
    assert_eq!(targets(&s), Some((vec![(4, 7), (12, 15)], 0)));
    // the preview of an older set, before Enter takes it
    s.keys("fsaved 2").await?;
    assert_eq!(targets(&s), Some((vec![(0, 3), (8, 11), (16, 19)], 0)));
    s.keys("<esc>").await?;
    assert_eq!(targets(&s), Some((vec![(4, 7), (12, 15)], 0)));
    s.keys("fsaved 3<ret>").await?;
    visible(&s, "No saved ranges 3 of this document");
    s.keys("<esc>fsaved 0<ret>").await?;
    visible(&s, "1 is the newest");
    s.keys("<esc>fsaved x y<ret>").await?;
    visible(&s, "Unknown refinement");
    s.keys("<esc>").await?;
    visible(&s, "Ranges 1/2 forward");
    s.keys("<esc>2\\M").await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("fsaved<ret>rZ<ret>").await?;
    assert_eq!(text(&s), "cat Z cat\nZ cat\n");
    s.keys("3\\M").await?;
    visible(&s, "No saved ranges 3 of this document");
    assert_eq!(targets(&s), None);
    s.end().await
}

/// Offsets are of the text they were saved on. After any change of it,
/// and after the undo of that change, they open nothing and edit nothing;
/// a session that is open keeps its own targets.
#[tokio::test(flavor = "multi_thread")]
async fn stale_saved_ranges_are_refused() -> anyhow::Result<()> {
    let mut s = Session::new(CATS).await?;
    s.keys("\\M").await?;
    visible(&s, "No saved ranges");
    s.keys(":ranges<ret>mcat<ret>fsave<ret><esc>").await?;
    // text of the same length is other text
    s.keys("rb\\M").await?;
    visible(&s, "Saved ranges expired: document changed");
    assert_eq!(targets(&s), None);
    // the keys that would have been of the session do nothing to the text
    assert_eq!(text(&s), "bat bee cat\ndog cat\n");
    s.keys("u:saved-ranges<ret>").await?;
    visible(&s, "Saved ranges expired: document changed");
    assert_eq!(targets(&s), None);
    assert_eq!(text(&s), "cat bee cat\ndog cat\n");
    s.keys(":ranges<ret>mbee<ret>fsaved").await?;
    visible(&s, "Saved ranges expired: document changed");
    s.keys("<ret>").await?;
    assert_eq!(targets(&s), Some((vec![(4, 7)], 0)));
    s.keys("<esc>rZ<ret>").await?;
    assert_eq!(text(&s), "cat Z cat\ndog cat\n");
    // a set saved on the text as it is now replaces the dead one
    s.keys(":ranges<ret>mcat<ret>fsave<ret><esc>").await?;
    assert_eq!(s.app.editor.range_history.len(), 1);
    s.keys("\\MrY<ret>").await?;
    assert_eq!(text(&s), "Y Z Y\ndog Y\n");
    s.end().await
}

/// A set is of the document it was saved in. Another document, though it
/// has the same text, is offered none; back in the first one the set is
/// still there.
#[tokio::test(flavor = "multi_thread")]
async fn saved_ranges_of_another_document_are_refused() -> anyhow::Result<()> {
    let mut s = Session::new(CATS).await?;
    s.keys(":ranges<ret>mcat<ret>fsave<ret><esc>").await?;
    s.keys(":new<ret>icat bee cat<ret>dog cat<esc>gg").await?;
    let other = text(&s);
    s.keys("\\M").await?;
    visible(&s, "Saved ranges are of another document");
    assert_eq!(targets(&s), None);
    s.keys(":ranges<ret>fsaved<ret>").await?;
    visible(&s, "Saved ranges are of another document");
    visible(&s, "Ranges 1/1 forward");
    s.keys("<esc><esc>").await?;
    assert_eq!(text(&s), other);
    // a set of its own does not hide the one of the first document
    s.keys(":ranges<ret>mdog<ret>fsave<ret><esc><C-w>p\\M")
        .await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("rZ<ret>").await?;
    assert_eq!(text(&s), "Z bee Z\ndog Z\n");
    s.keys("<C-w>p").await?;
    assert_eq!(text(&s), other);
    s.keys("\\M").await?;
    visible(&s, "Ranges 1/1 forward");
    s.end().await
}

/// A save is no jump and a jump restores no set: `CTRL-O` and `CTRL-I`
/// move the one cursor, and the command after them is of that cursor.
#[tokio::test(flavor = "multi_thread")]
async fn vim_jumps_stay_cursor_only_beside_saved_ranges() -> anyhow::Result<()> {
    let mut s = Session::new(CATS).await?;
    let jumps = |s: &Session| helix_view::view!(s.app.editor).jumps.iter().count();
    let before = jumps(&s);
    s.keys("w:ranges<ret>mcat<ret>fsave<ret><esc>").await?;
    assert_eq!(jumps(&s), before);
    // no jump was made, so there is none to go back to
    s.keys("<C-o>").await?;
    assert_eq!(cursor(&s), 4);
    s.keys("G<C-o>").await?;
    assert_eq!((cursor(&s), targets(&s)), (4, None));
    assert_eq!(s.app.editor.mode, Mode::Normal);
    assert_eq!(helix_view::doc!(s.app.editor).selections().len(), 1);
    s.keys("<C-i>").await?;
    assert_eq!((cursor(&s), targets(&s)), (16, None));
    s.keys("<C-o>x").await?;
    assert_eq!(text(&s), "cat ee cat\ndog cat\n");
    s.end().await
}

/// A recorded save and restore are of the text of the replay: the set is
/// saved anew there. A recorded restore alone, replayed on changed text,
/// is refused, and the keys recorded after it are not typed.
#[tokio::test(flavor = "multi_thread")]
async fn replayed_saved_ranges_are_of_the_current_text() -> anyhow::Result<()> {
    let mut s = Session::new("#[c|]#at bee cat\n").await?;
    s.keys("qa:ranges<ret>mcat<ret>fsave<ret><esc>:saved-ranges<ret>rZ<ret>q")
        .await?;
    assert_eq!(text(&s), "Z bee Z\n");
    s.keys("A cat<esc>0@a").await?;
    assert_eq!(text(&s), "Z bee Z Z\n");
    s.keys(":ranges<ret>mZ<ret>fsave<ret><esc>").await?;
    s.keys("qb:saved-ranges<ret>rcat<ret>q").await?;
    assert_eq!(text(&s), "cat bee cat cat\n");
    s.keys("@b").await?;
    visible(&s, "Saved ranges expired: document changed");
    assert_eq!((text(&s), targets(&s)), ("cat bee cat cat\n".into(), None));
    s.end().await
}

/// The command is found as the other named ones are: by its key after
/// the Leader in effect, by completion, in the palette and in the help.
#[tokio::test(flavor = "multi_thread")]
async fn saved_ranges_follow_effective_leader_and_respect_a_shadow() -> anyhow::Result<()> {
    let config = "mapleader=',,'\n[editor]\ntimeout=false\n";
    let mut s = Session::of(
        super::leader::configured(config)?
            .with_input_text(CATS)
            .build()?,
    )
    .await?;
    // a screen that holds the menu in one column, each label whole
    s.resize(110, 44).await?;
    s.keys(",,mmcat<ret>fsave<ret><esc>,,").await?;
    visible(
        &s,
        "Inspect and edit a target set that a range session saved",
    );
    s.keys("M").await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("<esc>:nnoremap ,,M <lt>Nop<gt><ret>,,M").await?;
    assert_eq!(targets(&s), None);
    s.keys(":saved-r<tab><ret>").await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("<esc>,,?saved-ranges<ret>").await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("<esc>:help :saved-ranges<ret>").await?;
    let doc = helix_view::doc!(s.app.editor);
    let line = doc.text().char_to_line(cursor(&s));
    assert!(doc
        .text()
        .line(line)
        .to_string()
        .starts_with(":saved-ranges "));
    s.keys(":helpclose<ret>").await?;
    s.end().await
}

/// The pinned `insert_newline_many_selections`: a line break before each of
/// several targets is `i`, `CTRL-J`, Enter in a session, and one change.
/// The pinned Enter also takes the blanks before the break away; here they
/// go when they are what is replaced.
#[tokio::test(flavor = "multi_thread")]
async fn ranges_insert_a_line_break_before_every_target() -> anyhow::Result<()> {
    let mut s = Session::new("#[o|]#ne\ntwo\nthree\n").await?;
    s.keys(":ranges<ret>m\\w+<ret>").await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("i<C-j><ret>").await?;
    assert_eq!(text(&s), "\none\n\ntwo\n\nthree\n");
    assert_eq!(s.app.editor.mode, Mode::Normal);
    s.keys("u").await?;
    assert_eq!(text(&s), "one\ntwo\nthree\n");
    s.keys("<C-r>").await?;
    assert_eq!(text(&s), "\none\n\ntwo\n\nthree\n");
    s.end().await?;

    // several targets in one line, graphemes of more than one character
    let mut s = Session::new("#[🏴‍☠️|]#  🏴‍☠️  🏴‍☠️\n").await?;
    s.keys(":ranges<ret>m🏴‍☠️<ret>").await?;
    visible(&s, "Ranges 1/3 forward");
    s.keys("i<C-j><ret>").await?;
    assert_eq!(text(&s), "\n🏴‍☠️  \n🏴‍☠️  \n🏴‍☠️\n");
    s.end().await?;

    // the blanks before each break are replaced by it
    let mut s = Session::new("#[i|]#d 1,Item 1\nid 2,Item 2\n").await?;
    s.keys(":ranges<ret>m<space>\\d<ret>s\\d<ret>").await?;
    visible(&s, "Ranges 1/4 forward");
    s.keys("r<C-j><ret>").await?;
    assert_eq!(text(&s), "id\n1,Item\n1\nid\n2,Item\n2\n");
    s.keys("u").await?;
    assert_eq!(text(&s), "id 1,Item 1\nid 2,Item 2\n");
    s.end().await
}
