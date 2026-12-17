//! The generator of the `:help` reference: the pages under `runtime/doc/`.
//!
//! `cargo xtask helpgen` writes them from the Conformance matrix, the option
//! list and the Ex command table. The binary shows the committed pages, and
//! the matrix check fails while they are not what the generator would write.

use std::{collections::BTreeSet, path::Path};

use toml::{Table, Value};

/// Directory of the pages, under the repository root.
const DOC_DIR: &str = "runtime/doc";
/// The width of a line of a page.
const WIDTH: usize = 78;
/// The indent of what is said about a key, an option or a command.
const INDENT: &str = "        ";

/// A matrix entry, as the reference shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The family file without its extension.
    pub family: String,
    pub mode: String,
    pub keys: String,
    pub tag: String,
    pub description: String,
    pub status: String,
    pub reason: String,
}

/// An option of the `:set` list, as the reference shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionRow {
    pub name: String,
    /// The short name; empty when the option has none.
    pub short: String,
    /// `boolean`, `number` or `string`.
    pub kind: &'static str,
    pub default: String,
    pub scope: &'static str,
}

/// An Ex command, as the reference shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRow {
    pub name: String,
    pub aliases: Vec<String>,
    pub doc: String,
}

/// The tables of the binary that the reference lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tables {
    pub options: Vec<OptionRow>,
    pub commands: Vec<CommandRow>,
}

/// The option list and the Ex command table of the application.
pub fn tables() -> Tables {
    use helix_view::options::{Options, Scope, Value as Held, DEFS};
    let defaults = Options::default();
    let options = DEFS
        .iter()
        .map(|def| {
            let (kind, default) = match defaults.get(def.opt) {
                Held::Bool(value) => ("boolean", if value { "on" } else { "off" }.to_string()),
                Held::Number(value) => ("number", value.to_string()),
                Held::String(value) => ("string", format!("\"{value}\"")),
            };
            OptionRow {
                name: def.name.into(),
                short: def.short.into(),
                kind,
                default,
                scope: match def.scope {
                    Scope::Global => "global",
                    Scope::Buffer => "local to buffer",
                    Scope::Window => "local to window",
                    Scope::GlobalBuffer => "global or local to buffer",
                    Scope::GlobalWindow => "global or local to window",
                },
            }
        })
        .collect();
    let commands = helix_term::commands::TYPABLE_COMMAND_LIST
        .iter()
        .map(|command| {
            // the names the command table gives it, then vim's: the whole
            // name and the shortest abbreviation the Ex line takes
            let vim = helix_term::vim::ex::names::NAMES
                .iter()
                .filter(|name| name.runs == Some(command.name))
                .flat_map(|name| [name.full, name.short]);
            let mut aliases: Vec<String> = Vec::new();
            for alias in command.aliases.iter().copied().chain(vim) {
                if alias != command.name && !aliases.iter().any(|known| known == alias) {
                    aliases.push(alias.to_string());
                }
            }
            CommandRow {
                name: command.name.into(),
                aliases,
                doc: command.doc.into(),
            }
        })
        .collect();
    Tables { options, commands }
}

/// The entries of the matrix in the conformance directory `root`, by family
/// file and in the order of each file.
pub fn entries(root: &Path) -> Result<Vec<Entry>, Vec<String>> {
    let matrix = root.join("matrix");
    let mut files: Vec<_> = std::fs::read_dir(&matrix)
        .map_err(|err| vec![format!("{}: {err}", matrix.display())])?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    files.sort();
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let family = name.strip_suffix(".toml").unwrap_or(&name).to_string();
        let table = std::fs::read_to_string(&path)
            .map_err(|err| err.to_string())
            .and_then(|text| text.parse::<Table>().map_err(|err| err.to_string()));
        let table = match table {
            Ok(table) => table,
            Err(err) => {
                problems.push(format!("{name}: {err}"));
                continue;
            }
        };
        let Some(Value::Array(list)) = table.get("entry") else {
            continue;
        };
        for entry in list.iter().filter_map(Value::as_table) {
            let text = |key: &str| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            entries.push(Entry {
                family: family.clone(),
                mode: text("mode"),
                keys: text("keys"),
                tag: text("tag"),
                description: text("description"),
                status: text("status"),
                reason: text("reason"),
            });
        }
    }
    if problems.is_empty() {
        Ok(entries)
    } else {
        Err(problems)
    }
}

/// The modes in the order of the key page, each with its heading and tag.
const MODES: &[(&str, &str, &str)] = &[
    ("insert", "Insert mode", "insert-index"),
    (
        "insert-completion",
        "Insert mode, with the popup menu shown",
        "insert-completion-index",
    ),
    ("normal", "Normal mode", "normal-index"),
    (
        "operator-pending",
        "Operator-pending mode",
        "operator-pending-index",
    ),
    ("visual", "Visual mode", "visual-index"),
    ("cmdline", "Command-line editing", "cmdline-index"),
    (
        "cmdline-wildmenu",
        "Command-line, with the wildmenu shown",
        "cmdline-wildmenu-index",
    ),
];

/// A page that is being written, and the tags of all pages so far.
struct Page<'a> {
    text: String,
    tags: &'a mut BTreeSet<String>,
    /// The tags of this page, in its order.
    placed: Vec<String>,
}

impl Page<'_> {
    /// A line of `left` with `tags` at its right end. A tag an earlier line
    /// has is left out: `:help` goes to the first one.
    fn heading(&mut self, left: &str, tags: &[&str]) {
        let mut stars = Vec::new();
        for tag in tags {
            if !tag.is_empty() && self.tags.insert(tag.to_string()) {
                self.placed.push(tag.to_string());
                stars.push(format!("*{tag}*"));
            }
        }
        let stars = stars.join(" ");
        if stars.is_empty() {
            self.line(left);
            return;
        }
        let (used, tags_width) = (left.chars().count(), stars.chars().count());
        if used + 2 + tags_width > WIDTH {
            // the tags have a line of their own, above
            self.line(&format!("{stars:>WIDTH$}"));
            self.line(left);
        } else {
            let gap = WIDTH - used - tags_width;
            self.line(&format!("{left}{}{stars}", " ".repeat(gap)));
        }
    }

    fn line(&mut self, text: &str) {
        self.text.push_str(text.trim_end());
        self.text.push('\n');
    }

    /// `text` in lines of the width of the page, indented.
    fn paragraph(&mut self, text: &str) {
        for source in text.lines() {
            let mut line = String::new();
            for word in source.split_whitespace() {
                if !line.is_empty() && INDENT.len() + line.len() + 1 + word.len() > WIDTH {
                    self.line(&format!("{INDENT}{line}"));
                    line.clear();
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            self.line(&format!("{INDENT}{line}"));
        }
    }

    /// A line of a table: indented, its columns as they are written.
    fn row(&mut self, text: &str) {
        self.line(&format!("{INDENT}{text}"));
    }

    fn section(&mut self, title: &str, tag: &str) {
        self.line("");
        self.line(&"=".repeat(WIDTH));
        self.heading(title, &[tag]);
        self.line("");
    }
}

/// The pages of the reference: the name of each file and its text, in the
/// order of the help buffer. Fails on an entry that is neither Supported nor
/// Excluded, and when the binary would not find a tag where it was written.
pub fn pages(entries: &[Entry], tables: &Tables) -> Result<Vec<(String, String)>, Vec<String>> {
    let mut problems = Vec::new();
    for entry in entries {
        let at = format!("{}.toml: {} `{}`", entry.family, entry.mode, entry.keys);
        match entry.status.as_str() {
            "supported" => {}
            "excluded" if !entry.reason.trim().is_empty() => {}
            "excluded" => problems.push(format!("{at}: Excluded without a reason")),
            other => problems.push(format!(
                "{at}: the reference states Supported or Excluded, not `{other}`"
            )),
        }
        if !MODES.iter().any(|(mode, ..)| *mode == entry.mode) {
            problems.push(format!("{at}: unknown mode `{}`", entry.mode));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let mut tags = BTreeSet::new();
    let mut written = Vec::new();
    let mut page = |name: &str, write: &dyn Fn(&mut Page)| {
        let mut page = Page {
            text: String::new(),
            tags: &mut tags,
            placed: Vec::new(),
        };
        write(&mut page);
        written.push((name.to_string(), page.text, page.placed));
    };

    page("help.txt", &|page| {
        page.heading("vilix reference", &["help.txt", "help"]);
        page.line("");
        page.paragraph(
            "vilix is a modal editor with the keys of Neovim 0.11 as `nvim --clean` has them. \
             This is its own reference. The help files of vim are not part of it.",
        );
        page.line("");
        page.paragraph(
            "It is written from the Conformance matrix, the list that says of every key \
             binding of Neovim's `:help index` and `:help default-mappings` whether vilix has \
             it. A key is either",
        );
        page.line("");
        page.row("Supported   it does what it does in Neovim, and tests pin that");
        page.row("Excluded    vilix leaves it out, for the reason given with it");
        page.line("");
        page.heading("The pages", &["help-pages"]);
        page.line("");
        page.row("|index.txt|     every key, by mode");
        page.row("|options.txt|   the options `:set` knows, with their defaults");
        page.row("|commands.txt|  the Ex commands");
        page.line("");
        page.heading("Moving around", &["help-keys"]);
        page.line("");
        page.paragraph(
            "A word between bars is a link, and a word between stars at the end of a line is \
             the tag a link goes to.",
        );
        page.line("");
        page.row("CTRL-]          go to the tag under the cursor");
        page.row("CTRL-T          go back");
        page.row(":help {topic}   go to the tag {topic}");
        page.row(":q              close the help window");
        page.row(":helpclose      close it from another window");
        page.line("");
        page.heading("How a topic is written", &["help-topics"]);
        page.line("");
        page.row("a Normal mode key          :help dw          :help CTRL-W_s");
        page.row("an Insert mode key         :help i_CTRL-R");
        page.row("a Visual mode key          :help v_o");
        page.row("a Command-line key         :help c_CTRL-R");
        page.row("an option                  :help 'scrolloff'");
        page.row("an Ex command              :help :s");
        page.line("");
        page.paragraph(
            "A topic is the whole name of a tag. For an option the quotes may be left off, \
             and for an Ex command the colon.",
        );
    });

    page("index.txt", &|page| {
        page.section("Keys", "index.txt");
        page.paragraph(
            "Every key of the Conformance matrix: the key, what it does, and whether it is \
             Supported or Excluded.",
        );
        page.line("");
        for (_, title, tag) in MODES {
            page.row(&format!("{:<28}{title}", format!("|{tag}|")));
        }
        for (mode, title, tag) in MODES {
            page.section(title, tag);
            let mut family = "";
            for entry in entries.iter().filter(|entry| entry.mode == *mode) {
                if entry.family != family {
                    family = &entry.family;
                    page.line(&format!("{title}: {family}"));
                    page.line("");
                }
                page.heading(&entry.keys, &[&entry.tag]);
                page.paragraph(&entry.description);
                if entry.status == "supported" {
                    page.paragraph("Supported");
                } else {
                    page.paragraph(&format!("Excluded: {}", entry.reason.trim()));
                }
                page.line("");
            }
        }
    });

    page("options.txt", &|page| {
        page.section("Options", "options.txt");
        page.paragraph(
            "The options `:set`, `:setlocal` and `:setglobal` know, with their defaults. Any \
             other name is `E518: Unknown option`.",
        );
        page.line("");
        for option in &tables.options {
            let name = format!("'{}'", option.name);
            let short = format!("'{}'", option.short);
            let mut left = name.clone();
            let mut tags = vec![name.as_str()];
            if !option.short.is_empty() {
                left = format!("{name} {short}");
                tags.push(&short);
            }
            page.heading(&left, &tags);
            page.paragraph(&format!("{} (default {})", option.kind, option.default));
            page.paragraph(option.scope);
            page.line("");
        }
    });

    page("commands.txt", &|page| {
        page.section("Ex commands", "commands.txt");
        page.paragraph("The commands of the Ex line, each with its shorter names.");
        page.line("");
        for command in &tables.commands {
            let names: Vec<String> = std::iter::once(&command.name)
                .chain(&command.aliases)
                .map(|name| format!(":{name}"))
                .collect();
            let tags: Vec<&str> = names.iter().map(String::as_str).collect();
            page.heading(&names.join(" "), &tags);
            page.paragraph(&command.doc);
            page.line("");
        }
    });

    // what the binary reads must be what was written
    let text: String = written.iter().map(|(_, text, _)| text.as_str()).collect();
    let placed: Vec<&String> = written.iter().flat_map(|(.., placed)| placed).collect();
    let read = helix_term::vim::help::tags(&text);
    let read: Vec<&String> = read.iter().map(|tag| &tag.name).collect();
    if read != placed {
        let differs = read
            .iter()
            .zip(&placed)
            .find(|(read, placed)| read != placed)
            .map(|(read, placed)| format!("`{placed}` is written where `{read}` is read"))
            .unwrap_or_else(|| format!("{} written, {} read", placed.len(), read.len()));
        return Err(vec![format!(
            "the tags of the reference are not read as they are written: {differs}"
        )]);
    }
    Ok(written
        .into_iter()
        .map(|(name, text, _)| (name, text))
        .collect())
}

/// Why the committed reference of the repository of the conformance
/// directory `root` is not what the generator would write: nothing when it
/// is up to date.
pub fn out_of_date(root: &Path, tables: &Tables) -> Vec<String> {
    let repo = root.parent().unwrap_or(root);
    let pages = match entries(root).and_then(|entries| pages(&entries, tables)) {
        Ok(pages) => pages,
        Err(problems) => return problems,
    };
    let mut problems = Vec::new();
    for (name, text) in &pages {
        let path = Path::new(DOC_DIR).join(name);
        match std::fs::read_to_string(repo.join(&path)) {
            Ok(committed) if committed == *text => {}
            Ok(_) => problems.push(format!(
                "{}: out of date with the matrix, the option list or the Ex command table: \
                 run `cargo xtask helpgen`",
                path.display()
            )),
            Err(err) => problems.push(format!(
                "{}: {err}: run `cargo xtask helpgen`",
                path.display()
            )),
        }
    }
    // the binary shows exactly these pages
    let built: Vec<&str> = helix_term::vim::help::PAGES
        .iter()
        .map(|(name, _)| *name)
        .collect();
    let names: Vec<&str> = pages.iter().map(|(name, _)| name.as_str()).collect();
    if built != names {
        problems.push(format!(
            "the binary shows the pages {built:?}, the generator writes {names:?}"
        ));
    }
    problems
}

/// Writes the reference of the repository of the conformance directory
/// `root`.
pub fn write(root: &Path, tables: &Tables) -> Result<(), Vec<String>> {
    let repo = root.parent().unwrap_or(root);
    let pages = pages(&entries(root)?, tables)?;
    let dir = repo.join(DOC_DIR);
    std::fs::create_dir_all(&dir).map_err(|err| vec![format!("{}: {err}", dir.display())])?;
    for (name, text) in pages {
        let path = dir.join(name);
        std::fs::write(&path, text).map_err(|err| vec![format!("{}: {err}", path.display())])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }

        fn page(&self, name: &str) -> String {
            std::fs::read_to_string(self.dir.path().join(DOC_DIR).join(name)).unwrap()
        }
    }

    fn entry(mode: &str, keys: &str, tag: &str, rest: &str) -> String {
        format!(
            "[[entry]]\nmode = '{mode}'\nkeys = '{keys}'\ntag = '{tag}'\n\
             description = 'what {keys} does'\nticket = 7\n{rest}\n"
        )
    }

    fn family() -> String {
        [
            entry(
                "normal",
                "dw",
                "dw",
                "status = 'supported'\nhand_written = true",
            ),
            entry(
                "insert",
                "CTRL-R {register}",
                "i_CTRL-R",
                "status = 'excluded'\nreason = 'Select mode is out of scope'",
            ),
            // the tag of an earlier entry
            entry(
                "visual",
                "x",
                "dw",
                "status = 'supported'\ncases = ['a.toml']",
            ),
        ]
        .concat()
    }

    fn two_tables() -> Tables {
        Tables {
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
            ],
            commands: vec![CommandRow {
                name: "substitute".into(),
                aliases: vec!["s".into()],
                doc: "Replace a match.\nSecond line.".into(),
            }],
        }
    }

    #[test]
    fn the_pages_list_every_entry_every_option_and_every_command() {
        let fixture = Fixture::new(&family());
        write(&fixture.root(), &two_tables()).unwrap();

        let index = fixture.page("index.txt");
        let tagged = |left: &str, tags: &str| {
            format!("{left}{}{tags}\n", " ".repeat(78 - left.len() - tags.len()))
        };
        // keys, tag, description and status, under the mode and the family
        let insert = format!(
            "{}\nInsert mode: motions\n\n{}        what CTRL-R {{register}} does\n        \
             Excluded: Select mode is out of scope\n",
            tagged("Insert mode", "*insert-index*"),
            tagged("CTRL-R {register}", "*i_CTRL-R*"),
        );
        assert!(index.contains(&insert), "{index}");
        let normal = format!(
            "Normal mode: motions\n\n{}        what dw does\n        Supported\n",
            tagged("dw", "*dw*"),
        );
        assert!(index.contains(&normal), "{index}");
        // a tag is written once
        assert!(index.contains("\nx\n        what x does\n        Supported\n"));

        let options = fixture.page("options.txt");
        let option = format!(
            "{}        number (default 0)\n        global or local to window\n",
            tagged("'scrolloff' 'so'", "*'scrolloff'* *'so'*"),
        );
        assert!(options.contains(&option), "{options}");
        let option = format!(
            "{}        boolean (default on)\n        global\n",
            tagged("'magic'", "*'magic'*"),
        );
        assert!(options.contains(&option), "{options}");

        let commands = fixture.page("commands.txt");
        let command = format!(
            "{}        Replace a match.\n        Second line.\n",
            tagged(":substitute :s", "*:substitute* *:s*"),
        );
        assert!(commands.contains(&command), "{commands}");

        // the first page names the others
        let help = fixture.page("help.txt");
        for page in ["|index.txt|", "|options.txt|", "|commands.txt|"] {
            assert!(help.contains(page), "{help}");
        }
    }

    #[test]
    fn nothing_is_written_while_an_entry_is_neither_supported_nor_excluded() {
        for (rest, problem) in [
            (
                "status = 'pending'",
                "motions.toml: normal `h`: the reference states Supported or Excluded, not `pending`",
            ),
            (
                "",
                "motions.toml: normal `h`: the reference states Supported or Excluded, not ``",
            ),
            (
                "status = 'excluded'",
                "motions.toml: normal `h`: Excluded without a reason",
            ),
        ] {
            let fixture = Fixture::new(&entry("normal", "h", "h", rest));
            assert_eq!(write(&fixture.root(), &two_tables()), Err(vec![problem.to_string()]));
            assert!(!fixture.dir.path().join(DOC_DIR).exists());
            assert_eq!(
                out_of_date(&fixture.root(), &two_tables()),
                [problem.to_string()]
            );
        }
    }

    #[test]
    fn a_long_line_is_wrapped_and_tags_that_do_not_fit_go_above() {
        let reason = "word ".repeat(30);
        let keys = "k".repeat(70);
        let family = entry(
            "normal",
            &keys,
            "a-long-tag",
            &format!("status = 'excluded'\nreason = '{reason}'"),
        );
        let fixture = Fixture::new(&family);
        write(&fixture.root(), &two_tables()).unwrap();
        let index = fixture.page("index.txt");
        assert!(index.lines().all(|line| line.len() <= 78), "{index}");
        assert!(index.contains(&format!("{:>78}\n{keys}\n", "*a-long-tag*")));
    }

    #[test]
    fn the_reference_is_out_of_date_when_the_matrix_or_a_table_changes() {
        let fixture = Fixture::new(&family());
        let tables = two_tables();
        // no reference yet
        let missing = out_of_date(&fixture.root(), &tables);
        assert_eq!(missing.len(), 4, "{missing:#?}");
        assert!(missing[0].starts_with("runtime/doc/help.txt: "));
        assert!(missing[0].ends_with(": run `cargo xtask helpgen`"));

        write(&fixture.root(), &tables).unwrap();
        assert_eq!(out_of_date(&fixture.root(), &tables), Vec::<String>::new());

        let stale = |page: &str| {
            vec![format!(
                "runtime/doc/{page}: out of date with the matrix, the option list or the Ex \
                 command table: run `cargo xtask helpgen`"
            )]
        };
        // the option list
        let mut changed = tables.clone();
        changed.options[0].default = "5".into();
        assert_eq!(out_of_date(&fixture.root(), &changed), stale("options.txt"));
        // the Ex command table
        let mut changed = tables.clone();
        changed.commands.push(CommandRow {
            name: "global".into(),
            aliases: vec!["g".into()],
            doc: "Run a command.".into(),
        });
        assert_eq!(
            out_of_date(&fixture.root(), &changed),
            stale("commands.txt")
        );
        // the matrix
        fixture.write(
            "conformance/matrix/motions.toml",
            &family().replace("Select mode is out of scope", "another reason"),
        );
        assert_eq!(out_of_date(&fixture.root(), &tables), stale("index.txt"));
    }

    fn committed() -> String {
        let doc = crate::path::project_root().join(DOC_DIR);
        helix_term::vim::help::PAGES
            .iter()
            .map(|(name, _)| std::fs::read_to_string(doc.join(name)).unwrap())
            .collect()
    }

    #[test]
    fn the_committed_reference_is_up_to_date() {
        let problems = out_of_date(&crate::path::conformance(), &tables());
        assert!(problems.is_empty(), "{problems:#?}");
        // and it is what the binary shows
        assert_eq!(helix_term::vim::help::reference(), committed());
    }

    #[test]
    fn the_committed_reference_states_no_other_status_than_supported_and_excluded() {
        let text = committed();
        // the word `pending` only names Operator-pending mode
        let lower = text.to_lowercase();
        for (at, _) in lower.match_indices("pending") {
            let line = text[..at].lines().count();
            assert!(
                !is_word(&lower, at) || lower[..at].ends_with("operator-"),
                "line {line}: the word `pending` outside `Operator-pending`"
            );
        }
        // every entry of the matrix is there with one of the two
        let entries = entries(&crate::path::conformance()).unwrap();
        let stated = text
            .lines()
            .filter(|line| *line == "        Supported" || line.starts_with("        Excluded: "))
            .count();
        assert_eq!(stated, entries.len());
    }

    /// Whether the `pending` at `at` is a word of its own, not a part of
    /// one (`appending`).
    fn is_word(text: &str, at: usize) -> bool {
        let before = text[..at].chars().next_back();
        let after = text[at + "pending".len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    }
}
