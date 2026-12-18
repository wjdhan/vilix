use std::process::Command;

#[test]
fn version_still_wins_over_tutor() {
    let output = Command::new(env!("CARGO_BIN_EXE_vx"))
        .args(["--tutor-ko", "--version"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let version = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        version.trim(),
        format!("vilix {}", helix_loader::VERSION_AND_GIT_HASH)
    );
}

#[test]
fn tutor_does_not_accept_a_value_or_hide_parse_errors() {
    for (arg, error) in [
        (
            "--tutor-ko=ko",
            "unexpected double dash argument: --tutor-ko=ko",
        ),
        ("--config", "--config must specify a path to read"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_vx"))
            .args(["--tutor-ko", arg])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(error),
            "{output:?}"
        );
    }
}

#[test]
fn help_lists_both_editions_and_takes_priority_over_version_and_tutor() {
    let output = Command::new(env!("CARGO_BIN_EXE_vx"))
        .args(["--version", "--help", "--tutor-ko"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).unwrap();
    for (flag, language) in [("--tutor", "English"), ("--tutor-ko", "Korean")] {
        assert!(
            help.lines().any(|line| {
                line.split_whitespace().next() == Some(flag) && line.contains(language)
            }),
            "{help}"
        );
    }
}
