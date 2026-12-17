//! Register behaviour the Golden format cannot set up or observe.

use super::*;
use helix_view::register::{Content, RegisterKind};

/// Drive the configured provider, not the user's desktop clipboard. The two
/// selections live in separate files; changing one externally must be visible
/// even after the editor cached its type.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn unnamed_register_links_to_the_selected_clipboard() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let clip = dir.path().join("clipboard");
    let primary = dir.path().join("primary");
    let read = |path: &std::path::Path| serde_json::json!({"command":"cat","args":[path]});
    let write = |path: &std::path::Path| serde_json::json!({"command":"sh","args":["-c","cat > \"$1\"","sh",path]});
    let mut config = test_config();
    config.editor.clipboard_provider = serde_json::from_value(serde_json::json!({"custom": {
        "yank":read(&clip),"paste":write(&clip),"yank-primary":read(&primary),"paste-primary":write(&primary)
    }}))?;
    for (option, path) in [("unnamed", &primary), ("unnamedplus", &clip)] {
        let mut app = AppBuilder::new().with_config(config.clone()).build()?;
        let keys = format!(":set clipboard={option}<ret>yy");
        let check = |app: &Application| {
            assert_eq!(std::fs::read_to_string(path).unwrap(), "\n");
            std::fs::write(path, "external").unwrap();
            assert_eq!(
                app.editor.registers.content(None, &app.editor),
                Some(Content::new("external", RegisterKind::Charwise))
            );
        };
        test_key_sequences(&mut app, vec![(Some(keys.as_str()), Some(&check))], false).await?;
    }
    Ok(())
}

/// As in the Oracle (Neovim 0.11.5 with a `g:clipboard` that records what it
/// is given): with `clipboard=unnamed` what a yank, a delete or a change
/// without a register name writes also goes to the register `*`, and a put
/// without a register name reads `*`; `unnamedplus` does the same with `+`;
/// with both, in either order, both are written and `+` is read. A command
/// with a register name, the black hole included, leaves them alone.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn clipboard_links_yanks_deletes_and_puts_to_the_clipboard_registers() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let plus = dir.path().join("clipboard");
    let star = dir.path().join("primary");
    let read = |path: &std::path::Path| serde_json::json!({"command":"cat","args":[path]});
    let write = |path: &std::path::Path| serde_json::json!({"command":"sh","args":["-c","cat > \"$1\"","sh",path]});
    let mut config = test_config();
    config.editor.clipboard_provider = serde_json::from_value(serde_json::json!({"custom": {
        "yank":read(&plus),"paste":write(&plus),"yank-primary":read(&star),"paste-primary":write(&star)
    }}))?;
    let fill = || {
        std::fs::write(&plus, "PLUS").unwrap();
        std::fs::write(&star, "STAR").unwrap();
    };
    // what the two clipboards hold, `+` first; they are filled again
    let clipboards = || {
        let held = [&plus, &star].map(|path| std::fs::read_to_string(path).unwrap());
        fill();
        held
    };
    for (option, to_plus, to_star) in [
        ("unnamed", false, true),
        ("unnamedplus", true, false),
        ("unnamed,unnamedplus", true, true),
        ("unnamedplus,unnamed", true, true),
    ] {
        fill();
        // the clipboards after a command that wrote `text` without a
        // register name, and the text a put without one reads
        let wrote = |text: &str| {
            let held = |linked: bool, other: &str| if linked { text } else { other }.to_string();
            assert_eq!(
                clipboards(),
                [held(to_plus, "PLUS"), held(to_star, "STAR")],
                "{option}"
            );
        };
        let untouched = || assert_eq!(clipboards(), ["PLUS", "STAR"], "{option}");
        let put = if to_plus { "PLUS" } else { "STAR" };
        let text = |app: &Application, expected: &str| {
            assert_eq!(helix_view::doc!(app.editor).text(), expected, "{option}");
        };
        let set = format!(":set clipboard={option}<ret>yw");
        let mut app = AppBuilder::new()
            .with_config(config.clone())
            .with_input_text("#[o|]#ne two\nthree\n")
            .build()?;
        test_key_sequences(
            &mut app,
            vec![
                (Some(set.as_str()), Some(&|_| wrote("one "))),
                (
                    Some("p"),
                    Some(&|app| {
                        text(app, &format!("o{put}ne two\nthree\n"));
                        untouched();
                    }),
                ),
                (
                    Some("u0P"),
                    Some(&|app| {
                        text(app, &format!("{put}one two\nthree\n"));
                        untouched();
                    }),
                ),
                (Some("u0\"ayw"), Some(&|_| untouched())),
                (
                    Some("\"ap"),
                    Some(&|app| {
                        text(app, "oone ne two\nthree\n");
                        untouched();
                    }),
                ),
                (
                    Some("u0\"_dw"),
                    Some(&|app| {
                        text(app, "two\nthree\n");
                        untouched();
                    }),
                ),
                (Some("u0dw"), Some(&|_| wrote("one "))),
                (Some("u0x"), Some(&|_| wrote("o"))),
                (Some("u0cwX<esc>"), Some(&|_| wrote("one"))),
                (Some("u0yy"), Some(&|_| wrote("one two\n"))),
                (Some("dd"), Some(&|_| wrote("one two\n"))),
                // a put over a Visual region reads the clipboard, then
                // writes what it replaced
                (
                    Some("u0vp"),
                    Some(&|app| {
                        text(app, &format!("{put}ne two\nthree\n"));
                        wrote("o");
                    }),
                ),
                (
                    Some("u0\"+yw"),
                    Some(&|_| assert_eq!(clipboards(), ["one ", "STAR"], "{option}")),
                ),
                (
                    Some("\"*p"),
                    Some(&|app| {
                        text(app, "oSTARne two\nthree\n");
                        untouched();
                    }),
                ),
            ],
            false,
        )
        .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn register_commands_list_typed_contents_and_put_uses_block_width() -> anyhow::Result<()> {
    let mut app = AppBuilder::new().build()?;
    app.editor.registers.set(
        'a',
        Content::new("x\nyy", RegisterKind::Blockwise { width: 2 }),
    );
    let listed = |app: &Application| {
        let info = app.editor.autoinfo.as_ref().expect("register display");
        assert!(info.text.contains("b  \"a   x^Jyy"), "{}", info.text);
    };
    let pasted = |app: &Application| {
        assert_eq!(
            helix_view::doc!(&app.editor).text().to_string(),
            "x x\nyyyy\n"
        )
    };
    test_key_sequences(
        &mut app,
        vec![
            (Some(":registers a<ret>"), Some(&listed)),
            (Some(":display a<ret>"), Some(&listed)),
            (Some("\"a2p"), Some(&pasted)),
        ],
        false,
    )
    .await
}

fn held(s: &misc::Session, name: char) -> Option<Content> {
    s.app.editor.registers.content(Some(name), &s.app.editor)
}

fn shown(s: &misc::Session, label: &str) {
    let screen = s.app.screen().join("\n");
    assert!(screen.contains(label), "missing {label} in {screen}");
}

fn buffer(s: &misc::Session) -> String {
    helix_view::doc!(s.app.editor).text().to_string()
}

/// `:copy-register`: the second register holds what the first does, with
/// its type; the first keeps it. A register that can only be read can be
/// copied from, and none of those can be copied to.
#[tokio::test(flavor = "multi_thread")]
async fn copy_register_copies_text_and_type() -> anyhow::Result<()> {
    use RegisterKind::{Blockwise, Charwise, Linewise};
    let dir = tempfile::tempdir()?;
    let mut s = misc::Session::new("#[o|]#ne two\nthree\n").await?;
    s.keys("\"ayiw\"byy<C-v>jl\"cy:copy-register a x<ret>")
        .await?;
    shown(&s, "Copied register a to x");
    s.keys(":copy-register b y<ret>:copy-register c z<ret>:copy-register a w<ret>")
        .await?;
    assert_eq!(held(&s, 'x'), Some(Content::new("one", Charwise)));
    assert_eq!(held(&s, 'y'), Some(Content::new("one two\n", Linewise)));
    let block = Content::new("on\nth", Blockwise { width: 2 });
    assert_eq!(held(&s, 'z'), Some(block.clone()));
    assert_eq!(held(&s, 'c'), Some(block));
    assert_eq!(held(&s, 'a'), Some(Content::new("one", Charwise)));
    // a put with no name still reads the register that was yanked into last
    s.keys("P").await?;
    assert_eq!(buffer(&s), "onone two\nththree\n");
    let path = dir.path().join("task.txt");
    s.keys(&format!("u:w {}<ret>", path.display())).await?;
    s.keys(":copy-register % f<ret>:copy-register \" g<ret>")
        .await?;
    assert!(held(&s, 'f').is_some_and(|name| name.text.ends_with("task.txt")));
    assert_eq!(held(&s, 'f'), held(&s, '%'));
    assert_eq!(held(&s, 'g'), held(&s, 'c'));
    // an uppercase name appends, as a yank into it does
    s.keys(":copy-register a X<ret>").await?;
    assert_eq!(held(&s, 'x'), Some(Content::new("oneone", Charwise)));
    for (command, message) in [
        ("copy-register q a", "Register q is empty"),
        ("copy-register a %", "Register % does not support writing"),
        ("copy-register a .", "Register . does not support writing"),
        ("copy-register a :", "Register : does not support writing"),
        ("copy-register ab c", "Invalid register ab"),
        ("copy-register a ?", "Invalid register ?"),
        ("copy-register a", "Name two registers"),
        ("copy-register a b c", "Name two registers"),
    ] {
        s.keys(&format!(":{command}<ret>")).await?;
        shown(&s, message);
    }
    assert_eq!(held(&s, 'a'), Some(Content::new("one", Charwise)));
    // by its name the unnamed register is written, as a yank into it is
    s.keys(":copy-register y \"<ret>").await?;
    let line = Some(Content::new("one two\n", Linewise));
    assert_eq!((held(&s, '"'), held(&s, '0')), (line.clone(), line));
    // into the black hole it is gone, and from there nothing comes
    s.keys(":copy-register a _<ret>:copy-register _ a<ret>")
        .await?;
    shown(&s, "Register _ is empty");
    assert_eq!(held(&s, 'a'), Some(Content::new("one", Charwise)));
    s.end().await
}

/// `/` set by name is the pattern `n` searches for, as Vim's `:let @/`
/// makes it; copied to, it is the text of the other register; cleared,
/// there is no pattern.
#[tokio::test(flavor = "multi_thread")]
async fn the_search_register_is_set_copied_to_and_cleared() -> anyhow::Result<()> {
    let mut s = misc::Session::new("#[o|]#ne two\nthree two\n").await?;
    s.keys("/two<ret>:set-register / thr<ret>").await?;
    assert_eq!(
        held(&s, '/'),
        Some(Content::new("thr", RegisterKind::Charwise))
    );
    s.keys("nx").await?;
    assert_eq!(buffer(&s), "one two\nhree two\n");
    s.keys("ugg\"ayiw:copy-register a /<ret>wnx").await?;
    assert_eq!(buffer(&s), "ne two\nthree two\n");
    s.keys("u:clear-register /<ret>").await?;
    shown(&s, "Register / cleared");
    assert_eq!(held(&s, '/'), None);
    s.keys("n").await?;
    shown(&s, "E35: No previous regular expression");
    s.keys("/two<ret>:clear-register<ret>").await?;
    assert_eq!(held(&s, '/'), None);
    s.end().await
}
