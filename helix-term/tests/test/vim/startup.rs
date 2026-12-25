//! Startup uses process-wide paths, including the user's persisted trust grants.
//! Run in fresh processes with private XDG directories, not the test builder's
//! fully trusted workspace.
use super::misc::{cursor, message, topline, Session};
use super::*;
use helix_loader::workspace_trust::WorkspaceTrust;
use helix_term::{args::Args, config::ConfigLoadError};
use std::{env, fs, path::Path, process::Command};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_startup_and_reload() -> anyhow::Result<()> {
    const CHILD: &str = "VILIX_TEST_PRODUCT_STARTUP";
    if let Ok(mode) = env::var(CHILD) {
        let root = env::current_dir()?;
        assert!(helix_loader::config_dir().starts_with(&root));
        assert!(helix_loader::data_dir().starts_with(&root));
        helix_loader::initialize_config_file((mode == "restart").then(|| root.join("old.toml")));
        return match mode.as_str() {
            "startup" => startup(&root),
            "restart" => restart().await,
            _ => unreachable!(),
        };
    }

    let dir = super::indentation::isolated_dir()?;
    let root = dir.path().canonicalize()?;
    for mode in ["startup", "restart"] {
        let output = Command::new(env::current_exe()?)
            .args(["--exact", "test::vim::startup::isolated_startup_and_reload"])
            .current_dir(&root)
            .env(CHILD, mode)
            .env("HOME", &root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .output()?;
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{mode}: {output:?}"
        );
    }
    Ok(())
}

fn startup(root: &Path) -> anyhow::Result<()> {
    let file = helix_loader::config_file();
    #[derive(Clone, Copy)]
    struct Expected {
        expandtab: bool,
        shiftwidth: i64,
        tabstop: i64,
        scrolloff: i64,
        relativenumber: bool,
        auto_pairs: bool,
    }
    let check = |config: Config, expected: Expected| {
        assert_eq!(
            config.editor.auto_pairs,
            AutoPairConfig::Enable(expected.auto_pairs)
        );
        let options = config.editor.options;
        assert_eq!(options.expandtab, expected.expandtab);
        assert_eq!(options.shiftwidth, expected.shiftwidth);
        assert_eq!(options.tabstop, expected.tabstop);
        assert_eq!(options.scrolloff, expected.scrolloff);
        assert_eq!(options.relativenumber, expected.relativenumber);
        assert_eq!(options.softtabstop, 0);
        assert!(options.smarttab);
        assert!(options.number);
    };
    let load = || Config::load_default().unwrap();
    let defaults = Expected {
        expandtab: true,
        shiftwidth: 4,
        tabstop: 4,
        scrolloff: 3,
        relativenumber: true,
        auto_pairs: true,
    };
    check(Config::default(), defaults);
    for text in ["", "[editor]\nmouse = false\n"] {
        fs::write(&file, text)?;
        check(load(), defaults);
    }
    for invalid in ["ts = 0", "auto-pairs = 1"] {
        fs::write(&file, format!("[editor]\n{invalid}\n"))?;
        assert!(matches!(
            Config::load_default(),
            Err(ConfigLoadError::BadConfig(_))
        ));
    }
    fs::write(
        &file,
        "[editor]\nts = 8\nso = 6\nrelativenumber = true\nauto-pairs = true\n",
    )?;
    let user = Expected {
        tabstop: 8,
        scrolloff: 6,
        ..defaults
    };
    check(load(), user);

    fs::create_dir(root.join(".vilix"))?;
    fs::write(
        root.join(".vilix/config.toml"),
        "[editor]\net = false\nsw = 2\nso = 1\nrelativenumber = false\nauto-pairs = false\n[editor.workspace-trust]\nlevel = 'insecure'\n",
    )?;
    fs::write(
        helix_loader::lang_config_file(),
        "[[language]]\nname = 'rust'\nindent = { tab-width = 3, unit = '   ' }\n",
    )?;
    fs::write(
        root.join(".vilix/languages.toml"),
        "[[language]]\nname = 'rust'\nindent = { tab-width = 5, unit = '     ' }\n",
    )?;
    let rust_width = |trust: &WorkspaceTrust| -> anyhow::Result<usize> {
        let loader = helix_core::config::user_lang_loader(trust)?;
        let rust = loader.language_for_filename(Path::new("main.rs")).unwrap();
        Ok(loader
            .language(rust)
            .config()
            .indent
            .as_ref()
            .unwrap()
            .tab_width)
    };
    let trust = WorkspaceTrust::new(Default::default());
    check(load(), user);
    assert_eq!(rust_width(&trust)?, 3);
    trust.trust(root);
    let merged = load();
    assert_eq!(
        merged.editor.workspace_trust,
        Config::default().editor.workspace_trust
    );
    let project = Expected {
        expandtab: false,
        shiftwidth: 2,
        scrolloff: 1,
        relativenumber: false,
        auto_pairs: false,
        ..defaults
    };
    check(
        merged,
        Expected {
            tabstop: user.tabstop,
            ..project
        },
    );

    // Missing user config returns early even with trusted project settings.
    // The language files are still merged separately.
    fs::remove_file(&file)?;
    assert!(
        matches!(Config::load_default(), Err(ConfigLoadError::Error(e)) if e.kind() == std::io::ErrorKind::NotFound)
    );
    assert_eq!(rust_width(&trust)?, 5);
    fs::write(&file, "")?;
    check(load(), project);
    trust.untrust(root);
    fs::write(
        root.join("old.toml"),
        indoc! {"
            [editor]
            expandtab = false
            tabstop = 8
            shiftwidth = 8
            softtabstop = 0
            scrolloff = 0
            relativenumber = false
            auto-pairs = false
        "},
    )?;
    Ok(())
}

async fn restart() -> anyhow::Result<()> {
    let config = Config::load_default().unwrap();
    let trust = WorkspaceTrust::new((&config.editor.workspace_trust).into());
    let loader = helix_core::config::user_lang_loader(&trust)?;
    let app = Application::new(Args::default(), config, loader, trust)?;
    let mut session = Session::of(app).await?;
    session.keys(":set so? nu? rnu?<ret>").await?;
    assert_eq!(
        message(&session.app),
        "  scrolloff=0    number  norelativenumber"
    );
    session
        .keys(":edit plain<ret>ia<tab>X<esc>O<tab>X<esc>")
        .await?;
    let text = helix_view::doc!(session.app.editor).text().to_string();
    assert_eq!(text.lines().collect::<Vec<_>>(), ["\tX", "a\tX"]);
    session.keys("jSabcdefghij<esc>gg0ljr*<gt><gt>").await?;
    let text = helix_view::doc!(session.app.editor).text().to_string();
    assert_eq!(text.lines().collect::<Vec<_>>(), ["\tX", "\tabcdefgh*j"]);

    session.keys("A(<esc>:w<ret>").await?;

    // With no margin, moving to line 20 still leaves line 1 in view.
    fs::write("viewport", "row\n".repeat(40))?;
    session.keys(":edit viewport<ret>19j").await?;
    assert_eq!(cursor(&session.app).0, 20);
    assert_eq!(topline(&session.app), 1);
    assert_eq!(session.app.screen()[0].split_whitespace().next(), Some("1"));

    // An unchanged config preserves the window's opt-in.
    session
        .keys(":setlocal rnu<ret>:config<minus>reload<ret>")
        .await?;
    assert_eq!(message(&session.app), "Config refreshed");
    session.keys(":set rnu?<ret>").await?;
    assert_eq!(message(&session.app), "  relativenumber");
    session.keys(":setglobal rnu?<ret>").await?;
    assert_eq!(message(&session.app), "norelativenumber");

    session
        .keys(":setlocal et sw=5 ts=6 so=5 nornu<ret>")
        .await?;
    // Omitting rnu restores the built-in in both scopes. The second
    // change also sets the width and clears this window's margin.
    for (width, local, margin, effective) in [(8, 6, 0, 5), (3, 3, 2, 2)] {
        fs::write(
            helix_loader::config_file(),
            format!("[editor]\net = false\nsw = 8\nts = {width}\nso = {margin}\n"),
        )?;
        session.keys(":config<minus>reload<ret>").await?;
        assert_eq!(message(&session.app), "Config refreshed");
        for (scope, expected) in [
            (
                "set",
                format!("  expandtab    shiftwidth=5    tabstop={local}    scrolloff={effective}    relativenumber"),
            ),
            (
                "setglobal",
                format!("noexpandtab    shiftwidth=8    tabstop={width}    scrolloff={margin}    relativenumber"),
            ),
        ] {
            session
                .keys(&format!(":{scope} et? sw? ts? so? rnu?<ret>"))
                .await?;
            assert_eq!(message(&session.app), expected);
        }
    }
    session.keys(":setlocal so?<ret>").await?;
    assert_eq!(message(&session.app), "  scrolloff=-1");

    // The two opt-outs are independent. Reloading an omitted key
    // restores its built-in value.
    for (setting, numbers, typed) in [
        ("rnu = false", "norelativenumber", "row()"),
        ("auto-pairs = false", "  relativenumber", "row("),
    ] {
        fs::write(
            helix_loader::config_file(),
            format!("[editor]\n{setting}\n"),
        )?;
        session.keys(":config<minus>reload<ret>").await?;
        assert_eq!(message(&session.app), "Config refreshed");
        session.keys(":set rnu?<ret>").await?;
        assert_eq!(message(&session.app), numbers);
        session.keys("ggA(<esc>").await?;
        let text = helix_view::doc!(session.app.editor).text().to_string();
        assert_eq!(text.lines().next(), Some(typed));
        session.keys("u").await?;
    }
    session.end().await?;
    let saved = "\tX\n\tabcdefgh*j(\n".replace('\n', helix_core::NATIVE_LINE_ENDING.as_str());
    assert_eq!(fs::read("plain")?, saved.as_bytes());
    Ok(())
}
