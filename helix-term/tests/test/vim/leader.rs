//! Hand-written tests of family `leader` (ticket 33): the Leader menu.
//!
//! The menu is Inherited features on key sequences the Oracle leaves
//! unbound, so there is no Golden to compare them with: this family has no
//! Conformance cases.

use super::misc::Session;
use super::*;
use helix_term::config::ConfigLoadError;
use helix_view::{
    document::Mode,
    mappings::{Modes, LEADER_GROUPS, LEADER_MENU},
};

/// An application with the mappings and options of the configuration file
/// `source`.
pub(super) fn configured(source: &str) -> anyhow::Result<AppBuilder> {
    let mut config = Config::load(Ok(&source.to_owned()), Err(ConfigLoadError::default()))
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    let mut test = helpers::test_config();
    std::mem::swap(&mut test.editor.mappings, &mut config.editor.mappings);
    test.editor.options = config.editor.options;
    test.editor.auto_info = config.editor.auto_info;
    test.editor.info_language = config.editor.info_language;
    Ok(AppBuilder::new().with_config(test))
}

/// Keys that begin a mapping wait for the rest of it for as long as it takes.
const NO_TIMEOUT: &str = "[editor]\ntimeout = false\n";

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

/// What is selected: in Visual mode the Visual area, else the character
/// under the cursor.
fn selected(app: &Application) -> String {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let range = doc.selection(view.id).primary();
    range.fragment(doc.text().slice(..)).into_owned()
}

/// The cursor as line and column, both from 0.
fn cursor(app: &Application) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let pos = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(pos);
    (line, pos - text.line_to_char(line))
}

fn visible(app: &Application, needle: &str) {
    let screen = app.screen().join("\n");
    assert!(screen.contains(needle), "missing {needle:?} in:\n{screen}");
}

fn visible_choice(app: &Application, key: &str, label: &str) {
    let screen = app.screen();
    assert!(
        screen.iter().any(|row| row
            .rsplit_once(label)
            .is_some_and(|(left, _)| left.trim_end().ends_with(key))),
        "missing {key}: {label} in {screen:#?}"
    );
}

fn hidden(app: &Application, needle: &str) {
    let screen = app.screen().join("\n");
    assert!(
        !screen.contains(needle),
        "{needle:?} is shown in:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn argument_hint_records_and_replays_without_showing_register_contents() -> anyhow::Result<()>
{
    let mut s = Session::new("#[a|]#bcdef\n").await?;
    s.keys("q").await?;
    visible(&s.app, "Record macro");
    visible(&s.app, "Open command history");
    s.keys("axq").await?;
    hidden(&s.app, "Record macro");
    s.keys("@").await?;
    visible(&s.app, "Last executed register");
    s.keys("a@@").await?;
    assert_eq!(text(&s.app), "def\n");
    // Leave different text in the unnamed register so a default put cannot pass.
    s.keys("Oprivate-register<esc>\"bddyy\"").await?;
    visible(&s.app, "Select register");
    hidden(&s.app, "private-register");
    s.keys("b").await?;
    hidden(&s.app, "Select register");
    s.keys("p").await?;
    assert_eq!(text(&s.app), "def\nprivate-register\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn argument_hint_follows_find_and_mark_targets() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bcabc\n").await?;
    s.keys("f").await?;
    visible(&s.app, "Character to find");
    s.keys("cm").await?;
    assert_eq!(cursor(&s.app), (0, 2));
    visible(&s.app, "Set mark in buffer");
    s.keys("a0g`").await?;
    visible(&s.app, "Jump to mark");
    visible(&s.app, "Sentence or paragraph boundary");
    s.keys("adf").await?;
    visible(&s.app, "Character to find");
    s.keys("b").await?;
    assert_eq!(text(&s.app), "abc\n");
    hidden(&s.app, "Character to find");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn argument_hint_follows_replacement_reader_stages() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\n").await?;
    s.keys("r").await?;
    visible(&s.app, "Replacement character");
    s.keys("<C-k>").await?;
    visible(&s.app, "First digraph character");
    s.keys("a").await?;
    visible(&s.app, "Second digraph character");
    s.keys(":").await?;
    assert_eq!(text(&s.app), "äbc\n");
    s.keys("lgr<C-v>x").await?;
    visible(&s.app, "Hexadecimal digit");
    s.keys("41").await?;
    assert_eq!(text(&s.app), "äAc\n");
    s.keys("vr").await?;
    visible(&s.app, "Replacement character");
    s.keys("<esc>").await?;
    hidden(&s.app, "Replacement character");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn argument_hint_follows_surround_change_and_undo() -> anyhow::Result<()> {
    let mut s = Session::new("(#[a|]#) (b)\n").await?;
    s.keys("cs").await?;
    visible(&s.app, "Old surrounding pair");
    s.keys(")").await?;
    visible(&s.app, "New surrounding pair");
    s.keys("]fb.").await?;
    assert_eq!(text(&s.app), "[a] [b]\n");
    s.keys("u").await?;
    assert_eq!(text(&s.app), "[a] (b)\n");
    s.keys("u").await?;
    assert_eq!(text(&s.app), "(a) (b)\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn text_hint_insert_prefix_ends_at_the_selected_command() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\nxyz\n").await?;
    s.keys("i<C-g>").await?;
    visible(&s.app, "Start new undo step");
    s.keys("j!").await?;
    assert_eq!(text(&s.app), "abc\n!xyz\n");
    hidden(&s.app, "Start new undo step");
    s.keys("<C-o>g").await?;
    visible(&s.app, "Normal g");
    s.keys("g<C-\\>").await?;
    visible(&s.app, "Leave Insert or Replace");
    s.keys("<C-n>").await?;
    assert_eq!(s.app.editor.mode, Mode::Normal);
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn text_hint_replace_reads_register_digraph_and_literal() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bcdef\n").await?;
    s.keys("\"aylRg<C-r>").await?;
    visible(&s.app, "Insert register literally");
    s.keys("<C-r>").await?;
    visible(&s.app, "register");
    hidden(&s.app, "Put register with indent");
    s.keys("a<C-k>a").await?;
    visible(&s.app, "Second digraph character");
    s.keys(":<esc>lgR<C-q>x").await?;
    visible(&s.app, "Hexadecimal digit");
    s.keys("41!").await?;
    hidden(&s.app, "Character input");
    assert_eq!(text(&s.app), "gaäA!f\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn text_hint_ctrl_x_yields_to_completion_and_errors() -> anyhow::Result<()> {
    let mut s = Session::new("alpha alpine\n#[a|]#\n").await?;
    s.keys("A<C-x>").await?;
    visible(&s.app, "File names");
    hidden(&s.app, "Dictionary");
    s.keys("<C-n>").await?;
    visible(&s.app, "Completion");
    hidden(&s.app, "File names");
    s.keys("<C-y>").await?;
    assert!(text(&s.app).lines().nth(1).unwrap().starts_with("alp"));
    s.keys("<C-x><C-e>").await?;
    visible(&s.app, "Scroll up one line");
    hidden(&s.app, "File names");
    s.keys("!<C-x><C-o>").await?;
    visible(&s.app, "E764");
    hidden(&s.app, "File names");
    s.keys("<C-n>!").await?;
    hidden(&s.app, "Scroll up one line");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn text_hint_ex_and_search_yield_to_the_prompt() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\näbc\n").await?;
    s.keys(":<C-\\>").await?;
    visible(&s.app, "Abandon command line");
    s.focus(false).await?;
    hidden(&s.app, "Abandon command line");
    s.focus(true).await?;
    visible(&s.app, "Abandon command line");
    s.keys("<C-g>/").await?;
    hidden(&s.app, "Abandon command line");
    s.keys("<C-k>a").await?;
    visible(&s.app, "Second digraph character");
    s.keys(":bc").await?;
    hidden(&s.app, "Character input");
    s.keys("<ret>").await?;
    assert_eq!(cursor(&s.app), (1, 0));
    s.keys(":<C-v>x").await?;
    visible(&s.app, "Hexadecimal digit");
    s.keys("41<C-r>").await?;
    visible(&s.app, "<system clipboard>");
    hidden(&s.app, "Character input");
    s.keys("<C-r>/").await?;
    visible(&s.app, ":Aäbc");
    hidden(&s.app, "<system clipboard>");
    s.keys("<esc>:bu<tab>").await?;
    visible(&s.app, "buffer");
    hidden(&s.app, "Character input");
    s.keys("<C-e><esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn text_hint_ordinary_and_pasted_input_stays_quiet() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\n").await?;
    s.keys("ihello").await?;
    s.paste("paste").await?;
    hidden(&s.app, "Insert ^");
    hidden(&s.app, "Character input");
    s.keys("<esc>0Rhi").await?;
    hidden(&s.app, "Replace ^");
    assert_eq!(text(&s.app), "hillopasteabc\n");
    s.keys("<esc>/").await?;
    s.paste("paste").await?;
    hidden(&s.app, "Character input");
    s.keys("<ret>").await?;
    assert_eq!(cursor(&s.app), (0, 5));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn reader_hint_uses_operator_and_insert_mappings() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha beta\n").await?;
    s.keys(":onoremap d <lt>Nop<gt><ret>:onoremap Q w<ret>d")
        .await?;
    visible_choice(&s.app, "Q", "w");
    hidden(&s.app, "Delete lines");
    s.keys("d").await?;
    assert_eq!(text(&s.app), "alpha beta\n");
    s.keys("Q").await?;
    assert_eq!(text(&s.app), "beta\n");
    s.keys(":inoremap <lt>C-f<gt> INSERTED<ret>i<C-x>").await?;
    visible_choice(&s.app, "^F", "INSERTED");
    hidden(&s.app, "File names");
    s.keys("<C-f><esc>").await?;
    assert_eq!(text(&s.app), "INSERTEDbeta\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn reader_hint_projects_raw_operator_register_and_ctrl_x_on_miss() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha beta\nalpha\na\n").await?;
    s.keys(":set notimeout<ret>:nnoremap dx $<ret>d").await?;
    visible_choice(&s.app, "x", "$");
    visible_choice(&s.app, "d", "Delete lines");
    s.keys("xd").await?;
    assert_eq!(cursor(&s.app), (0, 9));
    s.keys("d").await?;
    assert_eq!(text(&s.app), "alpha\na\n");
    s.keys(":nnoremap \"x $<ret>\"").await?;
    visible(&s.app, "Select unmapped register");
    s.keys("x").await?;
    assert_eq!(cursor(&s.app), (0, 4));
    s.keys("\"ayyG\"ap").await?;
    assert_eq!(text(&s.app), "alpha\na\nalpha\n");
    s.keys(":inoremap <lt>C-x<gt>x MAPPED<ret>2GA<C-x>").await?;
    visible_choice(&s.app, "x", "MAPPED");
    visible(&s.app, "Next local word");
    s.keys("<C-n><C-y><C-x>x<esc>").await?;
    assert_eq!(text(&s.app), "alpha\nalphaMAPPED\nalpha\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn deep_mapping_count_shows_both_executable_continuations() -> anyhow::Result<()> {
    for (paused, show) in [(true, true), (false, true), (true, false)] {
        for (suffix, expected, pos) in [
            ("x", "alpha\nbeta\ngamma\n", (0, 4)),
            ("d", "gamma\n", (0, 0)),
        ] {
            let config = format!("[editor]\ntimeout=false\nauto-info={show}\n[nnoremap]\nd2x='$'");
            let mut s = Session::of(
                configured(&config)?
                    .with_input_text("#[a|]#lpha\nbeta\ngamma\n")
                    .build()?,
            )
            .await?;
            if paused {
                s.keys("d2").await?;
                if show {
                    visible_choice(&s.app, "x", "$");
                    visible_choice(&s.app, "d", "Delete lines");
                } else {
                    hidden(&s.app, "Delete lines");
                }
                s.keys(suffix).await?;
            } else {
                s.keys(&format!("d2{suffix}")).await?;
            }
            hidden(&s.app, "Delete lines");
            assert_eq!(text(&s.app), expected);
            assert_eq!(cursor(&s.app), pos);
            s.end().await?;
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn deep_mapping_miss_rechecks_mappings_only_at_mappable_suffixes() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha beta gamma\ndelta\n").await?;
    s.keys(
        ":set notimeout<ret>:nnoremap d2x $<ret>:onoremap 2Q w<ret>:onoremap d <lt>Nop<gt><ret>d2",
    )
    .await?;
    visible_choice(&s.app, "Q", "w"); // the suffix 2Q wins before 2 becomes a count
    hidden(&s.app, "Delete lines");
    s.keys("Q").await?;
    assert_eq!(text(&s.app), "beta gamma\ndelta\n"); // one word, not two
    s.keys("d2d").await?;
    assert_eq!(s.app.editor.mode, Mode::OperatorPending);
    assert_eq!(text(&s.app), "beta gamma\ndelta\n");
    s.keys("<esc>:onoremap 2 l<ret>d2").await?;
    visible(&s.app, "Fallback: l");
    hidden(&s.app, "Motion count");
    s.keys("h").await?;
    assert_eq!(text(&s.app), "eta gamma\ndelta\n");
    s.keys(":ounmap 2<ret>:nnoremap dvix $<ret>:onoremap w <lt>Nop<gt><ret>dvi")
        .await?;
    visible_choice(&s.app, "w", "Inner word"); // i's next key is raw
    s.keys("w").await?;
    assert_eq!(text(&s.app), " gamma\ndelta\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn deep_mapping_miss_preserves_raw_argument_stages() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\n").await?;
    s.keys(":set notimeout<ret>:nnoremap r<lt>C-v<gt>x4Q $<ret>:nnoremap 1 $<ret>r<C-v>x4")
        .await?;
    visible_choice(&s.app, "Q", "$");
    visible(&s.app, "Hexadecimal digit");
    s.keys("1").await?;
    assert_eq!(text(&s.app), "Alpha\n");
    s.keys(":inoremap <lt>C-k<gt>aQ X<ret>i<C-k>a").await?;
    visible(&s.app, "Second digraph character");
    s.keys(":<esc>").await?;
    assert_eq!(text(&s.app), "äAlpha\n");
    s.keys(":cnoremap <lt>C-v<gt>x4Q X<ret>/<C-v>x4").await?;
    visible(&s.app, "Hexadecimal digit");
    s.keys("1").await?;
    visible(&s.app, "/A");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn deep_mapping_miss_keeps_printable_insert_maps_private() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\n").await?;
    s.keys(":set notimeout<ret>:inoremap <lt>C-x<gt>jQ OUTER<ret>:inoremap jk PRIVATE<ret>i<C-x>j")
        .await?;
    visible_choice(&s.app, "Q", "OUTER");
    hidden(&s.app, "PRIVATE");
    s.keys("k<esc>").await?;
    assert_eq!(text(&s.app), "PRIVATEalpha\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn deep_mapping_miss_only_accepts_an_unmodified_inner_count() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\n").await?;
    s.keys(":set notimeout<ret>:nnoremap z5x $<ret>:nnoremap z<lt>C-A-5<gt>x $<ret>z5")
        .await?;
    visible(&s.app, "Continue count");
    s.keys("x0z<C-A-5>").await?;
    visible_choice(&s.app, "x", "$");
    hidden(&s.app, "Continue count"); // AltGr can produce text, but this isn't a count digit
    s.keys("x").await?;
    assert_eq!(cursor(&s.app), (0, 4));
    assert_eq!(text(&s.app), "alpha\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn active_selector_consumes_dictionary_key_before_insert_reads_it() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\n").await?;
    s.keys(":set notimeout<ret>:inoremap <lt>C-k<gt>aQ MAPPED<ret>i<C-x><C-k>a")
        .await?;
    visible_choice(&s.app, "Q", "MAPPED");
    hidden(&s.app, "Second digraph character");
    s.keys("b<esc>").await?;
    assert_eq!(text(&s.app), "abalpha\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn selector_returns_register_key_to_insert_on_mapping_miss() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\n").await?;
    s.keys(":set notimeout<ret>:inoremap <lt>C-x<gt><lt>C-r<gt>Q OUT<ret>\"ayyi<C-x><C-r>")
        .await?;
    visible_choice(&s.app, "Q", "OUT");
    visible_choice(&s.app, "^R", "Insert register literally");
    visible_choice(&s.app, "register", "Insert register");
    s.keys("<C-r>a<esc>").await?;
    assert_eq!(text(&s.app), "alpha\nalpha\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapped_and_disabled_digits_shadow_inner_count_ranges() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\n").await?;
    s.resize(120, 100).await?;
    s.keys(":set notimeout<ret>:nnoremap z51 $<ret>:nnoremap z53 <lt>Nop<gt><ret>z")
        .await?;
    visible_choice(&s.app, "0, 1, 2, 3, 4, 6, 7, 8, 9", "Enter command count");
    s.keys("5").await?;
    visible_choice(&s.app, "1", "$");
    visible_choice(&s.app, "0, 2, 4, 5, 6, 7, 8, 9", "Continue count");
    s.keys("1").await?;
    assert_eq!(cursor(&s.app), (0, 4));
    for digit in [0, 2, 4, 5, 6, 7, 8, 9] {
        s.keys(&format!(":nnoremap z5{digit} <lt>Nop<gt><ret>"))
            .await?;
    }
    s.keys("z5").await?;
    visible_choice(&s.app, "1", "$");
    hidden(&s.app, "Continue count");
    s.keys("3").await?;
    assert_eq!(cursor(&s.app), (0, 4));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn reader_hint_yields_to_multiline_tab_listing() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\n").await?;
    let name = "long_filename_extending_across_the_screen_for_the_tab_listing.txt";
    s.keys(&format!(
        ":set notimeout<ret>:nnoremap gx $<ret>:tabnew {name}<ret>:tabnew other<ret>:tabs<ret>"
    ))
    .await?;
    let listing_row = s
        .app
        .screen()
        .into_iter()
        .find(|line| line.trim() == name)
        .expect("filename in :tabs output");
    s.keys("g").await?;
    assert!(s.app.screen().contains(&listing_row));
    hidden(&s.app, "Local textual declaration");
    s.keys("x").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn reader_hint_removes_nonmodifiable_actions() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\n").await?;
    s.resize(100, 100).await?;
    s.keys("yy:setlocal nomodifiable<ret>g").await?;
    visible(&s.app, "First line or count line");
    hidden(&s.app, "Put after, cursor past text");
    s.keys("p").await?;
    visible(&s.app, "E21");
    s.keys("vg").await?;
    hidden(&s.app, "Uppercase selection");
    s.keys("U").await?;
    visible(&s.app, "E21");
    assert_eq!(text(&s.app), "abc\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_combines_g_with_raw_mismatch_choices() -> anyhow::Result<()> {
    let mut s = Session::new("unrelated\nname declared\nother\n#[n|]#ame here\n").await?;
    s.keys(":set notimeout<ret>:nnoremap gx $<ret>").await?;
    for (key, destination) in [("x", (3, 8)), ("g", (0, 0)), ("d", (1, 0))] {
        s.keys("G0g").await?;
        visible_choice(&s.app, "x", "$");
        visible(&s.app, "First line or count line");
        visible(&s.app, "Local textual declaration");
        s.keys(key).await?;
        assert_eq!(cursor(&s.app), destination);
        hidden(&s.app, "Local textual declaration");
    }
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_tracks_exact_disabled_and_removed_bindings() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\n").await?;
    s.keys(":set notimeout<ret>:nnoremap g l<ret>:nnoremap gx $<ret>g")
        .await?;
    visible(&s.app, "Fallback: l");
    hidden(&s.app, "First line or count line");
    hidden(&s.app, "Local textual declaration");
    s.keys("l").await?;
    assert_eq!(cursor(&s.app), (0, 2)); // shorter map, then the mismatch
    s.keys(":nunmap g<ret>:nnoremap gd <lt>Nop<gt><ret>0g")
        .await?;
    visible(&s.app, "First line or count line");
    hidden(&s.app, "Local textual declaration");
    hidden(&s.app, "Nop");
    s.keys("d").await?;
    assert_eq!(cursor(&s.app), (0, 0));
    s.keys(":nnoremap gdz $<ret>gd").await?;
    visible(&s.app, "z  $");
    s.keys("z").await?;
    assert_eq!(cursor(&s.app), (0, 2));
    s.keys(":nmapclear<ret>:set timeout timeoutlen=1<ret>g")
        .await?;
    visible(&s.app, "Normal g");
    visible(&s.app, "Local textual declaration");
    s.keys("g").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_control_led_text_maps_but_not_printable_waits() -> anyhow::Result<()> {
    let config = "[editor]\ntimeout=false\n[inoremap]\n'<C-g>x'='INSERTED'\njj='QUIET'\n[cnoremap]\n'<C-g>x'='needle'\njj='quiet'";
    let mut s = Session::of(
        configured(config)?
            .with_input_text("#[a|]#bc\nneedle\n")
            .build()?,
    )
    .await?;
    s.keys("ij").await?;
    hidden(&s.app, "QUIET");
    s.keys("j<C-g>").await?;
    visible(&s.app, "INSERTED");
    s.focus(false).await?;
    hidden(&s.app, "INSERTED");
    s.focus(true).await?;
    s.keys("x<esc>").await?;
    assert_eq!(text(&s.app), "QUIETINSERTEDabc\nneedle\n");
    s.keys("/j").await?;
    hidden(&s.app, "quiet");
    s.keys("j<esc>/<C-g>").await?;
    assert!(s.app.screen().iter().any(|line| line.contains("x  needle")));
    s.keys("x<ret>").await?;
    assert_eq!(cursor(&s.app), (1, 0));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_uses_the_mode_and_preserves_recursive_and_raw_reads() -> anyhow::Result<()> {
    let config = "[editor]\ntimeout=false\n[nmap]\nQ='l'\ngx='Q'\n[nnoremap]\ngy='Q'\n[vnoremap]\ngx='U'\n[onoremap]\nix='w'";
    let mut s = Session::of(
        configured(config)?
            .with_input_text("#[a|]#lpha beta\n")
            .build()?,
    )
    .await?;
    s.keys("gx").await?;
    assert_eq!(cursor(&s.app), (0, 1));
    s.keys(":nnoremap l $<ret>0gx").await?;
    assert_eq!(cursor(&s.app), (0, 9));
    s.keys(":nnoremap gy l<ret>0gy").await?;
    assert_eq!(cursor(&s.app), (0, 1));
    s.keys("0vwg").await?;
    visible_choice(&s.app, "x", "U");
    s.keys("x").await?;
    assert_eq!(text(&s.app), "ALPHA Beta\n");
    s.keys("0di").await?;
    visible(&s.app, "Inner word");
    s.keys("x").await?;
    assert_eq!(text(&s.app), "Beta\n");
    s.keys(":nnoremap e $<ret>0fe").await?; // e is a raw find target
    assert_eq!(cursor(&s.app), (0, 1));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_preserves_output_and_macro_dot_with_or_without_display() -> anyhow::Result<()>
{
    for show in [true, false] {
        let mut config = helpers::test_config();
        config.editor.auto_info = show;
        let mut s = Session::of(
            AppBuilder::new()
                .with_config(config)
                .with_input_text("#[a|]#bcdef\n")
                .build()?,
        )
        .await?;
        s.keys(":set notimeout<ret>:nnoremap gx x<ret>:digraphs<ret>g")
            .await?;
        assert_eq!(s.app.editor.autoinfo.as_ref().unwrap().title, "Digraphs");
        if show {
            visible(&s.app, "Digraphs");
        }
        hidden(&s.app, "Local textual declaration");
        s.keys("<esc>qag").await?;
        if show {
            visible_choice(&s.app, "x", "x");
        } else {
            hidden(&s.app, "Local textual declaration");
        }
        s.keys("xq@a.").await?;
        assert_eq!(text(&s.app), "def\n");
        s.keys("u").await?;
        assert_eq!(text(&s.app), "cdef\n");
        s.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_multi_key_leader_and_partial_timeout() -> anyhow::Result<()> {
    let config = "mapleader=',,'\n[editor]\ntimeout=false\n[nnoremap]\n'<Leader>gx'='$'\ngx='$'";
    let mut s = Session::of(
        configured(config)?
            .with_input_text("first\n#[a|]#bc\n")
            .build()?,
    )
    .await?;
    s.keys(",,g").await?;
    visible(&s.app, "Goto");
    visible_choice(&s.app, "x", "$");
    s.keys("x").await?;
    assert_eq!(cursor(&s.app), (1, 2));
    s.keys(":set timeout timeoutlen=5<ret>0g").await?;
    visible(&s.app, "Normal g"); // partial mapping expired; still a built-in wait
    visible(&s.app, "First line or count line");
    s.keys("g").await?;
    assert_eq!(cursor(&s.app), (0, 0));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_includes_the_fallback_reader_without_shadowed_aliases() -> anyhow::Result<()>
{
    let config = "[editor]\ntimeout=false\n[nnoremap]\nfx='$'\n[cnoremap]\n'<C-\\><C-g>'='abc'";
    let mut s = Session::of(configured(config)?.with_input_text("#[a|]#bc\n").build()?).await?;
    s.keys("f").await?;
    visible(&s.app, "Character to find");
    s.keys("b").await?;
    assert_eq!(cursor(&s.app), (0, 1));
    s.keys("/<C-\\>").await?;
    visible_choice(&s.app, "^N", "Abandon command line");
    hidden(&s.app, "^N, ^G");
    visible_choice(&s.app, "^G", "abc");
    s.keys("<C-n>").await?;
    hidden(&s.app, "Abandon command line");
    assert_eq!(cursor(&s.app), (0, 1));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_hint_normalized_chord_and_unrelated_confirmation() -> anyhow::Result<()> {
    let config = "[editor]\ntimeout=false\n[nnoremap]\n'<S-z>x'='$'\ngx='w'";
    let mut s = Session::of(
        configured(config)?
            .with_input_text("#[a|]#bc\nb\nc\nd\n")
            .build()?,
    )
    .await?;
    s.keys("<S-Z>").await?;
    visible_choice(&s.app, "x", "$");
    s.keys("x").await?;
    assert_eq!(cursor(&s.app), (0, 2));
    s.keys(":4,2<gt><ret>g").await?;
    visible(&s.app, "Backwards range");
    hidden(&s.app, "First line or count line");
    s.keys("n").await?;
    s.end().await
}

/// Rendering between the keys of a counted yank must not consume its register
/// or change subsequent text input. Paste the abbreviation too: only the typed
/// copy should expand.
#[tokio::test(flavor = "multi_thread")]
async fn next_input_preserves_counted_register_and_text_entry() -> anyhow::Result<()> {
    for (pause, show) in [(false, true), (true, true), (true, false)] {
        let mut config = helpers::test_config();
        config.editor.auto_info = show;
        let mut s = Session::of(
            AppBuilder::new()
                .with_config(config)
                .with_input_text("#[a|]#lpha\nbeta\ngamma\n")
                .build()?,
        )
        .await?;
        s.keys(":iabbrev btw by-the-way<ret>").await?;
        if pause {
            s.keys("\"a2y").await?;
            if show {
                visible(&s.app, "Yank lines");
            } else {
                hidden(&s.app, "Yank lines");
            }
            s.keys("y").await?;
        } else {
            s.keys("\"a2yy").await?;
        }
        // Overwrite the unnamed register before putting the named one.
        s.keys("Gyy\"ap").await?;
        assert_eq!(text(&s.app), "alpha\nbeta\ngamma\nalpha\nbeta\n");
        assert_eq!(cursor(&s.app), (3, 0));
        s.keys("Ibtw<space>").await?;
        assert_eq!(s.app.editor.mode, Mode::Insert);
        s.paste("btw ").await?;
        s.keys("<esc>").await?;
        assert_eq!(s.app.editor.mode, Mode::Normal);
        assert_eq!(
            text(&s.app),
            "alpha\nbeta\ngamma\nby-the-way btw alpha\nbeta\n"
        );
        s.end().await?;
    }
    Ok(())
}

fn status(app: &Application) -> &str {
    app.editor.get_status().map(|s| s.0.as_ref()).unwrap_or("")
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_g_explains_the_two_distinct_destinations() -> anyhow::Result<()> {
    let mut session = Session::new("unrelated\nname declared\nother\n#[n|]#ame here\n").await?;
    for (suffix, destination) in [("g", 0), ("d", 1)] {
        session.keys("G0g").await?;
        let screen = session.app.screen();
        for (key, label) in [
            ("g", "First line or count line"),
            ("d", "Local textual declaration"),
        ] {
            assert!(
                screen
                    .iter()
                    .filter_map(|line| line.split_once(label))
                    .any(|(before, _)| before.trim_end().ends_with(key)),
                "{screen:#?}"
            );
        }
        session.keys(suffix).await?;
        assert_eq!(cursor(&session.app), (destination, 0));
        hidden(&session.app, "Local textual declaration");
    }
    session.keys("G0gg").await?;
    assert_eq!(cursor(&session.app), (0, 0));
    session.keys("G0gd").await?;
    assert_eq!(cursor(&session.app), (1, 0));
    hidden(&session.app, "Local textual declaration");
    session.end().await
}

/// The keys that can follow the Leader in Normal mode, as the box lists
/// them: a key of its own, or the first key of a group.
fn leader_choices() -> Vec<char> {
    let mut keys = Vec::new();
    for (lhs, modes, _) in helix_view::mappings::LEADER_MENU {
        let key = lhs.chars().next().unwrap();
        if modes.intersects(helix_view::mappings::Modes::NORMAL) && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Whether a row of the screen lists `key` as a choice: the key, alone
/// between blanks or the border, and two blanks before what it does.
fn offers(app: &Application, key: char) -> bool {
    let wanted = format!(" {key}  ");
    app.screen().iter().any(|row| {
        row.match_indices(&wanted).any(|(at, _)| {
            let before = row[..at].chars().next_back();
            before.is_none_or(|c| c == ' ' || c == '│')
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn leader_labels_are_distinct_and_the_six_scopes_fit_at_80_by_24() -> anyhow::Result<()> {
    let app = configured(NO_TIMEOUT)?
        .with_input_text("#[o|]#ne\n")
        .build()?;
    let mut session = Session::of(app).await?;
    session.resize(80, 24).await?;
    for (mode, enter) in [(Modes::NORMAL, ""), (Modes::VISUAL, "v")] {
        for &(prefix, _) in LEADER_GROUPS {
            if !LEADER_MENU
                .iter()
                .any(|(keys, modes, _)| modes.intersects(mode) && keys.starts_with(prefix))
            {
                continue;
            }
            session.keys(&format!("{enter}\\{prefix}")).await?;
            let (title, rows) = info(&session.app).expect("missing Leader box");
            let mut labels = std::collections::HashSet::new();
            let mut choices = std::collections::HashMap::new();
            for row in &rows {
                // Three or more spaces separate columns; two separate key and label.
                for choice in row.split("   ").map(str::trim).filter(|s| !s.is_empty()) {
                    let (key, label) = choice.split_once("  ").expect("missing choice label");
                    assert!(
                        labels.insert(label),
                        "{title}: duplicate {label:?} in {rows:#?}"
                    );
                    choices.insert(key, label);
                }
            }
            assert!(!choices.is_empty(), "{title}");
            if mode == Modes::NORMAL && prefix.is_empty() {
                for (key, expected) in [
                    ("s", "Pick a symbol of the buffer"),
                    ("S", "Pick a symbol of the workspace"),
                    ("d", "Pick a diagnostic of the buffer"),
                    ("D", "Pick a workspace diagnostic"),
                    ("e", "Explore files in the workspace"),
                    ("E", "Explore files beside the buffer"),
                ] {
                    assert_eq!(choices[key], expected, "{key}: {rows:#?}");
                }
            }
            session.keys("<esc><esc>").await?;
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_box_too_long_for_the_terminal_is_laid_out_in_two_columns() -> anyhow::Result<()> {
    let choices = leader_choices();
    assert!(choices.len() > 20, "{choices:?}");
    let app = configured(NO_TIMEOUT)?
        .with_input_text("#[o|]#ne\n")
        .build()?;
    let mut session = Session::of(app).await?;
    // rows enough: one column, a choice a row, as ever
    session.resize(100, 60).await?;
    session.keys("\\").await?;
    for key in &choices {
        assert!(
            offers(&session.app, *key),
            "{key} in {:#?}",
            session.app.screen()
        );
    }
    let one_column =
        |app: &Application| app.screen().iter().filter(|row| row.contains("│ ")).count();
    assert_eq!(one_column(&session.app), choices.len());
    // 80 by 24 has 20 rows for the box: every choice is listed, in two
    // columns, and none is counted as left out
    session.resize(80, 24).await?;
    for key in &choices {
        assert!(
            offers(&session.app, *key),
            "{key} in {:#?}",
            session.app.screen()
        );
    }
    hidden(&session.app, "more");
    assert_eq!(one_column(&session.app), choices.len().div_ceil(2));
    visible_choice(&session.app, "f", "Open the file picker in the work…");
    visible_choice(&session.app, "P", "Put the system clipboard before");
    // a column would be too narrow to say anything: one column and the count
    session.resize(40, 24).await?;
    visible(&session.app, &format!("… {} more", choices.len() - 19));
    // not even two columns hold them: one column, the last row the count
    session.resize(80, 12).await?;
    visible(&session.app, &format!("… {} more", choices.len() - 7));
    assert!(offers(&session.app, choices[0]));
    assert!(!offers(&session.app, *choices.last().unwrap()));
    // the choice still runs
    session.keys("l").await?;
    hidden(&session.app, "Leader");
    session.keys("<esc>").await?;
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_g_wait_uses_no_mapping_deadline_or_info_slot() -> anyhow::Result<()> {
    let app = configured("[editor]\ntimeoutlen = 5\n")?.build()?;
    let mut session = Session::of(app).await?;
    session.keys("g").await?;
    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    session.resize(32, 9).await?;
    visible(&session.app, "Normal g");
    visible(&session.app, "more");
    session.resize(100, 100).await?;
    visible(&session.app, "Screen line down");
    hidden(&session.app, "… ");
    session.keys("<esc>").await?;
    hidden(&session.app, "Normal g");
    session.keys("g!").await?;
    hidden(&session.app, "Normal g");
    session.keys("gR").await?;
    assert_eq!(session.app.editor.mode, Mode::Insert);
    hidden(&session.app, "Normal g");
    session.keys("<esc>:digraphs<ret>").await?;
    visible(&session.app, "Digraphs");
    session.keys("g").await?;
    visible(&session.app, "Normal g");
    session.keys("<lt>").await?;
    visible(&session.app, "Digraphs");
    hidden(&session.app, "Normal g");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_g_executes_without_auto_info() -> anyhow::Result<()> {
    let mut config = helpers::test_config();
    config.editor.auto_info = false;
    let app = AppBuilder::new()
        .with_config(config)
        .with_input_text("first\nname declared\n#[n|]#ame here\n")
        .build()?;
    let mut session = Session::of(app).await?;
    session.keys("g").await?;
    hidden(&session.app, "Normal g");
    session.keys("d").await?;
    assert_eq!(cursor(&session.app), (1, 0));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_prefixes_follow_the_active_window_and_count() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\nbeta\n").await?;
    s.resize(100, 100).await?;
    s.keys("2").await?;
    hidden(&s.app, "First line or count line");
    s.keys("g").await?;
    visible(&s.app, "First line or count line");
    s.keys("g").await?;
    assert_eq!(cursor(&s.app), (1, 0));
    s.keys("z").await?;
    visible(&s.app, "Center cursor line");
    s.keys("5").await?;
    visible(&s.app, "Set window height");
    hidden(&s.app, "Center cursor line");
    s.keys("l").await?;
    hidden(&s.app, "Set window height");
    s.keys(":set foldmethod=indent<ret>z").await?;
    hidden(&s.app, "Create fold over motion");
    visible(&s.app, "Open folds recursively");
    s.keys("u").await?;
    hidden(&s.app, "Normal z"); // no spell commands after zu
    s.keys("<esc>\"a").await?;
    hidden(&s.app, "Normal ");
    s.keys("[").await?;
    visible(&s.app, "Add empty lines above");
    visible(&s.app, "Open file under cursor");
    s.keys("<space>").await?;
    assert_eq!(text(&s.app), "alpha\n\nbeta\n");
    hidden(&s.app, "Add empty lines above");
    s.keys("]").await?;
    visible(&s.app, "Add empty lines below");
    s.keys("<esc>Z").await?;
    visible(&s.app, "Save if changed and quit");
    s.keys("<esc>gr").await?;
    visible(&s.app, "Rename symbol");
    s.keys("X").await?;
    assert!(text(&s.app).contains('X'));
    hidden(&s.app, "Rename symbol");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_prefixes_filter_cmdwin_and_follow_window_aliases() -> anyhow::Result<()> {
    let mut s = Session::new("#[x|]#\n").await?;
    s.resize(120, 100).await?;
    s.keys("<C-w>").await?;
    visible(&s.app, "^G, g");
    visible(&s.app, "Split horizontally");
    visible(&s.app, "1–9");
    s.keys("2g").await?;
    visible(&s.app, "Open file in new tab");
    s.keys("<esc><C-w><C-g>").await?;
    visible(&s.app, "Open file in new tab");
    s.keys("f").await?;
    assert!(status(&s.app).contains("E447"), "{}", status(&s.app));
    hidden(&s.app, "Open file in new tab");
    s.keys("q:<C-w>").await?;
    assert!(s.app.editor.cmdwin.is_some());
    visible(&s.app, "Close command-line window");
    hidden(&s.app, "Split horizontally");
    hidden(&s.app, "Tab, file and tag commands");
    s.keys("c").await?;
    assert!(s.app.editor.cmdwin.is_none());
    s.keys("q:Z").await?;
    hidden(&s.app, "Quit without saving");
    s.keys("<esc><C-\\>").await?;
    visible(&s.app, "Close command-line window");
    s.keys("<C-n>").await?;
    assert!(s.app.editor.cmdwin.is_none());
    hidden(&s.app, "Close command-line window");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn operator_choices_follow_the_motion_or_object() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha beta gamma\n").await?;
    s.resize(80, 24).await?;
    s.keys("d2").await?;
    visible(&s.app, "Delete lines");
    visible(&s.app, "Inner text objects");
    hidden(&s.app, "Rename symbol");
    s.keys("i").await?;
    visible(&s.app, "Inner word");
    s.keys("w").await?;
    assert_eq!(text(&s.app), "beta gamma\n");
    hidden(&s.app, "Inner word");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn visual_choices_follow_the_selection_kind() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\nbeta\n").await?;
    s.resize(100, 100).await?;
    s.keys("v").await?;
    hidden(&s.app, "Inner text objects");
    s.keys("i").await?;
    visible(&s.app, "Inner word");
    s.keys("w").await?;
    assert_eq!(selected(&s.app), "alpha");
    hidden(&s.app, "Inner word");
    s.keys("<esc>Vg").await?;
    visible(&s.app, "Uppercase selection");
    hidden(&s.app, "Uppercase over motion");
    hidden(&s.app, "Show character code");
    s.keys("r").await?;
    visible(&s.app, "Code action for selection");
    hidden(&s.app, "Rename symbol");
    s.keys("<esc><esc>gg0<C-v>jg").await?;
    visible(&s.app, "Uppercase block");
    s.keys("U").await?;
    assert_eq!(text(&s.app), "Alpha\nBeta\n");
    assert_eq!(cursor(&s.app), (0, 0));
    hidden(&s.app, "Uppercase block");
    s.keys("v<C-w>").await?;
    visible(&s.app, "Split horizontally");
    s.keys("<esc>").await?;
    hidden(&s.app, "Split horizontally");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn operator_choices_respect_forces_and_doubled_precedence() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#lpha\nbeta\n").await?;
    s.resize(120, 160).await?;
    s.keys("gw").await?;
    visible(&s.app, "Next word"); // gww uses the motion, not short doubling
    hidden(&s.app, "Format lines, keep cursor");
    s.keys("g").await?;
    visible(&s.app, "Format lines, keep cursor"); // gwgw is doubled
    s.keys("<esc>gcg").await?;
    visible(&s.app, "Comment block");
    hidden(&s.app, "Toggle comments on lines");
    s.keys("<esc>gU").await?;
    visible(&s.app, "Uppercase lines");
    s.keys("U").await?;
    assert_eq!(text(&s.app), "ALPHA\nbeta\n");
    s.keys("d<C-v>").await?;
    hidden(&s.app, "Delete lines");
    visible(&s.app, "Force linewise motion");
    visible(&s.app, "Remove surrounding pair");
    s.keys("Vg").await?;
    visible(&s.app, "First line or count line");
    hidden(&s.app, "Join without adding spaces");
    s.keys("g").await?;
    assert_eq!(text(&s.app), "beta\n");
    hidden(&s.app, "First line or count line");
    s.end().await
}

/// The title and the rows of the info box, if one is shown.
pub(super) fn info(app: &Application) -> Option<(String, Vec<String>)> {
    // Mapping discovery no longer takes the command-output Info slot.
    // Read the same title and rows from the real terminal instead.
    let screen = app.screen();
    let mut lines = screen.iter();
    let title = lines.find_map(|line| line.split_once('┌').map(|(_, s)| s))?;
    let title = title.split(['─', '┐']).next()?.trim().to_owned();
    let rows = lines
        .take_while(|line| !line.contains('└'))
        .filter_map(|line| Some(line.split_once('│')?.1.split_once('│')?.0.trim().to_owned()))
        .collect();
    Some((title, rows))
}

// ---------------------------------------------------------------------------
// The menu is mappings on keys the Oracle leaves free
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

/// No default mapping is on a key sequence the Oracle binds: none begins
/// with what the Conformance matrix lists for its mode, and nothing the
/// matrix lists begins with one.
#[test]
fn no_default_mapping_is_on_keys_of_the_conformance_matrix() {
    let entries = matrix_entries();
    // the matrix is read: these are Oracle bindings
    for known in [("normal", "y{motion}"), ("visual", "o")] {
        assert!(
            entries
                .iter()
                .any(|(mode, keys)| (&**mode, &**keys) == known),
            "{known:?} is not in the matrix"
        );
    }

    assert!(LEADER_MENU.len() > 60, "the Leader menu is not there");
    for (keys, modes, command) in LEADER_MENU {
        // as it is typed with the leader vilix starts with
        let typed = format!("\\{keys}");
        for (mode, bound) in &entries {
            let same_mode = match mode.as_str() {
                "normal" => modes.intersects(Modes::NORMAL),
                "visual" => modes.intersects(Modes::VISUAL),
                _ => false,
            };
            // a key of the matrix is its name (`CTRL-W`) or itself, and an
            // argument is written `{char}`
            let bound = bound.split('{').next().unwrap();
            assert!(
                !same_mode
                    || bound.is_empty()
                    || !(typed.starts_with(bound) || bound.starts_with(&typed)),
                "`<Leader>{keys}` (:{command}) is on `{bound}`, which the Oracle binds in {mode} mode"
            );
        }
    }
}

/// Each default mapping is `<Leader>{keys}` to `<Cmd>{name}<CR>`, and the
/// name is an Ex command of the command table.
#[tokio::test(flavor = "multi_thread")]
async fn every_default_mapping_runs_an_ex_command_by_its_name() -> anyhow::Result<()> {
    let app = AppBuilder::new().build()?;
    let mappings: Vec<_> = app.editor.mappings.maps(Modes::MAP).collect();
    assert_eq!(mappings.len(), LEADER_MENU.len());
    for mapping in mappings {
        assert!(mapping.lhs_text.starts_with("<Leader>"), "{mapping:?}");
        let name = mapping
            .rhs_text
            .strip_prefix("<Cmd>")
            .and_then(|rest| rest.strip_suffix("<CR>"))
            .unwrap_or_else(|| panic!("{} is no <Cmd>…<CR>", mapping.rhs_text));
        assert_eq!(
            mapping.rhs,
            [helix_view::mappings::Mapped::Cmd(name.to_owned())]
        );
        assert!(
            helix_term::commands::TYPABLE_COMMAND_LIST
                .iter()
                .any(|command| command.name == name),
            "`:{name}` of `{}` is no Ex command",
            mapping.lhs_text
        );
    }
    // an Ex command the engine runs is in the command table under its name
    for (name, _) in helix_term::vim::leader::COMMANDS {
        assert!(
            helix_term::commands::TYPABLE_COMMAND_LIST
                .iter()
                .any(|command| command.name == *name),
            "`:{name}` is not in the command table"
        );
    }
    // a group of the menu is the beginning of mappings of the menu
    for (group, _) in LEADER_GROUPS {
        assert!(
            LEADER_MENU
                .iter()
                .any(|(keys, _, _)| keys.len() > group.len() && keys.starts_with(group)),
            "no mapping of the menu begins with `<Leader>{group}`"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The info box
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_info_box_lists_the_keys_that_can_follow() -> anyhow::Result<()> {
    let mut app = configured(NO_TIMEOUT)?
        .with_file("foo.rs", None)
        .with_input_text("fn one() { #[t|]#wo(three) }\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (None, Some(&|app| assert_eq!(info(app), None))),
            (
                Some("\\"),
                Some(&|app| {
                    let (title, rows) = info(app).expect("no info box after <Leader>");
                    assert_eq!(title, "Leader");
                    // a mapping with what its Ex command does
                    assert!(
                        rows.contains(&"f  Open the file picker in the workspace".to_owned()),
                        "{rows:?}"
                    );
                    assert!(
                        rows.contains(&"l  Jump to a word by its label".to_owned()),
                        "{rows:?}"
                    );
                    // the beginning of several with the name of the group
                    assert!(rows.contains(&"G  +Debug".to_owned()), "{rows:?}");
                    assert!(rows.contains(&"t  +Syntax tree".to_owned()), "{rows:?}");
                    // only what Normal mode has
                    assert!(!rows.iter().any(|row| row.starts_with("y ")), "{rows:?}");
                    // each key once, in the order of the menu
                    assert_eq!(rows.iter().filter(|row| row.starts_with("G ")).count(), 1);
                    assert_eq!(rows[0], "f  Open the file picker in the workspace");
                    assert_eq!(app.editor.pending_keys, "\\");
                    visible(app, "Leader");
                    visible(app, "+Syntax tree");
                }),
            ),
            (
                // a group has a box of its own
                Some("G"),
                Some(&|app| {
                    let (title, rows) = info(app).expect("no info box after <Leader>G");
                    assert_eq!(title, "Debug");
                    assert!(
                        rows.contains(&"l  Launch the debug target".to_owned()),
                        "{rows:?}"
                    );
                    assert!(rows.contains(&"s  +Switch".to_owned()), "{rows:?}");
                    assert!(!rows.iter().any(|row| row.starts_with("f ")), "{rows:?}");
                    visible(app, "Launch the debug target");
                }),
            ),
            (
                Some("s"),
                Some(&|app| {
                    let (title, rows) = info(app).expect("no info box after <Leader>Gs");
                    assert_eq!(title, "Switch");
                    assert_eq!(rows.len(), 2, "{rows:?}");
                }),
            ),
            (
                // the key that ends a mapping runs it, and the box goes
                Some("t"),
                Some(&|app| {
                    assert_eq!(info(app), None);
                    assert_eq!(app.editor.pending_keys, "");
                    hidden(app, "+Syntax tree");
                    assert_eq!(text(app), "fn one() { two(three) }\n");
                    assert_eq!(cursor(app), (0, 11));
                }),
            ),
            (
                Some("\\t"),
                Some(&|app| {
                    let (title, rows) = info(app).expect("no info box after <Leader>t");
                    assert_eq!(title, "Syntax tree");
                    // (seven since parity ticket 23 added the matching bracket)
                    assert_eq!(rows.len(), 7, "{rows:?}");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                // the key that ends a mapping runs it: the box took none
                Some("o"),
                Some(&|app| {
                    assert_eq!(info(app), None);
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "two");
                }),
            ),
            (
                // Visual mode has its own menu
                Some("\\"),
                Some(&|app| {
                    let (_, rows) = info(app).expect("no info box in Visual mode");
                    assert!(
                        rows.iter().any(|row| row.starts_with("y  Yank")),
                        "{rows:?}"
                    );
                    assert!(
                        rows.iter().any(|row| row.starts_with("s  Surround")),
                        "{rows:?}"
                    );
                    assert!(!rows.iter().any(|row| row.starts_with("f ")), "{rows:?}");
                }),
            ),
            (
                // a key that ends no mapping: the box goes, and the keys
                // are what they are without the menu
                Some("<esc>"),
                Some(&|app| {
                    assert_eq!(info(app), None);
                    assert_eq!(app.editor.pending_keys, "");
                    assert_eq!(app.editor.mode, Mode::Normal);
                    assert_eq!(text(app), "fn one() { two(three) }\n");
                }),
            ),
        ],
        false,
    )
    .await
}

/// The box is shown while the keys wait and no longer: after `timeoutlen`
/// the keys are what they are without a mapping, as with no box.
#[tokio::test(flavor = "multi_thread")]
async fn the_info_box_goes_when_the_wait_is_over() -> anyhow::Result<()> {
    let mut app = configured("[editor]\ntimeoutlen = 5\n")?
        .with_input_text("#[o|]#ne two\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\"),
                Some(&|app| {
                    assert_eq!(info(app), None);
                    assert_eq!(app.editor.pending_keys, "");
                }),
            ),
            (
                // not `<Leader>w…`: the Motion
                Some("w"),
                Some(&|app| {
                    assert_eq!(cursor(app), (0, 4));
                    assert_eq!(app.editor.tree.views().count(), 1);
                }),
            ),
        ],
        false,
    )
    .await
}

/// What follows `<Leader>` and is no key of the menu does what it does
/// where there is no menu.
#[tokio::test(flavor = "multi_thread")]
async fn the_info_box_changes_no_key() -> anyhow::Result<()> {
    let run = |keys: &'static str| async move {
        let mut app = configured(NO_TIMEOUT)?
            .with_input_text("#[o|]#ne two three\n")
            .build()?;
        let state = std::cell::RefCell::new(None);
        let check = |app: &Application| {
            assert_eq!(info(app), None);
            *state.borrow_mut() = Some((text(app), cursor(app), app.editor.mode));
        };
        test_key_sequences(&mut app, vec![(Some(keys), Some(&check))], false).await?;
        anyhow::Ok(state.into_inner().unwrap())
    };
    // `x` and `z` end no mapping of the menu
    let with_menu = run("\\xw\\zdw").await?;
    let without = run(":mapclear<ret>\\xw\\zdw").await?;
    assert_eq!(with_menu, without);
    Ok(())
}

// ---------------------------------------------------------------------------
// The mappings of the menu are mappings
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_user_mapping_replaces_a_default_one() -> anyhow::Result<()> {
    let config = "[nnoremap]\n\"<Leader>f\" = \"dw\"\n";
    test_with_config(configured(config)?, ("#[o|]#ne two\n", "\\f", "#[t|]#wo\n")).await?;
    // at runtime too, and for its mode only
    let mut app = AppBuilder::new()
        .with_file("foo.rs", None)
        .with_input_text("fn one() { #[t|]#wo(three) }\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":nnoremap <lt>Leader<gt>to x<ret>\\to"),
                Some(&|app| {
                    assert_eq!(text(app), "fn one() { wo(three) }\n");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some("v\\to"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "wo");
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn unmap_removes_a_default_mapping() -> anyhow::Result<()> {
    let mut app = configured("[editor]\ntimeoutlen = 5\n")?
        .with_file("foo.rs", None)
        .with_input_text("fn one() { #[t|]#wo(three) }\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":map <lt>Leader<gt>to<ret>"),
                Some(&|app| {
                    assert!(
                        status(app).contains("<Leader>to")
                            && status(app).contains("<Cmd>syntax-expand<CR>"),
                        "{}",
                        status(app)
                    )
                }),
            ),
            (
                Some(":nunmap <lt>Leader<gt>to<ret>\\to"),
                Some(&|app| {
                    // `\`, `t` and `o` are what they are without it: `to`
                    // goes to before the next `o`
                    assert_eq!(app.editor.mode, Mode::Normal);
                    assert_eq!(cursor(app), (0, 12));
                }),
            ),
            (
                // Visual mode still has it
                Some("0fwv\\to"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "two");
                }),
            ),
            (
                Some("<esc>:unmap <lt>Leader<gt>to<ret>:unmap <lt>Leader<gt>to<ret>"),
                Some(&|app| assert_eq!(status(app), "E31: No such mapping")),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapleader_moves_the_whole_menu() -> anyhow::Result<()> {
    let config = "mapleader = \" \"\n[editor]\ntimeoutlen = 5\n";
    let mut app = configured(config)?
        .with_file("foo.rs", None)
        .with_input_text("fn one() { #[t|]#wo(three) }\n")
        .build()?;
    let space = helix_view::input::KeyEvent {
        code: helix_view::keyboard::KeyCode::Char(' '),
        modifiers: helix_view::keyboard::KeyModifiers::NONE,
    };
    let mappings: Vec<_> = app.editor.mappings.maps(Modes::MAP).collect();
    assert_eq!(mappings.len(), LEADER_MENU.len());
    for mapping in mappings {
        assert_eq!(mapping.lhs[0], space, "{mapping:?}");
    }
    test_key_sequences(
        &mut app,
        vec![
            (
                // nothing is left after `\`
                Some("\\to"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Normal);
                    assert_eq!(cursor(app), (0, 12));
                }),
            ),
            (
                Some("0fw<space>to"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "two");
                }),
            ),
            (
                // `<Space>` alone is the Motion it is in the Oracle
                Some("<esc>0<space>"),
                Some(&|app| assert_eq!(cursor(app), (0, 1))),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Pickers
// ---------------------------------------------------------------------------

/// A picker is opened from the menu and closed again: while it is open the
/// keys are its own, and no key reaches the buffer.
#[tokio::test(flavor = "multi_thread")]
async fn pickers_open_and_close() -> anyhow::Result<()> {
    for (keys, shown) in [
        ("\\f", None),
        ("\\F", None),
        ("\\e", None),
        // the buffer has no file: this says so and opens where `\e` does
        ("\\E", None),
        ("\\c", None),
        ("\\b", None),
        ("\\j", None),
        ("\\?", Some(":buffer-picker")),
        (":file-picker<ret>", None),
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("#[o|]#ne two\n")
            .build()?;
        test_key_sequences(
            &mut app,
            vec![
                (
                    Some(keys),
                    Some(&|app| {
                        let error = app.editor.get_status().is_some_and(|(_, severity)| {
                            *severity == helix_view::editor::Severity::Error
                        });
                        assert!(!error || keys == "\\E", "{keys}: {}", status(app));
                        if let Some(shown) = shown {
                            visible(app, shown);
                        }
                    }),
                ),
                (
                    // typed into the picker
                    Some("xdd"),
                    Some(&|app| assert_eq!(text(app), "one two\n", "{keys}")),
                ),
                (
                    Some("<esc>x"),
                    Some(&|app| assert_eq!(text(app), "ne two\n", "{keys}")),
                ),
            ],
            false,
        )
        .await?;
    }
    Ok(())
}

/// A picker that previews a file whose text gets no highlighting comes to
/// rest: a file of no language, and one of a language that has no grammar.
/// The preview asked for the highlighting again every time it was drawn, and
/// every answer drew it again, so the application was never idle while such
/// a file was previewed. `pickers_open_and_close` saw that wherever the
/// first file of the current directory was such a one.
#[tokio::test(flavor = "multi_thread")]
async fn a_picker_that_previews_a_file_without_highlighting_comes_to_rest() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["edited", "plain", "other.nogrammar"] {
        std::fs::write(dir.path().join(name), "one two\n")?;
    }
    let languages = r#"
        [[language]]
        name = "nogrammar"
        scope = "source.nogrammar"
        file-types = ["nogrammar"]
        roots = []
    "#;
    let mut app = AppBuilder::new()
        .with_lang_loader(helpers::test_syntax_loader(Some(languages.into())))
        .with_file(dir.path().join("edited"), None)
        .build()?;
    // every file of the directory is previewed once
    let typing = test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\E"),
                Some(&|app| {
                    visible(app, "plain");
                    visible(app, "other.nogrammar");
                }),
            ),
            (Some("<C-n>"), None),
            (Some("<C-n>"), None),
            (Some("<C-n>"), None),
            (
                Some("<esc>x"),
                Some(&|app| assert_eq!(text(app), "ne two\n")),
            ),
        ],
        false,
    );
    tokio::time::timeout(std::time::Duration::from_secs(30), typing)
        .await
        .map_err(|_| anyhow::anyhow!("the application is never idle"))?
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_picker_opens_again() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne two\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\'"),
                Some(&|app| assert_eq!(status(app), "no last picker")),
            ),
            (Some("\\?"), Some(&|app| visible(app, ":buffer-picker"))),
            (Some("<esc>"), Some(&|app| hidden(app, ":buffer-picker"))),
            (Some("\\'"), Some(&|app| visible(app, ":buffer-picker"))),
            (
                Some("<esc>x"),
                Some(&|app| assert_eq!(text(app), "ne two\n")),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn global_search_with_multibyte_chars() -> anyhow::Result<()> {
    // Assert that `helix_term::commands::global_search` handles multibyte characters correctly.
    test((
        indoc! {"\
            // Hello world!
            // #[|
            ]#
            "},
        // start global search
        "\\/«十分に長い マルチバイトキャラクター列» で検索<ret><esc>",
        indoc! {"\
            // Hello world!
            // #[|
            ]#
            "},
    ))
    .await?;

    Ok(())
}

// ---------------------------------------------------------------------------
// The gotos of the language server
// ---------------------------------------------------------------------------

async fn scripted() -> anyhow::Result<(tempfile::NamedTempFile, Application)> {
    let file = tempfile::Builder::new().suffix(".scripted").tempfile()?;
    std::fs::write(file.path(), "one\ntwo\ntag\nfour\ntype\nsix\n")?;
    let mut app = AppBuilder::new()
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

/// Types `keys` and waits until what the language server was asked for
/// has put the cursor in the line `line` (from 0).
async fn goes_to(session: &mut Session, keys: &str, line: usize) -> anyhow::Result<()> {
    session.keys(keys).await?;
    session.wait_for(|app| cursor(app).0 == line).await;
    assert_eq!(cursor(&session.app).0, line, "{keys}");
    Ok(())
}

/// Types `keys` and waits until the picker they open lists `rows`: its
/// list is there when the language server and the matcher have given it,
/// which is not when the key is handled.
async fn lists(session: &mut Session, keys: &str, rows: &[&str]) -> anyhow::Result<()> {
    session.keys(keys).await?;
    session
        .wait_for(|app| {
            let screen = app.screen().join("\n");
            rows.iter().all(|row| screen.contains(row))
        })
        .await;
    for row in rows {
        visible(&session.app, row);
    }
    Ok(())
}

/// The stand-in answers a declaration and a type definition with one place,
/// references and implementations with two: one is gone to, several are
/// listed in a picker.
#[tokio::test(flavor = "multi_thread")]
async fn language_server_gotos_go_or_list_in_a_picker() -> anyhow::Result<()> {
    let (_file, app) = scripted().await?;
    let mut session = Session::on_its_screen(app);
    let line = |session: &Session| cursor(&session.app).0;
    let listed = [".scripted:2", ".scripted:4"];

    goes_to(&mut session, "\\gD", 4).await?;
    // the jump is in the jumplist
    session.keys("<C-o>").await?;
    assert_eq!(line(&session), 0);
    goes_to(&mut session, "\\gy", 4).await?;
    goes_to(&mut session, "gg\\gd", 2).await?;
    lists(&mut session, "gg\\gi", &listed).await?;
    // the picker is given up: the cursor stays
    session.keys("<esc>").await?;
    assert_eq!(line(&session), 0);
    lists(&mut session, "\\gi", &listed).await?;
    session.keys("<ret>").await?;
    assert_eq!(line(&session), 1);
    lists(&mut session, "gg\\gr", &listed).await?;
    session.keys("<C-n><ret>").await?;
    assert_eq!(line(&session), 3);
    goes_to(&mut session, ":goto-declaration<ret>", 4).await?;
    session.end().await
}

/// The symbols and the diagnostics the stand-in gives are listed in their
/// pickers, and a picker that is given up leaves the cursor where it was.
#[tokio::test(flavor = "multi_thread")]
async fn symbol_and_diagnostics_pickers_list_what_the_language_server_gives() -> anyhow::Result<()>
{
    let (_file, app) = scripted().await?;
    let mut session = Session::on_its_screen(app);
    let closed = |session: &Session| {
        assert_eq!(cursor(&session.app), (0, 0));
        assert_eq!(text(&session.app), "one\ntwo\ntag\nfour\ntype\nsix\n");
    };

    lists(&mut session, "\\d", &["diagnostic 3"]).await?;
    session.keys("x<esc>").await?;
    closed(&session);
    lists(&mut session, "\\D", &["diagnostic 5"]).await?;
    session.keys("x<esc>").await?;
    closed(&session);
    lists(&mut session, "\\s", &["function tag"]).await?;
    session.keys("x<esc>").await?;
    closed(&session);
    // the symbols of the workspace are asked for as they are typed
    lists(&mut session, "\\Soutside", &["outside"]).await?;
    session.keys("<esc>").await?;
    closed(&session);
    // an accepted diagnostic is gone to: the second of the three the
    // picker lists
    let all = ["diagnostic 1", "diagnostic 3", "diagnostic 5"];
    lists(&mut session, "\\d", &all).await?;
    session.keys("<C-n><ret>").await?;
    assert_eq!(cursor(&session.app).0, 3);
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goto_without_a_language_server_says_so() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne two\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![(
            Some("\\gD"),
            Some(&|app| {
                assert!(status(app).contains("declaration"), "{}", status(app));
                assert_eq!(cursor(app), (0, 0));
            }),
        )],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// The syntax tree
// ---------------------------------------------------------------------------

const BRANCHES: &str = indoc! {r#"
    fn foo() {
        let result = if true {
            "yes"
        } else {
            "no"
        };
    }
"#};

/// A Rust buffer with `text`, the cursor at `line` and `column`.
fn rust(text: &str, line: usize, column: usize) -> anyhow::Result<Application> {
    let mut app = AppBuilder::new()
        .with_file("foo.rs", None)
        .with_input_text(format!("#[|{}]#", text))
        .build()?;
    let (view, doc) = helix_view::current!(app.editor);
    let pos = doc.text().line_to_char(line) + column;
    doc.set_selection(view.id, helix_core::Selection::single(pos, pos + 1));
    Ok(app)
}

/// Moved here by ticket 05 from Helix's `<A-e>`: the end of the parent node.
#[tokio::test(flavor = "multi_thread")]
async fn test_move_parent_node_end() -> anyhow::Result<()> {
    // on the closing quote of "no"
    let mut app = rust(BRANCHES, 4, 11)?;
    test_key_sequences(
        &mut app,
        vec![
            // the cursor is on the last character of the string: the node
            // around it is the block, which ends in `}`
            (Some("\\te"), Some(&|app| assert_eq!(cursor(app), (5, 4)))),
            // the declaration ends in `;`
            (Some("\\te"), Some(&|app| assert_eq!(cursor(app), (5, 5)))),
            // the body of the function
            (Some("\\te"), Some(&|app| assert_eq!(cursor(app), (6, 0)))),
            // nothing is around the function: the cursor stays
            (Some("\\te"), Some(&|app| assert_eq!(cursor(app), (6, 0)))),
            // from inside a node, its own end: the text of the string
            (
                Some("5G0fn\\te"),
                Some(&|app| assert_eq!(cursor(app), (4, 10))),
            ),
            // Visual mode extends: the text, the string, the block
            (
                Some("5G0fnv\\te\\te\\te"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "no\"\n    }");
                }),
            ),
        ],
        false,
    )
    .await
}

/// Moved here by ticket 05 from Helix's `<A-b>`: the start of the parent node.
#[tokio::test(flavor = "multi_thread")]
async fn test_move_parent_node_start() -> anyhow::Result<()> {
    // on the closing quote of "no"
    let mut app = rust(BRANCHES, 4, 11)?;
    test_key_sequences(
        &mut app,
        vec![
            // the string begins at its opening quote
            (Some("\\tb"), Some(&|app| assert_eq!(cursor(app), (4, 8)))),
            // the block of the `else`
            (Some("\\tb"), Some(&|app| assert_eq!(cursor(app), (3, 11)))),
            // the `else` clause
            (Some("\\tb"), Some(&|app| assert_eq!(cursor(app), (3, 6)))),
            // the `if` expression
            (Some("\\tb"), Some(&|app| assert_eq!(cursor(app), (1, 17)))),
            // the declaration
            (Some("\\tb"), Some(&|app| assert_eq!(cursor(app), (1, 4)))),
            // Visual mode extends, backwards
            (
                Some("5G0fnv\\tb\\tb"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "{\n        \"n");
                    assert_eq!(cursor(app), (3, 11));
                }),
            ),
        ],
        false,
    )
    .await
}

const FUNCTIONS: &str = indoc! {r##"
    fn inc(x: usize) -> usize { x + 1 }
    fn dec(x: usize) -> usize { x - 1 }
    fn ident(x: usize) -> usize { x }
"##};

/// Moved here by ticket 05 from Helix's `<A-n>`: the next sibling is
/// selected, in Visual mode.
#[tokio::test(flavor = "multi_thread")]
async fn test_select_next_sibling() -> anyhow::Result<()> {
    // on the `}` of the first function
    let mut app = rust(FUNCTIONS, 0, 34)?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\tn"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "fn dec(x: usize) -> usize { x - 1 }");
                    // the cursor is at the end
                    assert_eq!(cursor(app), (1, 34));
                }),
            ),
            (
                // from the Visual area, whichever end the cursor is at
                Some("o\\tn"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "fn ident(x: usize) -> usize { x }");
                    assert_eq!(cursor(app), (2, 32));
                }),
            ),
            (
                // an Operator takes what was selected
                Some("d"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Normal);
                    assert_eq!(text(app).lines().count(), 3);
                    assert_eq!(text(app).lines().nth(2), Some(""));
                }),
            ),
        ],
        false,
    )
    .await
}

/// Moved here by ticket 05 from Helix's `<A-p>`: the previous sibling is
/// selected, in Visual mode.
#[tokio::test(flavor = "multi_thread")]
async fn test_select_prev_sibling() -> anyhow::Result<()> {
    // on the `f` of the third function
    let mut app = rust(FUNCTIONS, 2, 0)?;
    test_key_sequences(
        &mut app,
        vec![
            (
                Some("\\tp"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "fn dec(x: usize) -> usize { x - 1 }");
                    // the cursor is at the start
                    assert_eq!(cursor(app), (1, 0));
                }),
            ),
            (
                Some("o\\tp"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "fn inc(x: usize) -> usize { x + 1 }");
                    assert_eq!(cursor(app), (0, 0));
                }),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn range_siblings_edit_only_named_nodes_in_the_injected_array() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_file("foo.html", None)
        .with_input_text("#[|<script>const xs = [10, 222, 34];</script>]#")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![(
            Some("0f1v\\mfsiblings<ret>rZ<ret>"),
            Some(&|app| {
                assert_eq!(
                    text(app).trim_end(),
                    "<script>const xs = [Z, Z, Z];</script>"
                );
                assert_eq!(app.editor.mode, Mode::Normal);
            }),
        )],
        false,
    )
    .await
}

/// Moved here by ticket 05: expand, shrink and the siblings look at the
/// syntax tree of the language injected where the cursor is.
#[tokio::test(flavor = "multi_thread")]
async fn tree_sitter_motions_work_across_injections() -> anyhow::Result<()> {
    const HTML: &str = "<script>let x = 1;</script>";
    let html = |keys: &'static str, expected: &'static str| async move {
        let mut app = AppBuilder::new()
            .with_file("foo.html", None)
            .with_input_text(format!("#[|{HTML}]#"))
            .build()?;
        let check = |app: &Application| {
            assert_eq!(app.editor.mode, Mode::Visual, "{keys}");
            assert_eq!(selected(app), expected, "{keys}");
        };
        test_key_sequences(&mut app, vec![(Some(keys), Some(&check))], false).await
    };
    // from the `x`
    html("0fx\\to", "x = 1").await?;
    // When the full injected layer is selected, expanding goes on to a
    // more shallow layer.
    html("0flvf;\\to", HTML).await?;
    html("0fxv4l\\ti", "x").await?;
    html("0fx\\tn", "=").await?;
    html("0fx\\tp", "let").await?;
    Ok(())
}

/// Moved here by ticket 05: shrinking goes back to what was selected before
/// it was expanded, but not to what was selected before an edit.
#[tokio::test(flavor = "multi_thread")]
async fn shrink_selection_after_edit() -> anyhow::Result<()> {
    let run = |keys: &'static str, expected: &'static str| async move {
        let mut app = AppBuilder::new()
            .with_file("foo.rs", None)
            .with_input_text("let x = foo(#[b|]#ar);\n")
            .build()?;
        let check = |app: &Application| {
            assert_eq!(app.editor.mode, Mode::Visual, "{keys}");
            assert_eq!(selected(app), expected, "{keys}");
        };
        test_key_sequences(&mut app, vec![(Some(keys), Some(&check))], false).await
    };
    run("\\to", "bar").await?;
    run("\\to\\to", "(bar)").await?;
    run("\\to\\to\\to", "foo(bar)").await?;
    // back the way it came
    run("\\to\\to\\to\\ti", "(bar)").await?;
    run("\\to\\to\\to\\ti\\ti", "bar").await?;
    // after an edit the way back is forgotten: the first child node
    run("\\to\\to<esc>Izzzz<esc>f(vf)\\ti", "(").await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_syntax_tree_is_needed() -> anyhow::Result<()> {
    for keys in [
        "\\to", "\\ti", "\\tn", "\\tp", "\\te", "\\tb", "\\]f", "\\[c",
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("one #[t|]#wo three\n")
            .build()?;
        let check = |app: &Application| {
            assert_eq!(
                status(app),
                "Syntax-tree is not available in current buffer",
                "{keys}"
            );
            assert_eq!(app.editor.mode, Mode::Normal, "{keys}");
            assert_eq!(cursor(app), (0, 4), "{keys}");
        };
        test_key_sequences(&mut app, vec![(Some(keys), Some(&check))], false).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tree-sitter motions
// ---------------------------------------------------------------------------

const MODULE: &str = indoc! {r#"
    // first
    struct One {}

    fn one(a: usize, b: usize) {}

    /// second
    struct Two {}

    #[test]
    fn two() {}

    fn three() {}
"#};

#[tokio::test(flavor = "multi_thread")]
async fn tree_sitter_motions_go_to_functions_classes_arguments_comments_and_tests(
) -> anyhow::Result<()> {
    let mut app = rust(MODULE, 0, 0)?;
    let at = |line: usize, column: usize| {
        move |app: &Application| assert_eq!(cursor(app), (line, column))
    };
    test_key_sequences(
        &mut app,
        vec![
            (Some("\\]f"), Some(&at(3, 0))),
            (Some("\\]f"), Some(&at(8, 0))),
            (Some("\\]f"), Some(&at(11, 0))),
            // there is no further one: the cursor stays
            (Some("\\]f"), Some(&at(11, 0))),
            (Some("\\[f"), Some(&at(8, 0))),
            // with a count
            (Some("gg2\\]f"), Some(&at(8, 0))),
            (Some("G2\\[f"), Some(&at(3, 0))),
            // it is a jump
            (Some("<C-o>"), Some(&at(11, 0))),
            (Some("gg\\]t"), Some(&at(1, 0))),
            (Some("\\]t"), Some(&at(6, 0))),
            (Some("\\[t"), Some(&at(1, 0))),
            (Some("\\]a"), Some(&at(3, 7))),
            (Some("\\]a"), Some(&at(3, 17))),
            (Some("\\[a"), Some(&at(3, 7))),
            (Some("gg\\]c"), Some(&at(5, 0))),
            (Some("\\[c"), Some(&at(0, 0))),
            (Some("\\]T"), Some(&at(8, 0))),
            (Some("G\\[T"), Some(&at(8, 0))),
            // Visual mode extends, and takes the function in (parity
            // ticket 23: before, the area ended on its first character)
            (
                Some("ggv\\]f"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(
                        selected(app),
                        "// first\nstruct One {}\n\nfn one(a: usize, b: usize) {}"
                    );
                }),
            ),
            (
                // an Ex command like any other
                Some("<esc>gg:goto-next-function<ret>"),
                Some(&at(3, 0)),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Jump labels
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_label_goes_to_its_word() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("#[o|]#ne two\nthree four\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![
            (
                // the labels are shown over the other words: `aa`, `ab`, …
                Some("\\l"),
                Some(&|app| {
                    visible(app, "aao");
                    visible(app, "abree");
                    assert_eq!(text(app), "one two\nthree four\n");
                }),
            ),
            (
                Some("ab"),
                Some(&|app| {
                    hidden(app, "abree");
                    assert_eq!(app.editor.mode, Mode::Normal);
                    assert_eq!(cursor(app), (1, 0));
                    assert_eq!(selected(app), "t");
                }),
            ),
            // the jump is in the jumplist
            (Some("<C-o>"), Some(&|app| assert_eq!(cursor(app), (0, 0)))),
            (
                // Visual mode extends to the word
                Some("v\\l"),
                Some(&|app| assert_eq!(app.editor.mode, Mode::Visual)),
            ),
            (
                Some("ab"),
                Some(&|app| {
                    assert_eq!(app.editor.mode, Mode::Visual);
                    assert_eq!(selected(app), "one two\nt");
                }),
            ),
            (
                // a key that is no label gives it up, and is no command
                Some("<esc>gg\\l<del>"),
                Some(&|app| {
                    hidden(app, "abree");
                    assert_eq!(text(app), "one two\nthree four\n");
                    assert_eq!(cursor(app), (0, 0));
                }),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Visual surround
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn visual_surround_puts_a_pair_around_the_area() -> anyhow::Result<()> {
    test(("one #[t|]#wo three\n", "viw\\s)", "one #[(|]#two) three\n")).await?;
    test((
        "one #[t|]#wo three\n",
        "ve\\s\"",
        "one #[\"|]#two\" three\n",
    ))
    .await?;
    // linewise: around the text of the lines
    test((
        "  #[o|]#ne\n  two\nthree\n",
        "Vj\\s{",
        "  #[{|]#one\n  two}\nthree\n",
    ))
    .await?;
    // one undo takes it back
    test(("one #[t|]#wo three\n", "viw\\s)u", "one #[t|]#wo three\n")).await?;
    // a key that is no character gives it up
    test((
        "one #[t|]#wo three\n",
        "viw\\s<esc>",
        "one #[t|]#wo three\n",
    ))
    .await?;

    // in Normal mode `<Leader>s` is the symbol picker; the Ex command says
    // what it needs
    let mut app = AppBuilder::new()
        .with_input_text("one #[t|]#wo three\n")
        .build()?;
    test_key_sequences(
        &mut app,
        vec![(
            Some(":surround-add<ret>"),
            Some(&|app| {
                assert!(status(app).contains("Visual mode"), "{}", status(app));
                assert_eq!(text(app), "one two three\n");
            }),
        )],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// Windows and the clipboard
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn window_keys_of_the_menu_do_what_ctrl_w_does() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    let windows = |app: &Application| app.editor.tree.views().count();
    let focused = |app: &Application| {
        let focus = app.editor.tree.focus;
        app.editor
            .tree
            .views()
            .position(|(view, _)| view.id == focus)
            .unwrap()
    };
    test_key_sequences(
        &mut app,
        vec![
            (Some("\\ws"), Some(&|app| assert_eq!(windows(app), 2))),
            (Some("\\wv"), Some(&|app| assert_eq!(windows(app), 3))),
            (
                Some("\\wq"),
                Some(&|app| {
                    assert_eq!(windows(app), 2);
                    assert_eq!(focused(app), 0);
                }),
            ),
            (Some("\\wj"), Some(&|app| assert_eq!(focused(app), 1))),
            (Some("\\wk"), Some(&|app| assert_eq!(focused(app), 0))),
            (Some("\\ww"), Some(&|app| assert_eq!(focused(app), 1))),
            (
                // moved to the very top, it is the first window
                Some("\\wK"),
                Some(&|app| {
                    assert_eq!(windows(app), 2);
                    assert_eq!(focused(app), 0);
                }),
            ),
            (Some("\\wo"), Some(&|app| assert_eq!(windows(app), 1))),
            (Some("\\wnv"), Some(&|app| assert_eq!(windows(app), 2))),
            (Some("\\wl"), Some(&|app| assert_eq!(focused(app), 1))),
            (Some("\\wh"), Some(&|app| assert_eq!(focused(app), 0))),
            (Some("\\wL"), Some(&|app| assert_eq!(focused(app), 1))),
            (Some("\\wH"), Some(&|app| assert_eq!(focused(app), 0))),
            (Some("\\wns"), Some(&|app| assert_eq!(windows(app), 3))),
            (Some("\\wJ"), Some(&|app| assert_eq!(focused(app), 2))),
        ],
        false,
    )
    .await
}

/// The clipboard keys are the register `+`: its provider is driven, not the
/// clipboard of the desktop.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn clipboard_keys_of_the_menu_use_the_plus_register() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let clip = dir.path().join("clipboard");
    let primary = dir.path().join("primary");
    std::fs::write(&clip, "")?;
    std::fs::write(&primary, "")?;
    let read = |path: &std::path::Path| serde_json::json!({"command":"cat","args":[path]});
    let write = |path: &std::path::Path| serde_json::json!({"command":"sh","args":["-c","cat > \"$1\"","sh",path]});
    let mut config = test_config();
    config.editor.clipboard_provider = serde_json::from_value(serde_json::json!({"custom": {
        "yank":read(&clip),"paste":write(&clip),"yank-primary":read(&primary),"paste-primary":write(&primary)
    }}))?;
    let mut app = AppBuilder::new()
        .with_config(config)
        .with_input_text("#[o|]#ne two\nthree\n")
        .build()?;
    let clipboard = || std::fs::read_to_string(&clip).unwrap();
    test_key_sequences(
        &mut app,
        vec![
            (
                // Normal mode: the line
                Some("\\Y"),
                Some(&|app| {
                    assert_eq!(clipboard(), "one two\n");
                    assert_eq!(text(app), "one two\nthree\n");
                }),
            ),
            (
                Some("j\\p"),
                Some(&|app| assert_eq!(text(app), "one two\nthree\none two\n")),
            ),
            (
                Some("gg\\P"),
                Some(&|app| assert_eq!(text(app), "one two\none two\nthree\none two\n")),
            ),
            (
                // the dot command repeats it as the put it is
                Some("."),
                Some(&|app| assert_eq!(text(app), "one two\none two\none two\nthree\none two\n")),
            ),
            (
                // Visual mode: the area
                Some("Gviw\\y"),
                Some(&|app| {
                    assert_eq!(clipboard(), "one");
                    assert_eq!(app.editor.mode, Mode::Normal);
                }),
            ),
            (
                Some("wviw\\R"),
                Some(&|app| {
                    assert_eq!(text(app).lines().last(), Some("one one"));
                    // the clipboard is what it was
                    assert_eq!(clipboard(), "one");
                }),
            ),
            (
                Some(":clipboard-paste-replace<ret>"),
                Some(&|app| assert!(status(app).contains("Visual mode"), "{}", status(app))),
            ),
        ],
        false,
    )
    .await
}

// ---------------------------------------------------------------------------
// The debugger
// ---------------------------------------------------------------------------

/// The debugger keys reach the debugger: with no session each says so, and
/// a breakpoint is kept for the session to come.
#[tokio::test(flavor = "multi_thread")]
async fn debugger_keys_reach_the_debugger() -> anyhow::Result<()> {
    let file = tempfile::Builder::new().suffix(".txt").tempfile()?;
    std::fs::write(file.path(), "one\ntwo\n")?;
    let mut app = AppBuilder::new().with_file(file.path(), None).build()?;
    let breakpoints =
        |app: &Application| app.editor.breakpoints.values().map(Vec::len).sum::<usize>();
    test_key_sequences(
        &mut app,
        vec![
            (Some("j\\Gb"), Some(&|app| assert_eq!(breakpoints(app), 1))),
            (Some("\\Gb"), Some(&|app| assert_eq!(breakpoints(app), 0))),
            (
                Some(":debug-toggle-breakpoint<ret>"),
                Some(&|app| assert_eq!(breakpoints(app), 1)),
            ),
            (
                Some("\\Gl"),
                Some(&|app| assert!(!status(app).is_empty(), "nothing is said")),
            ),
        ],
        false,
    )
    .await?;

    // without a session the keys that need one do nothing, and no key
    // reaches the buffer as something else
    for keys in [
        "\\Gc", "\\Gh", "\\Gi", "\\Go", "\\Gn", "\\Gv", "\\Gt", "\\Gr", "\\Gst", "\\Gsf", "\\Ge",
        "\\GE",
    ] {
        let mut app = AppBuilder::new()
            .with_input_text("#[o|]#ne two\n")
            .build()?;
        let check = |app: &Application| {
            assert_eq!(text(app), "one two\n", "{keys}");
            assert_eq!(cursor(app), (0, 0), "{keys}");
            assert_eq!(app.editor.mode, Mode::Normal, "{keys}");
        };
        test_key_sequences(&mut app, vec![(Some(keys), Some(&check))], false).await?;
    }
    Ok(())
}
