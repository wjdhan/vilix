//! Infobox guidance through the configured editor and rendered terminal.

use super::{leader::configured, misc::Session, *};

fn visible(app: &Application, text: &str) {
    let screen = screen_text(app).join("\n");
    assert!(screen.contains(text), "missing {text:?} in:\n{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn register_hint_uses_the_configured_language_without_showing_contents() -> anyhow::Result<()>
{
    for (config, title, name) in [
        ("", "Select register", "name"),
        ("[editor]\ninfo-language='en'", "Select register", "name"),
        ("[editor]\ninfo-language='ko'", "레지스터 선택", "이름"),
    ] {
        let app = configured(config)?
            .with_input_text("#[p|]#rivate\nnext\n")
            .build()?;
        let mut s = Session::of(app).await?;
        s.keys("\"bddyy\"").await?;
        visible(&s.app, title);
        visible(&s.app, &format!("│ {name}  a-z A-Z 0-9 \"-_.:%#/*+ │"));
        assert!(!s.app.screen().join("\n").contains("private"));
        s.keys("bp").await?;
        assert!(!screen_text(&s.app).join("\n").contains(title));
        assert_eq!(helix_view::doc!(s.app.editor).text(), "next\nprivate\n");
        s.end().await?;
    }
    Ok(())
}

fn choice(app: &Application, key: &str, label: &str) {
    let screen = screen_text(app);
    assert!(
        screen
            .iter()
            .any(|line| line.split('│').nth(1).is_some_and(|row| {
                row.trim_start()
                    .strip_prefix(key)
                    .is_some_and(|rest| rest.trim() == label)
            })),
        "missing {key}: {label} in:\n{}",
        screen.join("\n")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn switch_languages_from_operator_through_ex_help_and_replay() -> anyhow::Result<()> {
    let app = configured("[onoremap]\nQ = 'iw'")?
        .with_input_text("#[H|]#istory remains\n")
        .build()?;
    let mut s = Session::of(app).await?;
    s.resize(80, 24).await?;
    s.keys("d").await?;
    visible(&s.app, "┌Operator d");
    choice(&s.app, "d", "Delete lines");
    choice(&s.app, "Q", "iw");

    s.keys("<esc>:set-option info-language ko<ret>\"ad").await?;
    visible(&s.app, "┌연산자");
    choice(&s.app, "d", "줄 삭제");
    choice(&s.app, "Q", "iw");
    s.keys("Q").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), " remains\n");

    s.resize(35, 16).await?;
    s.keys(":reg a").await?;
    visible(&s.app, "레지스터의 종류와 내용");
    visible(&s.app, "`:registers a b`");
    assert_eq!(screen_text(&s.app).last().unwrap().trim_end(), ":reg a");
    s.keys("<ret>").await?;
    visible(&s.app, "┌ 종류 이름 내용");
    visible(&s.app, "│   c  \"a   History");

    s.keys(":set-option info-language en<ret>g<lt>").await?;
    visible(&s.app, "┌ 종류 이름 내용");
    visible(&s.app, "│   c  \"a   History");
    s.keys(":set-option auto-info false<ret>d").await?;
    assert!(!screen_text(&s.app).join("").contains('┌'));
    s.keys("d:reg a").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "\n");
    visible(&s.app, "List the registers");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn operator_guidance_keeps_counts_keys_and_edits() -> anyhow::Result<()> {
    for (language, title, delete, inner, count, word) in [
        (
            "en",
            "Operator",
            "Delete lines",
            "Inner text objects",
            "Motion count",
            "Inner word",
        ),
        (
            "ko",
            "연산자",
            "줄 삭제",
            "안쪽 텍스트 객체",
            "이동 횟수",
            "단어 자체",
        ),
    ] {
        let config = format!("[editor]\ninfo-language='{language}'");
        let app = configured(&config)?
            .with_input_text("#[a|]#lpha beta gamma\nnext\n")
            .build()?;
        let mut s = Session::of(app).await?;
        s.resize(80, 24).await?;
        s.keys("d").await?;
        visible(&s.app, &format!("┌{title} d"));
        choice(&s.app, "d", delete);
        choice(&s.app, "i", inner);
        choice(&s.app, "1–9", count);
        let (more, last) = if language == "ko" {
            ("… 36개 더", "접기 사이 이동")
        } else {
            ("… 36 more", "Fold motions")
        };
        visible(&s.app, more);
        s.resize(140, 32).await?;
        // All 55 choices now fit in two columns; the second starts
        // alongside the doubled Operator, with the last group visible.
        let screen = screen_text(&s.app);
        let (_, right) = screen
            .iter()
            .find_map(|row| row.split_once(delete))
            .unwrap();
        assert!(right.split_whitespace().count() > 2, "{right}");
        visible(&s.app, last);
        s.keys("2").await?;
        visible(&s.app, &format!("┌{title} d2"));
        visible(&s.app, "0–9");
        s.keys("i").await?;
        visible(&s.app, word);
        s.keys("w").await?;
        assert_eq!(helix_view::doc!(s.app.editor).text(), "beta gamma\nnext\n");
        s.keys("dd").await?;
        assert_eq!(helix_view::doc!(s.app.editor).text(), "next\n");
        s.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn korean_character_readers_follow_raw_input_and_mapping_misses() -> anyhow::Result<()> {
    let app = configured("[editor]\ninfo-language='ko'\ntimeout=false\n[nnoremap]\n'r<C-v>x4Q'='$'\n[inoremap]\n'<C-k>aQ'='X'")?
        .with_input_text("#[a|]#bcdef\n")
        .build()?;
    let mut s = Session::of(app).await?;
    s.keys("m").await?;
    choice(&s.app, "a-z", "버퍼 마크 설정");
    s.keys("af").await?;
    choice(&s.app, "글자", "찾을 글자");
    s.keys("b0r<C-v>x4").await?;
    choice(&s.app, "Q", "$");
    choice(&s.app, "0-9 a-f A-F", "16진수 한 자리");
    s.keys("1").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "Abcdef\n");
    s.keys("\"aylR<C-r>").await?;
    visible(&s.app, "덮어쓰기 모드 ^R");
    choice(&s.app, "레지스터", "레지스터 내용 입력");
    s.keys("a<C-k>a").await?;
    choice(&s.app, "글자", "다이그래프 두 번째 글자");
    s.keys(":<esc>").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "Aäcdef\n");
    s.keys("i<C-g>").await?;
    visible(&s.app, "입력 모드 ^G");
    choice(&s.app, "u", "새 실행 취소 단위 시작");
    s.keys("u<C-x>").await?;
    visible(&s.app, "입력 완성");
    choice(&s.app, "^F", "파일 이름");
    s.keys("<C-z><esc>:<C-\\>").await?;
    visible(&s.app, "명령줄");
    choice(&s.app, "텍스트", "텍스트 앞에 CTRL-\\ 입력");
    s.keys("<C-g>/<C-v>").await?;
    visible(&s.app, "글자 입력");
    choice(&s.app, "키 또는 숫자", "글자 그대로 입력(10진수, x/o/u/U)");
    s.keys("x").await?;
    choice(&s.app, "0-9 a-f A-F", "16진수 한 자리");
    s.keys("41").await?;
    visible(&s.app, "/A");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn korean_surround_hint_keeps_the_nearest_pair_shortcut_visible() -> anyhow::Result<()> {
    let app = configured("[editor]\ninfo-language='ko'")?
        .with_input_text("(#[a|]#)\n")
        .build()?;
    let mut s = Session::of(app).await?;
    s.resize(40, 10).await?;
    s.keys("cs").await?;
    choice(&s.app, "구분 기호", "기존 쌍(m=가장 가까운 쌍)");
    s.keys("m").await?;
    choice(&s.app, "글자", "새 기호 쌍");
    s.keys("]").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "[a]\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn korean_z_hint_distinguishes_the_first_nonblank_in_two_columns() -> anyhow::Result<()> {
    let app = configured("[editor]\ninfo-language='ko'")?
        .with_input_text("  ab#[c|]#\n")
        .build()?;
    let mut s = Session::of(app).await?;
    s.resize(80, 25).await?;
    s.keys("z").await?;
    assert!(!screen_text(&s.app).join("").contains('…'));
    for position in ["상단", "중앙", "하단"] {
        visible(&s.app, &format!("{position}, 첫 글자(공백 제외)"));
    }
    s.keys(".x").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "  bc\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn korean_guidance_tracks_the_active_selection_and_window() -> anyhow::Result<()> {
    let app = configured("[editor]\ninfo-language='ko'")?
        .with_input_text("#[a|]#lpha\nbeta\n")
        .build()?;
    let mut s = Session::of(app).await?;
    s.resize(120, 100).await?;
    s.keys("g").await?;
    visible(&s.app, "┌일반 모드 g");
    choice(&s.app, "<down>, j", "화면에서 한 줄 아래로");
    choice(&s.app, "U", "이동 범위 대문자로");
    s.keys("U").await?;
    choice(&s.app, "U", "줄 전체 대문자로");
    s.keys("U").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "ALPHA\nbeta\n");
    s.keys("uvi").await?;
    visible(&s.app, "┌비주얼 모드 i");
    choice(&s.app, "w", "단어 자체");
    s.keys("w<esc>Vg").await?;
    visible(&s.app, "┌줄 단위 비주얼 모드 g");
    choice(&s.app, "U", "선택 영역 대문자로");
    // Cancel the prefix and leave the line selection before starting a block.
    s.keys("<esc><esc>gg0<C-v>jg").await?;
    visible(&s.app, "┌블록 단위 비주얼 모드 g");
    choice(&s.app, "U", "블록 대문자로");
    s.keys("U").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "Alpha\nBeta\n");
    s.keys("d<C-v>").await?;
    assert!(!screen_text(&s.app).join("\n").contains("줄 삭제"));
    choice(&s.app, "V", "이동 범위를 줄 단위로 지정");
    s.keys("<esc><C-w>").await?;
    choice(&s.app, "^G, g", "탭·파일·태그 명령");
    s.keys("2g").await?;
    visible(&s.app, "새 탭에서 파일 열기");
    s.keys("<esc>q:<C-w>").await?;
    visible(&s.app, "명령줄 창 닫기");
    assert!(!screen_text(&s.app).join("\n").contains("탭·파일·태그 명령"));
    s.keys("c").await?;
    assert!(s.app.editor.cmdwin.is_none());
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn korean_mapping_misses_keep_raw_values_shadowing_and_privacy() -> anyhow::Result<()> {
    let config = r#"[editor]
info-language = "ko"
timeout = false
[nnoremap]
d2x = "Delete lines"
dvix = "$"
'"x' = "$"
[onoremap]
'2Q' = "w"
w = "<Nop>"
[inoremap]
'<C-x>jQ' = "OUTER"
jk = "PRIVATE"
"#;
    let mut s = Session::of(
        configured(config)?
            .with_input_text("#[a|]#lpha beta gamma\n")
            .build()?,
    )
    .await?;
    s.resize(120, 100).await?;
    s.keys("\"").await?;
    choice(&s.app, "이름", "매핑되지 않은 레지스터 선택");
    s.keys("ad2").await?;
    choice(&s.app, "x", "Delete lines");
    choice(&s.app, "d", "줄 삭제");
    choice(&s.app, "Q", "w");
    choice(&s.app, "<S-right>", "다음 단어"); // only w is shadowed
    s.keys("Q").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "beta gamma\n");
    s.keys("dvi").await?;
    choice(&s.app, "w", "단어 자체"); // raw, despite the Operator-pending mapping
    s.keys("w").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), " gamma\n");
    s.keys("i<C-x>j").await?;
    choice(&s.app, "Q", "OUTER");
    assert!(!screen_text(&s.app).join("\n").contains("PRIVATE"));
    s.keys("k<esc>").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "PRIVATE gamma\n");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ex_help_follows_command_resolution_even_without_auto_info() -> anyhow::Result<()> {
    let mut s = Session::of(
        configured("[editor]\ninfo-language='ko'\nauto-info=false")?
            .with_input_text("#[a|]#bc\ndef\n")
            .build()?,
    )
    .await?;
    s.resize(100, 18).await?;
    s.keys(":q!").await?;
    visible(&s.app, "현재 창을 닫고 해당 버퍼의 변경 사항을 버립니다");
    visible(&s.app, "별칭: q!");
    s.keys("<esc>:%de").await?;
    visible(&s.app, "범위 안의 줄을 삭제하고 레지스터에 넣습니다");
    visible(&s.app, "`:[range]d [x] [count]`");
    s.keys("<ret>").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "\n");
    s.keys(":set-option info-language en<ret>:q!").await?;
    visible(&s.app, "Close the current window and discard changes");
    visible(&s.app, "Aliases: q!");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn korean_ex_help_distinguishes_hiding_changes_from_discarding_them() -> anyhow::Result<()> {
    let mut s = Session::of(configured("[editor]\ninfo-language='ko'")?.build()?).await?;
    s.resize(90, 24).await?;
    for (command, consequence) in [
        (":b", "`!`로 버퍼를 숨기면"),
        (":next", "`:next!`는 변경 사항을 버립니다"),
    ] {
        s.keys(command).await?;
        visible(&s.app, "저장하지 않은 변경 사항");
        visible(&s.app, "`E37`");
        visible(&s.app, consequence);
        s.keys("<esc>").await?;
    }
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ex_help_preserves_flags_examples_and_yields_to_completion() -> anyhow::Result<()> {
    let mut s = Session::of(configured("[editor]\ninfo-language='ko'")?.build()?).await?;
    s.resize(100, 18).await?;
    s.keys(":wbc!").await?;
    visible(&s.app, "별칭: wbc!");
    visible(&s.app, ":write-buffer-close! some/path.txt");
    visible(&s.app, "플래그:");
    visible(&s.app, "--no-format        자동 서식 정리 생략");
    visible(&s.app, "--no-code-actions  저장 시 코드 작업 생략");
    s.keys("<esc>:bco").await?;
    visible(&s.app, "--skip-visible/-s  창에 보이는 버퍼는 닫지 않음");
    s.keys("<esc>:set").await?;
    visible(&s.app, "편집기 옵션을 설정하거나 조회합니다");
    s.keys("<C-d>").await?;
    visible(&s.app, "setlocal");
    assert!(!screen_text(&s.app).join("").contains("편집기 옵션을"));
    s.keys("<esc>:set<tab>").await?;
    visible(&s.app, "setlocal");
    assert!(!screen_text(&s.app).join("").contains("편집기 옵션을"));
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn ex_help_wraps_inside_borders_and_leaves_the_ex_line_editable() -> anyhow::Result<()> {
    use helix_core::unicode::width::UnicodeWidthStr;

    let mut s = Session::of(configured("[editor]\ninfo-language='ko'")?.build()?).await?;
    s.resize(29, 16).await?;
    s.keys(":q!").await?;
    visible(&s.app, "별칭: q!");
    visible(&s.app, "종료되지");
    for (cols, rows) in [(29, 16), (18, 6), (9, 5)] {
        s.resize(cols, rows).await?;
        let screen = screen_text(&s.app);
        let top = screen.iter().position(|s| s.starts_with('┌')).unwrap();
        let bottom = screen.len() - 3;
        assert!(!screen[bottom + 1].contains('│'));
        assert!(screen[top].ends_with('┐'));
        assert!(screen[bottom].starts_with('└') && screen[bottom].ends_with('┘'));
        for line in &screen[top + 1..bottom] {
            assert!(line.starts_with("│ ") && line.ends_with(" │"), "{line:?}");
            assert_eq!(line.width(), usize::from(cols));
        }
        assert_eq!(screen.last().unwrap().trim_end(), ":q!");
    }
    s.keys("<left>uit").await?;
    assert_eq!(screen_text(&s.app).last().unwrap().trim_end(), ":quit!");
    s.keys("<esc>:zzz").await?;
    assert!(!screen_text(&s.app).join("").contains('┌'));
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn leader_groups_and_commands_fit_the_menu_in_korean() -> anyhow::Result<()> {
    use helix_view::mappings::{Modes, LEADER_GROUPS, LEADER_MENU};

    let mut s =
        Session::of(configured("[editor]\ninfo-language='ko'\ntimeout=false")?.build()?).await?;
    s.resize(80, 24).await?;
    for &(prefix, english) in LEADER_GROUPS {
        for (mode, enter) in [(Modes::NORMAL, ""), (Modes::VISUAL, "v")] {
            if !LEADER_MENU
                .iter()
                .any(|(keys, modes, _)| modes.intersects(mode) && keys.starts_with(prefix))
            {
                continue;
            }
            s.keys(&format!("{enter}\\{prefix}")).await?;
            let screen = screen_text(&s.app);
            let title = screen
                .iter()
                .find_map(|line| line.split_once('┌'))
                .unwrap()
                .1;
            assert!(!title.starts_with(english), "{title}");
            if prefix.is_empty() && mode == Modes::NORMAL {
                for text in [
                    "┌리더 메뉴",
                    "s  버퍼 기호 선택",
                    "S  작업 공간 기호 선택",
                    "d  버퍼 진단 선택",
                    "D  작업 공간 진단 선택",
                    "e  작업 공간 파일 탐색",
                    "E  버퍼 폴더 파일 탐색",
                    "w  +창",
                ] {
                    visible(&s.app, text);
                }
            }
            if prefix == "Gs" {
                visible(&s.app, "┌전환");
                choice(&s.app, "f", "스택 프레임 전환");
            }
            let mut labels = std::collections::HashSet::new();
            for row in screen.iter().filter_map(|line| line.split('│').nth(1)) {
                for item in row
                    .trim()
                    .split("   ")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let (_, label) = item.split_once("  ").unwrap();
                    assert!(
                        labels.insert(label) && !label.contains('…'),
                        "{title}: {label}"
                    );
                }
            }
            assert!(!labels.is_empty(), "{title}");
            s.keys("<esc><esc>").await?;
        }
    }
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_help_translates_only_recognized_commands_and_keeps_priority() -> anyhow::Result<()>
{
    for (language, group, fallback, put, quit) in [
        (
            "en",
            "+2 mappings",
            "Fallback: Delete the lines",
            "Put the text of a register",
            "Close the current window and discard",
        ),
        (
            "ko",
            "+매핑 2개",
            "대체 동작: 줄 삭제",
            "아래에 줄 붙여 넣기",
            "변경 버리고 창 닫기",
        ),
    ] {
        let config = format!(
            r#"[editor]
info-language = "{language}"
timeout = false
[nnoremap]
',a' = "<Cmd>d<CR>"
',au' = "<Cmd>pu<CR>"
',aq' = "<Cmd>q!<CR>"
',r' = "Leader"
',s' = "Open the buffer picker"
',t' = "<Cmd>u<CR>x"
d2x = "$"
[onoremap]
'2' = "l"
'2Q' = "<Cmd>pu<CR>"
"#
        );
        let mut s = Session::of(
            configured(&config)?
                .with_input_text("#[a|]#bc\ndef\n")
                .build()?,
        )
        .await?;
        s.resize(120, 32).await?;
        s.keys(",").await?;
        choice(&s.app, "a", group);
        choice(&s.app, "r", "Leader");
        choice(&s.app, "s", "Open the buffer picker");
        choice(&s.app, "t", "<Cmd>u<CR>x");
        s.keys("a").await?;
        visible(&s.app, fallback);
        visible(&s.app, &format!("u  {put}"));
        visible(&s.app, &format!("q  {quit}"));
        s.keys("0").await?;
        assert_eq!(helix_view::doc!(s.app.editor).text(), "def\n");
        s.keys(",au").await?;
        assert_eq!(helix_view::doc!(s.app.editor).text(), "def\nabc\n");
        s.keys("d2").await?;
        visible(&s.app, &format!("Q  {put}"));
        visible(
            &s.app,
            if language == "ko" {
                "대체 동작: l"
            } else {
                "Fallback: l"
            },
        );
        s.keys("h").await?;
        assert_eq!(helix_view::doc!(s.app.editor).text(), "def\nbc\n");
        s.end().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn register_output_keeps_its_language_and_contents_on_replay() -> anyhow::Result<()> {
    let mut s = Session::new("#[H|]#istory\nother\n").await?;
    s.keys("\"ayiw:registers a<ret>").await?;
    visible(&s.app, "┌Type Name Content");
    visible(&s.app, "│   c  \"a   History");
    s.keys(":set-option info-language ko<ret>").await?;
    s.keys(":registers a<ret>").await?;
    visible(&s.app, "┌ 종류 이름 내용");
    visible(&s.app, "│   c  \"a   History");
    s.keys("j\"ayiw:set-option info-language en<ret>").await?;
    s.keys("g<lt>").await?;
    visible(&s.app, "┌ 종류 이름 내용");
    visible(&s.app, "│   c  \"a   History");
    s.keys(":registers a<ret>").await?;
    visible(&s.app, "┌Type Name Content");
    visible(&s.app, "│   c  \"a   other");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn position_headings_line_up_with_the_original_numbers_and_text() -> anyhow::Result<()> {
    let mut s = Session::of(
        configured("[editor]\ninfo-language='ko'")?
            .with_input_text("#[H|]#istory\nxLines\n")
            .build()?,
    )
    .await?;
    s.keys("lma:marks a<ret>").await?;
    visible(&s.app, "┌ 마크   줄   열 파일/텍스트");
    visible(&s.app, "│  a      1    1 History");
    s.keys(":clearjumps<ret>G:jumps<ret>").await?;
    visible(&s.app, "┌ 점프    줄   열 파일/텍스트");
    visible(&s.app, "│    1     1    1 History");
    s.keys("0xg;:changes<ret>").await?;
    visible(&s.app, "┌  변경    줄   열 텍스트");
    visible(&s.app, "│ >   0     2    0 Lines");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn completion_and_matches_keep_literal_candidates() -> anyhow::Result<()> {
    let mut s = Session::of(
        configured("[editor]\ninfo-language='ko'")?
            .with_input_text("Completion Command\n#[C|]#\n")
            .build()?,
    )
    .await?;
    s.keys("A<C-x><C-n>").await?;
    visible(&s.app, "┌완성 후보");
    visible(&s.app, "│ >  Completion");
    visible(&s.app, "│    Command");
    s.keys("<C-y><esc>").await?;
    assert_eq!(
        helix_view::doc!(s.app.editor).text(),
        "Completion Command\nCompletion\n"
    );
    s.keys(":set<C-d>").await?;
    visible(&s.app, "┌일치 항목");
    visible(&s.app, "setlocal");
    assert_eq!(screen_text(&s.app).last().unwrap().trim_end(), ":set");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn history_translates_sections_but_not_entries() -> anyhow::Result<()> {
    let mut s = Session::of(
        configured("[editor]\ninfo-language='ko'")?
            .with_input_text("#[s|]#earch history\n")
            .build()?,
    )
    .await?;
    s.keys("/search history<ret>:history all<ret>").await?;
    visible(&s.app, "┌기록");
    for section in ["명령", "검색", "표현식", "입력", "디버깅"] {
        visible(&s.app, &format!("#  {section} 기록"));
    }
    visible(&s.app, ">     1  history all");
    visible(&s.app, ">     1  search history");
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn digraph_categories_leave_the_keys_glyphs_and_numbers_intact() -> anyhow::Result<()> {
    let mut s = Session::of(configured("[editor]\ninfo-language='ko'")?.build()?).await?;
    s.resize(160, 180).await?;
    s.keys(":digraphs zq 9731<ret>:digraphs!<ret>").await?;
    for text in [
        "┌다이그래프",
        "라틴 문자 보충",
        "!I ¡  161",
        "그리스 문자와 콥트 문자",
        "A% Ά  902",
        "주음부호",
        "Ka カ 12459",
        "zq ☃  9731",
    ] {
        visible(&s.app, text);
    }
    s.keys(":digraphs<ret>").await?;
    visible(&s.app, "┌다이그래프");
    assert!(!screen_text(&s.app).join("").contains("라틴 문자 보충"));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn wide_digraph_keys_keep_columns_aligned_through_the_last_number() -> anyhow::Result<()> {
    let mut s = Session::of(configured("[editor]\ninfo-language='ko'")?.build()?).await?;
    s.resize(160, 180).await?;
    s.keys(":digraphs 가나 9731 다라 9732 마바 9733 사아 9734<ret>:digraphs<ret>")
        .await?;
    visible(
        &s.app,
        "가나 ☃  9731 다라 ☄  9732 마바 ★  9733 사아 ☆  9734",
    );
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn wide_digraph_keys_and_glyphs_leave_room_for_the_separator() -> anyhow::Result<()> {
    let mut s = Session::of(configured("[editor]\ninfo-language='ko'")?.build()?).await?;
    s.resize(160, 180).await?;
    s.keys(":digraphs 가나 44032 다라 44032 마바 44032 사아 44032<ret>:digraphs<ret>")
        .await?;
    for keys in ["가나", "다라", "마바", "사아"] {
        visible(&s.app, &format!("{keys} 가 44032"));
    }
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn output_labels_are_distinct_from_matched_lines_shell_text_and_status() -> anyhow::Result<()>
{
    let mut s = Session::of(
        configured("[editor]\ninfo-language='ko'")?
            .with_input_text("#[L|]#ines\nShell command\n")
            .build()?,
    )
    .await?;
    s.keys(":g/./p<ret>").await?;
    visible(&s.app, "┌줄 목록");
    visible(&s.app, "│ Lines");
    visible(&s.app, "│ Shell command");
    // Both sh and cmd accept &&; cmd would echo any space before it.
    s.keys(":!echo Shell command&& echo shell returned 3&& exit 3<ret>")
        .await?;
    visible(&s.app, "┌셸 명령");
    visible(&s.app, "│ Shell command");
    visible(&s.app, "│ shell returned 3");
    visible(&s.app, "│ 셸 종료 코드: 3");
    s.keys(":!exit 3<ret>").await?;
    assert_eq!(s.app.editor.get_status().unwrap().0, "shell returned 3");
    s.keys(":set-option auto-info false<ret>").await?;
    s.keys("g<lt>").await?;
    assert!(!screen_text(&s.app).join("").contains("┌셸 명령"));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn tag_stack_labels_distinguish_tag_names_from_deleted_origins() -> anyhow::Result<()> {
    let (_file, app) = super::lsp::scripted_with(
        configured("[editor]\ninfo-language='ko'")?,
        ".scripted",
        "History\ntwo\n태그\nfour\nfive\nsix\n",
    )
    .await?;
    let mut s = Session::of(app).await?;
    let name = helix_view::doc!(s.app.editor).display_name().into_owned();
    s.resize(160, 24).await?;
    s.keys("[I").await?;
    visible(&s.app, &format!("┌{name}"));
    s.keys("<C-]>").await?;
    s.keys("<C-]>").await?;
    s.keys(":tags<ret>").await?;
    visible(&s.app, "┌    # 대상 태그    출발점");
    visible(&s.app, &format!("│    1    1 History 1 {name}"));
    visible(&s.app, &format!("│    2    1 태그    3 {name}"));
    let next = tempfile::Builder::new().suffix(".scripted").tempfile()?;
    std::fs::write(next.path(), "other\ntwo\nthree\nfour\nfive\nsix\n")?;
    s.keys(&format!(
        ":open {}<ret>:bco<ret>:tags<ret>",
        next.path().display()
    ))
    .await?;
    visible(&s.app, "│    1    1 History [삭제됨]");
    s.keys(":set-option info-language en<ret>").await?;
    s.keys(":tags<ret>").await?;
    visible(&s.app, "┌# TO tag FROM");
    visible(&s.app, "│    2  1 태그 [deleted]");
    s.end().await
}

#[test]
fn info_language_only_accepts_the_two_strings() {
    for value in ["'KO'", "'kr'", "''", "false", "1", "['en']", "{ ko = {} }"] {
        assert!(
            configured(&format!("[editor]\ninfo-language={value}")).is_err(),
            "{value}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn register_hint_follows_live_options_and_auto_info() -> anyhow::Result<()> {
    let mut s = Session::new("#[a|]#bc\n").await?;
    s.keys(":get-option info-language<ret>").await?;
    visible(&s.app, "\"en\"");
    s.keys(":set-option info-language ko<ret>").await?;
    s.keys(":get-option info-language<ret>").await?;
    visible(&s.app, "\"ko\"");
    s.keys(":set-option info-language kr<ret>").await?;
    assert!(s.app.editor.is_err());
    s.keys("\"").await?;
    visible(&s.app, "레지스터 선택");
    s.keys("ayl:set-option auto-info false<ret>").await?;
    s.keys("\"").await?;
    assert!(!s.app.screen().join("\n").contains("a-z A-Z"));
    s.keys("ap").await?;
    assert_eq!(helix_view::doc!(s.app.editor).text(), "aabc\n");
    s.keys(":set-option auto-info true<ret>").await?;
    s.keys(":set-option info-language en<ret>").await?;
    s.keys("\"").await?;
    visible(&s.app, "Select register");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn register_hint_follows_disk_reload_not_locale_or_tutor() -> anyhow::Result<()> {
    const CHILD: &str = "VILIX_TEST_INFO_RELOAD";
    if std::env::var_os(CHILD).is_none() {
        // The config path is process-wide and can only be set once.
        let dir = tempfile::tempdir()?;
        let output = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(CHILD, "1")
            .env("LC_ALL", "ko_KR.UTF-8")
            .env("XDG_CONFIG_HOME", dir.path())
            .env("XDG_DATA_HOME", dir.path())
            .env("XDG_CACHE_HOME", dir.path())
            .env("APPDATA", dir.path())
            .env("LOCALAPPDATA", dir.path())
            .current_dir(dir.path())
            .output()?;
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        return Ok(());
    }

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    helix_loader::initialize_config_file(Some(path.clone()));
    let mut s = Session::of(AppBuilder::from_args(&["vx", "--tutor-ko"])?.build()?).await?;
    s.keys("\"").await?;
    visible(&s.app, "Select register");
    for (value, valid, title) in [
        ("ko", true, "레지스터 선택"),
        ("kr", false, "레지스터 선택"),
        ("en", true, "Select register"),
    ] {
        std::fs::write(&path, format!("[editor]\ninfo-language='{value}'\n"))?;
        s.keys("<esc>:config-reload<ret>").await?;
        assert_eq!(s.app.editor.is_err(), !valid);
        s.keys("\"").await?;
        visible(&s.app, &format!("┌{title}"));
        visible(&s.app, "│ ");
    }
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn output_fits_title_and_mixed_width_rows_above_status() -> anyhow::Result<()> {
    use helix_view::info::Info;

    // The left border crosses the joined emoji on line 5.
    let mut s = Session::new("#[x|]#\n\n\n\n12345678901234👩‍💻\n").await?;
    let rows = [("a", "X"), ("가", "Y")];
    for body in [&rows[..], &[]] {
        s.app.editor.show_output(Info::new("레지스터 선택", body));
        s.resize(40, 9).await?;
        visible(&s.app, "┌레지스터 선택──┐");
        visible(&s.app, "└───────────────┘");
        if !body.is_empty() {
            visible(&s.app, "│ a   X");
            visible(&s.app, "│ 가  Y");
        }
    }

    let rows = [("한글", "가나다라"); 10];
    s.app.editor.show_output(Info::new("가나다라마바사", &rows));
    s.resize(13, 7).await?;
    let screen = screen_text(&s.app);
    assert_eq!(screen[0], "┌가나다라마─┐");
    assert_eq!(screen[1], "│ 한글  가  │");
    assert_eq!(screen[4], "└───────────┘");
    assert!(!screen[5..].join("").contains('│'));
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn multiline_mapping_hint_counts_display_lines_including_later_choices() -> anyhow::Result<()>
{
    let config = r#"[editor]
info-language = "ko"
timeout = false
[nnoremap]
',a' = "i첫\n둘<Esc>"
',b' = "w"
"#;
    let mut s = Session::of(configured(config)?.build()?).await?;
    s.resize(40, 12).await?;
    s.keys(",").await?;
    choice(&s.app, "a", "i첫");
    visible(&s.app, "│ 둘<Esc>");
    choice(&s.app, "b", "w");
    s.resize(40, 6).await?;
    choice(&s.app, "a", "i첫");
    visible(&s.app, "… 2개 더");
    s.keys("<esc>").await?;
    s.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn hint_columns_clip_whole_glyphs_and_count_hidden_rows() -> anyhow::Result<()> {
    // 67 cells fit two 30-cell columns, a gap, margins and borders.
    let config = "[editor]\ninfo-language='ko'\ntimeout=false\n[nnoremap]\n\
        ',a'='가나다라마바사아자차카타👩‍💻끝'\n',b'='나'\n',c'='다'\n',d'='라'";
    let mut s = Session::of(configured(config)?.build()?).await?;
    s.resize(67, 6).await?;
    s.keys(",").await?;
    // Vilix measures the joined emoji as four cells. Only two remain
    // before the ellipsis, so neither part of the glyph should appear.
    visible(&s.app, "│ a  가나다라마바사아자차카타…   c  다 │");
    visible(&s.app, &format!("│ b  나{}d  라 │", " ".repeat(26)));
    s.resize(66, 6).await?;
    visible(&s.app, "… 3개 더");
    s.resize(67, 5).await?;
    visible(&s.app, "… 4개 더");
    s.keys("<esc>").await?;
    s.end().await
}
