//! Mapping behavior whose configuration, timeout or message a Golden cannot capture.

use super::*;
use helix_term::config::ConfigLoadError;

fn configured(source: &str) -> anyhow::Result<AppBuilder> {
    let mut config = Config::load(Ok(&source.to_owned()), Err(ConfigLoadError::default()))
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    let mut test = helpers::test_config();
    std::mem::swap(&mut test.editor.mappings, &mut config.editor.mappings);
    test.editor.options = config.editor.options;
    Ok(AppBuilder::new().with_config(test))
}

#[tokio::test(flavor = "multi_thread")]
async fn configured_leader_runs_the_mode_specific_mapping() -> anyhow::Result<()> {
    let config = r#"
        mapleader = ","
        [map]
        "<Leader>x" = "w"
        [nnoremap]
        "<Leader>x" = "dw"
        [nmap]
        d = "l"
    "#;
    test_with_config(configured(config)?, ("#[o|]#ne two", ",x", "#[t|]#wo")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prefix_runs_its_shorter_mapping_when_timeoutlen_expires() -> anyhow::Result<()> {
    let config = "[editor]\ntimeoutlen = 5\n[nmap]\nQ = 'w'\nQQ = 'dw'";
    test_with_config(configured(config)?, ("#[o|]#ne two", "Q", "one #[t|]#wo")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn notimeout_waits_across_idle_for_the_other_key() -> anyhow::Result<()> {
    let config = "[editor]\ntimeout = false\ntimeoutlen = 1\n[nmap]\nQ = 'w'\nQQ = 'dw'";
    let mut app = configured(config)?
        .with_input_text("#[o|]#ne two\n")
        .build()?;
    let waiting = |app: &Application| assert_eq!("Q", app.editor.pending_keys);
    let done = |app: &Application| assert_eq!(helix_view::doc!(app.editor).text(), "two\n");
    test_key_sequences(
        &mut app,
        vec![(Some("Q"), Some(&waiting)), (Some("Q"), Some(&done))],
        false,
    )
    .await
}

/// As in the Oracle (Neovim 0.11.5 in a terminal, `nmap Q w` and
/// `nmap QQ dw`, the keys typed with pauses): after `timeoutlen`
/// milliseconds `Q` alone runs the shorter mapping, and `QQ` typed without a
/// pause the longer one; with `notimeout` `Q` waits however long the next
/// key takes, and a key that does not go on with a mapping runs the shorter
/// one before itself. A built-in key that waits for more, such as `d`, is no
/// mapping and waits past `timeoutlen`.
#[tokio::test(flavor = "multi_thread")]
async fn timeout_and_timeoutlen_say_how_long_the_keys_of_a_mapping_wait() -> anyhow::Result<()> {
    let mut app = configured("[nmap]\nQ = 'w'\nQQ = 'dw'")?
        .with_input_text("#[o|]#ne two three\n")
        .build()?;
    // longer than every `timeoutlen` set here
    let pause = || std::thread::sleep(std::time::Duration::from_millis(150));
    let state = |app: &Application| {
        let (view, doc) = helix_view::current_ref!(app.editor);
        let text = doc.text().slice(..);
        let cursor = doc.selection(view.id).primary().cursor(text);
        let pending = app.editor.pending_keys.to_string();
        (text.to_string(), cursor, pending)
    };
    let is = |app: &Application, text: &str, cursor: usize, pending: &str| {
        assert_eq!(state(app), (text.to_string(), cursor, pending.to_string()))
    };
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set timeoutlen=50<ret>Q"),
                Some(&|app| is(app, "one two three\n", 4, "")),
            ),
            (Some("Q"), Some(&|app| is(app, "one two three\n", 8, ""))),
            (Some("0QQ"), Some(&|app| is(app, "two three\n", 0, ""))),
            (
                Some("u0d"),
                Some(&|app| {
                    assert_eq!(state(app).0, "one two three\n");
                    pause();
                }),
            ),
            (Some("w"), Some(&|app| is(app, "two three\n", 0, ""))),
            (
                Some("u0:set notimeout<ret>Q"),
                Some(&|app| {
                    is(app, "one two three\n", 0, "Q");
                    pause();
                }),
            ),
            (Some("x"), Some(&|app| is(app, "one wo three\n", 4, ""))),
            (
                Some("u0Q"),
                Some(&|app| {
                    is(app, "one two three\n", 0, "Q");
                    pause();
                }),
            ),
            (Some("Q"), Some(&|app| is(app, "two three\n", 0, ""))),
            (
                Some("u0:set timeout timeoutlen=0<ret>Q"),
                Some(&|app| is(app, "one two three\n", 4, "")),
            ),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn recursive_mappings_report_e223() -> anyhow::Result<()> {
    let config = "[editor]\nmaxmapdepth = 8\n[nmap]\nQ = 'Z'\nZ = 'Q'";
    let mut app = configured(config)?.build()?;
    let check = |app: &Application| {
        assert_eq!(
            app.editor.get_status().unwrap().0,
            "E223: Recursive mapping"
        )
    };
    test_key_sequence(&mut app, Some("Q"), Some(&check), false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn cmd_in_an_insert_mapping_does_not_leave_insert_mode() -> anyhow::Result<()> {
    let config = "[imap]\nQ = '<Cmd>set nonumber<CR>xy'";
    let mut app = configured(config)?.build()?;
    let check = |app: &Application| {
        assert!(!app.editor.options.number);
        assert_eq!(helix_view::doc!(app.editor).text(), "xyz\n");
    };
    test_key_sequence(&mut app, Some("iQz<esc>"), Some(&check), false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn map_without_arguments_lists_its_keys() -> anyhow::Result<()> {
    let mut app = configured("[vmap]\nQ = 'dw'\n[nmap]\nZ = '2x'")?.build()?;
    let check = |app: &Application| {
        let message = app.editor.get_status().unwrap().0;
        for item in ["Q", "dw", "Z", "2x"] {
            assert!(message.contains(item), "{message}");
        }
    };
    test_key_sequence(&mut app, Some(":map<ret>"), Some(&check), false).await
}
