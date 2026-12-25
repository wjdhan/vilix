use helix_core::unicode::width::UnicodeWidthStr;
use std::{borrow::Cow, fmt::Write};

#[derive(Debug, Clone)]
/// Info box used in editor. Rendering logic will be in other crate.
pub struct Info {
    /// Title shown at top.
    pub title: Cow<'static, str>,
    /// Text body, should contain newlines.
    pub text: String,
    /// Width in display cells, including the title but not border or margins.
    pub width: u16,
    /// Body height.
    pub height: u16,
}

impl Info {
    pub fn new<T, K, V>(title: T, body: &[(K, V)]) -> Self
    where
        T: Into<Cow<'static, str>>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let title = title.into();
        let item_width = body
            .iter()
            .map(|(item, _)| item.as_ref().width())
            .max()
            .unwrap_or(0);
        let mut text = String::new();

        for (item, desc) in body {
            let item = item.as_ref();
            text.push_str(item);
            text.extend(std::iter::repeat_n(' ', item_width - item.width() + 2));
            let _ = writeln!(text, "{}", desc.as_ref());
        }

        let width = text.lines().map(str::width).fold(title.width(), usize::max);
        Self {
            title,
            width: u16::try_from(width).unwrap_or(u16::MAX),
            height: u16::try_from(text.lines().count().max(1)).unwrap_or(u16::MAX),
            text,
        }
    }
}
