//! Choose built-in guidance before combining it with literal keys or user data.

use helix_core::unicode::width::UnicodeWidthStr;
use helix_view::editor::InfoLanguage;
use std::borrow::Cow;

mod bindings;
pub(crate) mod commands;

pub(crate) use bindings::binding;

#[derive(Clone, Copy)]
pub(crate) struct Label {
    en: &'static str,
    ko: &'static str,
}

impl Label {
    pub(crate) const fn new(en: &'static str, ko: &'static str) -> Self {
        Self { en, ko }
    }

    pub(crate) fn get(self, language: InfoLanguage) -> &'static str {
        match language {
            InfoLanguage::En => self.en,
            InfoLanguage::Ko => self.ko,
        }
    }
}

pub(crate) const SELECT_REGISTER: Label = Label::new("Select register", "레지스터 선택");
pub(crate) const NAME: Label = Label::new("name", "이름");
pub(crate) const CHARACTER: Label = Label::new("character", "글자");
pub(crate) const CHARACTER_INPUT: Label = Label::new("Character input", "글자 입력");
pub(crate) const FIND_CHARACTER: Label = Label::new("Character to find", "찾을 글자");
pub(crate) const NEW_PAIR: Label = Label::new("New surrounding pair", "새 기호 쌍");

/// The English tag stack is compact, with the origin right after each
/// name. Korean needs wider labels; align origins after the widest tag.
pub(crate) struct TagColumns {
    pub title: Cow<'static, str>,
    pub target_width: usize,
    pub tag_width: usize,
}

impl TagColumns {
    pub(crate) fn new<'a>(language: InfoLanguage, names: impl Iterator<Item = &'a str>) -> Self {
        match language {
            InfoLanguage::En => Self {
                title: "# TO tag FROM".into(),
                target_width: 2,
                tag_width: 0,
            },
            InfoLanguage::Ko => {
                let target = "대상";
                let tag = "태그";
                let tag_width = names.map(str::width).fold(tag.width(), usize::max);
                let pad = " ".repeat(tag_width - tag.width());
                Self {
                    title: format!("    # {target} {tag}{pad} 출발점").into(),
                    target_width: target.width(),
                    tag_width,
                }
            }
        }
    }
}

/// Names come only from the built-in LEADER_GROUPS table.
pub(crate) fn leader_group(language: InfoLanguage, name: &'static str) -> &'static str {
    if language == InfoLanguage::En {
        return name;
    }
    match name {
        "Leader" => "리더 메뉴",
        "Goto" => "이동",
        "Debug" => "디버깅",
        "Switch" => "전환",
        "Syntax tree" => "구문 트리",
        "Next" => "다음",
        "Previous" => "이전",
        "Window" => "창",
        "New buffer" => "새 버퍼",
        "Swap" => "창 맞바꾸기",
        "Sub-word" => "부분 단어",
        "Backward" => "역방향",
        "Across lines" => "여러 줄에서 찾기",
        _ => unreachable!("missing Leader group: {name}"),
    }
}

pub(crate) fn mapping_count(language: InfoLanguage, count: usize) -> String {
    match language {
        InfoLanguage::En => format!("+{count} mappings"),
        InfoLanguage::Ko => format!("+매핑 {count}개"),
    }
}

pub(crate) fn more(language: InfoLanguage, hidden: u16) -> String {
    match language {
        InfoLanguage::En => format!("… {hidden} more"),
        InfoLanguage::Ko => format!("… {hidden}개 더"),
    }
}
