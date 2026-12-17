//! Effects run only on confirmed Enter, after the session's freshness check.
use super::transform::{Place, Plan};
use helix_core::Selection;
use helix_view::{
    register::{Content, RegisterKind},
    Editor,
};

pub(super) enum Action<'a> {
    Store(Option<char>),
    Main(char),
    Join(char, Option<&'a str>),
    Paste(Place, Source),
}

/// What a paste gives each target.
pub(super) enum Source {
    Register(char),
    /// The extension-owned list `store` wrote.
    Fragments,
    /// The number of each target in their order, from 1.
    Indices,
    /// The text of each target itself.
    Targets,
}

impl<'a> Action<'a> {
    pub(super) fn parse(input: &'a str) -> Result<Self, &'static str> {
        let (op, arg) = input.split_once(' ').unwrap_or((input, ""));
        let reg = |s: &str| match s.as_bytes() {
            &[c @ (b'a'..=b'z' | b'0'..=b'9' | b'+' | b'*')] => Ok(char::from(c)),
            _ => Err("Name one register: a-z 0-9 + *"),
        };
        match op {
            "store" => Ok(Self::Store(match arg {
                "" => None,
                "+" | "*" => Some(reg(arg)?),
                _ => return Err("Use store [+|*]"),
            })),
            "main" => Ok(Self::Main(reg(arg)?)),
            "join" => {
                let (name, sep) = arg
                    .split_once(' ')
                    .map_or((arg, None), |(n, s)| (n, Some(s)));
                Ok(Self::Join(reg(name)?, sep))
            }
            "replace" | "before" | "after" => Ok(Self::Paste(
                match op {
                    "before" => Place::Before,
                    "after" => Place::After,
                    _ => Place::Replace,
                },
                match arg {
                    "fragments" => Source::Fragments,
                    "indices" => Source::Indices,
                    // in their own place the targets change nothing
                    "targets" if op == "replace" => return Err("Use before|after targets"),
                    "targets" => Source::Targets,
                    _ => Source::Register(reg(arg)?),
                },
            )),
            _ => Err("Choose a transfer"),
        }
    }

    pub(super) fn apply(
        self,
        editor: &mut Editor,
        targets: &Selection,
        input: super::RecipeInput,
    ) -> Result<Option<Plan>, String> {
        let endpoint = match self {
            Self::Store(reg) => reg,
            Self::Paste(_, Source::Register(reg)) | Self::Main(reg) | Self::Join(reg, _) => {
                Some(reg)
            }
            Self::Paste(..) => None,
        };
        if matches!(input, super::RecipeInput::Replay) && matches!(endpoint, Some('+' | '*')) {
            return Err("External clipboard disabled during range replay".into());
        }
        let doc = helix_view::doc!(editor);
        let ending = doc.line_ending.as_str();
        let text = doc.text().slice(..);
        let take = || {
            targets
                .slices(text)
                .map(|s| s.to_string().replace(ending, "\n"))
                .collect::<Vec<_>>()
        };
        let write = |ed: &mut Editor, reg, text: String| {
            ed.registers
                .set_checked(reg, Content::untyped(text))
                .map_err(|err| err.to_string())
        };
        match self {
            Self::Store(reg) => {
                let values = take();
                if let Some(reg) = reg {
                    write(editor, reg, values.join("\n"))?;
                }
                editor.range_fragments = values;
            }
            Self::Main(reg) => {
                let value = targets.primary().fragment(text).replace(ending, "\n");
                write(editor, reg, value)?;
            }
            Self::Join(reg, sep) => write(editor, reg, take().join(sep.unwrap_or("\n")))?,
            Self::Paste(mut place, source) => {
                super::writable(editor)?;
                let whole_lines = |values: &[String]| values.iter().any(|v| v.ends_with('\n'));
                let (content, made): (Content, Vec<String>);
                let (values, linewise) = match source {
                    Source::Register(reg) => {
                        content = editor
                            .registers
                            .read_checked(reg)
                            .map_err(|err| err.to_string())?;
                        (
                            std::slice::from_ref(&content.text),
                            content.kind == RegisterKind::Linewise,
                        )
                    }
                    Source::Fragments => {
                        let values = editor.range_fragments.as_slice();
                        (values, whole_lines(values))
                    }
                    Source::Indices => {
                        made = (1..=targets.len()).map(|n| n.to_string()).collect();
                        (made.as_slice(), false)
                    }
                    Source::Targets => {
                        made = take();
                        (made.as_slice(), whole_lines(&made))
                    }
                };
                let last = values.last().ok_or("No stored fragments")?;
                if linewise {
                    place = match place {
                        Place::Before => Place::LineBefore,
                        Place::After => Place::LineAfter,
                        p => p,
                    };
                }
                let payloads = values
                    .iter()
                    .chain(std::iter::repeat(last))
                    .take(targets.len())
                    .map(|s| s.replace('\n', ending).into())
                    .collect();
                return Ok(Some(Plan::transfer(
                    place,
                    payloads,
                    targets.primary_index(),
                )));
            }
        }
        Ok(None)
    }
}
