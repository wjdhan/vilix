//! The generator of the pages of the book that are written from the tables
//! of the application: the files under `book/src/generated/`.
//!
//! `cargo xtask docgen` writes them. The keymap page comes from the
//! Conformance matrix, the command page from the Ex command table, the
//! option table from the option list and the Leader menu from the mappings
//! the editor starts with: the sources of the `:help` reference
//! ([`crate::helpgen`]). The matrix check fails while one of them is not
//! what the generator would write.
//!
//! The tests here also read the configuration chapter of the book: every
//! `config.toml` example of it loads, and it quotes the load error of a
//! `[keys]` section as the editor gives it.

use crate::helpers;
use crate::helpgen::{self, Entry, Tables};
use crate::path;
use crate::DynError;

use helix_term::health::TsFeature;

use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Directory of the generated pages, under the repository root.
const GEN_DIR: &str = "book/src/generated";

pub const KEYMAP_MD_OUTPUT: &str = "keymap.md";
pub const TYPABLE_COMMANDS_MD_OUTPUT: &str = "typable-cmd.md";
pub const OPTIONS_MD_OUTPUT: &str = "options.md";
pub const LEADER_MENU_MD_OUTPUT: &str = "leader-menu.md";
pub const LANG_SUPPORT_MD_OUTPUT: &str = "lang-support.md";

/// A mapping of the Leader menu, as the book shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderRow {
    /// The keys typed after `<Leader>`.
    pub keys: String,
    /// The modes the mapping is defined in, by their names.
    pub modes: Vec<&'static str>,
    /// The Ex command the keys run.
    pub command: String,
}

/// What the pages are written from, besides the matrix.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// The option list and the Ex command table.
    pub tables: Tables,
    pub leader: Vec<LeaderRow>,
}

/// The tables of the application the pages are written from.
pub fn sources() -> Sources {
    use helix_view::mappings::{MapMode, LEADER_MENU};
    const NAMES: [(MapMode, &str); 5] = [
        (MapMode::Normal, "Normal"),
        (MapMode::Visual, "Visual"),
        (MapMode::OperatorPending, "Operator-pending"),
        (MapMode::Insert, "Insert"),
        (MapMode::Cmdline, "Command-line"),
    ];
    let leader = LEADER_MENU
        .iter()
        .map(|(keys, modes, command)| LeaderRow {
            keys: keys.to_string(),
            modes: NAMES
                .iter()
                .filter(|(mode, _)| modes.contains(*mode))
                .map(|(_, name)| *name)
                .collect(),
            command: command.to_string(),
        })
        .collect();
    Sources {
        tables: helpgen::tables(),
        leader,
    }
}

/// The modes of the matrix in the order of the keymap page, each with its
/// heading.
const MODES: &[(&str, &str)] = &[
    ("normal", "Normal mode"),
    ("operator-pending", "Operator-pending mode"),
    ("visual", "Visual mode"),
    ("insert", "Insert mode"),
    (
        "insert-completion",
        "Insert mode, with the popup menu shown",
    ),
    ("cmdline", "Command-line editing"),
    ("cmdline-wildmenu", "Command-line, with the wildmenu shown"),
];

fn md_table_heading(cols: &[&str]) -> String {
    let mut header = String::new();
    header += &md_table_row(cols);
    header += &md_table_row(&vec!["---"; cols.len()]);
    header
}

fn md_table_row<S: AsRef<str>>(cols: &[S]) -> String {
    let cols: Vec<&str> = cols.iter().map(AsRef::as_ref).collect();
    format!("| {} |\n", cols.join(" | "))
}

/// `text` as a code span of a table cell. The fence is longer than any run
/// of backticks in `text`, and a `|` is escaped so that it ends no column.
fn md_mono(text: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{}{pad}{fence}", text.replace('|', "\\|"))
}

/// `text` with every character escaped that Markdown or HTML would read
/// as markup.
fn md_escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '&' | '{' | '}'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `text` as the plain text of a table cell: on one line, and nothing in it
/// is markup.
fn md_text(text: &str) -> String {
    md_escaped(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The reason of an Excluded entry as a table cell. A reason is prose that
/// names keys between backticks: those stay code spans, and nothing else in
/// it is markup.
fn md_reason(reason: &str) -> String {
    let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let pieces: Vec<&str> = reason.split('`').collect();
    // a backtick with no partner is a key, not the fence of a code span
    if pieces.len().is_multiple_of(2)
        || pieces.iter().skip(1).step_by(2).any(|code| code.is_empty())
    {
        return md_escaped(&reason);
    }
    pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| {
            if index % 2 == 0 {
                md_escaped(piece)
            } else {
                md_mono(piece)
            }
        })
        .collect()
}

/// The text of an Ex command as a table cell. It is written as Markdown, so
/// its code spans stay; a `|` would end the column, and a `<` outside a
/// code span would begin an HTML tag.
fn md_doc(doc: &str) -> String {
    let mut out = String::new();
    for (index, piece) in doc.trim().split('`').enumerate() {
        if index > 0 {
            out.push('`');
        }
        if index % 2 == 0 {
            out.push_str(&piece.replace('<', "\\<"));
        } else {
            out.push_str(piece);
        }
    }
    out.replace('|', "\\|").replace('\n', "<br>")
}

/// The keymap page: every entry of the matrix by mode and family, with what
/// it does and whether it is Supported or Excluded.
fn keymap(entries: &[Entry]) -> String {
    let supported = entries
        .iter()
        .filter(|entry| entry.status == "supported")
        .count();
    let mut md = format!(
        "{} key bindings: {supported} Supported, {} Excluded.\n",
        entries.len(),
        entries.len() - supported
    );
    for (mode, title) in MODES {
        let mut family = "";
        for entry in entries.iter().filter(|entry| entry.mode == *mode) {
            if family.is_empty() {
                md.push_str(&format!("\n## {title}\n"));
            }
            if entry.family != family {
                family = &entry.family;
                md.push_str(&format!("\n### {title}: {family}\n\n"));
                md.push_str(&md_table_heading(&[
                    "Keys",
                    "Description",
                    "Status",
                    "`:help`",
                ]));
            }
            let status = if entry.status == "supported" {
                "Supported".to_string()
            } else {
                format!("Excluded: {}", md_reason(&entry.reason))
            };
            let tag = if entry.tag.is_empty() {
                String::new()
            } else {
                md_mono(&entry.tag)
            };
            md.push_str(&md_table_row(&[
                md_mono(&entry.keys),
                md_text(&entry.description),
                status,
                tag,
            ]));
        }
    }
    md
}

/// The command page: every command of the Ex command table with its
/// shorter names.
fn typable_commands(tables: &Tables) -> String {
    let mut md = md_table_heading(&["Name", "Description"]);
    for command in &tables.commands {
        let names = std::iter::once(&command.name)
            .chain(&command.aliases)
            .map(|name| md_mono(&format!(":{name}")))
            .collect::<Vec<_>>()
            .join(", ");
        md.push_str(&md_table_row(&[names, md_doc(&command.doc)]));
    }
    md
}

/// The table of the options of the `:set` list, with their defaults as
/// `config.toml` writes them.
fn options(tables: &Tables) -> String {
    let mut md = md_table_heading(&["Option", "Short", "Type", "Scope", "Default"]);
    for option in &tables.options {
        let short = if option.short.is_empty() {
            String::new()
        } else {
            md_mono(&option.short)
        };
        let default = match (option.kind, option.default.as_str()) {
            ("boolean", "on") => "true",
            ("boolean", "off") => "false",
            (_, default) => default,
        };
        md.push_str(&md_table_row(&[
            md_mono(&option.name),
            short,
            option.kind.to_string(),
            option.scope.to_string(),
            md_mono(default),
        ]));
    }
    md
}

/// The table of the Leader menu: each mapping with its modes, the Ex
/// command it runs and the first line of what that command says it does.
fn leader_menu(sources: &Sources) -> Result<String, Vec<String>> {
    let mut md = md_table_heading(&["Keys", "Modes", "Ex command", "Description"]);
    let mut problems = Vec::new();
    for row in &sources.leader {
        let command =
            sources.tables.commands.iter().find(|command| {
                command.name == row.command || command.aliases.contains(&row.command)
            });
        let Some(command) = command else {
            problems.push(format!(
                "the Leader menu runs `:{}` on `<Leader>{}`, which is no command of the Ex \
                 command table",
                row.command, row.keys
            ));
            continue;
        };
        md.push_str(&md_table_row(&[
            md_mono(&format!("<Leader>{}", row.keys)),
            row.modes.join(", "),
            md_mono(&format!(":{}", row.command)),
            md_doc(command.doc.lines().next().unwrap_or_default()),
        ]));
    }
    if problems.is_empty() {
        Ok(md)
    } else {
        Err(problems)
    }
}

/// The pages written from the matrix and the tables: the name of each file
/// and its text. Fails where the `:help` reference fails: on an entry that
/// is neither Supported nor Excluded with a reason, or of no known mode.
pub fn pages(
    entries: &[Entry],
    sources: &Sources,
) -> Result<Vec<(&'static str, String)>, Vec<String>> {
    // the rules of the reference are the rules of the book
    let mut problems = Vec::new();
    for entry in entries {
        let at = format!("{}.toml: {} `{}`", entry.family, entry.mode, entry.keys);
        match entry.status.as_str() {
            "supported" => {}
            "excluded" if !entry.reason.trim().is_empty() => {}
            "excluded" => problems.push(format!("{at}: Excluded without a reason")),
            other => problems.push(format!(
                "{at}: the keymap page states Supported or Excluded, not `{other}`"
            )),
        }
        if !MODES.iter().any(|(mode, _)| *mode == entry.mode) {
            problems.push(format!("{at}: unknown mode `{}`", entry.mode));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(vec![
        (KEYMAP_MD_OUTPUT, keymap(entries)),
        (
            TYPABLE_COMMANDS_MD_OUTPUT,
            typable_commands(&sources.tables),
        ),
        (OPTIONS_MD_OUTPUT, options(&sources.tables)),
        (LEADER_MENU_MD_OUTPUT, leader_menu(sources)?),
    ])
}

/// Why the committed pages of the repository of the conformance directory
/// `root` are not what the generator would write: nothing when they are up
/// to date.
pub fn out_of_date(root: &Path, sources: &Sources) -> Vec<String> {
    let repo = root.parent().unwrap_or(root);
    let pages = match helpgen::entries(root).and_then(|entries| pages(&entries, sources)) {
        Ok(pages) => pages,
        Err(problems) => return problems,
    };
    let mut problems = Vec::new();
    for (name, text) in &pages {
        let path = Path::new(GEN_DIR).join(name);
        match fs::read_to_string(repo.join(&path)) {
            Ok(committed) if committed == *text => {}
            Ok(_) => problems.push(format!(
                "{}: out of date with the matrix, the option list, the Ex command table or \
                 the Leader menu: run `cargo xtask docgen`",
                path.display()
            )),
            Err(err) => problems.push(format!(
                "{}: {err}: run `cargo xtask docgen`",
                path.display()
            )),
        }
    }
    problems
}

/// Writes the pages of the repository of the conformance directory `root`.
pub fn write_pages(root: &Path, sources: &Sources) -> Result<(), Vec<String>> {
    let repo = root.parent().unwrap_or(root);
    let pages = pages(&helpgen::entries(root)?, sources)?;
    let dir = repo.join(GEN_DIR);
    fs::create_dir_all(&dir).map_err(|err| vec![format!("{}: {err}", dir.display())])?;
    for (name, text) in pages {
        let path = dir.join(name);
        fs::write(&path, text).map_err(|err| vec![format!("{}: {err}", path.display())])?;
    }
    Ok(())
}

pub fn lang_features() -> Result<String, DynError> {
    let mut md = String::new();
    let ts_features = TsFeature::all();

    let mut cols = vec!["Language"];
    cols.extend(ts_features.iter().map(|t| t.long_title()));
    cols.push("Default language servers");

    md.push_str(&md_table_heading(&cols));
    let config = helix_core::config::default_lang_config();

    let mut langs = config
        .language
        .iter()
        .map(|l| l.language_id.clone())
        .collect::<Vec<_>>();
    langs.sort_unstable();

    let mut ts_features_to_langs = Vec::new();
    for &feat in ts_features {
        ts_features_to_langs.push((feat, helpers::ts_lang_support(feat)));
    }

    let mut row = Vec::new();
    for lang in langs {
        let lc = config
            .language
            .iter()
            .find(|l| l.language_id == lang)
            .unwrap(); // lang comes from config
        row.push(lc.language_id.clone());

        for (_feat, support_list) in &ts_features_to_langs {
            row.push(
                if support_list.contains(&lang) {
                    "✓"
                } else {
                    ""
                }
                .to_owned(),
            );
        }
        let mut seen_commands = HashSet::new();
        let mut commands = String::new();
        for ls_config in lc
            .language_servers
            .iter()
            .filter_map(|ls| config.language_server.get(&ls.name))
        {
            let command = &ls_config.command;
            if !seen_commands.insert(command) {
                continue;
            }

            if !commands.is_empty() {
                commands.push_str(", ");
            }

            commands.push_str(&md_mono(command));
        }
        row.push(commands);

        md.push_str(&md_table_row(&row));
        row.clear();
    }

    Ok(md)
}

pub fn write(filename: &str, data: &str) {
    let error = format!("Could not write to {}", filename);
    let path = path::book_gen().join(filename);
    fs::write(path, data).expect(&error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helpgen::{CommandRow, OptionRow};
    use tempfile::TempDir;

    /// A repository with a matrix of one family file, `motions.toml`.
    struct Fixture {
        dir: TempDir,
    }

    impl Fixture {
        fn new(family: &str) -> Self {
            let fixture = Self {
                dir: TempDir::new().unwrap(),
            };
            fixture.write("conformance/matrix/motions.toml", family);
            fixture
        }

        fn root(&self) -> std::path::PathBuf {
            self.dir.path().join("conformance")
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn page(&self, name: &str) -> String {
            fs::read_to_string(self.dir.path().join(GEN_DIR).join(name)).unwrap()
        }
    }

    fn entry(mode: &str, keys: &str, tag: &str, description: &str, rest: &str) -> String {
        format!(
            "[[entry]]\nmode = '{mode}'\nkeys = '{keys}'\ntag = '{tag}'\n\
             description = '{description}'\nticket = 7\n{rest}\n"
        )
    }

    fn family() -> String {
        [
            entry(
                "insert",
                "CTRL-R {register}",
                "i_CTRL-R",
                "insert the contents of a register",
                "status = 'excluded'\nreason = 'Select mode (`gh`, `<C-g>`) is *out* of scope'",
            ),
            entry(
                "normal",
                "dw",
                "dw",
                "delete a word",
                "status = 'supported'\nhand_written = true",
            ),
            entry(
                "normal",
                "`<",
                "`<",
                "same as <Esc>, see |v_o| and *that*",
                "status = 'supported'\ncases = ['a.toml']",
            ),
            entry(
                "normal",
                "|",
                "",
                "cursor to column N",
                "status = 'supported'\ncases = ['a.toml']",
            ),
        ]
        .concat()
    }

    fn two_sources() -> Sources {
        Sources {
            tables: Tables {
                options: vec![
                    OptionRow {
                        name: "scrolloff".into(),
                        short: "so".into(),
                        kind: "number",
                        default: "0".into(),
                        scope: "global or local to window",
                    },
                    OptionRow {
                        name: "magic".into(),
                        short: String::new(),
                        kind: "boolean",
                        default: "on".into(),
                        scope: "global",
                    },
                    OptionRow {
                        name: "whichwrap".into(),
                        short: "ww".into(),
                        kind: "string",
                        default: "\"b,s\"".into(),
                        scope: "global",
                    },
                ],
                commands: vec![
                    CommandRow {
                        name: "substitute".into(),
                        aliases: vec!["s".into()],
                        doc: "Replace a match, as `:s|a|b|`.\nSecond line.".into(),
                    },
                    CommandRow {
                        name: "file-picker".into(),
                        aliases: Vec::new(),
                        doc: "Open the <file> picker with `<CR>`.\nIn the workspace.".into(),
                    },
                ],
            },
            leader: vec![LeaderRow {
                keys: "f".into(),
                modes: vec!["Normal", "Visual"],
                command: "file-picker".into(),
            }],
        }
    }

    #[test]
    fn the_keymap_page_lists_every_entry_by_mode_and_family_with_its_status() {
        let fixture = Fixture::new(&family());
        write_pages(&fixture.root(), &two_sources()).unwrap();
        assert_eq!(
            fixture.page("keymap.md"),
            "4 key bindings: 3 Supported, 1 Excluded.\n\
             \n\
             ## Normal mode\n\
             \n\
             ### Normal mode: motions\n\
             \n\
             | Keys | Description | Status | `:help` |\n\
             | --- | --- | --- | --- |\n\
             | `dw` | delete a word | Supported | `dw` |\n\
             | `` `< `` | same as \\<Esc\\>, see \\|v\\_o\\| and \\*that\\* | Supported | `` `< `` |\n\
             | `\\|` | cursor to column N | Supported |  |\n\
             \n\
             ## Insert mode\n\
             \n\
             ### Insert mode: motions\n\
             \n\
             | Keys | Description | Status | `:help` |\n\
             | --- | --- | --- | --- |\n\
             | `CTRL-R {register}` | insert the contents of a register | Excluded: Select mode (`gh`, `<C-g>`) is \\*out\\* of scope | `i_CTRL-R` |\n"
        );
    }

    #[test]
    fn the_command_page_lists_every_ex_command_with_its_shorter_names() {
        let fixture = Fixture::new(&family());
        write_pages(&fixture.root(), &two_sources()).unwrap();
        assert_eq!(
            fixture.page("typable-cmd.md"),
            "| Name | Description |\n\
             | --- | --- |\n\
             | `:substitute`, `:s` | Replace a match, as `:s\\|a\\|b\\|`.<br>Second line. |\n\
             | `:file-picker` | Open the \\<file> picker with `<CR>`.<br>In the workspace. |\n"
        );
    }

    #[test]
    fn the_option_table_gives_each_default_as_the_configuration_file_writes_it() {
        let fixture = Fixture::new(&family());
        write_pages(&fixture.root(), &two_sources()).unwrap();
        assert_eq!(
            fixture.page("options.md"),
            "| Option | Short | Type | Scope | Default |\n\
             | --- | --- | --- | --- | --- |\n\
             | `scrolloff` | `so` | number | global or local to window | `0` |\n\
             | `magic` |  | boolean | global | `true` |\n\
             | `whichwrap` | `ww` | string | global | `\"b,s\"` |\n"
        );
    }

    #[test]
    fn the_leader_menu_table_gives_each_mapping_its_modes_and_its_ex_command() {
        let fixture = Fixture::new(&family());
        write_pages(&fixture.root(), &two_sources()).unwrap();
        assert_eq!(
            fixture.page("leader-menu.md"),
            "| Keys | Modes | Ex command | Description |\n\
             | --- | --- | --- | --- |\n\
             | `<Leader>f` | Normal, Visual | `:file-picker` | Open the \\<file> picker with `<CR>`. |\n"
        );

        // a mapping of the menu runs a command of the table
        let mut sources = two_sources();
        sources.leader[0].command = "no-such-command".into();
        assert_eq!(
            write_pages(&fixture.root(), &sources),
            Err(vec![
                "the Leader menu runs `:no-such-command` on `<Leader>f`, which is no command \
                 of the Ex command table"
                    .to_string()
            ])
        );
    }

    #[test]
    fn nothing_is_written_while_an_entry_is_neither_supported_nor_excluded() {
        let problem = "motions.toml: normal `h`: the keymap page states Supported or Excluded, \
                       not `pending`";
        let fixture = Fixture::new(&entry("normal", "h", "h", "left", "status = 'pending'"));
        assert_eq!(
            write_pages(&fixture.root(), &two_sources()),
            Err(vec![problem.to_string()])
        );
        assert!(!fixture.dir.path().join(GEN_DIR).exists());
        assert_eq!(
            out_of_date(&fixture.root(), &two_sources()),
            [problem.to_string()]
        );
    }

    #[test]
    fn the_pages_are_out_of_date_when_the_matrix_or_a_table_changes() {
        let fixture = Fixture::new(&family());
        let sources = two_sources();
        // no page yet
        let missing = out_of_date(&fixture.root(), &sources);
        assert_eq!(missing.len(), 4, "{missing:#?}");
        assert!(missing[0].starts_with("book/src/generated/keymap.md: "));
        assert!(missing[0].ends_with(": run `cargo xtask docgen`"));

        write_pages(&fixture.root(), &sources).unwrap();
        assert_eq!(out_of_date(&fixture.root(), &sources), Vec::<String>::new());

        let stale = |page: &str| {
            vec![format!(
                "book/src/generated/{page}: out of date with the matrix, the option list, the \
                 Ex command table or the Leader menu: run `cargo xtask docgen`"
            )]
        };
        // the option list
        let mut changed = sources.clone();
        changed.tables.options[0].default = "5".into();
        assert_eq!(out_of_date(&fixture.root(), &changed), stale("options.md"));
        // the Ex command table
        let mut changed = sources.clone();
        changed.tables.commands.push(CommandRow {
            name: "global".into(),
            aliases: vec!["g".into()],
            doc: "Run a command.".into(),
        });
        assert_eq!(
            out_of_date(&fixture.root(), &changed),
            stale("typable-cmd.md")
        );
        // the Leader menu
        let mut changed = sources.clone();
        changed.leader[0].keys = "F".into();
        assert_eq!(
            out_of_date(&fixture.root(), &changed),
            stale("leader-menu.md")
        );
        // the matrix
        fixture.write(
            "conformance/matrix/motions.toml",
            &family().replace("Select mode", "Another mode"),
        );
        assert_eq!(out_of_date(&fixture.root(), &sources), stale("keymap.md"));
    }

    #[test]
    fn the_committed_pages_are_up_to_date() {
        let problems = out_of_date(&path::conformance(), &sources());
        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// The pages of the configuration chapter that show `config.toml`.
    const CONFIGURATION_PAGES: [&str; 3] = ["configuration.md", "mappings.md", "editor.md"];

    fn book_page(name: &str) -> String {
        fs::read_to_string(path::project_root().join("book/src").join(name)).unwrap()
    }

    fn load(config: &str) -> Result<helix_term::config::Config, String> {
        use helix_term::config::{Config, ConfigLoadError};
        Config::load(Ok(&config.to_string()), Err(ConfigLoadError::default()))
            .map_err(|error| error.to_string())
    }

    #[test]
    fn every_configuration_example_of_the_book_loads() {
        let mut examples = 0;
        for name in CONFIGURATION_PAGES {
            let page = book_page(name);
            // every second piece between the fences is an example
            for example in page.split("\n```").skip(1).step_by(2) {
                let Some(config) = example.strip_prefix("toml\n") else {
                    continue;
                };
                // an example of `languages.toml`
                if config.contains("[[language]]") {
                    continue;
                }
                examples += 1;
                if let Err(error) = load(config) {
                    panic!("{name}: an example does not load: {error}\n{config}");
                }
            }
        }
        assert!(examples >= 10, "{examples} examples found");
    }

    #[test]
    fn the_book_quotes_the_load_error_of_a_keys_section() {
        let error = load("[keys.normal]\ny = \"move_line_down\"\n").unwrap_err();
        let message = error.trim();
        assert!(
            message.contains("`[keys]` is no longer a section"),
            "{message}"
        );
        let page = book_page("mappings.md");
        assert!(
            page.contains(message),
            "mappings.md does not quote the error of a `[keys]` section:\n{message}"
        );
    }
}
