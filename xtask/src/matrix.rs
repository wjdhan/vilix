//! The matrix check: validates the Conformance matrix under `conformance/`.
//!
//! The data format and the rules are described in `conformance/README.md`.
//! The check also lists the compiled integration tests; no Neovim is needed.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Component, Path},
};

use toml::{Table, Value};

/// Directory of the matrix family files.
const MATRIX_DIR: &str = "matrix";
/// Directory of the Conformance cases, under the conformance root.
const CASES_DIR: &str = "cases";
/// Directory of the Goldens, under the conformance root.
const GOLDENS_DIR: &str = "goldens";
/// The named Hand-written tests of the options, under the conformance root.
const OPTIONS_FILE: &str = "options.toml";
/// Directory of the integration tests, under the repository root (the parent
/// of the conformance root).
const INTEGRATION_TESTS: &str = "helix-term/tests";

const MODES: &[&str] = &[
    "insert",
    "insert-completion",
    "normal",
    "operator-pending",
    "visual",
    "cmdline",
    "cmdline-wildmenu",
];

const FILE_KEYS: &[&str] = &["entry"];
const ENTRY_KEYS: &[&str] = &[
    "mode",
    "keys",
    "tag",
    "description",
    "ticket",
    "status",
    "reason",
    "cases",
    "hand_written",
];

/// What a passing check counted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub entries: usize,
    pub supported: usize,
    pub excluded: usize,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} entries: {} supported, {} excluded",
            self.entries, self.supported, self.excluded
        )
    }
}

/// One thing a gate found: a hole a passing check would otherwise hide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateLine {
    /// The number of the gate: 1, 2 or 4. (Gate 3 is a rule of the replay
    /// harness.)
    pub gate: u8,
    /// The key family the line belongs to; `options` for gate 4.
    pub family: String,
    pub message: String,
}

impl fmt::Display for GateLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "gate {}: {}: {}", self.gate, self.family, self.message)
    }
}

/// An option of the `:set` list.
#[derive(Clone, Debug, PartialEq)]
pub struct SetOption {
    pub name: String,
    /// The short name; empty when the option has none.
    pub short: String,
    /// The value the replay harness starts every case with: the Oracle's.
    pub default: Value,
}

/// The `:set` list of the application, with the values of `nvim --clean`.
pub fn set_options() -> Vec<SetOption> {
    use helix_view::options::{Value as Held, DEFS, ORACLE_DEFAULTS};
    DEFS.iter()
        .map(|def| SetOption {
            name: def.name.into(),
            short: def.short.into(),
            default: match ORACLE_DEFAULTS.get(def.opt) {
                Held::Bool(value) => Value::Boolean(value),
                Held::Number(value) => Value::Integer(value),
                Held::String(value) => Value::String(value),
            },
        })
        .collect()
}

/// Check all classifications and gates, returning every violation.
pub fn check(root: &Path, options: &[SetOption]) -> Result<Report, Vec<String>> {
    let list = |ignored: bool| -> Result<String, Vec<String>> {
        let mut cargo = std::process::Command::new(env!("CARGO"));
        cargo
            .current_dir(root.parent().unwrap_or(root))
            .args(["integration-test", "--", "--list"]);
        if ignored {
            cargo.arg("--ignored");
        }
        let out = cargo.output().map_err(|e| vec![e.to_string()])?;
        if !out.status.success() {
            return Err(vec![format!(
                "cannot list integration tests: {}",
                String::from_utf8_lossy(&out.stderr)
            )]);
        }
        String::from_utf8(out.stdout).map_err(|e| vec![e.to_string()])
    };
    let registry = Registry::from_lists(&list(false)?, &list(true)?);
    check_with(root, options, Some(&registry))
}

struct Registry {
    all: BTreeSet<String>,
    ignored: BTreeSet<String>,
}

impl Registry {
    fn from_lists(all: &str, ignored: &str) -> Self {
        let names = |s: &str| {
            s.lines()
                .filter_map(|line| line.strip_suffix(": test").map(str::to_owned))
                .collect()
        };
        Self {
            all: names(all),
            ignored: names(ignored),
        }
    }
}

fn check_with(
    root: &Path,
    options: &[SetOption],
    registry: Option<&Registry>,
) -> Result<Report, Vec<String>> {
    let mut problems = Vec::new();
    let mut report = Report::default();
    let mut gates = Vec::new();
    let repo = root.parent().unwrap_or(root);

    let matrix = root.join(MATRIX_DIR);
    let mut files: Vec<_> = match std::fs::read_dir(&matrix) {
        Ok(dir) => dir
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
            .collect(),
        Err(err) => return Err(vec![format!("{}: {err}", matrix.display())]),
    };
    files.sort();
    if files.is_empty() {
        return Err(vec![format!("{}: no matrix files", matrix.display())]);
    }

    let mut seen = BTreeMap::new();
    for path in &files {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let table = std::fs::read_to_string(path)
            .map_err(|err| err.to_string())
            .and_then(|text| text.parse::<Table>().map_err(|err| err.to_string()));
        let table = match table {
            Ok(table) => table,
            Err(err) => {
                problems.push(format!("{name}: {err}"));
                continue;
            }
        };
        for key in table
            .keys()
            .filter(|key| !FILE_KEYS.contains(&key.as_str()))
        {
            problems.push(format!("{name}: unknown key `{key}`"));
        }
        let family = name.strip_suffix(".toml").unwrap_or(&name);
        let entries = match table.get("entry") {
            None => continue,
            Some(Value::Array(entries)) => entries,
            Some(_) => {
                problems.push(format!("{name}: `entry` must be an array of tables"));
                continue;
            }
        };
        for (index, entry) in entries.iter().enumerate() {
            let Some(entry) = entry.as_table() else {
                problems.push(format!("{name}: entry {} is not a table", index + 1));
                continue;
            };
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            let (mode, keys) = (text("mode"), text("keys"));
            // How messages name the entry.
            let at = match (mode, keys) {
                (Some(mode), Some(keys)) => format!("{name}: {mode} `{keys}`"),
                _ => format!("{name}: entry {}", index + 1),
            };
            let mut fail = |message: String| problems.push(format!("{at}: {message}"));

            for key in entry
                .keys()
                .filter(|key| !ENTRY_KEYS.contains(&key.as_str()))
            {
                fail(format!("unknown key `{key}`"));
            }
            match mode {
                Some(mode) if MODES.contains(&mode) => {}
                Some(mode) => fail(format!("unknown mode `{mode}`")),
                None => fail("no `mode`".into()),
            }
            if keys.is_none_or(str::is_empty) {
                fail("no `keys`".into());
            }
            // The tag is empty for the few index rows that have none.
            if text("tag").is_none() {
                fail("no `tag`".into());
            }
            if text("description").is_none_or(|text| text.trim().is_empty()) {
                fail("no `description`".into());
            }
            let ticket = entry.get("ticket").and_then(Value::as_integer);
            if ticket.is_none_or(|ticket| ticket < 1) {
                fail("no owning `ticket` number".into());
            }

            let id = mode.zip(keys).map(|(m, k)| (m.to_string(), k.to_string()));
            if let Some(id) = &id {
                if let Some(first) = seen.insert(id.clone(), name.clone()) {
                    fail(format!("listed more than once (also in {first})"));
                }
            }

            let cases = match entry.get("cases") {
                None => Vec::new(),
                Some(Value::Array(cases)) if cases.iter().all(Value::is_str) => {
                    cases.iter().filter_map(Value::as_str).collect()
                }
                Some(_) => {
                    fail("`cases` must be an array of paths".into());
                    Vec::new()
                }
            };
            for case in &cases {
                if let Err(message) = check_case(root, case) {
                    fail(message);
                }
            }
            // Gate 1: a Hand-written entry names its test.
            let mut gate = |message: String| {
                gates.push(GateLine {
                    gate: 1,
                    family: family.into(),
                    message: format!(
                        "{} `{}`: {message}",
                        mode.unwrap_or("?"),
                        keys.unwrap_or("?")
                    ),
                })
            };
            let hand_written = match entry.get("hand_written") {
                None | Some(Value::Boolean(false)) => false,
                Some(Value::Boolean(true)) => {
                    gate(format!(
                        "Hand-written without the name of its test \
                         (`hand_written = '{TEST_FORM}'`)"
                    ));
                    true
                }
                Some(Value::String(test)) => {
                    match find_test(repo, test, registry) {
                        Ok(()) => {}
                        Err(TestProblem::Malformed(message)) => fail(message),
                        Err(TestProblem::Gate(message)) => gate(message),
                    }
                    true
                }
                Some(_) => {
                    fail(format!(
                        "`hand_written` must be the name of a test, `{TEST_FORM}`"
                    ));
                    false
                }
            };

            report.entries += 1;
            match entry.get("status").map(|status| status.as_str()) {
                Some(Some("supported")) => {
                    report.supported += 1;
                    if cases.is_empty() && !hand_written {
                        fail(
                            "Supported with neither Conformance cases nor the Hand-written flag"
                                .into(),
                        );
                    }
                }
                Some(Some("excluded")) => {
                    report.excluded += 1;
                    if text("reason").is_none_or(|reason| reason.trim().is_empty()) {
                        fail("Excluded without a reason".into());
                    }
                }
                Some(Some(other)) => fail(format!(
                    "no classification: `{other}` is not supported or excluded"
                )),
                Some(None) | None => fail("no classification (`status`)".into()),
            }
        }
    }

    // Gate 2: no test left ignored, no field left out of a comparison
    // without a reason. Gate 4: every option is pinned.
    let cases = case_tables(root, &mut problems);
    gates.extend(ignored_tests(repo));
    if let Some(registry) = registry {
        problems.extend(
            registry
                .ignored
                .iter()
                .map(|name| format!("gate 2: compiled integration test `{name}` is ignored")),
        );
    }
    gates.extend(skips_without_reason(&cases));
    gates.extend(unpinned_options(
        root,
        repo,
        options,
        &cases,
        &mut problems,
        registry,
    ));

    problems.extend(gates.into_iter().map(|line| line.to_string()));
    problems.extend(derived_source(repo));

    if problems.is_empty() {
        Ok(report)
    } else {
        Err(problems)
    }
}

/// How a Hand-written test is named.
const TEST_FORM: &str = "<test file>::<test name>";

/// A test function found in a Rust source file.
struct TestFn {
    name: String,
    /// The reason of its `#[ignore]`, empty when it gives none.
    ignored: Option<String>,
}

/// The test functions of the Rust source `source`: the functions under a
/// `#[test]` or `#[<path>::test]` attribute. Attributes are read a line each,
/// as rustfmt writes them.
fn tests_in(source: &str) -> Vec<TestFn> {
    let mut tests = Vec::new();
    let (mut is_test, mut ignored) = (false, None);
    for line in source.lines().map(str::trim) {
        if let Some(attribute) = line.strip_prefix("#[") {
            let name = attribute
                .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
                .next()
                .unwrap_or_default();
            if name == "test" || name.ends_with("::test") {
                is_test = true;
            } else if name == "ignore" {
                let reason = attribute.split('"').nth(1).unwrap_or_default();
                ignored = Some(reason.to_string());
            }
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let function = line
            .split_once("fn ")
            .filter(|(before, _)| {
                before
                    .split_whitespace()
                    .all(|word| word.starts_with("pub") || matches!(word, "async" | "const"))
            })
            .and_then(|(_, rest)| rest.split(['(', '<']).next());
        if let Some(name) = function.filter(|_| is_test) {
            tests.push(TestFn {
                name: name.trim().to_string(),
                ignored: ignored.take(),
            });
        }
        (is_test, ignored) = (false, None);
    }
    tests
}

enum TestProblem {
    /// The reference is not of the form [`TEST_FORM`].
    Malformed(String),
    /// What gate 1 reports.
    Gate(String),
}

/// Looks for the test `reference` names, a file under the repository `repo`
/// and a test function in it.
fn find_test(repo: &Path, reference: &str, registry: Option<&Registry>) -> Result<(), TestProblem> {
    let parts = reference.rsplit_once("::").filter(|(file, name)| {
        let plain = Path::new(file)
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
        plain && !file.is_empty() && !name.is_empty()
    });
    let Some((file, name)) = parts else {
        return Err(TestProblem::Malformed(format!(
            "Hand-written test `{reference}` must be `{TEST_FORM}`, the file relative to the \
             repository"
        )));
    };
    if let Some(registry) = registry {
        let module = file
            .strip_prefix("helix-term/tests/")
            .and_then(|file| file.strip_suffix(".rs"))
            .unwrap_or("")
            .replace('/', "::");
        let linked = format!("{module}::{name}");
        if !registry.all.contains(&linked) {
            return Err(TestProblem::Gate(format!(
                "Hand-written test `{reference}` is not linked"
            )));
        }
        if registry.ignored.contains(&linked) {
            return Err(TestProblem::Gate(format!(
                "Hand-written test `{reference}` is ignored"
            )));
        }
    }
    let missing = || TestProblem::Gate(format!("Hand-written test `{reference}` does not exist"));
    let source = std::fs::read_to_string(repo.join(file)).map_err(|_| missing())?;
    let test = tests_in(&source)
        .into_iter()
        .find(|test| test.name == name)
        .ok_or_else(missing)?;
    match test.ignored {
        Some(_) => Err(TestProblem::Gate(format!(
            "Hand-written test `{reference}` is ignored"
        ))),
        None => Ok(()),
    }
}

/// The files with `extension` under `directory`, as sorted `/`-separated
/// paths relative to it.
fn files_under(directory: &Path, extension: &str) -> Vec<String> {
    fn walk(directory: &Path, prefix: &str, extension: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                walk(&path, &format!("{prefix}{name}/"), extension, out);
            } else if name.ends_with(extension) {
                out.push(format!("{prefix}{name}"));
            }
        }
    }
    let mut out = Vec::new();
    walk(directory, "", extension, &mut out);
    out.sort();
    out
}

/// Source the fork may not hold: every line of a file under a `helix-*/src`
/// directory of `repo` that says it was adapted from Neovim, or that names
/// Neovim's source tree. The fork matches the Oracle's behaviour and imports
/// none of its source (ADR 0006).
fn derived_source(repo: &Path) -> Vec<String> {
    let mut crates: Vec<String> = std::fs::read_dir(repo)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("helix-"))
        .collect();
    crates.sort();
    let mut problems = Vec::new();
    for name in crates {
        let directory = repo.join(&name).join("src");
        for file in files_under(&directory, "") {
            // a file that is no text holds no source
            let Ok(source) = std::fs::read_to_string(directory.join(&file)) else {
                continue;
            };
            for (index, line) in source.lines().enumerate() {
                let line = line.to_lowercase();
                let what = if line.contains("src/nvim") {
                    "names Neovim's source tree"
                } else if line.contains("adapted") && line.contains("neovim") {
                    "says it was adapted from Neovim"
                } else {
                    continue;
                };
                problems.push(format!(
                    "{name}/src/{file}:{}: the line {what}: the fork holds no source derived \
                     from Neovim",
                    index + 1
                ));
            }
        }
    }
    problems
}

/// Gate 2, tests: every integration test that is ignored. Its family is the
/// name of its file.
fn ignored_tests(repo: &Path) -> Vec<GateLine> {
    let directory = repo.join(INTEGRATION_TESTS);
    let mut lines = Vec::new();
    for file in files_under(&directory, ".rs") {
        let Ok(source) = std::fs::read_to_string(directory.join(&file)) else {
            continue;
        };
        let stem = file.rsplit('/').next().unwrap_or(&file);
        let family = stem.strip_suffix(".rs").unwrap_or(stem).replace('_', "-");
        for test in tests_in(&source) {
            let Some(reason) = test.ignored else { continue };
            let reason = match reason.as_str() {
                "" => "with no reason".to_string(),
                reason => format!("({reason})"),
            };
            lines.push(GateLine {
                gate: 2,
                family: family.clone(),
                message: format!(
                    "test {INTEGRATION_TESTS}/{file}::{} is ignored {reason}",
                    test.name
                ),
            });
        }
    }
    lines
}

/// One `[defaults]`, `[[case]]` or `[[product]]` table of a case file.
struct CaseTable {
    /// The case file, as a path under `cases/`.
    file: String,
    /// How messages name the table.
    what: String,
    /// Whether the table is the `[defaults]` of its file.
    defaults: bool,
    table: Table,
}

/// Every table of every case file under `cases/`, the `[defaults]` of a file
/// before its cases.
fn case_tables(root: &Path, problems: &mut Vec<String>) -> Vec<CaseTable> {
    let directory = root.join(CASES_DIR);
    let mut tables = Vec::new();
    for file in files_under(&directory, ".toml") {
        let parsed = std::fs::read_to_string(directory.join(&file))
            .map_err(|err| err.to_string())
            .and_then(|text| text.parse::<Table>().map_err(|err| err.to_string()));
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(err) => {
                problems.push(format!("{CASES_DIR}/{file}: {err}"));
                continue;
            }
        };
        let mut push = |what: String, defaults: bool, table: &Value| {
            if let Some(table) = table.as_table() {
                tables.push(CaseTable {
                    file: file.clone(),
                    what,
                    defaults,
                    table: table.clone(),
                });
            }
        };
        if let Some(defaults) = parsed.get("defaults") {
            push("[defaults]".into(), true, defaults);
        }
        for kind in ["case", "product"] {
            let Some(Value::Array(list)) = parsed.get(kind) else {
                continue;
            };
            for (index, table) in list.iter().enumerate() {
                let what = match table.get("name").and_then(Value::as_str) {
                    Some(name) => format!("{kind} `{name}`"),
                    None => format!("{kind} {}", index + 1),
                };
                push(what, false, table);
            }
        }
    }
    tables
}

/// Gate 2, cases: every `skip` that gives no `skip_reason` in its table. The
/// family is the directory of the case file.
fn skips_without_reason(cases: &[CaseTable]) -> Vec<GateLine> {
    cases
        .iter()
        .filter(|case| {
            let skips = case
                .table
                .get("skip")
                .and_then(Value::as_array)
                .is_some_and(|skip| !skip.is_empty());
            let reason = case
                .table
                .get("skip_reason")
                .and_then(Value::as_str)
                .is_some_and(|reason| !reason.trim().is_empty());
            skips && !reason
        })
        .map(|case| GateLine {
            gate: 2,
            family: case.file.split('/').next().unwrap_or_default().into(),
            message: format!(
                "{CASES_DIR}/{}: {}: `skip` without a `skip_reason`",
                case.file, case.what
            ),
        })
        .collect()
}

/// Gate 4: every option of the `:set` list that no Conformance case pins to
/// another value than its default and that names no Hand-written test in
/// `options.toml`, or names one that does not exist or is ignored.
fn unpinned_options(
    root: &Path,
    repo: &Path,
    options: &[SetOption],
    cases: &[CaseTable],
    problems: &mut Vec<String>,
    registry: Option<&Registry>,
) -> Vec<GateLine> {
    let named = |name: &str| {
        options.iter().find(|option| {
            option.name == name || (!option.short.is_empty() && option.short == name)
        })
    };

    // the options a case runs under are those of its file's defaults and its own
    let mut pinned = BTreeSet::new();
    let mut defaults: Option<(&str, &Table)> = None;
    let no_options = Table::new();
    for case in cases {
        let own = match case.table.get("options") {
            Some(Value::Table(own)) => own,
            _ => &no_options,
        };
        if case.defaults {
            defaults = Some((&case.file, own));
            continue;
        }
        let shared = defaults
            .filter(|(file, _)| *file == case.file)
            .map_or(&no_options, |(_, shared)| shared);
        let mut values: BTreeMap<&str, &Value> = BTreeMap::new();
        for (name, value) in shared.iter().chain(own) {
            if let Some(option) = named(name) {
                values.insert(&option.name, value);
            }
        }
        for option in options {
            if values
                .get(option.name.as_str())
                .is_some_and(|value| **value != option.default)
            {
                pinned.insert(option.name.as_str());
            }
        }
    }

    let path = root.join(OPTIONS_FILE);
    let mut tests: BTreeMap<&str, String> = BTreeMap::new();
    if path.is_file() {
        let parsed = std::fs::read_to_string(&path)
            .map_err(|err| err.to_string())
            .and_then(|text| text.parse::<Table>().map_err(|err| err.to_string()));
        match parsed {
            Err(err) => problems.push(format!("{OPTIONS_FILE}: {err}")),
            Ok(parsed) => {
                for key in parsed.keys().filter(|key| *key != "hand_written") {
                    problems.push(format!("{OPTIONS_FILE}: unknown key `{key}`"));
                }
                let listed = match parsed.get("hand_written") {
                    Some(Value::Table(listed)) => listed.clone(),
                    None => Table::new(),
                    Some(_) => {
                        problems.push(format!("{OPTIONS_FILE}: `hand_written` must be a table"));
                        Table::new()
                    }
                };
                for (name, test) in &listed {
                    match (named(name), test.as_str()) {
                        (Some(option), Some(test)) if option.name == *name => {
                            tests.insert(&option.name, test.to_string());
                        }
                        (Some(option), Some(_)) => problems.push(format!(
                            "{OPTIONS_FILE}: `{name}` must be written `{}`",
                            option.name
                        )),
                        (None, _) => problems.push(format!(
                            "{OPTIONS_FILE}: `{name}` is not an option of the `:set` list"
                        )),
                        (_, None) => problems.push(format!(
                            "{OPTIONS_FILE}: `{name}` must name a test, `{TEST_FORM}`"
                        )),
                    }
                }
            }
        }
    }

    let mut lines = Vec::new();
    for option in options {
        let name = option.name.as_str();
        let message = match tests.get(name).map(|test| find_test(repo, test, registry)) {
            Some(Err(TestProblem::Malformed(message))) => {
                problems.push(format!("{OPTIONS_FILE}: `{name}`: {message}"));
                continue;
            }
            _ if pinned.contains(name) => continue,
            Some(Ok(())) => continue,
            Some(Err(TestProblem::Gate(message))) => format!(
                "option `{name}` has no Conformance case under a non-default value, and its \
                 {message}"
            ),
            None => format!(
                "option `{name}` has neither a Conformance case under a non-default value \
                 nor a named Hand-written test"
            ),
        };
        lines.push(GateLine {
            gate: 4,
            family: "options".into(),
            message,
        });
    }
    lines
}

/// A case reference is the path of a case file under `cases/`. Its Golden is
/// the file with the same path and stem under `goldens/`, whatever its
/// extension.
fn check_case(root: &Path, case: &str) -> Result<(), String> {
    let relative = Path::new(case);
    let plain = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if case.is_empty() || !plain {
        return Err(format!(
            "case `{case}` must be a path relative to {CASES_DIR}/"
        ));
    }
    if !root.join(CASES_DIR).join(relative).is_file() {
        return Err(format!("case {CASES_DIR}/{case} is missing"));
    }
    let golden = root.join(GOLDENS_DIR).join(relative);
    let stem = relative.file_stem();
    let found = golden
        .parent()
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .is_some_and(|dir| {
            dir.filter_map(Result::ok)
                .map(|entry| entry.path())
                .any(|path| path.is_file() && path.file_stem() == stem)
        });
    if !found {
        // Built from the reference, not the path, so it reads the same on Windows.
        let extension = relative.extension().map_or(0, |ext| ext.len() + 1);
        let golden = &case[..case.len() - extension];
        return Err(format!(
            "Golden {GOLDENS_DIR}/{golden}.* is missing for case {CASES_DIR}/{case}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// A conformance directory holding one family file.
    struct Fixture {
        dir: TempDir,
    }

    impl Fixture {
        fn new(family: &str) -> Self {
            let fixture = Self {
                dir: TempDir::new().unwrap(),
            };
            fixture.write("matrix/motions.toml", family);
            fixture
        }

        /// The conformance directory, in a repository of its own.
        fn root(&self) -> std::path::PathBuf {
            self.dir.path().join("conformance")
        }

        /// Writes a file of the conformance directory.
        fn write(&self, path: &str, content: &str) {
            self.write_in_repo(&format!("conformance/{path}"), content);
        }

        /// Writes a file of the repository the conformance directory is in.
        fn write_in_repo(&self, path: &str, content: &str) {
            let path = self.dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }

        fn check(&self) -> Result<Report, Vec<String>> {
            check_with(&self.root(), &[], None)
        }

        fn reported(&self, options: &[SetOption]) -> Vec<String> {
            check_with(&self.root(), options, None)
                .err()
                .unwrap_or_default()
        }

        /// The single problem the check reports.
        fn problem(&self) -> String {
            let problems = self.check().unwrap_err();
            assert_eq!(problems.len(), 1, "{problems:#?}");
            problems.into_iter().next().unwrap()
        }
    }

    /// An entry for the key `keys` in Normal mode, owned by ticket 7, with
    /// `rest` as its classification lines.
    fn entry(keys: &str, rest: &str) -> String {
        format!(
            "[[entry]]\nmode = 'normal'\nkeys = '{keys}'\ntag = '{keys}'\n\
             description = 'moves'\nticket = 7\n{rest}\n"
        )
    }

    #[test]
    fn passes_with_every_classification() {
        let family = [
            entry("j", "status = 'supported'\ncases = ['motions/j.toml']"),
            entry(
                "l",
                "status = 'excluded'\nreason = 'Select mode is out of scope'",
            ),
        ]
        .concat();
        let fixture = Fixture::new(&family);
        fixture.write("cases/motions/j.toml", "");
        fixture.write("goldens/motions/j.json", "");
        assert_eq!(
            fixture.check(),
            Ok(Report {
                entries: 2,
                supported: 1,
                excluded: 1
            })
        );
    }

    #[test]
    fn rejects_the_build_time_classification() {
        let fixture = Fixture::new(&entry("h", "status = 'pending'"));
        assert!(fixture.problem().contains("no classification"));
    }

    #[test]
    fn fails_without_classification() {
        let fixture = Fixture::new(&entry("h", ""));
        assert_eq!(
            fixture.problem(),
            "motions.toml: normal `h`: no classification (`status`)"
        );

        let fixture = Fixture::new(&entry("h", "status = 'todo'"));
        assert!(fixture.problem().contains("no classification"));
    }

    #[test]
    fn fails_when_excluded_without_reason() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'"));
        assert_eq!(
            fixture.problem(),
            "motions.toml: normal `h`: Excluded without a reason"
        );

        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = '  '"));
        assert!(fixture.problem().contains("Excluded without a reason"));
    }

    #[test]
    fn fails_when_supported_without_cases_or_hand_written_flag() {
        for rest in [
            "status = 'supported'",
            "status = 'supported'\ncases = []",
            "status = 'supported'\nhand_written = false",
        ] {
            let fixture = Fixture::new(&entry("h", rest));
            assert_eq!(
                fixture.problem(),
                "motions.toml: normal `h`: Supported with neither Conformance cases nor the \
                 Hand-written flag"
            );
        }
    }

    /// A test file with the test `passes` and the ignored test `waits`.
    const TESTS: &str = "\
use super::*;

/// What it pins.
#[tokio::test(flavor = \"multi_thread\")]
async fn passes() -> anyhow::Result<()> {
    helper()
}

fn helper() {}

#[test]
#[ignore = \"ticket 12: needs `o`\"]
fn waits() {}
";

    /// A Supported entry for `keys` whose Hand-written test is `test`.
    fn hand_written(keys: &str, test: &str) -> String {
        entry(
            keys,
            &format!("status = 'supported'\nhand_written = '{test}'"),
        )
    }

    #[test]
    fn compiled_registry_rejects_unlinked_and_conditionally_ignored_tests() {
        let reference = "helix-term/tests/test/vim/motions.rs::passes";
        let fixture = Fixture::new(&hand_written("h", reference));
        fixture.write_in_repo("helix-term/tests/test/vim/motions.rs", TESTS);
        for (all, ignored, expected) in [
            ("", "", "not linked"),
            (
                "test::vim::motions::passes: test",
                "test::vim::motions::passes: test",
                "ignored",
            ),
        ] {
            let registry = Registry::from_lists(all, ignored);
            let errors = check_with(&fixture.root(), &[], Some(&registry)).unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|error| error.contains(reference) && error.contains(expected)),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn gate_1_passes_when_a_hand_written_entry_names_a_test_that_runs() {
        let fixture = Fixture::new(&hand_written("h", "tests/vim/motions.rs::passes"));
        fixture.write_in_repo("tests/vim/motions.rs", TESTS);
        assert_eq!(fixture.reported(&[]), [] as [&str; 0]);
        assert_eq!(fixture.check().map(|report| report.supported), Ok(1));
    }

    #[test]
    fn gate_1_reports_a_hand_written_entry_whose_test_does_not_exist() {
        let family = [
            hand_written("h", "tests/vim/motions.rs::gone"),
            hand_written("j", "tests/vim/none.rs::passes"),
            // a function that is no test does not count
            hand_written("k", "tests/vim/motions.rs::helper"),
        ]
        .concat();
        let fixture = Fixture::new(&family);
        fixture.write_in_repo("tests/vim/motions.rs", TESTS);
        assert_eq!(
            fixture.reported(&[]),
            [
                "gate 1: motions: normal `h`: Hand-written test `tests/vim/motions.rs::gone` \
                 does not exist",
                "gate 1: motions: normal `j`: Hand-written test `tests/vim/none.rs::passes` \
                 does not exist",
                "gate 1: motions: normal `k`: Hand-written test `tests/vim/motions.rs::helper` \
                 does not exist",
            ]
        );
    }

    #[test]
    fn gate_1_reports_a_hand_written_entry_whose_test_is_ignored() {
        let fixture = Fixture::new(&hand_written("h", "tests/vim/motions.rs::waits"));
        fixture.write_in_repo("tests/vim/motions.rs", TESTS);
        assert_eq!(
            fixture.reported(&[]),
            [
                "gate 1: motions: normal `h`: Hand-written test `tests/vim/motions.rs::waits` \
              is ignored"
            ]
        );
    }

    #[test]
    fn gate_1_reports_a_hand_written_entry_that_names_no_test() {
        let fixture = Fixture::new(&entry("h", "status = 'supported'\nhand_written = true"));
        assert_eq!(
            fixture.reported(&[]),
            [
                "gate 1: motions: normal `h`: Hand-written without the name of its test \
              (`hand_written = '<test file>::<test name>'`)"
            ]
        );
    }

    #[test]
    fn fails_when_a_hand_written_test_is_not_a_file_and_a_name() {
        for test in ["passes", "../outside.rs::passes", "tests/vim/motions.rs::"] {
            let fixture = Fixture::new(&hand_written("h", test));
            assert_eq!(
                fixture.problem(),
                format!(
                    "motions.toml: normal `h`: Hand-written test `{test}` must be \
                     `<test file>::<test name>`, the file relative to the repository"
                )
            );
        }
        let fixture = Fixture::new(&entry("h", "status = 'supported'\nhand_written = 1"));
        assert!(fixture.check().unwrap_err().contains(
            &"motions.toml: normal `h`: `hand_written` must be the name of a test, \
              `<test file>::<test name>`"
                .to_string()
        ));
    }

    #[test]
    fn passes_when_no_source_says_it_is_derived_from_neovim() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write_in_repo(
            "helix-term/src/vim/textobjects.rs",
            "//! Written from observations of the Oracle only.\n\
             // These three are adapted from std:\n\
             // as Neovim does, `i(` gives up the line of the bracket\n",
        );
        // only the source of the crates is looked at
        fixture.write_in_repo("docs/adr/0006.md", "never adapted from Neovim's src/nvim\n");
        fixture.write_in_repo("helix-term/tests/test/vim.rs", "// src/nvim\n");
        assert!(fixture.check().is_ok());
    }

    #[test]
    fn fails_on_source_that_says_it_was_adapted_from_neovim_or_names_its_source_tree() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write_in_repo(
            "helix-term/src/vim/textobjects.rs",
            "//! Operator-pending Text objects.\n//!\n\
             //! Adapted for Vilix's rope and operator engine from Neovim 0.11.5's\n\
             //! `src/nvim/textobject.c`.\n",
        );
        fixture.write_in_repo("helix-core/src/a/b.rs", "// see SRC/NVIM/search.c\n");
        assert_eq!(
            fixture.check().unwrap_err(),
            [
                "helix-core/src/a/b.rs:1: the line names Neovim's source tree: the fork holds \
                 no source derived from Neovim",
                "helix-term/src/vim/textobjects.rs:3: the line says it was adapted from Neovim: \
                 the fork holds no source derived from Neovim",
                "helix-term/src/vim/textobjects.rs:4: the line names Neovim's source tree: the \
                 fork holds no source derived from Neovim",
            ]
        );
    }

    #[test]
    fn gate_2_passes_when_no_test_is_ignored_and_every_skip_has_its_reason() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write_in_repo(
            "helix-term/tests/test/vim/motions.rs",
            "#[test]\nfn passes() {}\n",
        );
        fixture.write(
            "cases/motions/h.toml",
            "[defaults]\nskip = ['marks']\nskip_reason = 'the marks are not yet the Oracle ones'\n\
             [[case]]\nname = 'a'\nskip = []\n\
             [[product]]\nname = '{x}'\nskip = ['registers.q']\nskip_reason = \"a key with no character form\"\n",
        );
        assert_eq!(fixture.reported(&[]), [] as [&str; 0]);
    }

    #[test]
    fn gate_2_reports_an_ignored_integration_test() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write_in_repo("helix-term/tests/test/vim/visual_block.rs", TESTS);
        fixture.write_in_repo(
            "helix-term/tests/test/commands.rs",
            "#[test]\n#[ignore]\nfn slow() {}\n",
        );
        // a test outside the integration tests is not this gate's
        fixture.write_in_repo("helix-core/src/lib.rs", TESTS);
        assert_eq!(
            fixture.reported(&[]),
            [
                "gate 2: commands: test helix-term/tests/test/commands.rs::slow is ignored \
                 with no reason",
                "gate 2: visual-block: test helix-term/tests/test/vim/visual_block.rs::waits is \
                 ignored (ticket 12: needs `o`)",
            ]
        );
    }

    #[test]
    fn gate_2_reports_a_skip_without_a_reason() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write(
            "cases/motions/h.toml",
            "[defaults]\nskip = ['marks']\n\
             [[case]]\nname = 'a'\nskip = ['cursor']\nskip_reason = ' '\n\
             [[case]]\nname = 'b'\n\
             [[product]]\nname = '{x}'\nskip = ['registers.q']\n",
        );
        assert_eq!(
            fixture.reported(&[]),
            [
                "gate 2: motions: cases/motions/h.toml: [defaults]: `skip` without a `skip_reason`",
                "gate 2: motions: cases/motions/h.toml: case `a`: `skip` without a `skip_reason`",
                "gate 2: motions: cases/motions/h.toml: product `{x}`: `skip` without a \
                 `skip_reason`",
            ]
        );
    }

    /// The options `shiftwidth` (8) and `wrap` (on).
    fn two_options() -> Vec<SetOption> {
        vec![
            SetOption {
                name: "shiftwidth".into(),
                short: "sw".into(),
                default: Value::Integer(8),
            },
            SetOption {
                name: "wrap".into(),
                short: String::new(),
                default: Value::Boolean(true),
            },
        ]
    }

    #[test]
    fn gate_4_counts_only_departures_from_the_oracle() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        let names = ["nu", "rnu", "et", "sw", "ts", "so"];
        let options: Vec<_> = set_options()
            .into_iter()
            .filter(|option| names.contains(&option.short.as_str()))
            .collect();
        fixture.write(
            "cases/options/defaults.toml",
            "[[case]]\nname = 'a'\n\
             options = { nu = false, rnu = false, et = false, sw = 8, ts = 8, so = 0 }\n",
        );
        assert_eq!(fixture.reported(&options).len(), names.len());

        fixture.write(
            "cases/options/overrides.toml",
            "[[case]]\nname = 'b'\n\
             options = { nu = true, rnu = true, et = true, sw = 4, ts = 4, so = 3 }\n",
        );
        assert_eq!(fixture.reported(&options), [] as [&str; 0]);
    }

    #[test]
    fn gate_4_passes_when_every_option_has_a_non_default_case_or_a_named_test() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        // by its short name, in one case of a file
        fixture.write(
            "cases/options/shift.toml",
            "[[case]]\nname = 'a'\n[[case]]\nname = 'b'\noptions = { sw = 2 }\n",
        );
        fixture.write(
            "options.toml",
            "[hand_written]\nwrap = 'tests/vim/options.rs::passes'\n",
        );
        fixture.write_in_repo("tests/vim/options.rs", TESTS);
        assert_eq!(fixture.reported(&two_options()), [] as [&str; 0]);

        // in the defaults of a file with a case, or in a product
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write(
            "cases/options/shift.toml",
            "[defaults]\noptions = { shiftwidth = 2 }\n[[case]]\nname = 'a'\n",
        );
        fixture.write(
            "cases/options/wrap.toml",
            "[[product]]\nname = '{x}'\noptions = { wrap = false }\n",
        );
        assert_eq!(fixture.reported(&two_options()), [] as [&str; 0]);
    }

    #[test]
    fn gate_4_reports_an_option_with_no_non_default_case_and_no_named_test() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write(
            "cases/options/shift.toml",
            // the default value pins nothing, and a case may take back what
            // the defaults of its file set
            "[defaults]\noptions = { wrap = false }\n\
             [[case]]\nname = 'a'\noptions = { shiftwidth = 8, wrap = true }\n",
        );
        // the defaults of another file are not this file's
        fixture.write("cases/options/zz.toml", "[[case]]\nname = 'a'\n");
        assert_eq!(
            fixture.reported(&two_options()),
            [
                "gate 4: options: option `shiftwidth` has neither a Conformance case under a \
                 non-default value nor a named Hand-written test",
                "gate 4: options: option `wrap` has neither a Conformance case under a \
                 non-default value nor a named Hand-written test",
            ]
        );
    }

    #[test]
    fn gate_4_reports_an_option_whose_named_test_does_not_exist_or_is_ignored() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write(
            "options.toml",
            "[hand_written]\nshiftwidth = 'tests/vim/options.rs::gone'\n\
             wrap = 'tests/vim/options.rs::waits'\n",
        );
        fixture.write_in_repo("tests/vim/options.rs", TESTS);
        assert_eq!(
            fixture.reported(&two_options()),
            [
                "gate 4: options: option `shiftwidth` has no Conformance case under a \
                 non-default value, and its Hand-written test `tests/vim/options.rs::gone` \
                 does not exist",
                "gate 4: options: option `wrap` has no Conformance case under a non-default \
                 value, and its Hand-written test `tests/vim/options.rs::waits` is ignored",
            ]
        );
    }

    #[test]
    fn fails_when_the_options_file_names_no_option_of_the_set_list() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write(
            "options.toml",
            "[hand_written]\ncompleteopt = 'tests/vim/options.rs::passes'\n",
        );
        let problems = fixture.reported(&[]);
        assert_eq!(
            problems,
            ["options.toml: `completeopt` is not an option of the `:set` list"]
        );
    }

    #[test]
    fn fails_when_a_referenced_case_is_missing() {
        let family = entry("h", "status = 'supported'\ncases = ['motions/h.toml']");
        let fixture = Fixture::new(&family);
        fixture.write("goldens/motions/h.json", "");
        assert_eq!(
            fixture.problem(),
            "motions.toml: normal `h`: case cases/motions/h.toml is missing"
        );
    }

    #[test]
    fn fails_when_a_referenced_golden_is_missing() {
        let family = entry("h", "status = 'supported'\ncases = ['motions/h.toml']");
        let fixture = Fixture::new(&family);
        fixture.write("cases/motions/h.toml", "");
        // the Golden of another case does not count
        fixture.write("goldens/motions/hh.json", "");
        assert_eq!(
            fixture.problem(),
            "motions.toml: normal `h`: Golden goldens/motions/h.* is missing for case \
             cases/motions/h.toml"
        );
    }

    #[test]
    fn fails_when_a_case_path_leaves_the_cases_directory() {
        let family = entry(
            "h",
            "status = 'supported'\ncases = ['../matrix/motions.toml']",
        );
        let fixture = Fixture::new(&family);
        assert!(fixture.problem().contains("must be a path relative to"));
    }

    #[test]
    fn fails_when_an_entry_is_listed_twice() {
        let fixture = Fixture::new(&entry("h", "status = 'excluded'\nreason = 'Select mode'"));
        fixture.write(
            "matrix/search.toml",
            &entry("h", "status = 'excluded'\nreason = 'Select mode'"),
        );
        assert_eq!(
            fixture.problem(),
            "search.toml: normal `h`: listed more than once (also in motions.toml)"
        );
    }

    #[test]
    fn the_same_keys_in_two_modes_are_two_entries() {
        let family = [
            entry("h", "status = 'excluded'\nreason = 'Select mode'"),
            entry("h", "status = 'excluded'\nreason = 'Select mode'")
                .replace("'normal'", "'visual'"),
        ]
        .concat();
        let fixture = Fixture::new(&family);
        assert_eq!(fixture.check().map(|report| report.entries), Ok(2));
    }

    #[test]
    fn fails_on_an_incomplete_or_misspelt_entry() {
        let fixture = Fixture::new(
            "[[entry]]\nmode = 'normal'\nkeys = 'h'\nstatus = 'excluded'\nreasn = 'x'\n",
        );
        let problems = fixture.check().unwrap_err();
        for expected in [
            "unknown key `reasn`",
            "no `tag`",
            "no `description`",
            "no owning `ticket` number",
            "Excluded without a reason",
        ] {
            let message = format!("motions.toml: normal `h`: {expected}");
            assert!(problems.contains(&message), "{expected}: {problems:#?}");
        }

        let fixture = Fixture::new(
            &entry("h", "status = 'excluded'\nreason = 'Select mode'").replace("normal", "select"),
        );
        assert!(fixture
            .check()
            .unwrap_err()
            .contains(&"motions.toml: select `h`: unknown mode `select`".to_string()));
    }

    #[test]
    fn fails_on_a_file_that_is_not_toml() {
        let fixture = Fixture::new("[[entry");
        assert!(fixture.problem().starts_with("motions.toml: "));
    }

    /// The matrix check as part of `cargo test --workspace`.
    #[test]
    fn the_repository_matrix_passes() {
        let report = match check(&crate::path::conformance(), &set_options()) {
            Ok(report) => report,
            Err(problems) => panic!("matrix check failed:\n{}", problems.join("\n")),
        };
        assert!(report.entries > 700, "{report}");
    }
}
