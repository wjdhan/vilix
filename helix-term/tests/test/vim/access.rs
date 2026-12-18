//! Hand-written tests of the access to what the Helix-parity run shipped
//! (its ticket 19): the keys it added to the Leader menu and the Ex names it
//! added to the command table.
//!
//! Each key is one a user can change, so these tests type them under another
//! Leader, with a mapping of the user on the same keys, on more keys and on
//! fewer, turned off and taken away, and in the mode that has none. Each name
//! is found whole, by completion, in the palette and in the help, and by no
//! abbreviation: what vim abbreviates stays vim's.
//!
//! They are Inherited features on key sequences the Oracle leaves unbound,
//! so there is no Golden to compare them with: no Conformance cases.

use super::leader::{configured, info};
use super::misc::Session;
use super::*;
use helix_term::vim::ex::names::{self, Found};
use helix_view::{
    document::Mode,
    mappings::{self, MapMode, Mappings, Modes, LEADER_GROUPS, LEADER_MENU},
};

/// The keys the run added to the Leader menu, as they are typed after
/// `<Leader>`.
const SHIPPED_KEYS: &[&str] = &[
    "m", "h", "M", "gm", "tm", "]e", "[e", "]x", "[x", "]g", "[g", "]G", "[G", "uw", "ub", "ue",
    "uge", "af", "aF", "at", "aT", "a;", "a,", ".", "+", "-", "wxh", "wxj", "wxk", "wxl", "wt",
];

/// The Ex names the run added to the command table.
const SHIPPED_NAMES: &[&str] = &[
    "file-picker-buffer-directory",
    "file-explorer-cwd",
    "syntax-symbol-picker",
    "syntax-workspace-symbol-picker",
    "match-brackets",
    "goto-next-entry",
    "goto-previous-entry",
    "goto-next-xml-element",
    "goto-previous-xml-element",
    "goto-next-change",
    "goto-previous-change",
    "goto-first-change",
    "goto-last-change",
    "goto-last-modified-file",
    "goto-next-sub-word-start",
    "goto-previous-sub-word-start",
    "goto-next-sub-word-end",
    "goto-previous-sub-word-end",
    "find-next-char",
    "find-previous-char",
    "till-next-char",
    "till-previous-char",
    "repeat-find-char",
    "repeat-find-char-reverse",
    "repeat-last-motion",
    "search-word-bounded",
    "increment",
    "decrement",
    "ranges",
    "reference-ranges",
    "saved-ranges",
    "window-swap-left",
    "window-swap-down",
    "window-swap-up",
    "window-swap-right",
    "window-transpose",
    "align-view-middle",
    "tutor",
    "copy-register",
];

/// What vim abbreviates among the beginnings of the shipped names: the
/// typed letters and vim's command, of the commands of vim that vilix has.
/// Every other beginning of a shipped name names no command, or is the whole
/// name of another one (`:goto`, `:file-picker`).
const VIMS: &[(&str, &str)] = &[
    ("co", "copy"),
    ("cop", "copy"),
    ("copy", "copy"),
    ("d", "delete"),
    ("de", "delete"),
    ("g", "global"),
    ("m", "move"),
    ("ma", "mark"),
    ("r", "read"),
    ("re", "read"),
    ("s", "substitute"),
    ("sav", "saveas"),
    ("save", "saveas"),
    ("se", "set"),
    ("t", "t"),
    ("w", "write"),
];

const OTHER_LEADER: &str = "mapleader=',,'\n[editor]\ntimeout=false\n";

fn menu_entry(keys: &str) -> (Modes, &'static str) {
    LEADER_MENU
        .iter()
        .find(|(entry, _, _)| *entry == keys)
        .map(|(_, modes, command)| (*modes, *command))
        .unwrap_or_else(|| panic!("`<Leader>{keys}` is not in the menu"))
}

fn command(name: &str) -> &'static helix_term::commands::TypableCommand {
    helix_term::commands::TYPABLE_COMMAND_LIST
        .iter()
        .find(|command| command.name == name)
        .unwrap_or_else(|| panic!("`:{name}` is not in the command table"))
}

fn text(s: &Session) -> String {
    helix_view::doc!(s.app.editor).text().to_string()
}

fn screen(s: &Session) -> String {
    s.app.screen().join("\n")
}

/// The keys the box lists, without their labels.
fn listed(s: &Session) -> Vec<String> {
    let (_, rows) = info(&s.app).unwrap_or_else(|| panic!("no box in:\n{}", screen(s)));
    rows.iter()
        .filter_map(|row| row.split_whitespace().next().map(str::to_owned))
        .collect()
}

/// The row of `key` in the box, if it lists one.
fn row(s: &Session, key: &str) -> Option<String> {
    let (_, rows) = info(&s.app)?;
    rows.into_iter()
        .find(|row| row.split_whitespace().next() == Some(key))
}

/// A session on a screen that holds the whole menu.
async fn session(config: &str, text: &str) -> anyhow::Result<Session> {
    let mut s = Session::of(configured(config)?.with_input_text(text).build()?).await?;
    s.resize(110, 44).await?;
    Ok(s)
}

/// `keys` as the command line takes them in a mapping command typed by
/// `Session::keys`: a `<` is written `<lt>`.
fn typed(keys: &str) -> String {
    keys.replace('<', "<lt>")
}

// ---------------------------------------------------------------------------
// What was shipped is there
// ---------------------------------------------------------------------------

#[test]
fn what_the_run_shipped_is_in_the_menu_and_in_the_command_table() {
    for keys in SHIPPED_KEYS {
        let (modes, name) = menu_entry(keys);
        assert!(modes.intersects(Modes::NORMAL), "<Leader>{keys}");
        assert!(!command(name).doc.is_empty(), ":{name}");
    }
    for name in SHIPPED_NAMES {
        let command = command(name);
        assert!(!command.doc.is_empty(), ":{name}");
        // found by its whole name only: no alias that vim could mean
        assert_eq!(command.aliases, &[] as &[&str], ":{name}");
    }
    // a key of the menu that runs a shipped name was shipped with it
    for (keys, _, name) in LEADER_MENU {
        assert!(
            !SHIPPED_NAMES.contains(name) || SHIPPED_KEYS.contains(keys),
            "<Leader>{keys} runs :{name}, which this file does not type"
        );
    }
}

// ---------------------------------------------------------------------------
// Ex names: whole, and by no abbreviation of vim
// ---------------------------------------------------------------------------

/// A shipped name is found whole. No beginning of it finds it, and the
/// beginnings vim abbreviates are still vim's commands.
#[test]
fn no_beginning_of_a_shipped_name_is_taken_from_vim() {
    let mut vims = std::collections::BTreeSet::new();
    for name in SHIPPED_NAMES {
        match names::find(name, false) {
            Found::Command { command, vim: None } => assert_eq!(command.name, *name),
            _ => panic!("`:{name}` is not found by its name"),
        }
        assert!(
            matches!(names::find(name, true), Found::Unknown),
            "`:{name}!`"
        );
        for end in 1..name.len() {
            let typed = &name[..end];
            match names::find(typed, false) {
                Found::Unknown => {}
                Found::Command { vim: Some(vim), .. } | Found::Unbuilt(vim) => {
                    vims.insert((typed, vim.full));
                }
                Found::Command { command, vim: None } => {
                    // a whole other name of the table: `:file-picker` in
                    // `:file-picker-buffer-directory`
                    assert_ne!(command.name, *name, "`:{typed}` runs `:{name}`");
                    assert_eq!(command.name, typed);
                }
            }
        }
    }
    let expected: std::collections::BTreeSet<_> = VIMS.iter().copied().collect();
    assert_eq!(vims, expected);
    // and the names vim has no abbreviation near
    assert_eq!(names::collisions().len(), 4, "{:?}", names::collisions());
}

/// The abbreviations next to the shipped names do what they did: typed.
#[tokio::test(flavor = "multi_thread")]
async fn the_abbreviations_next_to_the_shipped_names_are_vims() -> anyhow::Result<()> {
    let mut s = session("", "#[o|]#ne\ntwo\nthree\n").await?;
    // `:r` reads, `:ranges` is not meant
    s.keys(":r<ret>").await?;
    assert!(screen(&s).contains("E32: No file name"), "{}", screen(&s));
    // `:co` copies a line, `:copy-register` is not meant
    s.keys(":1co$<ret>").await?;
    assert_eq!(text(&s), "one\ntwo\nthree\none\n");
    // `:m` moves a line, `:match-brackets` is not meant
    s.keys(":$m0<ret>").await?;
    assert_eq!(text(&s), "one\none\ntwo\nthree\n");
    // `:d` deletes, `:decrement` is not meant
    s.keys(":1d<ret>").await?;
    assert_eq!(text(&s), "one\ntwo\nthree\n");
    // `:t` copies, `:tutor` and `:till-next-char` are not meant
    s.keys(":1t1<ret>").await?;
    assert_eq!(text(&s), "one\none\ntwo\nthree\n");
    // `:g` is `:global`, `:goto-next-entry` is not meant
    s.keys(":g/one/d<ret>").await?;
    assert_eq!(text(&s), "two\nthree\n");
    // `:s` substitutes, `:saved-ranges` and `:syntax-symbol-picker` are not meant
    s.keys(":s/two/2<ret>").await?;
    assert_eq!(text(&s), "2\nthree\n");
    // `:sav` is `:saveas`
    s.keys(":sav<ret>").await?;
    assert!(
        screen(&s).contains("E471: Argument required"),
        "{}",
        screen(&s)
    );
    // what vim does not abbreviate names nothing
    for (typed, said) in [
        ("range", "E492: Not an editor command: range"),
        ("tu", "E492: Not an editor command: tu"),
        ("incr", "E492: Not an editor command: incr"),
        ("saved", "E492: Not an editor command: saved"),
        ("window-swap", "E492: Not an editor command: window-swap"),
    ] {
        s.keys(&format!(":{typed}<ret>")).await?;
        assert!(screen(&s).contains(said), "{typed}: {}", screen(&s));
    }
    s.end().await
}

/// Each shipped name is found as the others are: by `Tab` on the command
/// line, in the palette, and in the help.
#[tokio::test(flavor = "multi_thread")]
async fn every_shipped_name_is_found_by_completion_in_the_palette_and_in_the_help(
) -> anyhow::Result<()> {
    let mut s = session("", "#[o|]#ne\n").await?;
    for name in SHIPPED_NAMES {
        // all of it but the last letter, completed
        s.keys(&format!(":{}<tab>", &name[..name.len() - 1]))
            .await?;
        let last = s.app.screen().pop().unwrap_or_default();
        assert_eq!(last.trim_end(), format!(":{name}"), "completion");
        s.keys("<esc>").await?;

        s.keys(&format!("\\?{name}")).await?;
        let found = s
            .wait_for(|app| {
                app.screen()
                    .iter()
                    .any(|row| row.contains(&format!(" {name} ")))
            })
            .await;
        assert!(found, "`:{name}` is not in the palette:\n{}", screen(&s));
        s.keys("<esc>").await?;

        s.keys(&format!(":help :{name}<ret>")).await?;
        let (view, doc) = helix_view::current_ref!(s.app.editor);
        let line = doc
            .text()
            .line(
                doc.selection(view.id)
                    .primary()
                    .cursor_line(doc.text().slice(..)),
            )
            .to_string();
        assert!(
            line.starts_with(&format!(":{name}")) && line.contains(&format!("*:{name}*")),
            "`:help :{name}` is at {line:?}"
        );
        s.keys(":helpclose<ret>").await?;
        assert_eq!(text(&s), "one\n");
    }
    s.end().await
}

// ---------------------------------------------------------------------------
// The menu under another Leader
// ---------------------------------------------------------------------------

/// The keys that can follow `<Leader>{group}` in `mode`, in the order of the
/// menu, each once.
fn follows(group: &str, mode: Modes) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for (entry, modes, _) in LEADER_MENU {
        if modes.intersects(mode) && entry.len() > group.len() && entry.starts_with(group) {
            let key = entry[group.len()..].chars().next().unwrap().to_string();
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

/// With another Leader, of two keys, the box after it and after each group
/// lists the keys of the menu that mode has: the box follows the mappings
/// in effect, not the keys the menu was written with.
#[tokio::test(flavor = "multi_thread")]
async fn under_another_leader_every_group_lists_the_keys_in_effect() -> anyhow::Result<()> {
    let mut s = session(OTHER_LEADER, "#[o|]#ne two\n").await?;
    for (mode, enter) in [(Modes::NORMAL, ""), (Modes::VISUAL, "v")] {
        for (group, label) in LEADER_GROUPS {
            let expected = follows(group, mode);
            if expected.is_empty() {
                // the mode has nothing of this group
                continue;
            }
            s.keys(&format!("{enter},,{}", typed(group))).await?;
            let (title, _) = info(&s.app)
                .unwrap_or_else(|| panic!("no box after <Leader>{group}:\n{}", screen(&s)));
            assert_eq!(title, *label, "<Leader>{group}");
            assert_eq!(listed(&s), expected, "<Leader>{group} in {mode:?}");
            // the old Leader begins nothing
            s.keys("<esc><esc>").await?;
            assert_eq!(s.app.editor.mode, Mode::Normal);
            assert_eq!(s.app.editor.pending_keys, "");
        }
    }
    s.keys("\\").await?;
    assert_eq!(info(&s.app), None, "{}", screen(&s));
    assert_eq!(text(&s), "one two\n");
    s.end().await
}

/// Each shipped key under another Leader, one session each: it is listed
/// with what its command does; turned off (`<Nop>`) it is not listed and
/// does nothing; with a mapping of the user on the same keys that one is
/// listed and runs; taken away it is not listed. A mapping of Visual mode on
/// the same keys leaves Normal mode its own, and the name is still a command.
#[tokio::test(flavor = "multi_thread")]
async fn a_shipped_key_turned_off_shadowed_or_taken_away_is_not_advertised() -> anyhow::Result<()> {
    for keys in SHIPPED_KEYS {
        let (modes, name) = menu_entry(keys);
        let (group, key) = keys.split_at(keys.len() - 1);
        let lhs = typed(&format!(",,{keys}"));
        let open = typed(&format!(",,{group}"));
        let mut s = session(OTHER_LEADER, "#[o|]#ne two\n").await?;
        // Keys that wait for the rest of a mapping and get `<Esc>` instead
        // are typed as what they are without it; of the keys of the groups
        // `u` and `x` would change the text.
        s.keys(":noremap u <lt>Nop<gt><ret>:noremap x <lt>Nop<gt><ret>")
            .await?;

        s.keys(&open).await?;
        let listed_row = row(&s, key).unwrap_or_else(|| panic!("<Leader>{keys} is not listed"));
        let said: String = command(name).doc.chars().take(12).collect();
        assert!(listed_row.contains(&said), "{listed_row:?} is not :{name}");
        s.keys("<esc>").await?;

        // a mapping of Visual mode is of Visual mode
        if modes.intersects(Modes::VISUAL) {
            s.keys(&format!(":xnoremap {lhs} <lt>Nop<gt><ret>{open}"))
                .await?;
            assert_eq!(row(&s, key), Some(listed_row.clone()), "<Leader>{keys}");
            s.keys("<esc>v").await?;
            s.keys(&open).await?;
            assert_eq!(row(&s, key), None, "<Leader>{keys} in Visual mode");
            s.keys("<esc><esc>").await?;
            assert_eq!(s.app.editor.mode, Mode::Normal);
        }

        // turned off
        s.keys(&format!(":nnoremap {lhs} <lt>Nop<gt><ret>{open}"))
            .await?;
        assert_eq!(row(&s, key), None, "<Leader>{keys} turned off");
        s.keys(&typed(key)).await?;
        assert_eq!(
            (text(&s), s.app.editor.mode, info(&s.app)),
            ("one two\n".to_owned(), Mode::Normal, None),
            "<Leader>{keys} turned off"
        );
        assert_eq!(s.app.editor.pending_keys, "");

        // the user's own
        s.keys(&format!(":nnoremap {lhs} ix<lt>Esc<gt><ret>0{open}"))
            .await?;
        let own = row(&s, key).unwrap_or_else(|| panic!("the user's <Leader>{keys}"));
        assert!(own.contains("ix<Esc>"), "{own:?}");
        assert!(!own.contains(&said), "{own:?}");
        s.keys(&typed(key)).await?;
        assert_eq!(text(&s), "xone two\n", "the user's <Leader>{keys}");
        s.keys(":undo<ret>").await?;

        // taken away
        s.keys(&format!(":nunmap {lhs}<ret>")).await?;
        let found = s.app.editor.mappings.find(
            MapMode::Normal,
            &helix_view::input::parse_macro(&format!(",,{keys}"))?,
            true,
        );
        assert!(
            !matches!(found, mappings::Found::Mapping(mapping) if mapping.lhs.len() == keys.len() + 2),
            "<Leader>{keys} taken away"
        );
        s.keys(&open).await?;
        let label = LEADER_GROUPS
            .iter()
            .find(|(keys, _)| *keys == group)
            .map(|(_, label)| *label);
        match info(&s.app) {
            // the box of the group, without the key
            Some((title, _)) if Some(title.as_str()) == label => {
                assert_eq!(row(&s, key), None, "<Leader>{keys} taken away")
            }
            // the group had this key only: its keys are no mapping now, and
            // a box that is shown is of the keys as vim reads them
            _ => assert_eq!(follows(group, Modes::NORMAL), [key], "<Leader>{keys}"),
        }
        s.keys("<esc><esc>").await?;
        assert_eq!(text(&s), "one two\n");
        assert!(
            matches!(names::find(name, false), Found::Command { command, .. } if command.name == name)
        );
        s.end().await?;
    }
    Ok(())
}

/// The keys of Normal mode alone are no mapping in Visual mode, where the
/// same key can be another command: `s` lists symbols in Normal mode and
/// surrounds the area in Visual mode.
#[test]
fn a_key_of_one_mode_is_no_mapping_in_the_other() {
    let mappings = Mappings::default();
    let lhs = |keys: &str| helix_view::input::parse_macro(&format!("\\{keys}")).unwrap();
    for (keys, modes, name) in LEADER_MENU {
        for (mode, has) in [
            (MapMode::Normal, modes.intersects(Modes::NORMAL)),
            (MapMode::Visual, modes.intersects(Modes::VISUAL)),
        ] {
            let runs = match mappings.find(mode, &lhs(keys), true) {
                mappings::Found::Mapping(mapping) if mapping.lhs.len() == keys.len() + 1 => {
                    Some(mapping.rhs_text.clone())
                }
                _ => None,
            };
            let other = LEADER_MENU
                .iter()
                .find(|(entry, modes, _)| entry == keys && modes.intersects(Modes::of(mode)));
            match (has, other) {
                (true, _) => assert_eq!(runs, Some(format!("<Cmd>{name}<CR>")), "{keys}"),
                (false, Some((_, _, other))) => {
                    assert_eq!(runs, Some(format!("<Cmd>{other}<CR>")), "{keys}")
                }
                (false, None) => assert_eq!(runs, None, "<Leader>{keys} in {mode:?}"),
            }
        }
        // no mode but these two
        for mode in [MapMode::OperatorPending, MapMode::Insert, MapMode::Cmdline] {
            assert_eq!(
                mappings.find(mode, &lhs(keys), true),
                mappings::Found::None,
                "<Leader>{keys} in {mode:?}"
            );
        }
    }
    for keys in ["M", "h", "gm", "wxh", "wt"] {
        assert_eq!(menu_entry(keys).0, Modes::NORMAL, "<Leader>{keys}");
    }
}

// ---------------------------------------------------------------------------
// Longer and shorter mappings of the user
// ---------------------------------------------------------------------------

/// A mapping of the user on more keys than a shipped one: the shipped keys
/// wait for the rest as any mapping does, the box lists the key that goes
/// on, and when the wait is over the shipped command runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_longer_mapping_of_the_user_makes_a_shipped_key_wait() -> anyhow::Result<()> {
    let mut s = session(OTHER_LEADER, "#[c|]#at bee cat\n").await?;
    s.keys(":nnoremap ,,mz ix<lt>Esc<gt><ret>,,m").await?;
    // not run yet: `z` can follow
    assert!(!screen(&s).contains("Ranges"), "{}", screen(&s));
    assert!(row(&s, "z").is_some_and(|row| row.contains("ix<Esc>")));
    s.keys("z").await?;
    assert_eq!(text(&s), "xcat bee cat\n");
    // the wait over, `<Leader>m` is the session
    s.keys("u:set timeout timeoutlen=5<ret>,,m").await?;
    assert!(
        s.wait_for(|app| app.screen().join("\n").contains("Ranges 1/1"))
            .await,
        "{}",
        screen(&s)
    );
    s.keys("<esc>").await?;
    assert_eq!(text(&s), "cat bee cat\n");
    s.end().await
}

/// A mapping of the user on the keys of a group: the group still opens, the
/// box lists its keys, and a key of the group runs its command; when the
/// wait is over with no key the mapping of the user runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_mapping_of_the_user_on_a_group_leaves_the_keys_of_the_group() -> anyhow::Result<()> {
    let mut s = session(OTHER_LEADER, "#[f|]#ooBar baz\n").await?;
    s.keys(":nnoremap ,,u ix<lt>Esc<gt><ret>,,u").await?;
    assert_eq!(text(&s), "fooBar baz\n");
    for key in follows("u", Modes::NORMAL) {
        assert!(row(&s, &key).is_some(), "{key} in:\n{}", screen(&s));
    }
    s.keys("w").await?;
    let (view, doc) = helix_view::current_ref!(s.app.editor);
    assert_eq!(
        doc.selection(view.id)
            .primary()
            .cursor(doc.text().slice(..)),
        3,
        "the next sub-word"
    );
    s.keys("0:set timeout timeoutlen=5<ret>,,u").await?;
    assert!(
        s.wait_for(|app| helix_view::doc!(app.editor).text().to_string() == "xfooBar baz\n")
            .await,
        "{}",
        screen(&s)
    );
    s.keys("u").await?;
    s.end().await
}

/// A mapping of the user on the Leader itself: the menu is still after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_mapping_of_the_user_on_the_leader_leaves_the_menu() -> anyhow::Result<()> {
    let mut s = session(OTHER_LEADER, "#[c|]#at bee cat\n").await?;
    s.keys(":nnoremap ,, ix<lt>Esc<gt><ret>,,").await?;
    // what runs when no key of the menu follows, then the menu
    let rows = listed(&s);
    assert_eq!(rows[0], "Fallback:", "{}", screen(&s));
    assert!(screen(&s).contains("ix<Esc>"), "{}", screen(&s));
    assert_eq!(rows[1..], follows("", Modes::NORMAL));
    s.keys("m").await?;
    assert!(screen(&s).contains("Ranges 1/1"), "{}", screen(&s));
    s.keys("<esc>").await?;
    assert_eq!(text(&s), "cat bee cat\n");
    s.end().await
}

// ---------------------------------------------------------------------------
// No wait, no bare key
// ---------------------------------------------------------------------------

/// No default mapping is the beginning of another in a mode they share, so
/// none waits `timeoutlen` for a key that may follow: each runs with its
/// last key.
#[test]
fn no_default_mapping_waits_for_another() {
    let mappings = Mappings::default();
    for (keys, modes, _) in LEADER_MENU {
        let lhs = helix_view::input::parse_macro(&format!("\\{keys}")).unwrap();
        for mode in [MapMode::Normal, MapMode::Visual] {
            if modes.intersects(Modes::of(mode)) {
                assert!(
                    matches!(
                        mappings.find(mode, &lhs, false),
                        mappings::Found::Mapping(_)
                    ),
                    "<Leader>{keys} waits in {mode:?}"
                );
            }
        }
        // every key of the menu is after the Leader: none is a bare key
        assert!(mappings
            .maps(*modes)
            .all(|mapping| mapping.lhs.len() >= 2 && mapping.lhs_text.starts_with("<Leader>")));
    }
}

/// With the timing the editor starts with, a shipped key typed in one burst
/// with what follows it has run before the next key: nothing waits, nothing
/// is swallowed.
#[tokio::test(flavor = "multi_thread")]
async fn a_shipped_key_in_a_burst_runs_before_the_next_key() -> anyhow::Result<()> {
    let mut s = session("", "#[c|]#at bee cat\n").await?;
    assert!(s.app.editor.options.timeout);
    assert_eq!(s.app.editor.options.timeoutlen, 1000);
    // the session, a pattern, a replacement, and Vim keys after it
    s.keys("\\mmcat<ret>rZ<ret>A!<esc>").await?;
    assert_eq!(text(&s), "Z bee Z!\n");
    // a sub-word motion and an Operator-free edit after it
    s.keys("ccfooBar<esc>0\\uwix<esc>").await?;
    assert_eq!(text(&s), "fooxBar\n");
    s.keys("u\\+").await?;
    assert_eq!(s.app.editor.pending_keys, "");
    s.end().await
}

// ---------------------------------------------------------------------------
// The shell
// ---------------------------------------------------------------------------

/// Every flag `vx --help` names is completed by each of the five shells, as
/// the completions of the pinned editor did for its own (`--tutor` among
/// them).
#[test]
fn the_shell_completions_name_every_flag_of_the_help() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let main = std::fs::read_to_string(format!("{root}/helix-term/src/main.rs")).unwrap();
    let help = main
        .split("FLAGS:")
        .nth(1)
        .and_then(|rest| rest.split("\",").next())
        .expect("the help of main.rs");
    let flags: Vec<&str> = help
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| word.starts_with("--") && word.len() > 2)
        .collect();
    for flag in [
        "--tutor",
        "--tutor-ko",
        "--help",
        "--health",
        "--log",
        "--vsplit",
    ] {
        assert!(flags.contains(&flag), "{flag} is not in {flags:?}");
    }
    for shell in ["bash", "elv", "fish", "nu", "zsh"] {
        let completion =
            std::fs::read_to_string(format!("{root}/contrib/completion/vx.{shell}")).unwrap();
        for flag in &flags {
            // the pinned completions of bash and elvish have no
            // `--working-dir` either
            if *flag == "--working-dir" && ["bash", "elv"].contains(&shell) {
                continue;
            }
            // Match a complete option: --tutor-ko must not count as --tutor.
            let found = match shell {
                "bash" => completion.split([' ', '"']).any(|word| word == *flag),
                "elv" => completion.contains(&format!("$candidate \"{flag}\"")),
                "fish" => completion.contains(&format!("-l {} ", &flag[2..])),
                "nu" => completion
                    .lines()
                    .any(|line| line.trim_start().split([',', '(', ':']).next() == Some(*flag)),
                "zsh" => completion.contains(&format!("\"{flag}[")),
                _ => unreachable!(),
            };
            assert!(found, "vx.{shell} does not complete {flag}");
        }
    }
}
