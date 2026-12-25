//! Product indentation, through the same keys and file writes as a user.
use super::*;
use std::{fs, path::Path};

/// Keep EditorConfig rules above the temporary directory out of the fixture.
pub(super) fn isolated_dir() -> std::io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join(".editorconfig"), "root = true\n")?;
    Ok(dir)
}

async fn saved(path: &Path, initial: &str, keys: &str, expected: &str) -> anyhow::Result<()> {
    fs::write(path, initial)?;
    let mut config = helpers::test_config();
    config.editor.auto_format = false;
    let mut app = AppBuilder::new()
        .with_config(config)
        .with_file(path, None)
        .build()?;
    test_key_sequence(&mut app, Some(&format!("{keys}:w<ret>")), None, false).await?;
    let expected = if initial.is_empty() {
        expected.replace('\n', helix_core::NATIVE_LINE_ENDING.as_str())
    } else {
        expected.to_owned()
    };
    assert_eq!(fs::read(path)?, expected.as_bytes(), "{path:?}: {keys}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn leading_and_inline_tabs_and_backspace() -> anyhow::Result<()> {
    let dir = isolated_dir()?;
    let plain = dir.path().join("plain");
    for (initial, keys, expected) in [
        ("", "i<tab>X<esc>", "    X\n"),
        ("", "ia<tab>X<esc>", "a   X\n"),
        ("X\n", "<gt><gt>", "    X\n"),
        ("", "i<tab><backspace>X<esc>", "X\n"),
        ("", "ia<tab><backspace>X<esc>", "a  X\n"),
        ("", "i<C-v><tab>X<tab>Y<esc>", "\tX   Y\n"),
        ("", ":setlocal noet<ret>i<tab>X<esc>", "\tX\n"),
        ("", ":set ts=8<ret>i<tab>X<esc>", "    X\n"),
        ("", ":set ts=8<ret>ia<tab>X<esc>", "a       X\n"),
        ("", ":set noet ts=8<ret>i<tab>X<esc>", "    X\n"),
    ] {
        saved(&plain, initial, keys, expected).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hard_tab_changes_vertical_motion_without_being_converted() -> anyhow::Result<()> {
    let dir = isolated_dir()?;
    let plain = dir.path().join("plain");
    let initial = "\tX\nabcdefghij\n";
    // Replace the character reached by j; then shift that line.
    saved(&plain, initial, "ljr*<gt><gt>", "\tX\n    abcd*fghij\n").await?;
    saved(
        &plain,
        initial,
        ":setlocal noexpandtab tabstop=8 shiftwidth=8 softtabstop=0<ret>ljr*<gt><gt>",
        "\tX\n\tabcdefgh*j\n",
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn file_rules_take_priority_over_the_fallback() -> anyhow::Result<()> {
    let dir = isolated_dir()?;
    for (name, expected) in [
        ("main.rs", "    X\n"),
        ("main.js", "  X\n"),
        ("main.go", "\tX\n"),
        ("Makefile", "\tX\n"),
    ] {
        saved(&dir.path().join(name), "", "i<tab>X<esc>", expected).await?;
    }

    let rust = dir.path().join("main.rs");
    saved(&rust, "", "i<C-v><tab>X<esc>", "\tX\n").await?;
    // Detection beats Rust's four spaces, but does not set the tab width.
    let source = "x\n  y\n";
    saved(&rust, source, "i<tab>A<tab><esc>", "  A x\n  y\n").await?;

    let rules = dir.path().join(".editorconfig");
    fs::write(
        &rules,
        "root = true\n[*]\nindent_style = space\nindent_size = 3\ntab_width = 6\n",
    )?;
    saved(&rust, source, "i<tab>A<tab><esc>", "   A  x\n  y\n").await?;
    fs::write(&rules, "root = true\n[*]\ntab_width = 6\n")?;
    saved(&rust, source, "i<tab>A<tab><esc>", "  A   x\n  y\n").await?;
    fs::write(&rules, "root = true\n[*]\nindent_size = 5\n")?;
    saved(&rust, source, "i<tab>A<tab><esc>", "  A  x\n  y\n").await?;
    fs::write(&rules, "root = true\n[*]\nindent_style = tab\n")?;
    let plain = dir.path().join("plain");
    saved(&plain, "", "i<tab>X<esc>", "\tX\n").await?;

    // Style alone doesn't replace an inherited step with the display width.
    fs::write(&plain, "")?;
    let mut config = helpers::test_config();
    config.editor.options.tabstop = 8;
    let mut app = AppBuilder::new()
        .with_config(config)
        .with_file(&plain, None)
        .build()?;
    test_key_sequence(
        &mut app,
        Some(":set et? sw? ts?<ret>"),
        Some(&|app| {
            assert_eq!(
                app.editor.get_status().unwrap().0.as_ref(),
                "noexpandtab    shiftwidth=4    tabstop=8"
            )
        }),
        false,
    )
    .await
}
