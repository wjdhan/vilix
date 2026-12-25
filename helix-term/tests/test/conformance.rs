//! The Conformance replay harness.
//!
//! Replays every Conformance case under `conformance/cases/` on an in-memory
//! application, through the application key seam, and compares the state the
//! keys leave with the case's Golden under `conformance/goldens/`. The formats
//! are documented in `conformance/README.md`.
//!
//! Nothing here runs Neovim: Goldens are written by
//! `conformance/generate/generate.py` and committed. That script expands and
//! digests cases exactly as this file does; the digest in each Golden is what
//! catches the two drifting apart.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use anyhow::{anyhow, bail, ensure, Context};
use helix_core::{
    graphemes::next_grapheme_boundary,
    syntax::config::{AutoPairConfig, SoftWrap},
    Selection,
};
use helix_term::application::Application;
use helix_view::{
    document::Mode,
    editor::LineEndingConfig,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    options::ORACLE_DEFAULTS,
    register::RegisterKind,
};
use serde::Deserialize;
use tokio_stream::wrappers::UnboundedReceiverStream;

use helix_loader::workspace_trust::WorkspaceTrust;

use super::helpers;

/// The Oracle the Goldens must come from.
const ORACLE: &str = "nvim 0.11";
/// The screen of the Oracle: columns and lines.
const SIZE: (u16, u16) = (80, 24);
/// The registers a Golden records when a case touches them.
const REGISTERS: &str = "\"0123456789abcdefghijklmnopqrstuvwxyz-.:/";
/// The marks a Golden records when a case sets or moves them.
const MARKS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'\"[]^.<>";
/// How the generator is run, for messages.
const GENERATE: &str = "conformance/generate/generate.py";
/// The environment variable that narrows the replay to the case files a glob
/// matches. Unset or empty, every case file is replayed.
const ONLY: &str = "VILIX_CONFORMANCE";

fn conformance_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../conformance")
}

// ---------------------------------------------------------------------------
// Conformance cases
// ---------------------------------------------------------------------------

/// The value a case pins an option to.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
enum OptionValue {
    Bool(bool),
    Int(i64),
    Str(String),
}

impl std::fmt::Display for OptionValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptionValue::Bool(value) => write!(f, "{value}"),
            OptionValue::Int(value) => write!(f, "{value}"),
            OptionValue::Str(value) => write!(f, "{value}"),
        }
    }
}

type Options = BTreeMap<String, OptionValue>;

/// How long the application of a case has nothing to do before the harness
/// reads its state. The keys of a case are all in the queue when its event
/// loop starts, and the loop takes every one of them before it looks at this
/// timer, so the time only has to cover what a key leaves running in the
/// background. No case does: every one also passes with 1 ms here. The
/// editor's own value (250 ms) was more than all the rest of a case.
const IDLE: Duration = Duration::from_millis(10);

/// How long the replay of one case may take. A case takes well under a
/// second; one that is still running after this is in an endless loop.
const CASE_BOUND: Duration = Duration::from_secs(60);

/// One Conformance case, with the defaults of its file applied.
#[derive(Clone, Debug, PartialEq)]
struct Case {
    name: String,
    /// The initial buffer text; it ends with a newline.
    buffer: String,
    /// The initial cursor: line from 1, byte column from 0.
    cursor: (usize, usize),
    /// The keys, in vim key notation.
    keys: String,
    /// The option values the case pins, by vim option name.
    options: Options,
    /// The Golden fields the case does not compare.
    skip: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    buffer: Option<String>,
    cursor: Option<(usize, usize)>,
    #[serde(default)]
    options: Options,
    #[serde(default)]
    skip: Vec<String>,
    /// Why the fields in `skip` are not compared. The matrix check asks for
    /// it; the harness only lets it be written.
    #[allow(dead_code)]
    skip_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCase {
    name: String,
    #[serde(default)]
    keys: String,
    buffer: Option<String>,
    cursor: Option<(usize, usize)>,
    #[serde(default)]
    options: Options,
    #[serde(default)]
    skip: Vec<String>,
    /// Why the fields in `skip` are not compared. The matrix check asks for
    /// it; the harness only lets it be written.
    #[allow(dead_code)]
    skip_reason: Option<String>,
}

/// The compact form: one case per combination of one point of each axis.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProduct {
    name: String,
    keys: String,
    buffer: Option<String>,
    cursor: Option<(usize, usize)>,
    #[serde(default)]
    options: Options,
    #[serde(default)]
    skip: Vec<String>,
    #[allow(dead_code)]
    skip_reason: Option<String>,
    axes: Vec<Vec<BTreeMap<String, String>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    #[serde(default)]
    defaults: Defaults,
    #[serde(default)]
    case: Vec<RawCase>,
    #[serde(default)]
    product: Vec<RawProduct>,
}

/// Replaces `{word}` where `word` is a placeholder; any other `{` is a key.
fn substitute(template: &str, values: &BTreeMap<&str, &str>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let word_len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let value = (word_len > 0 && after[word_len..].starts_with('}'))
            .then(|| values.get(&after[..word_len]))
            .flatten();
        match value {
            Some(value) => {
                out.push_str(value);
                rest = &after[word_len + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The cases of a `[[product]]`, first axis outermost.
fn expand(product: RawProduct) -> anyhow::Result<Vec<RawCase>> {
    ensure!(
        !product.axes.is_empty() && product.axes.iter().all(|axis| !axis.is_empty()),
        "product `{}`: `axes` must be a list of axes, each a non-empty list of tables of strings",
        product.name
    );
    let mut combinations: Vec<BTreeMap<&str, &str>> = vec![BTreeMap::new()];
    for axis in &product.axes {
        combinations = combinations
            .iter()
            .flat_map(|values| {
                axis.iter().map(move |point| {
                    let mut values = values.clone();
                    values.extend(point.iter().map(|(k, v)| (k.as_str(), v.as_str())));
                    values
                })
            })
            .collect();
    }
    Ok(combinations
        .iter()
        .map(|values| RawCase {
            name: substitute(&product.name, values),
            keys: substitute(&product.keys, values),
            buffer: product.buffer.clone(),
            cursor: product.cursor,
            options: product.options.clone(),
            skip: product.skip.clone(),
            skip_reason: None,
        })
        .collect())
}

/// Whether `field` names something a Golden records: `text`, `cursor`,
/// `mode`, `registers`, `registers.<name>`, `marks`, `marks.<name>`,
/// `topline`, `layout`, `tabs` or `folds`.
fn is_field(field: &str) -> bool {
    const WHOLE: [&str; 9] = [
        "text",
        "cursor",
        "mode",
        "registers",
        "marks",
        "topline",
        "layout",
        "tabs",
        "folds",
    ];
    let one_name = |prefix| {
        field
            .strip_prefix(prefix)
            .is_some_and(|name: &str| name.chars().count() == 1)
    };
    WHOLE.contains(&field) || one_name("registers.") || one_name("marks.")
}

fn resolve(raw: RawCase, defaults: &Defaults) -> anyhow::Result<Case> {
    let name = raw.name;
    ensure!(!name.is_empty(), "a case needs a name");

    let mut buffer = raw
        .buffer
        .or_else(|| defaults.buffer.clone())
        .unwrap_or_default();
    if !buffer.ends_with('\n') {
        buffer.push('\n');
    }

    let cursor = raw.cursor.or(defaults.cursor).unwrap_or((1, 0));
    let on_a_character = cursor.0 >= 1
        && buffer.lines().nth(cursor.0 - 1).is_some_and(|line| {
            cursor.1 <= line.len().saturating_sub(1) && line.is_char_boundary(cursor.1)
        });
    ensure!(
        on_a_character,
        "case `{name}`: the cursor [{}, {}] is not on a character of the buffer",
        cursor.0,
        cursor.1
    );

    let mut options = defaults.options.clone();
    options.extend(raw.options);

    let mut skip = defaults.skip.clone();
    skip.extend(raw.skip);
    if let Some(unknown) = skip.iter().find(|field| !is_field(field)) {
        bail!("case `{name}`: `{unknown}` in `skip` is not a Golden field");
    }

    Ok(Case {
        name,
        buffer,
        cursor,
        keys: raw.keys,
        options,
        skip,
    })
}

/// The Conformance cases of a case file, in order: the `[[case]]` tables,
/// then the expansion of each `[[product]]`.
fn parse_cases(source: &str) -> anyhow::Result<Vec<Case>> {
    // A checkout may give the file CRLF line ends; a line break written in a
    // buffer is a newline all the same. (A case that wants a CR writes `\r`.)
    let file: CaseFile = toml::from_str(&source.replace("\r\n", "\n"))?;
    let mut raws = file.case;
    for product in file.product {
        raws.extend(expand(product)?);
    }
    let mut cases = Vec::new();
    let mut names = BTreeSet::new();
    for raw in raws {
        let case = resolve(raw, &file.defaults)?;
        ensure!(
            names.insert(case.name.clone()),
            "two cases are named `{}`",
            case.name
        );
        cases.push(case);
    }
    ensure!(!cases.is_empty(), "the file has no case");
    Ok(cases)
}

/// Identifies the input a Golden was generated from (FNV-1a, 64 bit). The
/// generator computes the same value; a Golden with another one is stale.
fn digest(case: &Case) -> String {
    let mut parts = vec![
        case.buffer.clone(),
        case.cursor.0.to_string(),
        case.cursor.1.to_string(),
        case.keys.clone(),
    ];
    parts.extend(
        case.options
            .iter()
            .map(|(name, value)| format!("{name}={value}")),
    );
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in parts.join("\0").bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

// ---------------------------------------------------------------------------
// Goldens and state
// ---------------------------------------------------------------------------

/// A register a case touched. `kind` is `charwise`, `linewise` or
/// `blockwise <width>`; `None` when the application cannot tell, which never
/// equals what a Golden records.
#[derive(Clone, Debug, PartialEq)]
struct Register {
    text: String,
    kind: Option<String>,
}

/// The windows of the current tab page as `[row, column, width, height]` of
/// their text area on the screen, sorted, and the index of the current one.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Layout {
    current: usize,
    windows: Vec<[u16; 4]>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            current: 0,
            windows: vec![[0, 0, SIZE.0, SIZE.1 - 2]],
        }
    }
}

/// What a Golden records, and what the harness observes of the application.
///
/// A missing observed field fails the replay.
#[derive(Clone, Debug, PartialEq)]
struct State {
    text: String,
    /// Line from 1, byte column from 0.
    cursor: (usize, usize),
    mode: String,
    /// The registers the case touched.
    registers: BTreeMap<char, Register>,
    /// The marks the case set, as line from 1 and byte column from 0.
    marks: Option<BTreeMap<char, (usize, usize)>>,
    /// The first buffer line the current window shows, from 1.
    topline: usize,
    layout: Layout,
    /// The number of tab pages and the current one, from 1.
    tabs: Option<(usize, usize)>,
    /// The closed folds of the current window, as first and last line.
    folds: Option<Vec<(usize, usize)>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoldenRegister {
    text: String,
    #[serde(rename = "type")]
    kind: String,
    width: Option<usize>,
}

fn default_mode() -> String {
    "normal".into()
}

fn default_topline() -> usize {
    1
}

fn default_tabs() -> (usize, usize) {
    (1, 1)
}

/// One case of a Golden file. A field the file leaves out has the value of a
/// case that only edits text: Normal mode, nothing touched, one window
/// showing the buffer from its first line, one tab page, no closed fold.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Golden {
    name: String,
    input: String,
    text: String,
    cursor: (usize, usize),
    #[serde(default = "default_mode")]
    mode: String,
    #[serde(default)]
    registers: BTreeMap<char, GoldenRegister>,
    #[serde(default)]
    marks: BTreeMap<char, (usize, usize)>,
    #[serde(default = "default_topline")]
    topline: usize,
    #[serde(default)]
    layout: Layout,
    #[serde(default = "default_tabs")]
    tabs: (usize, usize),
    #[serde(default)]
    folds: Vec<(usize, usize)>,
}

impl Golden {
    fn state(&self) -> State {
        State {
            text: self.text.clone(),
            cursor: self.cursor,
            mode: self.mode.clone(),
            registers: self
                .registers
                .iter()
                .map(|(name, register)| {
                    let kind = match register.width {
                        Some(width) => format!("{} {width}", register.kind),
                        None => register.kind.clone(),
                    };
                    let register = Register {
                        text: register.text.clone(),
                        kind: Some(kind),
                    };
                    (*name, register)
                })
                .collect(),
            marks: Some(self.marks.clone()),
            topline: self.topline,
            layout: self.layout.clone(),
            tabs: Some(self.tabs),
            folds: Some(self.folds.clone()),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoldenFile {
    oracle: String,
    cases: Vec<Golden>,
}

/// Pairs each case of a case file with its Golden, or says what is wrong with
/// the Golden file: wrong Oracle, a case without a Golden, a Golden generated
/// from another input, a Golden without a case.
fn pair<'a>(
    cases: &'a [Case],
    goldens: &'a GoldenFile,
) -> Result<Vec<(&'a Case, &'a Golden)>, Vec<String>> {
    let mut problems = Vec::new();
    if goldens.oracle != ORACLE {
        problems.push(format!(
            "the Goldens come from `{}`, not from the Oracle `{ORACLE}`",
            goldens.oracle
        ));
    }
    let mut pairs = Vec::new();
    for case in cases {
        match goldens.cases.iter().find(|golden| golden.name == case.name) {
            None => problems.push(format!("case `{}` has no Golden", case.name)),
            Some(golden) if golden.input != digest(case) => problems.push(format!(
                "the Golden of case `{}` is stale: the case changed after it was generated",
                case.name
            )),
            Some(golden) => pairs.push((case, golden)),
        }
    }
    for golden in &goldens.cases {
        if !cases.iter().any(|case| case.name == golden.name) {
            problems.push(format!("the Golden `{}` has no case", golden.name));
        }
    }
    if problems.is_empty() {
        Ok(pairs)
    } else {
        Err(problems)
    }
}

// ---------------------------------------------------------------------------
// Comparing
// ---------------------------------------------------------------------------

/// One Golden field on which the application and the Oracle disagree.
#[derive(Debug, PartialEq)]
struct Difference {
    field: String,
    expected: String,
    actual: String,
}

fn skipped(skip: &[String], field: &str) -> bool {
    skip.iter().any(|skip| {
        skip == field
            || field
                .strip_prefix(skip.as_str())
                .is_some_and(|rest| rest.starts_with('.') && !skip.contains('.'))
    })
}

fn show_register(register: Option<&Register>) -> String {
    match register {
        None => "untouched".into(),
        Some(Register {
            text,
            kind: Some(kind),
        }) => format!("{text:?} ({kind})"),
        Some(Register { text, kind: None }) => format!("{text:?}"),
    }
}

/// What a field the application does not produce is reported as.
const NOT_PRODUCED: &str = "not produced by vilix";

/// Compare the Golden and observed state, except for the case's explicit skips.
fn differences(expected: &State, actual: &State, skip: &[String]) -> Vec<Difference> {
    let mut out = Vec::new();
    let mut differ = |field: &str, same: bool, expected: String, actual: String| {
        if !same && !skipped(skip, field) {
            out.push(Difference {
                field: field.into(),
                expected,
                actual,
            });
        }
    };
    macro_rules! compare {
        ($field:literal, $expected:expr, $actual:expr) => {
            differ(
                $field,
                $expected == $actual,
                format!("{:?}", $expected),
                format!("{:?}", $actual),
            )
        };
    }

    compare!("text", expected.text, actual.text);
    compare!("cursor", expected.cursor, actual.cursor);
    compare!("mode", expected.mode, actual.mode);

    let names: BTreeSet<char> = expected
        .registers
        .keys()
        .chain(actual.registers.keys())
        .copied()
        .collect();
    for name in names {
        let (golden, register) = (expected.registers.get(&name), actual.registers.get(&name));
        let same = match (golden, register) {
            (Some(golden), Some(register)) => {
                golden.text == register.text && golden.kind == register.kind
            }
            _ => false,
        };
        differ(
            &format!("registers.{name}"),
            same,
            show_register(golden),
            show_register(register),
        );
    }

    let mut missing_fields = Vec::new();
    // A case may skip comparing a value, not producing the field itself.
    let missing = |field: &str, expected| Difference {
        field: field.into(),
        expected,
        actual: NOT_PRODUCED.into(),
    };

    if actual.marks.is_none() {
        missing_fields.push(missing(
            "marks",
            format!("{:?}", expected.marks.clone().unwrap_or_default()),
        ));
    }
    if let (Some(golden), Some(marks)) = (&expected.marks, &actual.marks) {
        let names: BTreeSet<char> = golden.keys().chain(marks.keys()).copied().collect();
        for name in names {
            let show = |mark: Option<&(usize, usize)>| match mark {
                Some(mark) => format!("{mark:?}"),
                None => "not set".into(),
            };
            let (golden, mark) = (golden.get(&name), marks.get(&name));
            differ(
                &format!("marks.{name}"),
                golden == mark,
                show(golden),
                show(mark),
            );
        }
    }

    compare!("topline", expected.topline, actual.topline);
    compare!("layout", expected.layout, actual.layout);
    match (expected.tabs, actual.tabs) {
        (Some(expected), Some(actual)) => compare!("tabs", expected, actual),
        (expected, None) => missing_fields.push(missing(
            "tabs",
            format!("{:?}", expected.unwrap_or(default_tabs())),
        )),
        (None, Some(_)) => {}
    }
    match (&expected.folds, &actual.folds) {
        (Some(expected), Some(actual)) => compare!("folds", expected, actual),
        (expected, None) => missing_fields.push(missing(
            "folds",
            format!("{:?}", expected.clone().unwrap_or_default()),
        )),
        (None, Some(_)) => {}
    }
    out.extend(missing_fields);
    out
}

/// What a failing case prints: the case, its keys, and each differing field
/// with the Oracle's value and the application's.
fn report(file: &str, case: &Case, differences: &[Difference]) -> String {
    let keys = if case.keys.is_empty() {
        "(none)"
    } else {
        &case.keys
    };
    let mut out = format!(
        "{file}: case `{}` differs from its Golden\n  keys: {keys}\n",
        case.name
    );
    for difference in differences {
        let _ = write!(
            out,
            "  {}:\n    expected {}\n    actual   {}\n",
            difference.field, difference.expected, difference.actual
        );
    }
    out
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// The keys of a case. They are written in vim key notation, which the
/// engine reads for its own bindings too: `<Esc>`, `<CR>`, `<C-v>`, `<lt>`
/// for `<`. A `<` that does not start a key name is itself a key, as in `<<`.
fn parse_keys(keys: &str) -> Vec<KeyEvent> {
    helix_term::vim::keys::parse(keys)
}

// ---------------------------------------------------------------------------
// The application
// ---------------------------------------------------------------------------

/// The editor configuration every case runs under: the values of
/// `nvim --clean` for whatever changes what keys do, so that a product default
/// never changes a Golden, and on top of them the options the case pins.
fn pinned_config(options: &Options) -> anyhow::Result<helix_view::editor::Config> {
    use helix_view::options::Value;

    let mut config = helix_view::editor::Config {
        options: ORACLE_DEFAULTS.clone(),
        // the Helix settings that would change a Golden: the Oracle pairs
        // nothing, and draws a wrapped line with no mark and no indent
        auto_pairs: AutoPairConfig::Enable(false),
        soft_wrap: SoftWrap {
            max_indent_retain: Some(0),
            wrap_indicator: Some(String::new()),
            ..Default::default()
        },
        // The Oracle's window is as wide as its text: it has no Helix
        // diagnostics, diff or spacer gutters. Keep the line-number gutter
        // so the number options can turn it on.
        gutters: vec![helix_view::editor::GutterType::LineNumbers].into(),
        default_line_ending: LineEndingConfig::LF,
        idle_timeout: IDLE,
        ..helpers::test_editor_config()
    };
    for (name, value) in options {
        let pinned = match value {
            OptionValue::Bool(value) => Value::Bool(*value),
            OptionValue::Int(value) => Value::Number(*value),
            OptionValue::Str(value) => Value::String(value.clone()),
        };
        // `filetype` belongs to a buffer and cannot be given as a start value
        ensure!(
            helix_view::options::Opt::named(name) != Some(helix_view::options::Opt::Filetype),
            "the harness cannot pin the option `{name}`"
        );
        let (opt, pinned) = helix_term::vim::options::checked(name, pinned).map_err(|error| {
            anyhow!("the option `{name}` cannot be pinned to `{value}`: {error}")
        })?;
        config.options.set(opt, pinned);
    }
    Ok(config)
}

/// Everything [`observe`] reads, before it is narrowed to what a case touched.
struct Snapshot {
    state: State,
    registers: BTreeMap<char, Register>,
}

/// Reads the application's state as a Golden records it.
///
/// This is the one place that knows where the application keeps each field.
/// Fields it cannot read yet are `None` in the [`State`].
fn observe(app: &mut Application) -> Snapshot {
    let command_line = app.command_line_active();
    let editor = &app.editor;
    let (view, doc) = helix_view::current_ref!(editor);
    let text = doc.text().slice(..);

    let head = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(head);
    let column = text.char_to_byte(head) - text.line_to_byte(line);

    let mode = match editor.mode() {
        _ if command_line => "cmdline",
        // a backwards range waits for the answer to its question
        _ if editor.ex.question.is_some() => "prompt",
        // so does a substitute command for the answer to its own
        _ if editor.ex.confirming.is_some() => "prompt",
        Mode::Normal if editor.insert_normal => "insert-normal",
        Mode::Normal => "normal",
        Mode::Visual => "visual",
        Mode::VisualLine => "visual-line",
        Mode::VisualBlock => "visual-block",
        Mode::Insert => match editor.replace_mode() {
            None => "insert",
            Some(helix_view::editor::ReplaceMode::Replace) => "replace",
            Some(helix_view::editor::ReplaceMode::Virtual) => "virtual-replace",
        },
        Mode::OperatorPending => "operator-pending",
    };

    let registers = REGISTERS
        .chars()
        .filter_map(|name| {
            let content = editor.registers.content(Some(name), editor)?;
            let kind = match content.kind {
                RegisterKind::Charwise => "charwise".into(),
                RegisterKind::Linewise => "linewise".into(),
                RegisterKind::Blockwise { width } => format!("blockwise {width}"),
            };
            let register = Register {
                text: content.text,
                kind: Some(kind),
            };
            Some((name, register))
        })
        .collect();

    let marks = MARKS
        .chars()
        .filter_map(|name| {
            if matches!(name, '<' | '>') {
                let (line, col) = doc.marks.visual_endpoints()[usize::from(name == '>')]?;
                return Some((name, (line + 1, col)));
            }
            match helix_term::vim::marks::place(editor, name)? {
                helix_term::vim::marks::Place::Here((line, column)) => {
                    Some((name, (line + 1, column)))
                }
                helix_term::vim::marks::Place::Elsewhere {
                    pos: (line, column),
                    ..
                } => Some((name, (line + 1, column))),
            }
        })
        .collect();

    let mut windows: Vec<_> = editor
        .tree
        .views()
        .map(|(view, focused)| {
            // without the status line, if the window has one
            let area = view.area.clip_bottom(u16::from(view.status_line));
            ([area.y, area.x, area.width, area.height], focused)
        })
        .collect();
    windows.sort();
    let layout = Layout {
        current: windows
            .iter()
            .position(|(_, focused)| *focused)
            .unwrap_or(0),
        windows: windows.into_iter().map(|(window, _)| window).collect(),
    };

    let state = State {
        text: text.to_string(),
        cursor: (line + 1, column),
        mode: mode.into(),
        registers: BTreeMap::new(),
        marks: Some(marks),
        topline: text.char_to_line(doc.view_offset(view.id).anchor) + 1,
        layout,
        tabs: Some((editor.tree.tab_count(), editor.tree.tab_index() + 1)),
        folds: Some(
            doc.folds(view.id)
                .map(|folds| folds.closed(view.folds_shown(doc)))
                .unwrap_or_default()
                .into_iter()
                .map(|(first, last)| (first + 1, last + 1))
                .collect(),
        ),
    };
    Snapshot { state, registers }
}

#[cfg(not(windows))]
fn resize_event() -> termina::event::Event {
    termina::event::Event::WindowResized(termina::WindowSize {
        cols: SIZE.0,
        rows: SIZE.1,
        pixel_width: None,
        pixel_height: None,
    })
}

#[cfg(windows)]
fn resize_event() -> crossterm::event::Event {
    crossterm::event::Event::Resize(SIZE.0, SIZE.1)
}

/// Feeds the keys of `case` to a fresh in-memory application and returns the
/// state they leave.
async fn replay(case: &Case) -> anyhow::Result<State> {
    replay_and_check(case, |_| {}).await
}

/// Also let a Hand-written test inspect what a Golden cannot record.
async fn replay_and_check(case: &Case, check: impl FnOnce(&Application)) -> anyhow::Result<State> {
    let mut config = helpers::test_config();
    config.editor = pinned_config(&case.options)?;
    // One language loader for every case: to build one takes longer than
    // all the rest of a case. A case reads it and changes nothing in it.
    static LOADER: OnceLock<Arc<helix_core::syntax::Loader>> = OnceLock::new();
    let loader = LOADER.get_or_init(|| Arc::new(helpers::test_syntax_loader(None)));
    let mut app = Application::with_loader(
        Default::default(),
        config,
        Arc::clone(loader),
        WorkspaceTrust::fully_trusted(),
    )?;

    app.editor.option_defaults = &ORACLE_DEFAULTS;

    // the window has the size of the Oracle's before it shows the text: a
    // window that changes its height later scrolls its text
    app.editor
        .resize(helix_view::graphics::Rect::new(0, 0, SIZE.0, SIZE.1 - 1));
    let scrolloff = app.editor.options.scrolloff();
    {
        let (view, doc) = helix_view::current!(app.editor);
        let transaction = helix_core::Transaction::change(
            doc.text(),
            [(0, doc.text().len_chars(), Some(case.buffer.as_str().into()))].into_iter(),
        );
        doc.apply(&transaction, view.id);
        let text = doc.text().slice(..);
        let line = text
            .try_line_to_byte(case.cursor.0 - 1)
            .map_err(|_| anyhow!("the cursor is outside the buffer"))?;
        let cursor = text.byte_to_char(line + case.cursor.1);
        let selection = Selection::single(cursor, next_grapheme_boundary(text, cursor));
        doc.set_selection(view.id, selection);
        // the initial text is no change: undo must not take it away
        doc.append_changes_to_history(view);
        doc.history.set(helix_core::history::History::default());
        // the generator sets the text of the Oracle's buffer: its one empty
        // line is a line, not that of a buffer that holds none
        doc.set_has_lines();
        // Installing the case text also leaves the original empty first line
        // available to `U`, independently of ordinary undo history.
        doc.line_undo = Some(helix_view::document::LineUndo {
            line: 0,
            text: String::new(),
            column: 0,
        });
        // nor does it set a mark, and it deletes the one a buffer begins with
        doc.marks = Default::default();
        doc.marks.delete('"');
        view.ensure_cursor_in_view(doc, scrolloff);
    }
    // the folds of `foldmethod=indent` are those of the text
    app.editor.sync_folds();

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut rx_stream = UnboundedReceiverStream::new(rx);

    // registers are what a case can touch without a key leaving a trace
    let before = observe(&mut app);

    // one run of the event loop: it reports idle once, when all is handled
    tx.send(Ok(resize_event()))?;
    for key in parse_keys(&case.keys) {
        tx.send(Ok(helpers::terminal_key(key)))?;
    }
    let running = app.event_loop_until_idle(&mut rx_stream).await;
    let after = running.then(|| observe(&mut app));

    if running {
        check(&app);
        if app.editor.insert_normal {
            // after Insert-mode `CTRL-O` the first `<Esc>` of the keys
            // that quit goes back to Insert mode
            tx.send(Ok(helpers::terminal_key(parse_keys("<Esc>").remove(0))))?;
        }
        helpers::quit(&mut app, &tx, &mut rx_stream).await?;
    }
    helpers::close(&mut app).await?;

    let Snapshot {
        mut state,
        registers,
    } = after.context("the keys made the application exit")?;
    // a register is touched when the keys left it different from before
    state.registers = registers
        .into_iter()
        .filter(|(name, register)| before.registers.get(name) != Some(register))
        .collect();
    if let (Some(marks), Some(initial)) = (&mut state.marks, before.state.marks) {
        marks.retain(|name, pos| initial.get(name) != Some(pos));
    }
    Ok(state)
}

/// A case that is being replayed, as the watchdog reports it.
struct Watched {
    since: Instant,
    file: String,
    name: String,
    keys: String,
}

/// The cases that are being replayed now, by the number `watch` gave them.
static WATCHED: OnceLock<Mutex<BTreeMap<u64, Watched>>> = OnceLock::new();

/// Takes the case out of the watchdog's sight when its replay ends.
struct Watching(u64);

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(watched) = WATCHED.get() {
            watched.lock().unwrap().remove(&self.0);
        }
    }
}

/// The report of every watched case that has run longer than `bound` at `now`.
fn overdue(watched: &BTreeMap<u64, Watched>, now: Instant, bound: Duration) -> Vec<String> {
    watched
        .values()
        .filter(|case| now.saturating_duration_since(case.since) > bound)
        .map(|case| {
            format!(
                "{}: case `{}` (keys: {}) is still running after {} s",
                case.file,
                case.name,
                case.keys,
                bound.as_secs()
            )
        })
        .collect()
}

/// Puts the replay of `case` under the watchdog until the returned value is
/// dropped. A replay that runs longer than `CASE_BOUND` is an endless loop in
/// the application: nothing can stop the thread that spins in it, so the
/// watchdog names the case and ends the test process as failed.
fn watch(file: &str, case: &Case) -> Watching {
    static NEXT: Mutex<u64> = Mutex::new(0);
    let watched = WATCHED.get_or_init(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(watched) = WATCHED.get() else {
                continue;
            };
            let overdue = overdue(&watched.lock().unwrap(), Instant::now(), CASE_BOUND);
            if overdue.is_empty() {
                continue;
            }
            // written straight to the stream: the test's output is captured,
            // and the process ends before the capture is shown
            use std::io::Write as _;
            let mut report = String::from("\nconformance watchdog: a case does not end\n");
            for case in overdue {
                let _ = writeln!(report, "  {case}");
            }
            let mut stderr = std::io::stderr().lock();
            let _ = stderr.write_all(report.as_bytes());
            let _ = stderr.flush();
            std::process::exit(101);
        });
        Mutex::default()
    });
    let mut next = NEXT.lock().unwrap();
    *next += 1;
    watched.lock().unwrap().insert(
        *next,
        Watched {
            since: Instant::now(),
            file: format!("cases/{file}"),
            name: case.name.clone(),
            keys: case.keys.clone(),
        },
    );
    Watching(*next)
}

/// An application takes its event hooks out of its runtime when it is
/// closed: the replay builds thousands of applications, and a hook that
/// stayed would be called for every event of every later one.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_application_leaves_no_hook_in_its_runtime() -> anyhow::Result<()> {
    // this test has a runtime of its own
    assert_eq!(helix_event::hook_count(), 0);
    let mut of_one = None;
    for _ in 0..3 {
        let mut app = helpers::AppBuilder::new()
            .with_input_text("#[o|]#ne\n")
            .build()?;
        let hooks = helix_event::hook_count();
        assert!(hooks > 0, "an application has hooks");
        // as many as the first one had: none of a closed one is left
        assert_eq!(*of_one.get_or_insert(hooks), hooks);
        helpers::test_key_sequence(&mut app, Some("ix<esc>"), None, false).await?;
        assert_eq!(helix_event::hook_count(), 0);
    }
    Ok(())
}

/// How many cases are replayed in one Tokio runtime: the unit the replay
/// hands to a core. An application takes its hooks out of its runtime when
/// it is closed, so a case costs the same wherever it is in its run.
const RUNTIME_CASES: usize = 100;

/// One case file (a path under `conformance/cases/`) with its Goldens.
struct Loaded {
    file: String,
    cases: Vec<Case>,
    goldens: GoldenFile,
}

/// Reads a case file and its Golden file. `Err` is what is wrong with them.
fn load_file(root: &Path, file: &str) -> Result<Loaded, Vec<String>> {
    let prefixed = |problem: String| format!("cases/{file}: {problem}\n");

    let cases = std::fs::read_to_string(root.join("cases").join(file))
        .map_err(anyhow::Error::from)
        .and_then(|source| parse_cases(&source))
        .map_err(|error| vec![prefixed(format!("{error:#}"))])?;

    let golden_path = Path::new("goldens").join(file).with_extension("json");
    let goldens = std::fs::read_to_string(root.join(&golden_path))
        .map_err(|_| anyhow!("no Golden file; run {GENERATE}"))
        .and_then(|source| {
            serde_json::from_str::<GoldenFile>(&source)
                .with_context(|| format!("cannot read {}", golden_path.display()))
        })
        .map_err(|error| vec![prefixed(format!("{error:#}"))])?;

    if let Err(problems) = pair(&cases, &goldens) {
        return Err(problems
            .into_iter()
            .map(|problem| prefixed(format!("{problem}; run {GENERATE}")))
            .collect());
    }
    Ok(Loaded {
        file: file.to_string(),
        cases,
        goldens,
    })
}

/// Replays cases of the case file `file` in one Tokio runtime and returns
/// what failed. It makes the runtime, so it is not called inside one.
fn replay_cases(file: &str, pairs: &[(&Case, &Golden)]) -> Vec<String> {
    let mut failures = Vec::new();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap();
    runtime.block_on(async {
        for (case, golden) in pairs {
            let _watching = watch(file, case);
            match replay(case).await {
                Ok(state) => {
                    let expected = golden.state();
                    let differences = differences(&expected, &state, &case.skip);
                    if !differences.is_empty() {
                        failures.push(report(&format!("cases/{file}"), case, &differences));
                    }
                }
                Err(error) => failures.push(format!(
                    "cases/{file}: case `{}` (keys: {}) could not be replayed: {error:#}\n",
                    case.name, case.keys
                )),
            }
        }
    });
    failures
}

/// What replaying case files gave: how many cases were replayed and compared
/// with their Golden, and what failed.
#[derive(Default)]
struct Replayed {
    cases: usize,
    failures: Vec<String>,
}

/// Whether `text` matches the glob `pattern`: `*` stands for any run of
/// characters, `/` included, and `?` for any one character.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    // the text positions the pattern read so far can end at
    let mut ends = BTreeSet::from([0]);
    for symbol in pattern {
        ends = match symbol {
            '*' => match ends.first() {
                Some(&first) => (first..=text.len()).collect(),
                None => BTreeSet::new(),
            },
            _ => ends
                .into_iter()
                .filter(|&end| end < text.len() && (symbol == '?' || text[end] == symbol))
                .map(|end| end + 1)
                .collect(),
        };
    }
    ends.contains(&text.len())
}

/// The case files (paths under `cases/` without `.toml`) that `only` selects:
/// all of them without a glob, else those whose path matches it. The glob is
/// written as the path of a case file is, with or without the leading
/// `cases/` and the `.toml`: `motions/*`, `cases/engine/dw.toml`.
fn selected<'a>(files: &'a [String], only: Option<&str>) -> Vec<&'a String> {
    let Some(pattern) = only.filter(|pattern| !pattern.is_empty()) else {
        return files.iter().collect();
    };
    let pattern = pattern.strip_prefix("cases/").unwrap_or(pattern);
    let pattern = pattern.strip_suffix(".toml").unwrap_or(pattern);
    files
        .iter()
        .filter(|file| glob_matches(pattern, file))
        .collect()
}

/// The files with `extension` under `directory`, as sorted `/`-separated
/// paths relative to it without the extension.
fn stems(directory: &Path, extension: &str) -> Vec<String> {
    fn walk(directory: &Path, prefix: &str, extension: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                walk(&path, &format!("{prefix}{name}/"), extension, out);
            } else if let Some(stem) = name.strip_suffix(extension) {
                out.push(format!("{prefix}{stem}"));
            }
        }
    }
    let mut out = Vec::new();
    walk(directory, "", extension, &mut out);
    out.sort();
    out
}

/// Every Conformance case in the repository gives, in the application, the
/// state its Golden records.
#[test]
fn conformance_cases_match_their_goldens() {
    let root = conformance_root();
    let cases = stems(&root.join("cases"), ".toml");
    assert!(!cases.is_empty(), "no case file under conformance/cases/");

    let only = std::env::var(ONLY).ok();
    let files = selected(&cases, only.as_deref());
    assert!(
        !files.is_empty(),
        "{ONLY}={} matches no case file under conformance/cases/",
        only.unwrap_or_default()
    );

    // Applications have runtime-local event hooks, so two applications never
    // run concurrently in the same Tokio runtime. The cases are therefore
    // replayed in runs of `RUNTIME_CASES` cases of one file, each run in a
    // runtime of its own, one run per core at a time. The runs are the unit
    // and not the files, because a few case files hold most of the cases.
    let mut loaded = Vec::new();
    let mut unreadable = Replayed::default();
    for file in &files {
        match load_file(&root, &format!("{file}.toml")) {
            Ok(file) => loaded.push(file),
            Err(failures) => unreadable.failures.extend(failures),
        }
    }
    let paired: Vec<(&str, Vec<(&Case, &Golden)>)> = loaded
        .iter()
        .map(|file| {
            let pairs = pair(&file.cases, &file.goldens).unwrap_or_default();
            (file.file.as_str(), pairs)
        })
        .collect();
    let runs: Vec<(&str, &[(&Case, &Golden)])> = paired
        .iter()
        .flat_map(|(file, pairs)| pairs.chunks(RUNTIME_CASES).map(move |run| (*file, run)))
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(runs.len().max(1));
    let queue = std::sync::Mutex::new(runs.iter());
    let mut replayed = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut replayed = Replayed::default();
                    loop {
                        let run = queue.lock().unwrap().next();
                        let Some((file, pairs)) = run else { break };
                        replayed.cases += pairs.len();
                        replayed.failures.extend(replay_cases(file, pairs));
                    }
                    replayed
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    replayed.push(unreadable);
    let replayed_cases: usize = replayed.iter().map(|replayed| replayed.cases).sum();
    let mut failures: Vec<String> = replayed
        .into_iter()
        .flat_map(|replayed| replayed.failures)
        .collect();
    failures.sort_unstable();
    // shown by `cargo integration-test conformance -- --nocapture`
    println!(
        "conformance: replayed {replayed_cases} cases of {} of {} case files, {workers} runs of at most {RUNTIME_CASES} cases at a time",
        files.len(),
        cases.len()
    );
    for golden in stems(&root.join("goldens"), ".json") {
        if !cases.contains(&golden) {
            failures.push(format!(
                "goldens/{golden}.json: no case file cases/{golden}.toml; run {GENERATE}\n"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} Conformance failures:\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Tests of the harness itself
// ---------------------------------------------------------------------------

fn case(keys: &str) -> Case {
    Case {
        name: "a case".into(),
        buffer: "\n".into(),
        cursor: (1, 0),
        keys: keys.into(),
        options: Options::new(),
        skip: Vec::new(),
    }
}

// A Golden cannot record the message left by an Ex line.
async fn check_message(case: &Case, expected: &str) -> anyhow::Result<()> {
    replay_and_check(case, |app| {
        let message = app.editor.get_status().map(|(text, _)| text.as_ref());
        assert_eq!(message, Some(expected), "after {}", case.keys);
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_lists_differences_from_the_oracle() -> anyhow::Result<()> {
    check_message(
        &case(":set nu? rnu? et? sw? ts? so?<CR>"),
        "nonumber  norelativenumber  noexpandtab    shiftwidth=8    tabstop=8    scrolloff=0",
    )
    .await?;
    check_message(&case(":set<CR>"), "--- Options ---").await?;
    check_message(&case(":set nu!<CR>:set<CR>"), "--- Options ---  number").await
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_resets_to_the_oracle() -> anyhow::Result<()> {
    for reset in ["nu&", "nu&vi", "nu&vim", "all&"] {
        let keys = format!(":set nu! {reset}<CR>");
        check_message(&case(&format!("{keys}:set nu?<CR>")), "nonumber").await?;
        check_message(&case(&format!("{keys}:set<CR>")), "--- Options ---").await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_pins_override_startup_but_not_the_oracle() -> anyhow::Result<()> {
    for (keys, expected) in [
        (
            ":set ts? nu? rnu?<CR>",
            "  tabstop=4    number    relativenumber",
        ),
        (
            ":set<CR>",
            "--- Options ---  tabstop=4  number  relativenumber",
        ),
        (
            ":set ts& nu& rnu&<CR>:set ts? nu? rnu?<CR>",
            "  tabstop=8  nonumber  norelativenumber",
        ),
        (":set all&<CR>:set<CR>", "--- Options ---"),
    ] {
        let mut pinned = case(keys);
        pinned.options = Options::from([
            ("tabstop".into(), OptionValue::Int(4)),
            ("number".into(), OptionValue::Bool(true)),
            ("relativenumber".into(), OptionValue::Bool(true)),
        ]);
        check_message(&pinned, expected).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_never_pairs_an_opener() -> anyhow::Result<()> {
    assert_eq!(replay(&case("i(<Esc>")).await?.text, "(\n");
    Ok(())
}

#[test]
fn the_watchdog_names_the_case_that_runs_longer_than_the_bound() {
    let start = Instant::now();
    let watched = |since, name: &str| Watched {
        since,
        file: "cases/ex/range.toml".into(),
        name: name.into(),
        keys: ":1,2d<CR>".into(),
    };
    let cases = BTreeMap::from([
        (1, watched(start, "endless")),
        (2, watched(start + Duration::from_secs(30), "fresh")),
    ]);
    let bound = Duration::from_secs(60);

    assert!(overdue(&cases, start + bound, bound).is_empty());
    assert_eq!(
        overdue(&cases, start + Duration::from_secs(61), bound),
        ["cases/ex/range.toml: case `endless` (keys: :1,2d<CR>) is still running after 60 s"]
    );
}

fn golden(json: &str) -> State {
    serde_json::from_str::<Golden>(json).unwrap().state()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disagreement_is_reported_with_case_keys_field_expected_and_actual() -> anyhow::Result<()>
{
    let case = Case {
        name: "types a word".into(),
        skip: vec!["cursor".into(), "registers".into()],
        ..case("ihello<Esc>")
    };
    let golden = golden(
        r#"{"name":"types a word","input":"","text":"goodbye\n","cursor":[1,6],"mode":"insert","marks":{"[":[1,0],"]":[1,5],".":[1,0],"^":[1,5]}}"#,
    );

    let state = replay(&case).await?;
    let differences = differences(&golden, &state, &case.skip);

    assert_eq!(
        report("cases/selftest/x.toml", &case, &differences),
        concat!(
            "cases/selftest/x.toml: case `types a word` differs from its Golden\n",
            "  keys: ihello<Esc>\n",
            "  text:\n",
            "    expected \"goodbye\\n\"\n",
            "    actual   \"hello\\n\"\n",
            "  mode:\n",
            "    expected \"insert\"\n",
            "    actual   \"normal\"\n",
        )
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_field_the_case_marks_as_not_compared_is_skipped() -> anyhow::Result<()> {
    // The Oracle stores the macro as its internal key codes; the application
    // would store `<Up>` (and today records no macro on `q` at all).
    let golden = golden(
        r#"{"name":"a case","input":"","text":"\n","cursor":[1,0],
            "registers":{"q":{"text":"i\ufffdku\u001b","type":"charwise"}}}"#,
    );
    let state = replay(&case("")).await?;

    let differences = |skip: &[String]| differences(&golden, &state, skip);
    let compared = differences(&[]);
    assert_eq!(
        compared,
        [Difference {
            field: "registers.q".into(),
            expected: "\"i\u{fffd}ku\\u{1b}\" (charwise)".into(),
            actual: "untouched".into(),
        }]
    );

    assert_eq!(differences(&["registers.q".into()]), []);
    assert_eq!(differences(&["registers".into()]), []);
    // another register's skip does not hide it
    assert_eq!(differences(&["registers.a".into()]).len(), 1);
    Ok(())
}

#[test]
fn every_golden_field_is_compared_once_the_application_has_it() {
    let expected = golden(
        r#"{"name":"a","input":"","text":"a\n","cursor":[1,0],"mode":"visual",
            "registers":{"\"":{"text":"a\n","type":"linewise"},"b":{"text":"a","type":"blockwise","width":1}},
            "marks":{"a":[1,0],"<":[1,0]},"topline":3,
            "layout":{"current":1,"windows":[[0,0,40,22],[0,41,39,22]]},
            "tabs":[2,1],"folds":[[1,2]]}"#,
    );
    let actual = State {
        text: "b\n".into(),
        cursor: (1, 1),
        mode: "normal".into(),
        registers: BTreeMap::from([
            (
                '"',
                Register {
                    text: "a\n".into(),
                    kind: Some("charwise".into()),
                },
            ),
            (
                'b',
                Register {
                    text: "a".into(),
                    kind: Some("blockwise 1".into()),
                },
            ),
            (
                'c',
                Register {
                    text: "c".into(),
                    kind: None,
                },
            ),
        ]),
        marks: Some(BTreeMap::from([('a', (2, 0)), ('b', (1, 0))])),
        topline: 1,
        layout: Layout::default(),
        tabs: Some((1, 1)),
        folds: Some(Vec::new()),
    };

    let fields: Vec<_> = differences(&expected, &actual, &[])
        .into_iter()
        .map(|difference| {
            format!(
                "{}: {} / {}",
                difference.field, difference.expected, difference.actual
            )
        })
        .collect();
    assert_eq!(
        fields,
        [
            "text: \"a\\n\" / \"b\\n\"",
            "cursor: (1, 0) / (1, 1)",
            "mode: \"visual\" / \"normal\"",
            "registers.\": \"a\\n\" (linewise) / \"a\\n\" (charwise)",
            "registers.c: untouched / \"c\"",
            "marks.<: (1, 0) / not set",
            "marks.a: (1, 0) / (2, 0)",
            "marks.b: not set / (1, 0)",
            "topline: 3 / 1",
            "layout: Layout { current: 1, windows: [[0, 0, 40, 22], [0, 41, 39, 22]] } / \
             Layout { current: 0, windows: [[0, 0, 80, 22]] }",
            "tabs: (2, 1) / (1, 1)",
            "folds: [(1, 2)] / []",
        ]
    );
}

/// Gate 3: a field a Golden records and vilix does not produce fails the
/// case by name.
#[test]
fn a_golden_field_vilix_does_not_produce_fails() {
    let expected = golden(
        r#"{"name":"closes a fold","input":"","text":"a\nb\n","cursor":[1,0],
            "registers":{"a":{"text":"a\n","type":"linewise"}},
            "marks":{"a":[1,0]},"tabs":[2,1],"folds":[[1,2]]}"#,
    );
    // vilix gives the text, the cursor and the rest, and has no folds
    let actual = State {
        folds: None,
        ..expected.clone()
    };
    let case = Case {
        name: "closes a fold".into(),
        ..case("zfj")
    };

    let failed = differences(&expected, &actual, &[]);
    assert_eq!(
        report("cases/fold/create.toml", &case, &failed),
        concat!(
            "cases/fold/create.toml: case `closes a fold` differs from its Golden\n",
            "  keys: zfj\n",
            "  folds:\n",
            "    expected [(1, 2)]\n",
            "    actual   not produced by vilix\n",
        )
    );
    assert_eq!(differences(&expected, &actual, &["folds".into()]), failed);

    // a Golden that leaves the field out records its default, and fails too
    let plain = golden(r#"{"name":"a","input":"","text":"a\n","cursor":[1,0]}"#);
    let actual = State {
        marks: None,
        tabs: None,
        folds: None,
        ..plain.clone()
    };
    let fields: Vec<_> = differences(&plain, &actual, &[])
        .into_iter()
        .map(|d| format!("{}: {} / {}", d.field, d.expected, d.actual))
        .collect();
    assert_eq!(
        fields,
        [
            "marks: {} / not produced by vilix",
            "tabs: (1, 1) / not produced by vilix",
            "folds: [] / not produced by vilix",
        ]
    );

    // the type of a register is part of what a Golden records
    let untyped = State {
        registers: BTreeMap::from([(
            'a',
            Register {
                text: "a\n".into(),
                kind: None,
            },
        )]),
        ..expected.clone()
    };
    assert_eq!(
        differences(&expected, &untyped, &[]),
        [Difference {
            field: "registers.a".into(),
            expected: "\"a\\n\" (linewise)".into(),
            actual: "\"a\\n\"".into(),
        }]
    );
}

const CASE_FILE: &str = r#"
[defaults]
buffer = "one two\nthree"
options = { shiftwidth = 4, expandtab = true }
skip = ['marks']

[[case]]
name = 'plain'
keys = 'dw'

[[case]]
name = 'own'
buffer = "x\n"
cursor = [1, 0]
options = { shiftwidth = 2, iskeyword = '@,48-57' }
skip = ['registers.q']

[[product]]
name = '{op}{motion}{then}'
keys = '{op}{motion}{finish}{then}{'
cursor = [2, 1]
axes = [
  [{ op = 'd', finish = '' }, { op = 'c', finish = 'X<Esc>' }],
  [{ motion = '}' }],
  [{ then = '' }, { then = '.' }],
]
"#;

#[test]
fn a_case_file_gives_its_cases_and_the_expansion_of_its_products() -> anyhow::Result<()> {
    let cases = parse_cases(CASE_FILE)?;

    let summary: Vec<_> = cases
        .iter()
        .map(|case| format!("{} = {}", case.name, case.keys))
        .collect();
    assert_eq!(
        summary,
        [
            "plain = dw",
            "own = ",
            // `{` and `}` that are no placeholder stay keys
            "d} = d}{",
            "d}. = d}.{",
            "c} = c}X<Esc>{",
            "c}. = c}X<Esc>.{",
        ]
    );

    assert_eq!(cases[0].buffer, "one two\nthree\n");
    assert_eq!(cases[0].cursor, (1, 0));
    assert_eq!(cases[0].skip, ["marks"]);
    assert_eq!(cases[1].buffer, "x\n");
    assert_eq!(
        cases[1].options,
        Options::from([
            ("expandtab".into(), OptionValue::Bool(true)),
            ("iskeyword".into(), OptionValue::Str("@,48-57".into())),
            ("shiftwidth".into(), OptionValue::Int(2)),
        ])
    );
    assert_eq!(cases[1].skip, ["marks", "registers.q"]);
    assert_eq!(cases[2].cursor, (2, 1));

    // the generator computes the same digests: conformance/generate/generate.py
    assert_eq!(digest(&cases[0]), "cfdc968ebaa9cf52");
    assert_eq!(digest(&cases[1]), "b0bddd702c9a9ad6");
    Ok(())
}

#[test]
fn a_glob_narrows_the_replay_to_the_matching_case_files() {
    let files: Vec<String> = [
        "motions/line",
        "motions/word",
        "visual-block/put",
        "visual/grow",
    ]
    .map(String::from)
    .into();
    let only = |glob| selected(&files, glob);

    // unset or empty: everything
    assert_eq!(only(None), files.iter().collect::<Vec<_>>());
    assert_eq!(only(Some("")), files.iter().collect::<Vec<_>>());
    assert_eq!(only(Some("*")), files.iter().collect::<Vec<_>>());

    // one family; a family whose name starts another is not that other
    assert_eq!(only(Some("motions/*")), ["motions/line", "motions/word"]);
    assert_eq!(only(Some("visual/*")), ["visual/grow"]);
    assert_eq!(only(Some("visual*")), ["visual-block/put", "visual/grow"]);

    // one file, written as the generator and the matrix write it
    assert_eq!(only(Some("motions/word")), ["motions/word"]);
    assert_eq!(only(Some("motions/word.toml")), ["motions/word"]);
    assert_eq!(only(Some("cases/motions/word.toml")), ["motions/word"]);
    assert_eq!(only(Some("*/?ord")), ["motions/word"]);
    assert_eq!(only(Some("*/*o*")), ["motions/word", "visual/grow"]);

    // the whole path must match
    assert!(only(Some("motions")).is_empty());
    assert!(only(Some("word")).is_empty());
    assert!(only(Some("motions/wor")).is_empty());
    assert!(only(Some("motions/?")).is_empty());
}

#[test]
fn a_malformed_case_file_is_refused() {
    let error = |source: &str| parse_cases(source).unwrap_err().to_string();

    assert!(error("[[case]]\nname = 'a'\nkey = 'x'").contains("unknown field `key`"));
    assert_eq!(
        error("[[case]]\nname = 'a'\n[[case]]\nname = 'a'"),
        "two cases are named `a`"
    );
    assert_eq!(
        error("[[case]]\nname = 'a'\nskip = ['register.q']"),
        "case `a`: `register.q` in `skip` is not a Golden field"
    );
    assert_eq!(
        error("[[case]]\nname = 'a'\nbuffer = 'ab'\ncursor = [1, 2]"),
        "case `a`: the cursor [1, 2] is not on a character of the buffer"
    );
    assert_eq!(
        error("[[case]]\nname = 'a'\nbuffer = 'ab'\ncursor = [2, 0]"),
        "case `a`: the cursor [2, 0] is not on a character of the buffer"
    );
    assert_eq!(error(""), "the file has no case");
}

#[test]
fn a_case_file_checked_out_with_crlf_line_ends_gives_the_same_cases() -> anyhow::Result<()> {
    assert_eq!(
        parse_cases(&CASE_FILE.replace('\n', "\r\n"))?,
        parse_cases(CASE_FILE)?
    );
    Ok(())
}

#[test]
fn a_golden_file_that_does_not_fit_its_cases_is_refused() -> anyhow::Result<()> {
    let cases = parse_cases("[[case]]\nname = 'a'\n[[case]]\nname = 'b'\nkeys = 'x'")?;
    let goldens = |oracle: &str, a: &str| GoldenFile {
        oracle: oracle.into(),
        cases: ["a", "old"]
            .into_iter()
            .map(|name| Golden {
                name: name.into(),
                input: a.into(),
                ..serde_json::from_str(r#"{"name":"","input":"","text":"\n","cursor":[1,0]}"#)
                    .unwrap()
            })
            .collect(),
    };

    assert_eq!(
        pair(&cases, &goldens("nvim 0.10", "0")).unwrap_err(),
        [
            "the Goldens come from `nvim 0.10`, not from the Oracle `nvim 0.11`",
            "the Golden of case `a` is stale: the case changed after it was generated",
            "case `b` has no Golden",
            "the Golden `old` has no case",
        ]
    );

    let mut fitting = goldens(ORACLE, &digest(&cases[0]));
    fitting.cases[1].name = "b".into();
    fitting.cases[1].input = digest(&cases[1]);
    assert_eq!(pair(&cases, &fitting).unwrap().len(), 2);
    Ok(())
}

#[test]
fn keys_are_read_in_vim_key_notation() {
    let key = |code, modifiers| KeyEvent { code, modifiers };
    let plain = |c| key(KeyCode::Char(c), KeyModifiers::NONE);
    let ctrl = |c| key(KeyCode::Char(c), KeyModifiers::CONTROL);

    assert_eq!(
        parse_keys("ia<Esc><CR><lt>"),
        [
            plain('i'),
            plain('a'),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            plain('<'),
        ]
    );
    assert_eq!(
        parse_keys("<C-v><C-W><c-]><C--><S-Tab><M-x><C-S-Left><F5>"),
        [
            ctrl('v'),
            ctrl('w'),
            ctrl(']'),
            ctrl('-'),
            key(KeyCode::Tab, KeyModifiers::SHIFT),
            key(KeyCode::Char('x'), KeyModifiers::ALT),
            key(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
            key(KeyCode::F(5), KeyModifiers::NONE),
        ]
    );
    // a `<` that starts no key name is a key: `<<`, `d<x>`, `>` alone
    assert_eq!(
        parse_keys("<<>한<x>"),
        [
            plain('<'),
            plain('<'),
            plain('>'),
            plain('한'),
            plain('<'),
            plain('x'),
            plain('>'),
        ]
    );
}
