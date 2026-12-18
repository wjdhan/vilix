use std::process::Command;

#[test]
fn help_shows_the_current_vilix_contact() {
    let output = Command::new(env!("CARGO_BIN_EXE_vx"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let help = String::from_utf8(output.stdout).unwrap();
    assert_eq!(help.lines().nth(1), Some("wjdhan <mineship0505@naver.com>"));
}
