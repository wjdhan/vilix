//! Tab pages: Normal bindings and Ex tab addresses (one-based; insertion
//! addresses name the page *before* the insertion point).
use super::{Bindings, Command, Cx};
use crate::{commands::typed::execute_command_line, compositor, ui::PromptEvent};
use anyhow::{bail, ensure, Context, Result};
use helix_view::{editor::Action, Editor};

pub(super) fn register(b: &mut Bindings) {
    b.describe_normal(&[
        ("<C-w>gt", "Next tab or tab by number"),
        ("<C-w>gT", "Previous tab"),
        ("<C-w>g<Tab>", "Previously used tab"),
        ("<C-w>T", "Move window to new tab"),
        ("gt", "Next tab or tab by number"),
        ("gT", "Previous tab"),
        ("g<Tab>", "Previously used tab"),
    ]);
    // going to another tab page is a command of Visual mode too
    for keys in ["gt", "gT"] {
        b.in_visual_too(keys);
    }
    for (keys, run) in [
        (&["gt", "<C-PageDown>", "<C-w>gt"][..], next as fn(&mut Cx)),
        (&["gT", "<C-PageUp>", "<C-w>gT"], prev),
        (&["g<Tab>", "<C-Tab>", "<C-w>g<Tab>"], alternate),
        (&["<C-w>T"], detach),
    ] {
        for key in keys {
            b.normal(key, Command::new(run));
            if let Some(key) = key.strip_prefix("<C-w>") {
                b.normal_with_count("<C-w>", key, Command::new(run));
            }
        }
    }
}
fn select(ed: &mut Editor, i: usize) {
    ed.tree.select_tab(i);
    ed.windows_resized();
}
fn next(cx: &mut Cx) {
    let ed = &mut cx.helix.editor;
    let i = cx.inner_count.or(cx.count).map_or_else(
        || (ed.tree.tab_index() + 1) % ed.tree.tab_count(),
        |n| n.saturating_sub(1),
    );
    if i < ed.tree.tab_count() {
        select(ed, i)
    } else {
        cx.fail()
    }
}
fn prev(cx: &mut Cx) {
    let n = cx.inner_count.or(cx.count).unwrap_or(1);
    let ed = &mut cx.helix.editor;
    let len = ed.tree.tab_count();
    select(ed, (ed.tree.tab_index() + len - n % len) % len);
}
fn alternate(cx: &mut Cx) {
    if let Some(i) = cx.helix.editor.tree.alternate_tab() {
        select(cx.helix.editor, i)
    } else {
        cx.fail()
    }
}
fn detach(cx: &mut Cx) {
    let ed = &mut cx.helix.editor;
    if ed.tree.len() == 1 {
        ed.set_status("Already only one window");
        return;
    }
    super::visual::end(cx);
    let ed = &mut cx.helix.editor;
    let after = cx
        .inner_count
        .or(cx.count)
        .map_or(ed.tree.tab_index() + 1, |n| {
            n.saturating_sub(1).min(ed.tree.tab_count())
        });
    ed.tree.detach_window(after);
    ed.windows_resized();
}
pub(crate) fn listed(
    cx: &mut compositor::Context,
    cmd: &str,
    arg: &str,
    event: PromptEvent,
) -> Result<()> {
    if event == PromptEvent::Validate {
        execute(cx, cmd, "", false, arg)
    } else {
        Ok(())
    }
}
const INVALID: &str = "E16: Invalid range";
fn address(ed: &Editor, addr: &str, moving: bool) -> Result<usize> {
    let cur = ed.tree.tab_index() + 1;
    let n = match addr {
        "." => cur,
        "$" => ed.tree.tab_count(),
        "#" => ed.tree.alternate_tab().context(INVALID)? + 1,
        s if s.starts_with(['+', '-']) => {
            let step = if s.len() == 1 {
                1
            } else {
                s[1..].parse().context(INVALID)?
            };
            if s.starts_with('-') {
                cur.checked_sub(step)
                    .and_then(|i| i.checked_sub(usize::from(moving)))
            } else {
                cur.checked_add(step)
            }
            .context(INVALID)?
        }
        s => s.parse().context(INVALID)?,
    };
    ensure!(n <= ed.tree.tab_count(), INVALID);
    Ok(n)
}
fn close_page(ed: &mut Editor, i: usize, force: bool) -> Result<()> {
    ensure!(ed.tree.tab_count() > 1, "E784: Cannot close last tab page");
    let ids: Vec<_> = ed.tree.tab_windows(i).map(|(id, _)| id).collect();
    if !force && !ed.options.hidden {
        // Check the whole page before removing any of its windows. Two
        // windows on this page alone do not protect their shared buffer.
        for &id in &ids {
            let doc = ed.tree.get(id).doc;
            if ed.documents[&doc].is_modified()
                && !ed
                    .tree
                    .all_views()
                    .any(|(view, _)| view.doc == doc && !ids.contains(&view.id))
            {
                if i == ed.tree.tab_index() && id != ed.tree.focus {
                    bail!("E445: Other window contains changes");
                }
                bail!("E37: No write since last change (add ! to override)");
            }
        }
    }
    for id in ids {
        ed.close(id);
    }
    Ok(())
}
pub(crate) fn run(
    cx: &mut compositor::Context,
    line: &str,
    event: PromptEvent,
) -> Option<Result<()>> {
    let line = line.trim_start_matches([' ', ':', '\t']);
    let start = line.find(|c: char| c.is_ascii_alphabetic())?;
    let prefix = line[..start].trim();
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let typed = &rest[..end];
    if !typed.starts_with("tab") {
        return None;
    }
    let cmd = crate::commands::typed::TYPABLE_COMMAND_LIST
        .iter()
        .find(|cmd| {
            cmd.name.starts_with(typed)
                && typed.len() >= cmd.aliases.first().unwrap_or(&cmd.name).len()
        })?
        .name;
    let rest = &rest[end..];
    let bang = rest.starts_with('!');
    let arg = rest.strip_prefix('!').unwrap_or(rest).trim();
    if event != PromptEvent::Validate {
        return Some(Ok(()));
    }
    Some(execute(cx, cmd, prefix, bang, arg))
}
fn execute(
    cx: &mut compositor::Context,
    cmd: &str,
    prefix: &str,
    bang: bool,
    arg: &str,
) -> Result<()> {
    let ed = &mut cx.editor;
    let cur = ed.tree.tab_index() + 1;
    let len = ed.tree.tab_count();
    ensure!(
        !bang || matches!(cmd, "tabnew" | "tabedit" | "tabclose" | "tabonly"),
        "E477: No ! allowed"
    );
    if matches!(cmd, "tabfirst" | "tabrewind" | "tablast" | "tabs") {
        ensure!(prefix.is_empty(), "E481: No range allowed");
        ensure!(arg.is_empty(), "E488: Trailing characters: {arg}");
    }
    if cmd == "tabdo" {
        ensure!(!arg.is_empty(), "E471: Argument required");
        let (from, to) = match prefix {
            "" | "%" => (1, len),
            s => {
                let (a, b) = s.split_once(',').unwrap_or((s, s));
                (address(ed, a, false)?, address(ed, b, false)?)
            }
        };
        ensure!(from > 0 && to >= from, INVALID);
        for i in from..=to {
            ensure!(i <= cx.editor.tree.tab_count(), INVALID);
            select(cx.editor, i - 1);
            for line in arg.split('|') {
                cx.editor.clear_status();
                execute_command_line(cx, line.trim(), PromptEvent::Validate)?;
                // Some command families report Vim errors directly in the editor.
                if cx.editor.is_err() {
                    return Ok(());
                }
            }
        }
        return Ok(());
    }
    if matches!(cmd, "tabnew" | "tabedit" | "tab") {
        let named;
        let arg = if cmd == "tab" {
            arg
        } else {
            named = super::files::expand_names(ed, arg).map_err(anyhow::Error::msg)?;
            &named
        };
        let after = if prefix.is_empty() {
            cur
        } else {
            address(ed, prefix, false)?
        };
        let from = (!arg.is_empty()).then(|| helix_view::view!(ed).doc);
        let previous = ed.tree.redirect_split_to_tab(Some(after));
        let result = if cmd == "tab" {
            execute_command_line(cx, arg, PromptEvent::Validate)
        } else if arg.is_empty() {
            ed.new_file(Action::HorizontalSplit);
            Ok(())
        } else {
            let open = crate::commands::typed::TYPABLE_COMMAND_MAP["hsplit"];
            crate::commands::typed::execute_command(cx, open, arg, PromptEvent::Validate)
        };
        cx.editor.tree.redirect_split_to_tab(previous);
        if let (Some(from), false) = (from, cmd == "tab") {
            super::files::alternate_from(cx.editor, from);
        }
        return result;
    }
    ensure!(prefix.is_empty() || arg.is_empty(), INVALID);
    let addr = if prefix.is_empty() { arg } else { prefix };
    let addressed = |ed: &Editor, moving: bool| -> Result<usize> {
        if arg.is_empty() {
            return address(ed, addr, moving);
        }
        ensure!(
            arg != "." && !matches!(arg, "+0" | "-0"),
            "E475: Invalid argument: {arg}"
        );
        address(ed, addr, moving).map_err(|_| anyhow::anyhow!("E475: Invalid argument: {arg}"))
    };
    match cmd {
        "tabmove" => {
            let after = if addr.is_empty() {
                len
            } else {
                addressed(ed, true)?
            };
            ed.tree.reorder_tab(after);
        }
        "tabprevious" | "tabNext" => {
            let n = if addr.is_empty() {
                1
            } else {
                addr.parse().context(INVALID)?
            };
            ensure!(n > 0, "E475: Invalid argument: {addr}");
            select(ed, (cur - 1 + len - n % len) % len);
        }
        "tabs" => {
            let mut entries = Vec::new();
            for i in 0..len {
                entries.push(format!("Tab page {}", i + 1));
                for (id, v) in ed.tree.tab_windows(i) {
                    let doc = &ed.documents[&v.doc];
                    entries.push(format!(
                        "{} {} {}",
                        if id == ed.tree.focus { ">" } else { " " },
                        if doc.is_modified() { "+" } else { " " },
                        doc.display_name()
                    ));
                }
            }
            ed.set_status(entries.join("\n"));
        }
        _ => {
            let n = if !addr.is_empty() {
                addressed(ed, false)?
            } else {
                match cmd {
                    "tabnext" => cur % len + 1,
                    "tabfirst" | "tabrewind" => 1,
                    "tablast" => len,
                    _ => cur,
                }
            };
            let i = n.checked_sub(1).context(INVALID)?;
            match cmd {
                "tabonly" => {
                    select(ed, i);
                    while ed.tree.tab_count() > 1 {
                        let other = usize::from(ed.tree.tab_index() == 0);
                        close_page(ed, other, bang)?;
                    }
                }
                "tabclose" => close_page(ed, i, bang)?,
                "tabnext" | "tabfirst" | "tablast" | "tabrewind" => select(ed, i),
                _ => bail!(INVALID),
            }
        }
    }
    Ok(())
}
