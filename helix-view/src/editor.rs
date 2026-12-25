use crate::options::{self, Opt, Options};
use crate::quickfix::Which;
use crate::{
    annotations::diagnostics::{DiagnosticFilter, InlineDiagnosticsConfig},
    clipboard::ClipboardProvider,
    document::{
        DocumentOpenError, DocumentSavedEventFuture, DocumentSavedEventResult, Mode, SavePoint,
    },
    events::{DocumentDidClose, DocumentDidOpen, DocumentFocusLost},
    graphics::{CursorKind, Rect},
    handlers::Handlers,
    info::Info,
    input::KeyEvent,
    register::Registers,
    theme::{self, Theme},
    tree::{self, Tree},
    Document, DocumentId, View, ViewId,
};
use helix_event::dispatch;
use helix_loader::workspace_trust::{ImplicitTrustLevel, TrustQuery, WorkspaceTrust};
use helix_vcs::DiffProviderRegistry;

use futures_util::stream::select_all::SelectAll;
use futures_util::StreamExt;
use helix_lsp::{Call, LanguageServerId};
use tokio_stream::wrappers::UnboundedReceiverStream;

use std::{
    borrow::Cow,
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs,
    io::{self, stdin},
    num::{NonZeroU8, NonZeroUsize},
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use tokio::{
    sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender},
    time::{sleep, Duration, Instant, Sleep},
};

use anyhow::{anyhow, bail, Error};

pub use helix_core::diagnostic::Severity;
use helix_core::{
    auto_pairs::AutoPairs,
    diagnostic::DiagnosticProvider,
    syntax::{
        self,
        config::{AutoPairConfig, IndentationHeuristic, LanguageServerFeature, SoftWrap},
    },
    Change, LineEnding, Position, Range, Selection, Uri, NATIVE_LINE_ENDING,
};
use helix_dap::{self as dap, registry::DebugAdapterId};
use helix_lsp::lsp;
use helix_stdx::path::canonicalize;

use serde::{ser::SerializeMap, Deserialize, Deserializer, Serialize, Serializer};

use arc_swap::{
    access::{DynAccess, DynGuard},
    ArcSwap,
};

pub const DIR_STACK_CAP: usize = 10;
pub const DEFAULT_AUTO_SAVE_DELAY: u64 = 3000;

fn deserialize_duration_millis<'de, D>(deserializer: D) -> Result<Duration, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let millis = u64::deserialize(deserializer)?;
    Ok(Duration::from_millis(millis))
}

fn serialize_duration_millis<S>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_u64(
        duration
            .as_millis()
            .try_into()
            .map_err(|_| serde::ser::Error::custom("duration value overflowed u64"))?,
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct GutterConfig {
    /// Gutter Layout
    pub layout: Vec<GutterType>,
    /// Options specific to the "line-numbers" gutter
    pub line_numbers: GutterLineNumbersConfig,
}

impl Default for GutterConfig {
    fn default() -> Self {
        Self {
            layout: vec![
                GutterType::Diagnostics,
                GutterType::Spacer,
                GutterType::LineNumbers,
                GutterType::Spacer,
                GutterType::Diff,
            ],
            line_numbers: GutterLineNumbersConfig::default(),
        }
    }
}

impl From<Vec<GutterType>> for GutterConfig {
    fn from(x: Vec<GutterType>) -> Self {
        GutterConfig {
            layout: x,
            ..Default::default()
        }
    }
}

fn deserialize_gutter_seq_or_struct<'de, D>(deserializer: D) -> Result<GutterConfig, D::Error>
where
    D: Deserializer<'de>,
{
    struct GutterVisitor;

    impl<'de> serde::de::Visitor<'de> for GutterVisitor {
        type Value = GutterConfig;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(
                formatter,
                "an array of gutter names or a detailed gutter configuration"
            )
        }

        fn visit_seq<S>(self, mut seq: S) -> Result<Self::Value, S::Error>
        where
            S: serde::de::SeqAccess<'de>,
        {
            let mut gutters = Vec::new();
            while let Some(gutter) = seq.next_element::<String>()? {
                gutters.push(
                    gutter
                        .parse::<GutterType>()
                        .map_err(serde::de::Error::custom)?,
                )
            }

            Ok(gutters.into())
        }

        fn visit_map<M>(self, map: M) -> Result<Self::Value, M::Error>
        where
            M: serde::de::MapAccess<'de>,
        {
            let deserializer = serde::de::value::MapAccessDeserializer::new(map);
            Deserialize::deserialize(deserializer)
        }
    }

    deserializer.deserialize_any(GutterVisitor)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct GutterLineNumbersConfig {
    /// Minimum number of characters to use for line number gutter. Defaults to 3.
    pub min_width: usize,
}

impl Default for GutterLineNumbersConfig {
    fn default() -> Self {
        Self { min_width: 3 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct FilePickerConfig {
    /// IgnoreOptions
    /// Enables ignoring hidden files.
    /// Whether to hide hidden files in file picker and global search results. Defaults to true.
    pub hidden: bool,
    /// Enables following symlinks.
    /// Whether to follow symbolic links in file picker and file or directory completions. Defaults to true.
    pub follow_symlinks: bool,
    /// Hides symlinks that point into the current directory. Defaults to true.
    pub deduplicate_links: bool,
    /// Enables reading ignore files from parent directories. Defaults to true.
    pub parents: bool,
    /// Enables reading `.ignore` files.
    /// Whether to hide files listed in .ignore in file picker and global search results. Defaults to true.
    pub ignore: bool,
    /// Enables reading `.gitignore` files.
    /// Whether to hide files listed in .gitignore in file picker and global search results. Defaults to true.
    pub git_ignore: bool,
    /// Enables reading global .gitignore, whose path is specified in git's config: `core.excludefile` option.
    /// Whether to hide files listed in global .gitignore in file picker and global search results. Defaults to true.
    pub git_global: bool,
    /// Enables reading `.git/info/exclude` files.
    /// Whether to hide files listed in .git/info/exclude in file picker and global search results. Defaults to true.
    pub git_exclude: bool,
    /// WalkBuilder options
    /// Maximum Depth to recurse directories in file picker and global search. Defaults to `None`.
    pub max_depth: Option<usize>,
}

impl Default for FilePickerConfig {
    fn default() -> Self {
        Self {
            hidden: true,
            follow_symlinks: true,
            deduplicate_links: true,
            parents: true,
            ignore: true,
            git_ignore: true,
            git_global: true,
            git_exclude: true,
            max_depth: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct FileExplorerConfig {
    /// IgnoreOptions
    /// Enables ignoring hidden files.
    /// Whether to hide hidden files in file explorer and global search results. Defaults to false.
    pub hidden: bool,
    /// Enables following symlinks.
    /// Whether to follow symbolic links in file picker and file or directory completions. Defaults to false.
    pub follow_symlinks: bool,
    /// Enables reading ignore files from parent directories. Defaults to false.
    pub parents: bool,
    /// Enables reading `.ignore` files.
    /// Whether to hide files listed in .ignore in file picker and global search results. Defaults to false.
    pub ignore: bool,
    /// Enables reading `.gitignore` files.
    /// Whether to hide files listed in .gitignore in file picker and global search results. Defaults to false.
    pub git_ignore: bool,
    /// Enables reading global .gitignore, whose path is specified in git's config: `core.excludefile` option.
    /// Whether to hide files listed in global .gitignore in file picker and global search results. Defaults to false.
    pub git_global: bool,
    /// Enables reading `.git/info/exclude` files.
    /// Whether to hide files listed in .git/info/exclude in file picker and global search results. Defaults to false.
    pub git_exclude: bool,
    /// Whether to flatten single-child directories in file explorer. Defaults to true.
    pub flatten_dirs: bool,
}

impl Default for FileExplorerConfig {
    fn default() -> Self {
        Self {
            hidden: false,
            follow_symlinks: false,
            parents: false,
            ignore: false,
            git_ignore: false,
            git_global: false,
            git_exclude: false,
            flatten_dirs: true,
        }
    }
}

fn serialize_alphabet<S>(alphabet: &[char], serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let alphabet: String = alphabet.iter().collect();
    serializer.serialize_str(&alphabet)
}

fn deserialize_alphabet<'de, D>(deserializer: D) -> Result<Vec<char>, D::Error>
where
    D: Deserializer<'de>,
{
    use serde::de::Error;

    let str = String::deserialize(deserializer)?;
    let chars: Vec<_> = str.chars().collect();
    let unique_chars: HashSet<_> = chars.iter().copied().collect();
    if unique_chars.len() != chars.len() {
        return Err(<D::Error as Error>::custom(
            "jump-label-alphabet must contain unique characters",
        ));
    }
    Ok(chars)
}

/// Language of Infobox guidance.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InfoLanguage {
    #[default]
    En,
    Ko,
}

impl<'de> Deserialize<'de> for InfoLanguage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A derived enum would also accept TOML tables like { ko = {} }.
        match String::deserialize(deserializer)?.as_str() {
            "en" => Ok(Self::En),
            "ko" => Ok(Self::Ko),
            other => Err(serde::de::Error::unknown_variant(other, &["en", "ko"])),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct Config {
    /// The vim options as `config.toml` gives them. They are written in
    /// `[editor]` under their vim names, next to the settings below, and
    /// read by `helix-term`'s config loader, which knows the names.
    ///
    /// These are the values the editor starts with. The values in effect,
    /// which `:set` changes, are [`Editor::options`].
    #[serde(skip)]
    pub options: Options,
    /// The mappings as `config.toml` gives them, in its tables named after
    /// vim's map commands, read by `helix-term`'s config loader.
    ///
    /// These are the mappings the editor starts with. The ones in effect,
    /// which `:map` changes, are [`Editor::mappings`].
    #[serde(skip)]
    pub mappings: crate::mappings::Mappings,
    /// Number of lines to scroll at once. Defaults to 3
    pub scroll_lines: isize,
    /// Mouse support. Defaults to true.
    pub mouse: bool,
    /// Which register to use for mouse yank.
    pub mouse_yank_register: char,
    /// Shell to use for shell commands. Defaults to ["cmd", "/C"] on Windows and ["sh", "-c"] otherwise.
    pub shell: Vec<String>,
    /// Highlight the columns cursors are currently on. Defaults to false.
    pub cursorcolumn: bool,
    #[serde(deserialize_with = "deserialize_gutter_seq_or_struct")]
    pub gutters: GutterConfig,
    /// Middle click paste support. Defaults to true.
    pub middle_click_paste: bool,
    /// Automatic insertion of pairs to parentheses, brackets,
    /// etc. Optionally, this can be a list of 2-tuples to specify a
    /// global list of characters to pair. Defaults to true.
    pub auto_pairs: AutoPairConfig,
    /// Automatic auto-completion, automatically pop up without user trigger. Defaults to true.
    pub auto_completion: bool,
    /// Enable filepath completion.
    /// Show files and directories if an existing path at the cursor was recognized,
    /// either absolute or relative to the current opened document or current working directory (if the buffer is not yet saved).
    /// Defaults to true.
    pub path_completion: bool,
    /// Configures completion of words from open buffers.
    /// Defaults to enabled with a trigger length of 7.
    pub word_completion: WordCompletion,
    /// Automatic formatting on save. Defaults to true.
    pub auto_format: bool,
    /// Automatic save on focus lost and/or after delay.
    /// Time delay in milliseconds since last edit after which auto save timer triggers.
    /// Time delay defaults to false with 3000ms delay. Focus lost defaults to false.
    #[serde(deserialize_with = "deserialize_auto_save")]
    pub auto_save: AutoSave,
    /// Time in milliseconds since last keypress before idle timers trigger.
    /// Used for various UI timeouts. Defaults to 250ms.
    #[serde(
        serialize_with = "serialize_duration_millis",
        deserialize_with = "deserialize_duration_millis"
    )]
    pub idle_timeout: Duration,
    /// Time in milliseconds after typing a word character before auto completions
    /// are shown, set to 5 for instant. Defaults to 250ms.
    #[serde(
        serialize_with = "serialize_duration_millis",
        deserialize_with = "deserialize_duration_millis"
    )]
    pub completion_timeout: Duration,
    /// Whether to insert the completion suggestion on hover. Defaults to true.
    pub preview_completion_insert: bool,
    pub completion_trigger_len: u8,
    /// Whether to instruct the LSP to replace the entire word when applying a completion
    /// or to only insert new text
    pub completion_replace: bool,
    /// Whether to display infoboxes. Defaults to true.
    pub auto_info: bool,
    /// Language of Infobox guidance. Defaults to English.
    pub info_language: InfoLanguage,
    pub file_picker: FilePickerConfig,
    pub file_explorer: FileExplorerConfig,
    /// Configuration of the statusline elements
    pub statusline: StatusLineConfig,
    /// Shape for cursor in each mode
    pub cursor_shape: CursorShapeConfig,
    /// Set to `true` to override automatic detection of terminal truecolor support in the event of a false negative. Defaults to `false`.
    pub true_color: bool,
    /// Set to `true` to override automatic detection of terminal undercurl support in the event of a false negative. Defaults to `false`.
    pub undercurl: bool,
    pub lsp: LspConfig,
    pub terminal: Option<TerminalConfig>,
    #[serde(default)]
    pub whitespace: WhitespaceConfig,
    /// Persistently display open buffers along the top
    pub bufferline: BufferLine,
    /// Vertical indent width guides.
    pub indent_guides: IndentGuidesConfig,
    /// Whether to color modes with different colors. Defaults to `false`.
    pub color_modes: bool,
    pub soft_wrap: SoftWrap,
    /// Workspace specific lsp ceiling dirs
    pub workspace_lsp_roots: Vec<PathBuf>,
    /// Which line ending to choose for new documents. Defaults to `native`. i.e. `crlf` on Windows, otherwise `lf`.
    pub default_line_ending: LineEndingConfig,
    /// Whether to use atomic operations to write documents to disk.
    /// This prevents data loss if the editor is interrupted while writing the file, but may
    /// confuse some file watching/hot reloading programs. Defaults to `true`.
    pub atomic_save: bool,
    /// Whether to automatically remove all trailing line-endings after the final one on write.
    /// Defaults to `false`.
    pub trim_final_newlines: bool,
    /// Whether to automatically remove all whitespace characters preceding line-endings on write.
    /// Defaults to `false`.
    pub trim_trailing_whitespace: bool,
    /// Enables smart tab
    pub smart_tab: Option<SmartTabConfig>,
    /// Draw border around popups.
    pub popup_border: PopupBorderConfig,
    /// Which indent heuristic to use when a new line is inserted
    #[serde(default)]
    pub indent_heuristic: IndentationHeuristic,
    /// labels characters used in jumpmode
    #[serde(
        serialize_with = "serialize_alphabet",
        deserialize_with = "deserialize_alphabet"
    )]
    pub jump_label_alphabet: Vec<char>,
    /// Display diagnostic below the line they occur.
    pub inline_diagnostics: InlineDiagnosticsConfig,
    pub end_of_line_diagnostics: DiagnosticFilter,
    // Set to override the default clipboard provider
    pub clipboard_provider: ClipboardProvider,
    /// Whether to read settings from [EditorConfig](https://editorconfig.org) files. Defaults to
    /// `true`.
    pub editor_config: bool,
    /// Whether to render rainbow colors for matching brackets. Defaults to `false`.
    pub rainbow_brackets: bool,
    /// Whether to enable Kitty Keyboard Protocol
    pub kitty_keyboard_protocol: KittyKeyboardProtocolConfig,
    pub buffer_picker: BufferPickerConfig,
    /// Workspace-trust configuration.
    pub workspace_trust: WorkspaceTrustConfig,
}

/// User-facing configuration for `[editor.workspace-trust]`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct WorkspaceTrustConfig {
    /// What to trust implicitly without an explicit grant.
    pub level: ImplicitTrustLevel,
    /// Whether opening a file in an untrusted workspace surfaces the trust modal. The statusline
    /// `[⚠]` indicator is always shown either way; disabling the prompt is for users who would
    /// rather act explicitly via `:workspace-trust` than be interrupted. Defaults to `true`.
    pub prompt: bool,
    /// Glob patterns whose matching workspaces are implicitly trusted.
    pub trusted: Vec<String>,
}

impl Default for WorkspaceTrustConfig {
    fn default() -> Self {
        Self {
            level: ImplicitTrustLevel::default(),
            prompt: true,
            trusted: Vec::new(),
        }
    }
}

impl From<&WorkspaceTrustConfig> for helix_loader::workspace_trust::Config {
    fn from(v: &WorkspaceTrustConfig) -> Self {
        Self {
            level: v.level,
            prompt: v.prompt,
            trusted_globs: helix_loader::workspace_trust::build_trusted_globs(&v.trusted),
        }
    }
}

impl Config {
    pub fn code_action_hint(&self) -> bool {
        self.gutters.layout.contains(&GutterType::CodeActionHint)
            || self
                .statusline
                .left
                .contains(&StatusLineElement::CodeActionHint)
            || self
                .statusline
                .center
                .contains(&StatusLineElement::CodeActionHint)
            || self
                .statusline
                .right
                .contains(&StatusLineElement::CodeActionHint)
    }
}

#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub struct BufferPickerConfig {
    pub start_position: PickerStartPosition,
}

#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum PickerStartPosition {
    #[default]
    Current,
    Previous,
}

impl PickerStartPosition {
    #[must_use]
    pub fn is_previous(self) -> bool {
        matches!(self, Self::Previous)
    }

    #[must_use]
    pub fn is_current(self) -> bool {
        matches!(self, Self::Current)
    }
}

#[derive(Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum KittyKeyboardProtocolConfig {
    #[default]
    Auto,
    Disabled,
    Enabled,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize, Eq, PartialOrd, Ord)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct SmartTabConfig {
    /// Off unless the configuration turns it on, as in the Oracle: `<Tab>`
    /// inserts.
    pub enable: bool,
    pub supersede_menu: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct TerminalConfig {
    pub command: String,
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

#[cfg(windows)]
pub fn get_terminal_provider() -> Option<TerminalConfig> {
    use helix_stdx::env::binary_exists;

    if binary_exists("wt") {
        return Some(TerminalConfig {
            command: "wt".to_string(),
            args: vec![
                "new-tab".to_string(),
                "--title".to_string(),
                "DEBUG".to_string(),
                "cmd".to_string(),
                "/C".to_string(),
            ],
        });
    }

    Some(TerminalConfig {
        command: "conhost".to_string(),
        args: vec!["cmd".to_string(), "/C".to_string()],
    })
}

#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn get_terminal_provider() -> Option<TerminalConfig> {
    use helix_stdx::env::{binary_exists, env_var_is_set};

    if env_var_is_set("TMUX") && binary_exists("tmux") {
        return Some(TerminalConfig {
            command: "tmux".to_string(),
            args: vec!["split-window".to_string()],
        });
    }

    if env_var_is_set("WEZTERM_UNIX_SOCKET") && binary_exists("wezterm") {
        return Some(TerminalConfig {
            command: "wezterm".to_string(),
            args: vec!["cli".to_string(), "split-pane".to_string()],
        });
    }

    None
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct LspConfig {
    /// Enables LSP
    pub enable: bool,
    /// Display LSP messagess from $/progress below statusline
    pub display_progress_messages: bool,
    /// Display LSP messages from window/showMessage below statusline
    pub display_messages: bool,
    /// Enable automatic pop up of signature help (parameter hints)
    pub auto_signature_help: bool,
    /// Display docs under signature help popup
    pub display_signature_help_docs: bool,
    /// Display inlay hints
    pub display_inlay_hints: bool,
    /// Automatically highlight symbol references at the cursor.
    pub auto_document_highlight: bool,
    /// Maximum displayed length of inlay hints (excluding the added trailing `…`).
    /// If it's `None`, there's no limit
    pub inlay_hints_length_limit: Option<NonZeroU8>,
    /// Display document color swatches
    pub display_color_swatches: bool,
    /// Whether to enable snippet support
    pub snippets: bool,
    /// Whether to include declaration in the goto reference query
    pub goto_reference_include_declaration: bool,
}

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            enable: true,
            display_progress_messages: false,
            display_messages: true,
            auto_signature_help: true,
            display_signature_help_docs: true,
            display_inlay_hints: false,
            auto_document_highlight: false,
            inlay_hints_length_limit: None,
            snippets: true,
            goto_reference_include_declaration: true,
            display_color_swatches: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct StatusLineConfig {
    pub left: Vec<StatusLineElement>,
    pub center: Vec<StatusLineElement>,
    pub right: Vec<StatusLineElement>,
    pub separator: String,
    pub mode: ModeConfig,
    pub diagnostics: Vec<Severity>,
    pub workspace_diagnostics: Vec<Severity>,
}

impl Default for StatusLineConfig {
    fn default() -> Self {
        use StatusLineElement as E;

        Self {
            left: vec![
                E::Mode,
                E::Spinner,
                E::FileName,
                E::ReadOnlyIndicator,
                E::FileModificationIndicator,
            ],
            center: vec![],
            right: vec![
                E::Diagnostics,
                E::Selections,
                E::PendingKeys,
                E::Position,
                E::FileEncoding,
            ],
            separator: String::from("│"),
            mode: ModeConfig::default(),
            diagnostics: vec![Severity::Warning, Severity::Error],
            workspace_diagnostics: vec![Severity::Warning, Severity::Error],
        }
    }
}

/// The two Replace modes: what is typed takes the place of the text under
/// the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceMode {
    /// `R`: a character for every character typed.
    Replace,
    /// `gR`: as many screen columns as what is typed fills.
    Virtual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default, deny_unknown_fields)]
pub struct ModeConfig {
    pub normal: String,
    pub insert: String,
    pub replace: String,
    pub operator_pending: String,
    pub visual: String,
    pub visual_line: String,
    pub visual_block: String,
}

impl Default for ModeConfig {
    fn default() -> Self {
        Self {
            normal: String::from("NORMAL"),
            insert: String::from("INSERT"),
            replace: String::from("REPLACE"),
            operator_pending: String::from("O-PENDING"),
            visual: String::from("VISUAL"),
            visual_line: String::from("V-LINE"),
            visual_block: String::from("V-BLOCK"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StatusLineElement {
    /// The editor mode (Normal, Insert, Operator-pending)
    Mode,

    /// The count and keys of a command that is not complete yet
    PendingKeys,

    /// The LSP activity spinner
    Spinner,

    /// The file basename (the leaf of the open file's path)
    FileBaseName,

    /// The relative file path
    FileName,

    /// The file absolute path
    FileAbsolutePath,

    // The file modification indicator
    FileModificationIndicator,

    /// An indicator that shows `"[readonly]"` when a file cannot be written
    ReadOnlyIndicator,

    /// The file encoding
    FileEncoding,

    /// The file line endings (CRLF or LF)
    FileLineEnding,

    /// The file indentation style
    FileIndentStyle,

    /// The file type (language ID or "text")
    FileType,

    /// A summary of the number of errors and warnings
    Diagnostics,

    /// A summary of the number of errors and warnings on file and workspace
    WorkspaceDiagnostics,

    /// The number of selections (cursors)
    Selections,

    /// The number of characters currently in primary selection
    PrimarySelectionLength,

    /// The cursor position
    Position,

    /// The separator string
    Separator,

    /// The cursor position as a percent of the total file
    PositionPercentage,

    /// The total line numbers of the current file
    TotalLineNumbers,

    /// A single space
    Spacer,

    /// Current version control information
    VersionControl,

    /// Indicator for selected register
    Register,

    /// The base of current working directory
    CurrentWorkingDirectory,

    /// Indicator for when code actions are available
    CodeActionHint,
}

// Cursor shape is read and used on every rendered frame and so needs
// to be fast. Therefore we avoid a hashmap and use an enum indexed array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorShapeConfig([CursorKind; 6]);

/// The modes a cursor shape is configured for, in the order of [`Mode`].
const SHAPED_MODES: [Mode; 6] = [
    Mode::Normal,
    Mode::OperatorPending,
    Mode::Insert,
    Mode::Visual,
    Mode::VisualLine,
    Mode::VisualBlock,
];

impl CursorShapeConfig {
    pub fn from_mode(&self, mode: Mode) -> CursorKind {
        self.get(mode as usize).copied().unwrap_or_default()
    }
}

impl<'de> Deserialize<'de> for CursorShapeConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let m = HashMap::<Mode, CursorKind>::deserialize(deserializer)?;
        let visual = m.get(&Mode::Visual).copied().unwrap_or_default();
        // `visual` alone is the shape of the three Visual modes
        Ok(CursorShapeConfig(SHAPED_MODES.map(|mode| {
            let fallback = if mode.is_visual() {
                visual
            } else {
                CursorKind::default()
            };
            m.get(&mode).copied().unwrap_or(fallback)
        })))
    }
}

impl Serialize for CursorShapeConfig {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for mode in SHAPED_MODES {
            map.serialize_entry(&mode, &self.from_mode(mode))?;
        }
        map.end()
    }
}

impl std::ops::Deref for CursorShapeConfig {
    type Target = [CursorKind; 6];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Default for CursorShapeConfig {
    fn default() -> Self {
        Self([CursorKind::Block; 6])
    }
}

/// bufferline render modes
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BufferLine {
    /// Don't render bufferline
    #[default]
    Never,
    /// Always render
    Always,
    /// Only if multiple buffers are open
    Multiple,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GutterType {
    /// Show diagnostics and other features like breakpoints
    Diagnostics,
    /// Show line numbers
    LineNumbers,
    /// Show one blank space
    Spacer,
    /// Highlight local changes
    Diff,
    /// Indicator for when code actions are available
    CodeActionHint,
}

impl std::str::FromStr for GutterType {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "diagnostics" => Ok(Self::Diagnostics),
            "spacer" => Ok(Self::Spacer),
            "line-numbers" => Ok(Self::LineNumbers),
            "diff" => Ok(Self::Diff),
            "code-action-hint" => Ok(Self::CodeActionHint),
            _ => anyhow::bail!(
                "Gutter type can only be `diagnostics`, `spacer`, `line-numbers` or `diff`."
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhitespaceConfig {
    pub render: WhitespaceRender,
    pub characters: WhitespaceCharacters,
}

impl Default for WhitespaceConfig {
    fn default() -> Self {
        Self {
            // what is drawn once the option `list` is on
            render: WhitespaceRender::Specific {
                default: None,
                space: None,
                nbsp: Some(WhitespaceRenderValue::All),
                nnbsp: None,
                tab: Some(WhitespaceRenderValue::All),
                newline: None,
            },
            characters: WhitespaceCharacters::default(),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, rename_all = "kebab-case")]
pub enum WhitespaceRender {
    Basic(WhitespaceRenderValue),
    Specific {
        default: Option<WhitespaceRenderValue>,
        space: Option<WhitespaceRenderValue>,
        nbsp: Option<WhitespaceRenderValue>,
        nnbsp: Option<WhitespaceRenderValue>,
        tab: Option<WhitespaceRenderValue>,
        newline: Option<WhitespaceRenderValue>,
    },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhitespaceRenderValue {
    None,
    // TODO
    // Selection,
    All,
}

impl WhitespaceRender {
    pub fn space(&self) -> WhitespaceRenderValue {
        match *self {
            Self::Basic(val) => val,
            Self::Specific { default, space, .. } => {
                space.or(default).unwrap_or(WhitespaceRenderValue::None)
            }
        }
    }
    pub fn nbsp(&self) -> WhitespaceRenderValue {
        match *self {
            Self::Basic(val) => val,
            Self::Specific { default, nbsp, .. } => {
                nbsp.or(default).unwrap_or(WhitespaceRenderValue::None)
            }
        }
    }
    pub fn nnbsp(&self) -> WhitespaceRenderValue {
        match *self {
            Self::Basic(val) => val,
            Self::Specific { default, nnbsp, .. } => {
                nnbsp.or(default).unwrap_or(WhitespaceRenderValue::None)
            }
        }
    }
    pub fn tab(&self) -> WhitespaceRenderValue {
        match *self {
            Self::Basic(val) => val,
            Self::Specific { default, tab, .. } => {
                tab.or(default).unwrap_or(WhitespaceRenderValue::None)
            }
        }
    }
    pub fn newline(&self) -> WhitespaceRenderValue {
        match *self {
            Self::Basic(val) => val,
            Self::Specific {
                default, newline, ..
            } => newline.or(default).unwrap_or(WhitespaceRenderValue::None),
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct AutoSave {
    /// Auto save after a delay in milliseconds. Defaults to disabled.
    #[serde(default)]
    pub after_delay: AutoSaveAfterDelay,
    /// Auto save on focus lost. Defaults to false.
    #[serde(default)]
    pub focus_lost: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AutoSaveAfterDelay {
    #[serde(default)]
    /// Enable auto save after delay. Defaults to false.
    pub enable: bool,
    #[serde(default = "default_auto_save_delay")]
    /// Time delay in milliseconds. Defaults to [DEFAULT_AUTO_SAVE_DELAY].
    pub timeout: u64,
}

impl Default for AutoSaveAfterDelay {
    fn default() -> Self {
        Self {
            enable: false,
            timeout: DEFAULT_AUTO_SAVE_DELAY,
        }
    }
}

fn default_auto_save_delay() -> u64 {
    DEFAULT_AUTO_SAVE_DELAY
}

fn deserialize_auto_save<'de, D>(deserializer: D) -> Result<AutoSave, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize, Serialize)]
    #[serde(untagged, deny_unknown_fields, rename_all = "kebab-case")]
    enum AutoSaveToml {
        EnableFocusLost(bool),
        AutoSave(AutoSave),
    }

    match AutoSaveToml::deserialize(deserializer)? {
        AutoSaveToml::EnableFocusLost(focus_lost) => Ok(AutoSave {
            focus_lost,
            ..Default::default()
        }),
        AutoSaveToml::AutoSave(auto_save) => Ok(auto_save),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhitespaceCharacters {
    pub space: char,
    pub nbsp: char,
    pub nnbsp: char,
    pub tab: char,
    pub tabpad: char,
    pub newline: char,
}

impl Default for WhitespaceCharacters {
    fn default() -> Self {
        Self {
            space: '·',   // U+00B7
            nbsp: '⍽',    // U+237D
            nnbsp: '␣',   // U+2423
            tab: '→',     // U+2192
            newline: '⏎', // U+23CE
            tabpad: ' ',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct IndentGuidesConfig {
    pub render: bool,
    pub character: char,
    pub skip_levels: u8,
}

impl Default for IndentGuidesConfig {
    fn default() -> Self {
        Self {
            skip_levels: 0,
            render: false,
            character: '│',
        }
    }
}

/// Line ending configuration.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEndingConfig {
    /// The platform's native line ending.
    ///
    /// `crlf` on Windows, otherwise `lf`.
    #[default]
    Native,
    /// Line feed.
    LF,
    /// Carriage return followed by line feed.
    Crlf,
    /// Form feed.
    #[cfg(feature = "unicode-lines")]
    FF,
    /// Carriage return.
    #[cfg(feature = "unicode-lines")]
    CR,
    /// Next line.
    #[cfg(feature = "unicode-lines")]
    Nel,
}

impl From<LineEndingConfig> for LineEnding {
    fn from(line_ending: LineEndingConfig) -> Self {
        match line_ending {
            LineEndingConfig::Native => NATIVE_LINE_ENDING,
            LineEndingConfig::LF => LineEnding::LF,
            LineEndingConfig::Crlf => LineEnding::Crlf,
            #[cfg(feature = "unicode-lines")]
            LineEndingConfig::FF => LineEnding::FF,
            #[cfg(feature = "unicode-lines")]
            LineEndingConfig::CR => LineEnding::CR,
            #[cfg(feature = "unicode-lines")]
            LineEndingConfig::Nel => LineEnding::Nel,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PopupBorderConfig {
    None,
    All,
    Popup,
    Menu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct WordCompletion {
    pub enable: bool,
    pub trigger_length: NonZeroU8,
}

impl Default for WordCompletion {
    fn default() -> Self {
        Self {
            enable: true,
            trigger_length: NonZeroU8::new(7).unwrap(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            options: Options::default(),
            mappings: Default::default(),
            scroll_lines: 3,
            mouse: true,
            mouse_yank_register: '*',
            shell: if cfg!(windows) {
                vec!["cmd".to_owned(), "/C".to_owned()]
            } else {
                vec!["sh".to_owned(), "-c".to_owned()]
            },
            cursorcolumn: false,
            gutters: GutterConfig::default(),
            middle_click_paste: true,
            auto_pairs: AutoPairConfig::default(),
            auto_completion: true,
            path_completion: true,
            word_completion: WordCompletion::default(),
            auto_format: true,
            auto_save: AutoSave::default(),
            idle_timeout: Duration::from_millis(250),
            completion_timeout: Duration::from_millis(250),
            preview_completion_insert: true,
            completion_trigger_len: 2,
            auto_info: true,
            info_language: InfoLanguage::default(),
            file_picker: FilePickerConfig::default(),
            file_explorer: FileExplorerConfig::default(),
            statusline: StatusLineConfig::default(),
            cursor_shape: CursorShapeConfig::default(),
            true_color: false,
            undercurl: false,
            lsp: LspConfig::default(),
            terminal: get_terminal_provider(),
            whitespace: WhitespaceConfig::default(),
            bufferline: BufferLine::default(),
            indent_guides: IndentGuidesConfig::default(),
            color_modes: false,
            // `enable` is the option `wrap`
            soft_wrap: SoftWrap::default(),
            completion_replace: false,
            workspace_lsp_roots: Vec::new(),
            default_line_ending: LineEndingConfig::default(),
            atomic_save: true,
            trim_final_newlines: false,
            trim_trailing_whitespace: false,
            smart_tab: Some(SmartTabConfig::default()),
            popup_border: PopupBorderConfig::None,
            indent_heuristic: IndentationHeuristic::default(),
            jump_label_alphabet: ('a'..='z').collect(),
            inline_diagnostics: InlineDiagnosticsConfig::default(),
            end_of_line_diagnostics: DiagnosticFilter::Enable(Severity::Hint),
            clipboard_provider: ClipboardProvider::default(),
            editor_config: true,
            rainbow_brackets: false,
            kitty_keyboard_protocol: Default::default(),
            buffer_picker: BufferPickerConfig::default(),
            workspace_trust: WorkspaceTrustConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Breakpoint {
    pub id: Option<usize>,
    pub verified: bool,
    pub message: Option<String>,

    pub line: usize,
    pub column: Option<usize>,
    pub condition: Option<String>,
    pub hit_condition: Option<String>,
    pub log_message: Option<String>,
}

use futures_util::stream::{Flatten, Once};

type Diagnostics = BTreeMap<Uri, Vec<(lsp::Diagnostic, DiagnosticProvider)>>;

/// The output of a command that took several lines, as it was shown.
#[derive(Debug, Clone)]
pub enum Output {
    /// In the info box.
    Box(Info),
    /// As a message of several lines.
    Message(String),
}

/// Identifies the text against which a range-session preview was computed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RangeSource {
    view: ViewId,
    document: DocumentId,
    version: i32,
}

impl RangeSource {
    pub fn of(view: &View, doc: &Document) -> Self {
        Self {
            view: view.id,
            document: doc.id(),
            version: doc.version(),
        }
    }
}

/// The targets a range session was asked to save, with the text they are of.
pub struct SavedRanges {
    pub document: DocumentId,
    /// The [version](Document::version) of the document the offsets are of.
    pub version: i32,
    pub targets: Selection,
}

pub struct Editor {
    /// Current editing mode.
    pub mode: Mode,
    /// Which Replace mode Insert mode is, if it is one. Read it with
    /// [`Editor::replace_mode`].
    pub replace: Option<ReplaceMode>,
    /// Insert mode was left with `CTRL-O` and goes on after the one
    /// Normal-mode command that is typed now.
    pub insert_normal: bool,
    pub tree: Tree,
    /// Window area before reserving a row for the tab line.
    viewport: Rect,
    pub next_document_id: DocumentId,
    pub documents: BTreeMap<DocumentId, Document>,

    // We Flatten<> to resolve the inner DocumentSavedEventFuture. For that we need a stream of streams, hence the Once<>.
    // https://stackoverflow.com/a/66875668
    pub saves: HashMap<DocumentId, UnboundedSender<Once<DocumentSavedEventFuture>>>,
    pub save_queue: SelectAll<Flatten<UnboundedReceiverStream<Once<DocumentSavedEventFuture>>>>,
    pub write_count: usize,

    pub count: Option<std::num::NonZeroUsize>,
    pub selected_register: Option<char>,
    /// What the Ex line hands to the command it runs, and what it waits for.
    pub ex: crate::ex::State,
    /// Transient range-session highlights; never the Vim cursor or Visual area.
    pub range_preview: Option<(RangeSource, Selection)>,
    /// Ordered LF-normalized text explicitly stored by a range session.
    pub range_fragments: Vec<String>,
    /// The target sets range sessions saved, the newest last. No Vim jump
    /// reads or writes them.
    pub range_history: Vec<SavedRanges>,
    /// The count and keys typed so far of a command that is not complete yet.
    pub pending_keys: String,
    /// The register named for the command being typed, for the `register`
    /// element of the statusline.
    pub pending_register: Option<char>,
    pub registers: Registers,
    /// The marks `A`–`Z` and `0`–`9`: positions in files.
    pub global_marks: crate::marks::GlobalMarks,
    /// What is known of files that are not open: their marks, and which
    /// of them jumplist entries are in.
    pub files: crate::marks::Files,
    pub macro_recording: Option<(char, Vec<KeyEvent>)>,
    /// An error was set since this was last taken: a command failed, and
    /// what a mapping or an executed register still had to type is dropped.
    pub errored: bool,
    pub macro_replaying: Vec<char>,
    pub language_servers: helix_lsp::Registry,
    pub diagnostics: Diagnostics,
    pub diff_providers: DiffProviderRegistry,

    pub debug_adapters: dap::registry::Registry,
    pub breakpoints: HashMap<PathBuf, Vec<Breakpoint>>,

    pub syn_loader: Arc<ArcSwap<syntax::Loader>>,
    pub theme_loader: Arc<theme::Loader>,
    /// last_theme is used for theme previews. We store the current theme here,
    /// and if previewing is cancelled, we can return to it.
    pub last_theme: Option<Theme>,
    /// The currently applied editor theme. While previewing a theme, the previewed theme
    /// is set here.
    pub theme: Theme,

    /// The primary Selection prior to starting a goto_line_number preview. This is
    /// restored when the preview is aborted, or added to the jumplist when it is
    /// confirmed.
    pub last_selection: Option<Selection>,

    pub status_msg: Option<(Cow<'static, str>, Severity)>,
    pub autoinfo: Option<Info>,
    /// The last output of a command that took several lines, which `g<`
    /// shows again.
    pub last_output: Option<Output>,
    /// The info box shows the output of a command: the next key takes it
    /// away.
    pub output_shown: bool,
    /// Whether a key is typed ahead of the one being handled: the terminal
    /// had it already.
    pub typed_ahead: bool,

    pub config: Arc<dyn DynAccess<Config>>,
    /// The global values of the vim options. A buffer and a window hold the
    /// values of the options local to them; [`Editor::option`] reads the one
    /// in effect.
    pub options: Options,
    /// The baseline for Vim option resets and difference lists. Conformance
    /// replay uses the Oracle's, not the case's initial values.
    pub option_defaults: &'static Options,
    /// The mappings and abbreviations: those of `config.toml` and what
    /// `:map` and `:ab` made of them.
    pub mappings: crate::mappings::Mappings,
    /// The digraphs: the default ones and those `:digraphs` defined.
    pub digraphs: crate::digraphs::Digraphs,
    /// The lines that were entered on the command line.
    pub cmdline_history: crate::cmdline::Histories,
    /// The cmdline window, while it is open.
    pub cmdwin: Option<crate::cmdline::Window>,
    /// The quickfix lists and the quickfix window.
    pub quickfix: crate::quickfix::Quickfix,
    /// The help window, while it is open: [`Self::help_window`] reads it.
    pub help: Option<crate::quickfix::Window>,
    /// The location lists, by the number a window names them with
    /// (`View::location`), each with the window that shows them.
    pub locations: HashMap<usize, crate::quickfix::Quickfix>,
    /// The number the next location lists get.
    next_location: usize,
    /// The last search pattern and what else searching remembers. The
    /// search Motions of the vim engine change it while they only read the
    /// editor.
    pub search: std::cell::RefCell<helix_core::search::State>,
    pub auto_pairs: Option<AutoPairs>,

    pub idle_timer: Pin<Box<Sleep>>,
    redraw_timer: Pin<Box<Sleep>>,
    last_motion: Option<Motion>,
    pub last_completion: Option<CompleteAction>,
    pub last_cwd: Option<PathBuf>,
    pub dir_stack: VecDeque<PathBuf>,

    pub exit_code: i32,

    pub config_events: (UnboundedSender<ConfigEvent>, UnboundedReceiver<ConfigEvent>),
    pub needs_redraw: bool,
    /// Cached position of the cursor calculated during rendering.
    /// The content of `cursor_cache` is returned by `Editor::cursor` if
    /// set to `Some(_)`. The value will be cleared after it's used.
    /// If `cursor_cache` is `None` then the `Editor::cursor` function will
    /// calculate the cursor position.
    ///
    /// `Some(None)` represents a cursor position outside of the visible area.
    /// This will just cause `Editor::cursor` to return `None`.
    ///
    /// This cache is only a performance optimization to
    /// avoid calculating the cursor position multiple
    /// times during rendering and should not be set by other functions.
    pub handlers: Handlers,

    pub mouse_down_range: Option<Range>,
    pub cursor_cache: CursorCache,
    pub workspace_trust: WorkspaceTrust,
}

/// Which values `:set`, `:setlocal` and `:setglobal` change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetScope {
    /// The value of the current window or buffer and the global value.
    Both,
    Local,
    Global,
}

pub type Motion = Box<dyn Fn(&mut Editor)>;

#[derive(Debug)]
pub enum EditorEvent {
    DocumentSaved(DocumentSavedEventResult),
    ConfigEvent(ConfigEvent),
    LanguageServerMessage((LanguageServerId, Call)),
    DebuggerEvent((DebugAdapterId, dap::Payload)),
    IdleTimer,
    Redraw,
}

#[derive(Debug, Clone)]
pub enum ConfigEvent {
    Refresh,
    Update(Box<Config>),
    ThemeChanged,
}

enum ThemeAction {
    Set,
    Preview,
}

#[derive(Debug, Clone)]
pub enum CompleteAction {
    Triggered,
    /// A savepoint of the currently selected completion. The savepoint
    /// MUST be restored before sending any event to the LSP
    Selected {
        savepoint: Arc<SavePoint>,
    },
    Applied {
        trigger_offset: usize,
        changes: Vec<Change>,
        placeholder: bool,
    },
}

#[derive(Debug, Copy, Clone)]
pub enum Action {
    Load,
    Replace,
    HorizontalSplit,
    VerticalSplit,
}

impl Action {
    /// Whether to align the view to the cursor after executing this action
    pub fn align_view(&self, view: &View, new_doc: DocumentId) -> bool {
        !matches!((self, view.doc == new_doc), (Action::Load, false))
    }
}

/// Error thrown on failed document closed
pub enum CloseError {
    /// Document doesn't exist
    DoesNotExist,
    /// Buffer is modified
    BufferModified(String),
    /// Document failed to save
    SaveError(anyhow::Error),
}

impl Editor {
    pub fn new(
        mut area: Rect,
        theme_loader: Arc<theme::Loader>,
        syn_loader: Arc<ArcSwap<syntax::Loader>>,
        config: Arc<dyn DynAccess<Config>>,
        handlers: Handlers,
        workspace_trust: WorkspaceTrust,
    ) -> Self {
        let language_servers = helix_lsp::Registry::new(syn_loader.clone());
        let conf = config.load();
        let auto_pairs = (&conf.auto_pairs).into();

        // HAXX: offset the render area height by 1 to account for prompt/commandline
        area.height -= 1;

        Self {
            mode: Mode::Normal,
            viewport: area,
            tree: {
                let mut tree = Tree::new(area);
                tree.set_sizing(tree::Sizing::from(&conf.options), None);
                tree
            },
            next_document_id: DocumentId::default(),
            documents: BTreeMap::new(),
            saves: HashMap::new(),
            save_queue: SelectAll::new(),
            write_count: 0,
            count: None,
            selected_register: None,
            ex: crate::ex::State::default(),
            range_preview: None,
            range_fragments: Vec::new(),
            range_history: Vec::new(),
            pending_keys: String::new(),
            pending_register: None,
            macro_recording: None,
            errored: false,
            macro_replaying: Vec::new(),
            theme: theme_loader.default(),
            language_servers,
            diagnostics: Diagnostics::new(),
            diff_providers: DiffProviderRegistry::default(),
            debug_adapters: dap::registry::Registry::new(),
            breakpoints: HashMap::new(),
            syn_loader,
            theme_loader,
            last_theme: None,
            last_selection: None,
            global_marks: Default::default(),
            files: Default::default(),
            registers: Registers::new(Box::new(arc_swap::access::Map::new(
                Arc::clone(&config),
                |config: &Config| &config.clipboard_provider,
            ))),
            status_msg: None,
            autoinfo: None,
            last_output: None,
            output_shown: false,
            typed_ahead: false,
            idle_timer: Box::pin(sleep(conf.idle_timeout)),
            redraw_timer: Box::pin(sleep(Duration::MAX)),
            last_motion: None,
            last_completion: None,
            last_cwd: None,
            options: conf.options.clone(),
            option_defaults: &options::PRODUCT_DEFAULTS,
            mappings: conf.mappings.clone(),
            digraphs: Default::default(),
            cmdline_history: Default::default(),
            cmdwin: None,
            quickfix: Default::default(),
            help: None,
            locations: HashMap::new(),
            next_location: 0,
            replace: None,
            insert_normal: false,
            search: Default::default(),
            config,
            auto_pairs,
            exit_code: 0,
            config_events: unbounded_channel(),
            needs_redraw: false,
            handlers,
            mouse_down_range: None,
            cursor_cache: CursorCache::default(),
            dir_stack: VecDeque::with_capacity(DIR_STACK_CAP),
            workspace_trust,
        }
    }

    /// A window on `doc`. Its options are those of the current window, as
    /// after a split, or the global ones when it is the first window.
    fn new_view(&self, doc: DocumentId) -> View {
        let mut view = View::new(doc, self.config().gutters.clone());
        view.options = match self.tree.try_get(self.tree.focus) {
            Some(current) => current.options.clone(),
            None => options::Local::new(&self.options),
        };
        view
    }

    /// The value of the vim option `opt` in the current window and buffer.
    pub fn option(&self, opt: Opt) -> options::Value {
        if opt.is_global() || self.tree.try_get(self.tree.focus).is_none() {
            return self.options.get(opt);
        }
        let (view, doc) = current_ref!(self);
        if opt.in_document() {
            match doc.options.get_set(opt) {
                None if opt.is_global_local() => self.options.get(opt),
                _ => doc.option(opt),
            }
        } else {
            match view.options.get_set(opt) {
                None if opt.is_global_local() => self.options.get(opt),
                _ => view.options.values.get(opt),
            }
        }
    }

    /// Gives the vim option `opt` a value: in the current window or buffer,
    /// as the value new ones start from, or both, as `:setlocal`,
    /// `:setglobal` and `:set` do. The value is taken as valid. `filetype`
    /// is only recorded: the caller sets the language.
    pub fn set_option(&mut self, opt: Opt, value: options::Value, scope: SetScope) {
        let global = opt.is_global() || scope != SetScope::Local;
        let local = !opt.is_global() && scope != SetScope::Global;
        if global {
            self.options.set(opt, value.clone());
            if opt == Opt::Hlsearch {
                self.search.get_mut().highlight = true;
            }
            if matches!(opt, Opt::Sidescroll | Opt::Sidescrolloff | Opt::Foldclose) {
                for (view, _) in self.tree.views_mut() {
                    view.options.follow(opt, value.clone());
                }
            }
        }
        if self.tree.try_get(self.tree.focus).is_none() {
            return;
        }
        let (view, doc) = current!(self);
        if local && opt.is_global_local() && scope == SetScope::Both {
            // `:set` takes back what the window or buffer overrode
            if opt.in_document() {
                doc.options.unset(opt, value);
            } else {
                view.options.unset(opt, value);
            }
        } else if local {
            if opt.in_document() {
                doc.set_option(opt, value);
            } else {
                view.options.set(opt, value);
            }
        }
        // `foldlevel` is applied when it is set: what commands opened and
        // closed is forgotten
        if opt == Opt::Foldlevel && local {
            let (view, doc) = current!(self);
            doc.folds_mut(view.id).reset();
        }
        if matches!(opt, Opt::Foldmethod | Opt::Shiftwidth | Opt::Tabstop) {
            self.sync_folds();
        }
        if matches!(opt, Opt::Scrolloff | Opt::Wrap | Opt::Linebreak) {
            let scrolloff = self.options.scrolloff();
            let (view, doc) = current!(self);
            view.ensure_cursor_in_view(doc, scrolloff);
        }
        if matches!(opt, Opt::Showtabline | Opt::Laststatus) {
            self._refresh();
        }
        // the options of the window layout act when they are set
        let size_option = match opt {
            Opt::Winheight => Some(tree::SizeOption::Winheight),
            Opt::Winwidth => Some(tree::SizeOption::Winwidth),
            _ => None,
        };
        let sizing = tree::Sizing::from(&self.options);
        if size_option.is_some() || sizing != self.tree.sizing() {
            self.tree.set_sizing(sizing, size_option);
            self._refresh();
        }
    }

    /// Makes the folds of every window those of its `foldmethod`.
    /// Whatever may have changed the text or the options is followed by
    /// this.
    pub fn sync_folds(&mut self) {
        for (view, _) in self.tree.views() {
            if let Some(doc) = self.documents.get_mut(&view.doc) {
                let indent = view.options.values.foldmethod == "indent";
                doc.sync_folds(view.id, indent);
                if !indent && doc.folds(view.id).is_some() {
                    let shown = view.folds_shown(doc);
                    doc.folds_mut(view.id).measure_closed(shown);
                }
            }
        }
    }

    /// Takes back the value the current window or buffer gave a global-local
    /// option, as `:setlocal {option}<` does.
    pub fn unset_local_option(&mut self, opt: Opt) {
        if !opt.is_global_local() {
            return;
        }
        let value = self.options.get(opt);
        let (view, doc) = current!(self);
        if opt.in_document() {
            doc.options.unset(opt, value);
        } else {
            view.options.unset(opt, value);
        }
    }

    pub fn popup_border(&self) -> bool {
        self.config().popup_border == PopupBorderConfig::All
            || self.config().popup_border == PopupBorderConfig::Popup
    }

    pub fn menu_border(&self) -> bool {
        self.config().popup_border == PopupBorderConfig::All
            || self.config().popup_border == PopupBorderConfig::Menu
    }

    pub fn apply_motion<F: Fn(&mut Self) + 'static>(&mut self, motion: F) {
        motion(self);
        self.last_motion = Some(Box::new(motion));
    }

    /// Current editing mode for the [`Editor`].
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The Replace mode the editor is in: Insert mode in which what is
    /// typed takes the place of the text under the cursor.
    pub fn replace_mode(&self) -> Option<ReplaceMode> {
        self.replace.filter(|_| self.mode == Mode::Insert)
    }

    pub fn config(&self) -> DynGuard<Config> {
        self.config.load()
    }

    /// Call if the config has changed to let the editor update all
    /// relevant members.
    pub fn refresh_config(&mut self, old_config: &Config) {
        let config = self.config();
        // an option the configuration gives another value than before takes
        // it, as after `:set`; what was set at runtime otherwise stays
        for def in options::DEFS {
            let value = config.options.get(def.opt);
            if value != old_config.options.get(def.opt) {
                self.set_option(def.opt, value, SetScope::Both);
            }
        }
        // the mappings of a configuration that changed them replace what
        // `:map` made of the old ones
        if config.mappings != old_config.mappings {
            self.mappings = config.mappings.clone();
        }
        self.auto_pairs = (&config.auto_pairs).into();
        self.reset_idle_timer();
        self._refresh();
        helix_event::dispatch(crate::events::ConfigDidChange {
            editor: self,
            old: old_config,
            new: &config,
        })
    }

    pub fn clear_idle_timer(&mut self) {
        // equivalent to internal Instant::far_future() (30 years)
        self.idle_timer
            .as_mut()
            .reset(Instant::now() + Duration::from_secs(86400 * 365 * 30));
    }

    pub fn reset_idle_timer(&mut self) {
        let config = self.config();
        self.idle_timer
            .as_mut()
            .reset(Instant::now() + config.idle_timeout);
    }

    pub fn clear_status(&mut self) {
        self.status_msg = None;
    }

    /// Shows the output of a command, which takes several lines, in the
    /// info box until the next key is typed.
    pub fn show_output(&mut self, info: Info) {
        self.last_output = Some(Output::Box(info.clone()));
        self.autoinfo = Some(info);
        self.output_shown = true;
    }

    /// Shows the last output of a command that took several lines again,
    /// the way it was shown, if there was one.
    pub fn show_last_output(&mut self) {
        match self.last_output.clone() {
            Some(Output::Box(info)) => self.show_output(info),
            Some(Output::Message(message)) => self.set_status(message),
            None => {}
        }
    }

    #[inline]
    pub fn set_status<T: Into<Cow<'static, str>>>(&mut self, status: T) {
        let status = status.into();
        log::debug!("editor status: {}", status);
        if status.contains('\n') {
            self.last_output = Some(Output::Message(status.to_string()));
        }
        self.status_msg = Some((status, Severity::Info));
    }

    #[inline]
    pub fn set_error<T: Into<Cow<'static, str>>>(&mut self, error: T) {
        let error = error.into();
        log::debug!("editor error: {}", error);
        self.status_msg = Some((error, Severity::Error));
        self.errored = true;
    }

    #[inline]
    pub fn set_warning<T: Into<Cow<'static, str>>>(&mut self, warning: T) {
        let warning = warning.into();
        log::warn!("editor warning: {}", warning);
        self.status_msg = Some((warning, Severity::Warning));
    }

    #[inline]
    pub fn get_status(&self) -> Option<(&Cow<'static, str>, &Severity)> {
        self.status_msg.as_ref().map(|(status, sev)| (status, sev))
    }

    /// Returns true if the current status is an error
    #[inline]
    pub fn is_err(&self) -> bool {
        self.status_msg
            .as_ref()
            .map(|(_, sev)| *sev == Severity::Error)
            .unwrap_or(false)
    }

    pub fn unset_theme_preview(&mut self) -> anyhow::Result<()> {
        if let Some(last_theme) = self.last_theme.take() {
            self.set_theme(last_theme)?;
        }
        // None likely occurs when the user types ":theme" and then exits before previewing
        Ok(())
    }

    pub fn set_theme_preview(&mut self, theme: Theme) -> anyhow::Result<()> {
        self.set_theme_impl(theme, ThemeAction::Preview)
    }

    pub fn set_theme(&mut self, theme: Theme) -> anyhow::Result<()> {
        self.set_theme_impl(theme, ThemeAction::Set)
    }

    fn set_theme_impl(&mut self, theme: Theme, preview: ThemeAction) -> anyhow::Result<()> {
        // `ui.selection` is the only scope required to be able to render a theme.
        if theme.find_highlight_exact("ui.selection").is_none() {
            bail!("Invalid theme: `ui.selection` required");
        }

        let scopes = theme.scopes();
        (*self.syn_loader).load().set_scopes(scopes.to_vec());

        match preview {
            ThemeAction::Preview => {
                let last_theme = std::mem::replace(&mut self.theme, theme);
                // only insert on first preview: this will be the last theme the user has saved
                self.last_theme.get_or_insert(last_theme);
            }
            ThemeAction::Set => {
                self.last_theme = None;
                self.theme = theme;
            }
        }

        self._refresh();
        self.config_events.0.send(ConfigEvent::ThemeChanged)?;

        Ok(())
    }

    #[inline]
    pub fn language_server_by_id(
        &self,
        language_server_id: LanguageServerId,
    ) -> Option<&helix_lsp::Client> {
        self.language_servers
            .get_by_id(language_server_id)
            .map(|client| &**client)
    }

    /// Refreshes the language server for a given document
    pub fn refresh_language_servers(&mut self, doc_id: DocumentId) {
        self.launch_language_servers(doc_id)
    }

    /// moves/renames a path, invoking any event handlers (currently only lsp)
    /// and calling `set_doc_path` if the file is open in the editor
    pub fn move_path(&mut self, old_path: &Path, new_path: &Path) -> io::Result<()> {
        let new_path = canonicalize(new_path);
        // sanity check
        if old_path == new_path {
            return Ok(());
        }
        let is_dir = old_path.is_dir();
        let language_servers: Vec<_> = self
            .language_servers
            .iter_clients()
            .filter(|client| client.is_initialized())
            .cloned()
            .collect();
        for language_server in language_servers {
            let Some(request) = language_server.will_rename(old_path, &new_path, is_dir) else {
                continue;
            };
            // This blocks the main tokio task, so run it outside the cooperative budget. Once the
            // budget is spent, the reply and the timeout would both stay pending forever.
            let edit = match helix_lsp::block_on(tokio::task::unconstrained(request)) {
                Ok(edit) => edit.unwrap_or_default(),
                Err(err) => {
                    log::error!("invalid willRename response: {err:?}");
                    continue;
                }
            };
            if let Err(err) = self.apply_workspace_edit(language_server.offset_encoding(), &edit) {
                log::error!("failed to apply workspace edit: {err:?}")
            }
        }

        if old_path.exists() {
            fs::rename(old_path, &new_path)?;
        }

        if let Some(doc) = self.document_by_path(old_path) {
            self.set_doc_path(doc.id(), &new_path);
        }
        let is_dir = new_path.is_dir();
        for ls in self.language_servers.iter_clients() {
            // A new language server might have been started in `set_doc_path` and won't
            // be initialized yet. Skip the `did_rename` notification for this server.
            if !ls.is_initialized() {
                continue;
            }
            ls.did_rename(old_path, &new_path, is_dir);
        }
        self.language_servers
            .file_event_handler
            .file_changed(old_path.to_owned());
        self.language_servers
            .file_event_handler
            .file_changed(new_path);
        Ok(())
    }

    pub fn create_path(&mut self, path: &Path, is_dir: bool) -> io::Result<()> {
        let path = canonicalize(path);
        let language_servers: Vec<_> = self
            .language_servers
            .iter_clients()
            .filter(|client| client.is_initialized())
            .cloned()
            .collect();
        for language_server in language_servers {
            let Some(request) = language_server.will_create(&path, is_dir) else {
                continue;
            };
            let edit = match helix_lsp::block_on(tokio::task::unconstrained(request)) {
                Ok(edit) => edit.unwrap_or_default(),
                Err(err) => {
                    log::error!("invalid willCreate response: {err:?}");
                    continue;
                }
            };
            if let Err(err) = self.apply_workspace_edit(language_server.offset_encoding(), &edit) {
                log::error!("failed to apply workspace edit: {err:?}")
            }
        }

        if let Some(dir) = path.parent() {
            if !dir.is_dir() {
                fs::create_dir_all(dir)?;
            }
        }
        if is_dir {
            fs::create_dir(&path)?;
        } else {
            fs::write(&path, [])?;
        }

        for ls in self.language_servers.iter_clients() {
            if !ls.is_initialized() {
                continue;
            }
            ls.did_create(&path, is_dir);
        }
        self.language_servers.file_event_handler.file_changed(path);
        Ok(())
    }

    pub fn delete_path(&mut self, path: &Path, recursive: bool) -> io::Result<()> {
        let path = canonicalize(path);
        let is_dir = path.is_dir();
        let language_servers: Vec<_> = self
            .language_servers
            .iter_clients()
            .filter(|client| client.is_initialized())
            .cloned()
            .collect();
        for language_server in language_servers {
            let Some(request) = language_server.will_delete(&path, is_dir) else {
                continue;
            };
            let edit = match helix_lsp::block_on(tokio::task::unconstrained(request)) {
                Ok(edit) => edit.unwrap_or_default(),
                Err(err) => {
                    log::error!("invalid willDelete response: {err:?}");
                    continue;
                }
            };
            if let Err(err) = self.apply_workspace_edit(language_server.offset_encoding(), &edit) {
                log::error!("failed to apply workspace edit: {err:?}")
            }
        }

        if is_dir {
            if recursive {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_dir(&path)?;
            }
        } else {
            fs::remove_file(&path)?;
        }

        for ls in self.language_servers.iter_clients() {
            if !ls.is_initialized() {
                continue;
            }
            ls.did_delete(&path, is_dir);
        }
        self.language_servers.file_event_handler.file_changed(path);
        Ok(())
    }

    pub fn set_doc_path(&mut self, doc_id: DocumentId, path: &Path) {
        let doc = doc_mut!(self, &doc_id);
        let old_path = doc.path();

        if let Some(old_path) = old_path {
            // sanity check, should not occur but some callers (like an LSP) may
            // create bogus calls
            if old_path == path {
                return;
            }
            // if we are open in LSPs send did_close notification
            for language_server in doc.language_servers() {
                language_server.text_document_did_close(doc.identifier());
            }
        }
        // we need to clear the list of language servers here so that
        // refresh_doc_language/refresh_language_servers doesn't resend
        // text_document_did_close. Since we called `text_document_did_close`
        // we have fully unregistered this document from its LS
        doc.language_servers.clear();
        doc.set_path(Some(path));
        doc.detect_editor_config();
        self.refresh_doc_language(doc_id)
    }

    pub fn refresh_doc_language(&mut self, doc_id: DocumentId) {
        let loader = self.syn_loader.load();
        let doc = doc_mut!(self, &doc_id);
        doc.detect_language(&loader);
        doc.detect_editor_config();
        doc.detect_indent_style();
        self.refresh_language_servers(doc_id);
        let doc = doc_mut!(self, &doc_id);
        let diagnostics = Editor::doc_diagnostics(&self.language_servers, &self.diagnostics, doc);
        doc.replace_diagnostics(diagnostics, &[], None);
        doc.reset_all_inlay_hints();
    }

    /// Launch a language server for a given document
    pub fn launch_language_servers(&mut self, doc_id: DocumentId) {
        if !self.config().lsp.enable {
            return;
        }
        // if doc doesn't have a URL it's a scratch buffer, ignore it
        let Some(doc) = self.documents.get_mut(&doc_id) else {
            return;
        };
        let Some(doc_url) = doc.url() else {
            return;
        };
        let (lang, path) = (doc.language.clone(), doc.path());
        let config = doc.config.load();
        let root_dirs = &config.workspace_lsp_roots;

        let workspace = doc.workspace_root();
        let trust = self.workspace_trust.query(workspace, TrustQuery::Lsp);
        if !trust.is_trusted() {
            return;
        }

        // store only successfully started language servers
        let language_servers = lang.as_ref().map_or_else(HashMap::default, |language| {
            self.language_servers
                .get(language, path, root_dirs, config.lsp.snippets)
                .filter_map(|(lang, client)| match client {
                    Ok(client) => Some((lang, client)),
                    Err(err) => {
                        if let helix_lsp::Error::ExecutableNotFound(err) = err {
                            // Silence by default since some language servers might just not be installed
                            log::debug!(
                                "Language server not found for `{}` {} {}", language.scope, lang, err,
                            );
                        } else {
                            log::error!(
                                "Failed to initialize the language servers for `{}` - `{}` {{ {} }}",
                                language.scope,
                                lang,
                                err
                            );
                        }
                        None
                    }
                })
                .collect::<HashMap<_, _>>()
        });

        if language_servers.is_empty() && doc.language_servers.is_empty() {
            return;
        }

        let language_id = doc.language_id().map(ToOwned::to_owned).unwrap_or_default();

        // only spawn new language servers if the servers aren't the same
        let doc_language_servers_not_in_registry =
            doc.language_servers.iter().filter(|(name, doc_ls)| {
                language_servers
                    .get(*name)
                    .is_none_or(|ls| ls.id() != doc_ls.id())
            });

        for (_, language_server) in doc_language_servers_not_in_registry {
            language_server.text_document_did_close(doc.identifier());
        }

        let language_servers_not_in_doc = language_servers.iter().filter(|(name, ls)| {
            doc.language_servers
                .get(*name)
                .is_none_or(|doc_ls| ls.id() != doc_ls.id())
        });

        for (_, language_server) in language_servers_not_in_doc {
            // TODO: this now races with on_init code if the init happens too quickly
            language_server.text_document_did_open(
                doc_url.clone(),
                doc.version(),
                doc.text(),
                language_id.clone(),
            );
        }

        doc.language_servers = language_servers;
    }

    fn _refresh(&mut self) {
        self.fit_tree();
        let config = self.config();

        // Reset the inlay hints annotations *before* updating the views, that way we ensure they
        // will disappear during the `.sync_change(doc)` call below.
        //
        // We can't simply check this config when rendering because inlay hints are only parts of
        // the possible annotations, and others could still be active, so we need to selectively
        // drop the inlay hints.
        if !config.lsp.display_inlay_hints {
            for doc in self.documents_mut() {
                doc.reset_all_inlay_hints();
            }
        }

        for page in 0..self.tree.tab_count() {
            let parked = page != self.tree.tab_index();
            for (id, view) in self.tree.tab_windows(page) {
                self.documents
                    .get_mut(&view.doc)
                    .unwrap()
                    .park_view(id, parked);
            }
        }

        // a window whose height changed keeps its cursor line in place
        for change in self.tree.take_changes() {
            match change {
                tree::Change::Height { window, height } if self.tree.contains(window) => {
                    let view = self.tree.get_mut(window);
                    let doc = doc_mut!(self, &view.doc);
                    view.height_changed(doc, height.into());
                }
                tree::Change::Moved { window, beside }
                    if self.tree.contains(window) && self.tree.contains(beside) =>
                {
                    let view = self.tree.get_mut(beside);
                    view.capture_fraction(&self.documents[&view.doc]);
                    let beside = view.clone();
                    self.tree.get_mut(window).moved_beside(&beside);
                }
                _ => {}
            }
        }

        for (view, _) in self.tree.views_mut() {
            let doc = doc_mut!(self, &view.doc);
            view.gutters = config.gutters.clone();
            view.ensure_cursor_in_view(doc, self.options.scrolloff())
        }
    }

    /// Call after changing the sizes of windows through [`Editor::tree`]:
    /// every window shows its cursor again.
    pub fn windows_resized(&mut self) {
        self._refresh();
    }

    fn replace_document_in_view(&mut self, current_view: ViewId, doc_id: DocumentId) {
        let scrolloff = self.options.scrolloff();
        let view = self.tree.get_mut(current_view);

        let switched_buffer = view.doc != doc_id;
        view.doc = doc_id;
        let doc = doc_mut!(self, &doc_id);

        if switched_buffer {
            view.jumps.buffer_context(doc);
            self.options.start_foldlevel(&mut view.options);
        }
        doc.ensure_view_init(view.id);
        doc.mark_as_focused();

        view.ensure_cursor_in_view(doc, scrolloff)
    }

    pub fn switch(&mut self, id: DocumentId, action: Action) {
        use crate::tree::Layout;

        if !self.documents.contains_key(&id) {
            log::error!("cannot switch to document that does not exist (anymore)");
            return;
        }
        // the cmdline window shows no other buffer and is not split
        if !matches!(action, Action::Load) && self.in_cmdwin() {
            return;
        }

        if !matches!(action, Action::Load) {
            self.enter_normal_mode();
        }

        let focust_lost = match action {
            Action::Replace => {
                let (view, doc) = current_ref!(self);
                // If the current view is an empty scratch buffer and is not displayed in any other views, delete it.
                // Boolean value is determined before the call to `view_mut` because the operation requires a borrow
                // of `self.tree`, which is mutably borrowed when `view_mut` is called.
                let remove_empty_scratch = !doc.is_modified()
                    // If the buffer has no path and is not modified, it is an empty scratch buffer.
                    && doc.path().is_none()
                    // vim keeps a buffer with no name that holds text
                    && doc.is_blank()
                    // If the buffer we are changing to is not this buffer
                    && id != doc.id
                    // Ensure the buffer is not displayed in any other splits.
                    && !self
                        .tree
                        .all_views()
                        .any(|(v, _)| v.doc == doc.id && v.id != view.id);

                let (view, doc) = current!(self);
                let view_id = view.id;

                // Append any outstanding changes to history in the old document.
                doc.append_changes_to_history(view);

                if remove_empty_scratch {
                    // Copy `doc.id` into a variable before calling `self.documents.remove`, which requires a mutable
                    // borrow, invalidating direct access to `doc.id`.
                    let id = doc.id;
                    self.documents.remove(&id);

                    // Remove the scratch buffer from any jumplists
                    for (view, _) in self.tree.views_mut() {
                        view.remove_document(&id);
                    }
                } else {
                    view.push_jump(doc);
                    // Set last accessed doc if it is a different document
                    if doc.id != id {
                        doc.leave_view(view);
                        if let Some(path) = doc.path() {
                            self.files.closed_at.remove(path);
                        }
                        view.add_to_history(view.doc);
                        // Set last modified doc if modified and last modified doc is different
                        if std::mem::take(&mut doc.modified_since_accessed)
                            && view.last_modified_docs[0] != Some(view.doc)
                        {
                            view.last_modified_docs = [Some(view.doc), view.last_modified_docs[0]];
                        }
                    }
                }

                self.replace_document_in_view(view_id, id);

                dispatch(DocumentFocusLost {
                    editor: self,
                    doc: id,
                });
                return;
            }
            Action::Load => {
                let view_id = view!(self).id;
                let doc = doc_mut!(self, &id);
                doc.ensure_view_init(view_id);
                doc.mark_as_focused();
                return;
            }
            Action::HorizontalSplit | Action::VerticalSplit => {
                let previous_view = self.tree.focus;
                let focus_lost = self.tree.try_get(previous_view).map(|view| view.doc);
                // a window on the same buffer shows it as the current one does
                let old = self.tree.try_get(self.tree.focus).filter(|v| id == v.doc);
                let shown = old.and_then(|view| {
                    let doc = self.documents.get(&id)?;
                    Some((
                        doc.selection(view.id).clone(),
                        doc.get_view_offset(view.id)?,
                    ))
                });
                if self.tree.try_get(self.tree.focus).is_some() {
                    let view = self.tree.get_mut(self.tree.focus);
                    view.capture_fraction(&self.documents[&view.doc]);
                }
                // copy the current view, unless there is no view yet
                let view = self
                    .tree
                    .try_get(self.tree.focus)
                    .filter(|v| id == v.doc) // Different Document
                    .cloned()
                    .map(|mut view| {
                        view.split_off();
                        view
                    })
                    .unwrap_or_else(|| self.new_view(id));
                let view_id = self.tree.split(
                    view,
                    match action {
                        Action::HorizontalSplit => Layout::Horizontal,
                        Action::VerticalSplit => Layout::Vertical,
                        _ => unreachable!(),
                    },
                );
                // a window that is split off another gets a copy of its
                // location lists
                if self.tree.try_get(previous_view).is_some() && previous_view != view_id {
                    self.inherit_location(previous_view, view_id);
                } else {
                    self.tree.get_mut(view_id).location = None;
                }
                // A split onto another buffer starts with the source window's
                // jumps, plus the place it left, and its own context mark.
                if let Some(old_id) = focus_lost.filter(|old| *old != id) {
                    let old_view = self.tree.get(previous_view);
                    let left = old_view.cursor_entry(&self.documents[&old_id]);
                    let jumps = old_view.jumps.enter_buffer(left, doc_mut!(self, &id));
                    self.tree.get_mut(view_id).jumps = jumps;
                }
                if focus_lost == Some(id) {
                    // a window on the same buffer has the folds of the
                    // current one
                    doc_mut!(self, &id).copy_folds(previous_view, view_id);
                } else if focus_lost.is_some() || self.documents[&id].path().is_some() {
                    // the buffer with no name the editor starts with is
                    // not one it starts to edit
                    let view = self.tree.get_mut(view_id);
                    self.options.start_foldlevel(&mut view.options);
                }
                let doc = doc_mut!(self, &id);
                doc.ensure_view_init(view_id);
                if let Some((selection, offset)) = shown {
                    doc.set_selection(view_id, selection);
                    doc.set_view_offset(view_id, offset);
                }
                doc.mark_as_focused();
                focus_lost
            }
        };

        self._refresh();
        if let Some(focus_lost) = focust_lost {
            dispatch(DocumentFocusLost {
                editor: self,
                doc: focus_lost,
            });
        }
    }

    /// Generate an id for a new document and register it.
    fn new_document(&mut self, mut doc: Document) -> DocumentId {
        let id = self.next_document_id;
        // Safety: adding 1 from 1 is fine, practically impossible to reach usize max
        self.next_document_id =
            DocumentId(unsafe { NonZeroUsize::new_unchecked(self.next_document_id.0.get() + 1) });
        doc.id = id;
        doc.inherit_options(&self.options);
        // the quickfix entries in the file of the buffer follow its text
        if let Some(path) = doc.path().map(|path| path.to_path_buf()) {
            let stacks = std::iter::once(&self.quickfix)
                .chain(self.locations.values())
                .map(|lists| &lists.stack);
            for entry in stacks.flat_map(|stack| stack.entries()) {
                if entry.path == path {
                    doc.quickfix_lines.track(entry);
                }
            }
        }
        self.documents.insert(id, doc);

        let (save_sender, save_receiver) = tokio::sync::mpsc::unbounded_channel();
        self.saves.insert(id, save_sender);

        let stream = UnboundedReceiverStream::new(save_receiver).flatten();
        self.save_queue.push(stream);

        id
    }

    /// Shows `doc`, a buffer that no file was read into, in a window that
    /// `action` makes.
    pub fn new_file_from_document(&mut self, action: Action, doc: Document) -> DocumentId {
        let parked = self.park_empty_scratch(action);
        let id = self.new_document(doc);
        self.unpark(parked);
        self.switch(id, action);
        id
    }

    /// vim edits a file in an empty buffer with no name in the place of
    /// that buffer, which so keeps its number. Here the window is about to
    /// show a new buffer in its place and the empty one will be forgotten
    /// (see [`Editor::switch`]): the empty buffer gives its number to the
    /// buffer that is made next and takes the number after it. Returns the
    /// number it took.
    fn park_empty_scratch(&mut self, action: Action) -> Option<DocumentId> {
        if !matches!(action, Action::Replace) || self.cmdwin.is_some() {
            return None;
        }
        let view = self.tree.try_get(self.tree.focus)?;
        let doc = self.documents.get(&view.doc)?;
        let alone = !self
            .tree
            .all_views()
            .any(|(other, _)| other.doc == doc.id && other.id != view.id);
        if doc.is_modified() || doc.path().is_some() || !doc.is_blank() || !alone {
            return None;
        }
        let old = doc.id;
        let parked = self.next_document_id;
        let mut doc = self.documents.remove(&old)?;
        doc.id = parked;
        self.documents.insert(parked, doc);
        if let Some(sender) = self.saves.remove(&old) {
            self.saves.insert(parked, sender);
        }
        for (view, _) in self.tree.views_mut() {
            view.remove_document(&old);
            if view.doc == old {
                view.doc = parked;
            }
        }
        self.next_document_id = old;
        Some(parked)
    }

    /// The buffer made after [`Editor::park_empty_scratch`] took the number
    /// of the empty one: the next buffer takes the number the empty one is
    /// parked on, which is free once the window shows another buffer.
    fn unpark(&mut self, parked: Option<DocumentId>) {
        if let Some(parked) = parked {
            self.next_document_id = parked;
        }
    }

    pub fn new_file(&mut self, action: Action) -> DocumentId {
        self.new_file_from_document(
            action,
            Document::default(self.config.clone(), self.syn_loader.clone()),
        )
    }

    pub fn new_file_from_stdin(&mut self, action: Action) -> Result<DocumentId, Error> {
        let (stdin, encoding, has_bom) = crate::document::read_to_string(&mut stdin(), None)?;
        let doc = Document::from(
            helix_core::Rope::default(),
            Some((encoding, has_bom)),
            self.config.clone(),
            self.syn_loader.clone(),
        );
        let doc_id = self.new_file_from_document(action, doc);
        let doc = doc_mut!(self, &doc_id);
        let view = view_mut!(self);
        doc.ensure_view_init(view.id);
        let transaction =
            helix_core::Transaction::insert(doc.text(), doc.selection(view.id), stdin.into())
                .with_selection(Selection::point(0));
        doc.apply(&transaction, view.id);
        doc.append_changes_to_history(view);
        Ok(doc_id)
    }

    /// Where the window `id` is, and the entries of its jumplist, as far
    /// as they are in files.
    pub fn window_places(&self, id: ViewId) -> Option<crate::marks::WindowPlaces> {
        let view = self.tree.try_get(id)?;
        let cursor = self.documents.get(&view.doc).and_then(|doc| {
            let path = doc.path()?.to_path_buf();
            let text = doc.text().slice(..);
            let cursor = doc.selections().get(&view.id)?.primary().cursor(text);
            let line = text.char_to_line(cursor);
            let column = text.char_to_byte(cursor) - text.line_to_byte(line);
            Some((path, (line, column)))
        });
        let jumps = view
            .jumps
            .iter()
            .filter_map(|entry| {
                Some(match self.documents.get(&entry.doc_id) {
                    Some(doc) => (doc.path()?.to_path_buf(), entry.pos(doc), entry.time()),
                    None => (
                        self.files.path_of(entry.doc_id)?.to_path_buf(),
                        entry.pos_in_file(),
                        entry.time(),
                    ),
                })
            })
            .collect();
        Some(crate::marks::WindowPlaces { cursor, jumps })
    }

    /// The file `path` is the buffer `id` now: what was known of the file
    /// while it was not open belongs to the buffer: the uppercase and
    /// numbered marks in it, its own marks, and the jumplist entries in it.
    pub fn file_opened(&mut self, id: DocumentId, path: &Path) {
        self.global_marks.buffer_opened(id, path);
        if let Some(marks) = self.files.marks.remove(path) {
            if let Some(doc) = self.documents.get_mut(&id) {
                doc.marks.restore_file(&marks);
                // what reading the file did not set
                for (mark, was) in doc.change_marks.iter_mut().zip(marks.changed) {
                    *mark = mark.or(was);
                }
            }
        }
        if let Some(was) = self.files.opened(path) {
            for (view, _) in self.tree.views_mut() {
                view.jumps.file_opened(was, id);
            }
        }
    }

    pub fn document_id_by_path(&self, path: &Path) -> Option<DocumentId> {
        self.document_by_path(path).map(|doc| doc.id)
    }

    // ??? possible use for integration tests
    pub fn open(&mut self, path: &Path, action: Action) -> Result<DocumentId, DocumentOpenError> {
        let path = helix_stdx::path::canonicalize(path);
        let id = self.document_id_by_path(&path);

        let id = if let Some(id) = id {
            id
        } else {
            let mut doc = Document::open(
                &path,
                None,
                true,
                self.config.clone(),
                self.syn_loader.clone(),
            )?;

            let diagnostics =
                Editor::doc_diagnostics(&self.language_servers, &self.diagnostics, &doc);
            doc.replace_diagnostics(diagnostics, &[], None);

            let trust_full = self
                .workspace_trust
                .query(doc.workspace_root(), TrustQuery::Git)
                .is_trusted();
            if let Some(diff_base) = self.diff_providers.get_diff_base(&path, trust_full) {
                doc.set_diff_base(diff_base);
            }
            doc.set_version_control_head(
                self.diff_providers.get_current_head_name(&path, trust_full),
            );

            let parked = self.park_empty_scratch(action);
            let id = self.new_document(doc);
            self.unpark(parked);
            self.file_opened(id, &path);
            self.launch_language_servers(id);

            helix_event::dispatch(DocumentDidOpen {
                editor: self,
                doc: id,
            });

            id
        };

        self.switch(id, action);

        Ok(id)
    }

    /// The height of the cmdline window: the Oracle's default of
    /// `cmdwinheight`.
    const CMDWIN_HEIGHT: u16 = 7;

    /// Opens the cmdline window for the command line that begins with
    /// `kind`: a window at the bottom on a new buffer of `lines`, with the
    /// cursor in the last one at the byte `column`. The editor is in Normal
    /// mode in it.
    pub fn open_cmdwin(&mut self, kind: char, lines: &[&str], column: usize) -> Result<(), String> {
        if self.cmdwin.is_some() {
            return Err("E1292: Command-line window is already open".into());
        }
        let offsets = self
            .tree
            .views()
            .map(|(view, _)| {
                (
                    view.id,
                    view.doc,
                    self.documents[&view.doc].view_offset(view.id),
                )
            })
            .collect();
        {
            let (view, doc) = current!(self);
            doc.append_changes_to_history(view);
        }

        let mut text = lines.join("\n");
        text.push('\n');
        let doc = Document::from(
            helix_core::Rope::from(text),
            None,
            self.config.clone(),
            self.syn_loader.clone(),
        );
        let doc_id = self.new_document(doc);
        let view = self.new_view(doc_id);
        let Some((view_id, saved)) = self.tree.open_at_bottom(view, Self::CMDWIN_HEIGHT) else {
            self.documents.remove(&doc_id);
            self.saves.remove(&doc_id);
            return Err("E36: Not enough room".into());
        };
        self.mode = Mode::Normal;
        let doc = doc_mut!(self, &doc_id);
        doc.ensure_view_init(view_id);
        // the marks `"` and `'` of a buffer that is new in its window
        self.tree.get_mut(view_id).jumps.buffer_context(doc);
        let slice = doc.text().slice(..);
        let line = lines.len().saturating_sub(1);
        let start = slice.line_to_byte(line);
        let column = column.min(lines.last().map_or(0, |line| line.len()));
        let pos = slice.byte_to_char(start + column);
        let selection = if column > 0 && column == lines.last().map_or(0, |line| line.len()) {
            // the cursor of the command line was after its last character,
            // and there it stays
            Selection::point(pos)
        } else {
            Selection::single(
                pos,
                helix_core::graphemes::next_grapheme_boundary(slice, pos),
            )
        };
        doc.set_selection(view_id, selection);
        doc.mark_as_focused();
        self.cmdwin = Some(crate::cmdline::Window {
            kind,
            return_to_prompt: false,
            view: view_id,
            doc: doc_id,
            saved,
            offsets,
        });
        self._refresh();
        Ok(())
    }

    /// Closes the cmdline window and deletes its buffer: the other windows
    /// are as large as they were and show what they showed. Returns the
    /// window that was open, if one was.
    pub fn close_cmdwin(&mut self) -> Option<crate::cmdline::Window> {
        let mut window = self.cmdwin.take()?;
        if !self.tree.contains(window.view) {
            return Some(window);
        }
        for doc in self.documents_mut() {
            doc.remove_view(window.view);
        }
        let saved = window.saved.clone();
        self.tree.close_restoring(window.view, saved);
        self.documents.remove(&window.doc);
        self.saves.remove(&window.doc);
        for (view, _) in self.tree.views_mut() {
            view.remove_document(&window.doc);
        }
        self.mode = Mode::Normal;
        self._refresh();
        for (view, doc, offset) in std::mem::take(&mut window.offsets) {
            let shows = self.tree.try_get(view).is_some_and(|view| view.doc == doc);
            if let Some(doc) = self.documents.get_mut(&doc).filter(|_| shows) {
                doc.set_view_offset(view, offset);
            }
        }
        Some(window)
    }

    /// The lists `which` names: the quickfix lists, or the location
    /// lists of that number, if there are any.
    pub fn lists(&self, which: Which) -> Option<&crate::quickfix::Quickfix> {
        match which {
            Which::Quickfix => Some(&self.quickfix),
            Which::Location(number) => self.locations.get(&number),
        }
    }

    /// As [`Self::lists`]; location lists of a number that has none yet
    /// start with no list.
    pub fn lists_mut(&mut self, which: Which) -> &mut crate::quickfix::Quickfix {
        match which {
            Which::Quickfix => &mut self.quickfix,
            Which::Location(number) => self.locations.entry(number).or_default(),
        }
    }

    /// The location lists of the window `view`: those it has, or new ones
    /// with no list in them.
    pub fn location_of(&mut self, view: ViewId) -> Which {
        if let Some(number) = self.tree.get(view).location {
            return Which::Location(number);
        }
        self.forget_locations();
        let number = self.next_location;
        self.next_location += 1;
        self.locations.insert(number, Default::default());
        self.tree.get_mut(view).location = Some(number);
        Which::Location(number)
    }

    /// The window `to` gets a copy of the location lists of the window
    /// `from`, as a window that is split off another does.
    fn inherit_location(&mut self, from: ViewId, to: ViewId) {
        let stack = self
            .tree
            .get(from)
            .location
            .and_then(|number| self.locations.get(&number))
            .map(|lists| lists.stack.clone());
        self.tree.get_mut(to).location = None;
        if let Some(stack) = stack {
            let which = self.location_of(to);
            self.lists_mut(which).stack = stack;
        }
    }

    /// The location lists no window names any more are forgotten.
    fn forget_locations(&mut self) {
        // the buffer of a window of lists that was closed goes first
        let numbers: Vec<usize> = self.locations.keys().copied().collect();
        for number in numbers {
            self.quickfix_window(Which::Location(number));
        }
        let named: Vec<usize> = self
            .tree
            .all_views()
            .filter_map(|(view, _)| view.location)
            .collect();
        self.locations.retain(|number, _| named.contains(number));
    }

    /// Which lists the window `view` shows, if it is the quickfix window
    /// or the window of location lists.
    pub fn list_window(&self, view: ViewId) -> Option<Which> {
        let shows = |lists: &crate::quickfix::Quickfix| {
            lists.window.is_some_and(|window| {
                window.view == view
                    && self
                        .tree
                        .try_get(view)
                        .is_some_and(|view| view.doc == window.doc)
            })
        };
        if shows(&self.quickfix) {
            return Some(Which::Quickfix);
        }
        self.locations
            .iter()
            .find(|(_, lists)| shows(lists))
            .map(|(number, _)| Which::Location(*number))
    }

    /// The window that shows the lists `which` (the quickfix window, or
    /// the window of location lists), if it is open. One that was closed
    /// as any window is, or shows another buffer now, is forgotten with
    /// its buffer.
    pub fn quickfix_window(&mut self, which: Which) -> Option<crate::quickfix::Window> {
        let window = self.lists(which)?.window?;
        let shows = self
            .tree
            .all_views()
            .any(|(view, _)| view.id == window.view && view.doc == window.doc);
        if shows {
            return Some(window);
        }
        let lists = self.lists_mut(which);
        lists.window = None;
        lists.left_at = Some(lists.cursor_line);
        let elsewhere = self
            .tree
            .all_views()
            .any(|(view, _)| view.doc == window.doc);
        if !elsewhere {
            self.documents.remove(&window.doc);
            self.saves.remove(&window.doc);
            for (view, _) in self.tree.views_mut() {
                view.remove_document(&window.doc);
            }
        }
        None
    }

    /// Opens the window of the lists `which`. The quickfix window splits
    /// the last window and the window of location lists the current one;
    /// the new window below it is `height` lines high and shows a new
    /// buffer of `lines` that takes no change, with the cursor in the line
    /// `current`. The window has the focus.
    pub fn open_quickfix_window(
        &mut self,
        which: Which,
        lines: &[String],
        current: usize,
        height: u16,
    ) -> Result<(), String> {
        {
            let (view, doc) = current!(self);
            doc.append_changes_to_history(view);
        }
        if which == Which::Quickfix {
            if let Some((last, _)) = self.tree.traverse().next_back() {
                self.focus(last);
            }
        }
        if !self.tree.has_room_to_split(crate::tree::Layout::Horizontal) {
            return Err("E36: Not enough room".into());
        }
        let doc = Document::from(
            helix_core::Rope::from(lines.join("\n") + "\n"),
            None,
            self.config.clone(),
            self.syn_loader.clone(),
        );
        let doc_id = self.new_document(doc);
        let mut view = self.new_view(doc_id);
        // the window of location lists shares them with the window it
        // was opened from
        view.location = match which {
            Which::Quickfix => None,
            Which::Location(number) => Some(number),
        };
        // below the window that is split, whatever `splitbelow` says
        let sizing = self.tree.sizing();
        let mut below = sizing;
        below.splitbelow = true;
        self.tree.set_sizing(below, None);
        self.tree.size_next_split(Some(height));
        let view_id = self.tree.split(view, crate::tree::Layout::Horizontal);
        self.tree.set_sizing(sizing, None);
        self.mode = Mode::Normal;
        let left_at = self.lists(which).and_then(|lists| lists.left_at);
        let doc = doc_mut!(self, &doc_id);
        doc.ensure_view_init(view_id);
        doc.set_option(
            crate::options::Opt::Modifiable,
            crate::options::Value::Bool(false),
        );
        self.tree.get_mut(view_id).jumps.buffer_context(doc);
        // the buffer of a window that was closed is where its cursor was
        // left: the mark `"` says so
        if let Some(line) = left_at {
            let line = line.min(lines.len().saturating_sub(1));
            doc.marks.set('"', (line, 0));
        }
        doc.mark_as_focused();
        self.lists_mut(which).window = Some(crate::quickfix::Window {
            view: view_id,
            doc: doc_id,
        });
        self.set_quickfix_line(which, current);
        self._refresh();
        Ok(())
    }

    /// Puts the cursor of the window of the lists `which` in the line
    /// `line`, from 0.
    pub fn set_quickfix_line(&mut self, which: Which, line: usize) {
        let Some(window) = self.quickfix_window(which) else {
            return;
        };
        let scrolloff = self.options.scrolloff();
        let doc = doc_mut!(self, &window.doc);
        let slice = doc.text().slice(..);
        let line = line.min(slice.len_lines().saturating_sub(2));
        let pos = slice.line_to_char(line);
        let end = helix_core::graphemes::next_grapheme_boundary(slice, pos);
        let empty = slice.get_char(pos).is_none_or(|c| c == '\n' || c == '\r');
        let selection = if empty {
            Selection::point(pos)
        } else {
            Selection::single(pos, end)
        };
        doc.set_selection(window.view, selection);
        let view = self.tree.get_mut(window.view);
        view.ensure_cursor_in_view(doc, scrolloff);
    }

    /// The window of the lists `which` lists `lines` from now on, with the
    /// cursor in the line `current`.
    pub fn set_quickfix_lines(&mut self, which: Which, lines: &[String], current: usize) {
        let Some(window) = self.quickfix_window(which) else {
            return;
        };
        let doc = doc_mut!(self, &window.doc);
        let text = lines.join("\n") + "\n";
        if *doc.text() != text {
            let transaction = helix_core::Transaction::change(
                doc.text(),
                [(0, doc.text().len_chars(), Some(text.into()))].into_iter(),
            );
            // the list is no change of the user: it sets no mark
            doc.apply_same_text(&transaction, window.view);
            let view = self.tree.get_mut(window.view);
            let doc = doc_mut!(self, &window.doc);
            doc.append_changes_to_history(view);
            doc.reset_modified();
        }
        self.set_quickfix_line(which, current);
    }

    /// Closes the window of the lists `which` and forgets its buffer.
    /// Returns whether it was open.
    pub fn close_quickfix_window(&mut self, which: Which) -> bool {
        let Some(window) = self.quickfix_window(which) else {
            return false;
        };
        self.close(window.view);
        // the buffer goes with the window
        self.quickfix_window(which);
        true
    }

    /// The help window, if it is open. One that was closed as any window
    /// is, or shows another buffer now, is forgotten with its buffer.
    pub fn help_window(&mut self) -> Option<crate::quickfix::Window> {
        let window = self.help?;
        let shows = self
            .tree
            .all_views()
            .any(|(view, _)| view.id == window.view && view.doc == window.doc);
        if shows {
            return Some(window);
        }
        self.help = None;
        let elsewhere = self
            .tree
            .all_views()
            .any(|(view, _)| view.doc == window.doc);
        if !elsewhere {
            self.documents.remove(&window.doc);
            self.saves.remove(&window.doc);
            for (view, _) in self.tree.views_mut() {
                view.remove_document(&window.doc);
            }
        }
        None
    }

    /// Gives the help window the focus. If there is none it opens,
    /// `height` lines high, on a new buffer of `text` that takes no change
    /// and is in no buffer list: above the current window if that is as
    /// wide as the screen or at least 80 columns, else at the very top.
    pub fn open_help_window(&mut self, text: &str, height: u16) -> Result<(), String> {
        if self.cmdwin.is_some() {
            return Err(crate::cmdline::E11.into());
        }
        if let Some(window) = self.help_window() {
            if self.tree.views().any(|(view, _)| view.id == window.view) {
                self.focus(window.view);
                self.enter_normal_mode();
                return Ok(());
            }
            // there is one help window: that of another tab page moves here
            self.close(window.view);
        }
        self.enter_normal_mode();
        {
            let (view, doc) = current!(self);
            doc.append_changes_to_history(view);
        }
        if !self.tree.has_room_to_split(crate::tree::Layout::Horizontal) {
            return Err("E36: Not enough room".into());
        }
        let wide = {
            let width = self.tree.window_width(self.tree.focus);
            width >= 80 || width >= self.tree.area().width.saturating_sub(1)
        };
        let doc = Document::from(
            helix_core::Rope::from(text),
            None,
            self.config.clone(),
            self.syn_loader.clone(),
        );
        let doc_id = self.new_document(doc);
        let view = self.new_view(doc_id);
        // above the window that is split, whatever `splitbelow` says
        let sizing = self.tree.sizing();
        let mut above = sizing;
        above.splitbelow = false;
        self.tree.set_sizing(above, None);
        self.tree.size_next_split(Some(height));
        let view_id = self.tree.split(view, crate::tree::Layout::Horizontal);
        if !wide {
            let moved = self
                .tree
                .move_to_edge(crate::tree::Direction::Up, Some(height));
            if moved.is_ok() {
                self.tree.set_window_height(view_id, height.into());
            }
        }
        self.tree.set_sizing(sizing, None);
        self.mode = Mode::Normal;
        let doc = doc_mut!(self, &doc_id);
        doc.ensure_view_init(view_id);
        doc.set_option(
            crate::options::Opt::Modifiable,
            crate::options::Value::Bool(false),
        );
        doc.set_option(
            crate::options::Opt::Readonly,
            crate::options::Value::Bool(true),
        );
        self.tree.get_mut(view_id).jumps.buffer_context(doc);
        doc.mark_as_focused();
        self.help = Some(crate::quickfix::Window {
            view: view_id,
            doc: doc_id,
        });
        self._refresh();
        Ok(())
    }

    /// Whether the cmdline window is open and `leaving` it for another
    /// window or buffer is refused: the error is shown.
    pub fn in_cmdwin(&mut self) -> bool {
        if self.cmdwin.is_some() {
            self.set_error(crate::cmdline::E11);
            true
        } else {
            false
        }
    }

    /// The window `id` goes, or its buffer does. If no other window shows
    /// the buffer, where the cursor is in it becomes the mark `"`.
    fn leave_last_view(&mut self, id: ViewId) {
        let Some(view) = self.tree.try_get(id) else {
            return;
        };
        let doc_id = view.doc;
        if self
            .tree
            .all_views()
            .any(|(other, _)| other.id != id && other.doc == doc_id)
        {
            return;
        }
        if let Some(doc) = self.documents.get_mut(&doc_id) {
            doc.leave_view(self.tree.get(id));
        }
    }

    pub fn close(&mut self, id: ViewId) {
        let places = self.window_places(id);
        if let Some((path, pos)) = places.as_ref().and_then(|places| places.cursor.clone()) {
            self.files.closed_at.insert(path, pos);
        }
        if id == self.tree.focus {
            self.files.left = places;
        }
        self.leave_last_view(id);
        // Remove selections for the closed view on all documents.
        for doc in self.documents_mut() {
            doc.remove_view(id);
        }
        self.tree.remove(id);
        // the buffer of the help window goes with the window
        self.help_window();
        self._refresh();
    }

    pub fn close_document(&mut self, doc_id: DocumentId, force: bool) -> Result<(), CloseError> {
        let doc = match self.documents.get(&doc_id) {
            Some(doc) => doc,
            None => return Err(CloseError::DoesNotExist),
        };
        if !force && doc.is_modified() {
            return Err(CloseError::BufferModified(doc.display_name().into_owned()));
        }

        // This will also disallow any follow-up writes
        self.saves.remove(&doc_id);

        // where the cursor is in the buffer is its mark `"`, which its file
        // keeps
        let focus = self.tree.focus;
        let shown = self
            .tree
            .all_views()
            .map(|(view, _)| view)
            .filter(|view| view.doc == doc_id)
            .max_by_key(|view| view.id == focus)
            .map(|view| view.id);
        if let Some(view) = shown {
            doc_mut!(self, &doc_id).leave_view(self.tree.get(view));
        }

        enum Action {
            Close(ViewId),
            ReplaceDoc(ViewId, DocumentId),
        }

        let actions: Vec<Action> = self
            .tree
            .views_mut()
            .filter_map(|(view, _focus)| {
                view.remove_document(&doc_id);

                if view.doc == doc_id {
                    // something was previously open in the view, switch to previous doc
                    if let Some(prev_doc) = view.docs_access_history.pop() {
                        Some(Action::ReplaceDoc(view.id, prev_doc))
                    } else {
                        // only the document that is being closed was in the view, close it
                        Some(Action::Close(view.id))
                    }
                } else {
                    None
                }
            })
            .collect();

        for action in actions {
            match action {
                Action::Close(view_id) => {
                    self.close(view_id);
                }
                Action::ReplaceDoc(view_id, doc_id) => {
                    self.replace_document_in_view(view_id, doc_id);
                }
            }
        }

        let doc = self.documents.remove(&doc_id).unwrap();
        self.global_marks.buffer_closed(doc_id, &doc.marks);
        if let Some(path) = doc.path() {
            let mut marks = doc.marks.for_file(None);
            marks.changed = doc.change_marks;
            self.files.marks.insert(path.to_path_buf(), marks);
        }

        // If the document we removed was visible in all views, we will have no more views. We don't
        // want to close the editor just for a simple buffer close, so we need to create a new view
        // containing either an existing document, or a brand new document.
        if self.tree.views().next().is_none() {
            let doc_id = self
                .documents
                .iter()
                .map(|(&doc_id, _)| doc_id)
                .next()
                .unwrap_or_else(|| {
                    self.new_document(Document::default(
                        self.config.clone(),
                        self.syn_loader.clone(),
                    ))
                });
            let view = self.new_view(doc_id);
            let view_id = self.tree.insert(view);
            let doc = doc_mut!(self, &doc_id);
            doc.ensure_view_init(view_id);
            doc.mark_as_focused();
        }

        self._refresh();

        helix_event::dispatch(DocumentDidClose { editor: self, doc });

        Ok(())
    }

    pub fn save<P: Into<PathBuf>>(
        &mut self,
        doc_id: DocumentId,
        path: Option<P>,
        force: bool,
    ) -> anyhow::Result<()> {
        // convert a channel of futures to pipe into main queue one by one
        // via stream.then() ? then push into main future

        let path = path.map(|path| path.into());
        let doc = doc_mut!(self, &doc_id);
        let doc_save_future = doc.save(path, force)?;

        // When a file is written to, notify the file event handler.
        // Note: This can be removed once proper file watching is implemented.
        let handler = self.language_servers.file_event_handler.clone();
        let future = async move {
            let res = doc_save_future.await;
            if let Ok(event) = &res {
                handler.file_changed(event.path.clone());
            }
            res
        };

        use futures_util::stream;

        self.saves
            .get(&doc_id)
            .ok_or_else(|| anyhow::format_err!("saves are closed for this document!"))?
            .send(stream::once(Box::pin(future)))
            .map_err(|err| anyhow!("failed to send save event: {}", err))?;

        self.write_count += 1;

        Ok(())
    }

    /// Whether the first line of the screen is taken: by the tab line, or
    /// by the line of buffers where the tab line leaves it free.
    pub fn show_tabline(&self) -> bool {
        self.show_tab_pages() || self.show_bufferline()
    }

    /// Whether the tab pages are listed on the first line (`showtabline`).
    pub fn show_tab_pages(&self) -> bool {
        match self.options.showtabline {
            0 => false,
            1 => self.tree.tab_count() > 1,
            // as in vim, every other value is "always"
            _ => true,
        }
    }

    /// Whether the open buffers are listed on the first line (the
    /// `bufferline` setting). The tab line comes first: with it on the
    /// screen there is no line of buffers.
    pub fn show_bufferline(&self) -> bool {
        !self.show_tab_pages()
            && match self.config().bufferline {
                BufferLine::Always => true,
                BufferLine::Multiple => self.documents.len() > 1,
                BufferLine::Never => false,
            }
    }

    /// Whether there is one status line for all windows (`laststatus=3`):
    /// that of the current window, at the bottom of the screen.
    pub fn global_status_line(&self) -> bool {
        self.options.laststatus == 3
    }

    /// Gives the windows the part of the screen that the tab line and the
    /// command line leave them. Says whether that changed.
    fn fit_tree(&mut self) -> bool {
        let area = self.viewport.clip_top(u16::from(self.show_tabline()));
        let resized = self.tree.resize(area);
        let last_status = tree::LastStatus::of(self.options.laststatus);
        self.tree.set_last_status(last_status) || resized
    }

    pub fn resize(&mut self, area: Rect) {
        self.viewport = area;
        if self.fit_tree() {
            self._refresh();
        };
    }

    pub fn focus(&mut self, view_id: ViewId) {
        if self.tree.focus == view_id {
            return;
        }
        // the cmdline window cannot be left for another window
        if self.in_cmdwin() {
            return;
        }

        // Reset mode to normal and ensure any pending changes are committed in the old document.
        self.enter_normal_mode();
        let (view, doc) = current!(self);
        doc.append_changes_to_history(view);
        self.ensure_cursor_in_view(view_id);

        let prev_id = self.tree.focus;
        // the window grows to `winheight` and `winwidth`
        self.tree.enter(view_id);
        self._refresh();
        doc_mut!(self).mark_as_focused();

        let focus_lost = self.tree.get(prev_id).doc;
        dispatch(DocumentFocusLost {
            editor: self,
            doc: focus_lost,
        });
    }

    pub fn swap_split_in_direction(&mut self, direction: tree::Direction) {
        self.tree.swap_split_in_direction(direction);
    }

    pub fn should_close(&self) -> bool {
        self.tree.is_empty()
    }

    pub fn ensure_cursor_in_view(&mut self, id: ViewId) {
        let scrolloff = self.options.scrolloff();
        let view = self.tree.get(id);
        let doc = doc_mut!(self, &view.doc);
        view.ensure_cursor_in_view(doc, scrolloff)
    }

    /// See [`View::ensure_cursor_in_view_from`].
    pub fn ensure_cursor_in_view_from(&mut self, id: ViewId, bottom: usize) {
        let scrolloff = self.options.scrolloff();
        let view = self.tree.get(id);
        let doc = doc_mut!(self, &view.doc);
        view.ensure_cursor_in_view_from(doc, scrolloff, bottom)
    }

    #[inline]
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.get(&id)
    }

    #[inline]
    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.get_mut(&id)
    }

    #[inline]
    pub fn documents(&self) -> impl Iterator<Item = &Document> {
        self.documents.values()
    }

    #[inline]
    pub fn documents_mut(&mut self) -> impl Iterator<Item = &mut Document> {
        self.documents.values_mut()
    }

    pub fn document_by_path<P: AsRef<Path>>(&self, path: P) -> Option<&Document> {
        self.documents()
            .find(|doc| doc.path().is_some_and(|p| p == path.as_ref()))
    }

    /// Returns all supported diagnostics for the document
    pub fn doc_diagnostics<'a>(
        language_servers: &'a helix_lsp::Registry,
        diagnostics: &'a Diagnostics,
        document: &Document,
    ) -> impl Iterator<Item = helix_core::Diagnostic> + 'a {
        Editor::doc_diagnostics_with_filter(language_servers, diagnostics, document, |_, _| true)
    }

    /// Returns all supported diagnostics for the document
    /// filtered by `filter` which is invocated with the raw `lsp::Diagnostic` and the language server id it came from
    pub fn doc_diagnostics_with_filter<'a>(
        language_servers: &'a helix_lsp::Registry,
        diagnostics: &'a Diagnostics,
        document: &Document,
        filter: impl Fn(&lsp::Diagnostic, &DiagnosticProvider) -> bool + 'a,
    ) -> impl Iterator<Item = helix_core::Diagnostic> + 'a {
        let text = document.text().clone();
        let language_config = document.language.clone();
        document
            .uri()
            .and_then(|uri| diagnostics.get(&uri))
            .map(|diags| {
                diags.iter().filter_map(move |(diagnostic, provider)| {
                    let server_id = provider.language_server_id()?;
                    let ls = language_servers.get_by_id(server_id)?;
                    language_config
                        .as_ref()
                        .and_then(|c| {
                            c.language_servers.iter().find(|features| {
                                features.name == ls.name()
                                    && features.has_feature(LanguageServerFeature::Diagnostics)
                            })
                        })
                        .and_then(|_| {
                            if filter(diagnostic, provider) {
                                Document::lsp_diagnostic_to_diagnostic(
                                    &text,
                                    language_config.as_deref(),
                                    diagnostic,
                                    provider.clone(),
                                    ls.offset_encoding(),
                                )
                            } else {
                                None
                            }
                        })
                })
            })
            .into_iter()
            .flatten()
    }

    /// Gets the primary cursor position in screen coordinates,
    /// or `None` if the primary cursor is not visible on screen.
    pub fn cursor(&self) -> (Option<Position>, CursorKind) {
        let config = self.config();
        let (view, doc) = current_ref!(self);
        if let Some(mut pos) = self.cursor_cache.get(view, doc) {
            let inner = view.inner_area(doc);
            pos.col += inner.x as usize;
            pos.row += inner.y as usize;
            let cursorkind = config.cursor_shape.from_mode(self.mode);
            (Some(pos), cursorkind)
        } else {
            (None, CursorKind::default())
        }
    }

    /// Closes language servers with timeout. The default timeout is 10000 ms, use
    /// `timeout` parameter to override this.
    pub async fn close_language_servers(&self, timeout: Option<u64>) {
        // Remove all language servers from the file event handler.
        // Note: this is non-blocking.
        for client in self.language_servers.iter_clients() {
            self.language_servers
                .file_event_handler
                .remove_client(client.id());
        }

        // Enqueue shutdown+exit for every server (non-blocking fire-and-forget).
        for client in self.language_servers.iter_clients() {
            client.force_shutdown();
        }

        // Wait until shutdown+exit have actually been written to each server's stdin
        // before the runtime (and the pipes) are torn down, so well-behaved servers
        // can act on `exit` before kill_on_drop reaps them. This waits only on our
        // own outbound write -- not on any server response -- so a slow server (e.g.
        // gopls flushing logs) doesn't delay it. Capped so a wedged write can't hang
        // the quit.
        let cap = Duration::from_millis(timeout.unwrap_or(1000));
        let _ = tokio::time::timeout(cap, async {
            for client in self.language_servers.iter_clients() {
                client.wait_shutdown_flushed().await;
            }
        })
        .await;
    }

    pub async fn wait_event(&mut self) -> EditorEvent {
        // the loop only runs once or twice and would be better implemented with a recursion + const generic
        // however due to limitations with async functions that can not be implemented right now
        loop {
            tokio::select! {
                biased;

                Some(event) = self.save_queue.next() => {
                    self.write_count -= 1;
                    return EditorEvent::DocumentSaved(event)
                }
                Some(config_event) = self.config_events.1.recv() => {
                    return EditorEvent::ConfigEvent(config_event)
                }
                Some(message) = self.language_servers.incoming.next() => {
                    return EditorEvent::LanguageServerMessage(message)
                }
                Some(event) = self.debug_adapters.incoming.next() => {
                    return EditorEvent::DebuggerEvent(event)
                }

                _ = helix_event::redraw_requested() => {
                    if  !self.needs_redraw{
                        self.needs_redraw = true;
                        let timeout = Instant::now() + Duration::from_millis(33);
                        if timeout < self.idle_timer.deadline() && timeout < self.redraw_timer.deadline(){
                            self.redraw_timer.as_mut().reset(timeout)
                        }
                    }
                }

                _ = &mut self.redraw_timer  => {
                    self.redraw_timer.as_mut().reset(Instant::now() + Duration::from_secs(86400 * 365 * 30));
                    return EditorEvent::Redraw
                }
                _ = &mut self.idle_timer  => {
                    return EditorEvent::IdleTimer
                }
            }
        }
    }

    pub async fn flush_writes(&mut self) -> anyhow::Result<()> {
        while self.write_count > 0 {
            if let Some(save_event) = self.save_queue.next().await {
                self.write_count -= 1;

                let save_event = match save_event {
                    Ok(event) => event,
                    Err(err) => {
                        self.set_error(err.to_string());
                        bail!(err);
                    }
                };

                let doc = doc_mut!(self, &save_event.doc_id);
                doc.set_last_saved_revision(save_event.revision, save_event.save_time);
            }
        }

        Ok(())
    }

    /// Switches the editor into normal mode.
    pub fn enter_normal_mode(&mut self) {
        use helix_core::graphemes;

        if self.mode == Mode::Normal {
            return;
        }

        self.mode = Mode::Normal;
        let (view, doc) = current!(self);

        try_restore_indent(doc, view);

        // if leaving append mode, move cursor back by 1
        if doc.restore_cursor {
            let text = doc.text().slice(..);
            let selection = doc.selection(view.id).clone().transform(|range| {
                let mut head = range.to();
                if range.head > range.anchor {
                    head = graphemes::prev_grapheme_boundary(text, head);
                }

                Range::new(range.from(), head)
            });

            doc.set_selection(view.id, selection);
            doc.restore_cursor = false;
        }
    }

    pub fn current_stack_frame(&self) -> Option<&dap::StackFrame> {
        self.debug_adapters.current_stack_frame()
    }

    /// Returns the id of a view that this doc contains a selection for, preferring the current
    /// view. If there are no selections the current view is initialized for the doc.
    pub fn get_synced_view_id(&mut self, id: DocumentId) -> ViewId {
        let current_view = view_mut!(self);
        let doc = self.documents.get_mut(&id).unwrap();
        if doc.selections().contains_key(&current_view.id) {
            current_view.id
        } else if let Some(view_id) = doc.selections().keys().next() {
            *view_id
        } else {
            doc.ensure_view_init(current_view.id);
            current_view.id
        }
    }

    pub fn set_cwd(&mut self, path: &Path) -> std::io::Result<()> {
        self.last_cwd = helix_stdx::env::set_current_working_dir(path)?;
        self.clear_doc_relative_paths();
        Ok(())
    }

    pub fn get_last_cwd(&mut self) -> Option<&Path> {
        self.last_cwd.as_deref()
    }

    /// Shows the buffer `doc_id` in the window `view_id` without adding to
    /// its jumplist, as a walk through the jumplist does.
    pub fn show_document(&mut self, view_id: ViewId, doc_id: DocumentId) {
        let old_doc_id = view!(self, view_id).doc;
        if old_doc_id == doc_id || !self.documents.contains_key(&doc_id) {
            return;
        }
        let view = view_mut!(self, view_id);
        let doc = doc_mut!(self, &old_doc_id);
        doc.append_changes_to_history(view);
        doc.leave_view(view);
        if let Some(path) = doc.path() {
            self.files.closed_at.remove(path);
        }
        view.add_to_history(old_doc_id);
        self.replace_document_in_view(view_id, doc_id);
        dispatch(DocumentFocusLost {
            editor: self,
            doc: old_doc_id,
        });
    }
}

fn try_restore_indent(doc: &mut Document, view: &mut View) {
    use helix_core::{
        chars::char_is_whitespace,
        line_ending::{line_end_char_index, str_is_line_ending},
        unicode::segmentation::UnicodeSegmentation,
        Operation, Transaction,
    };

    fn inserted_a_new_blank_line(changes: &[Operation], pos: usize, line_end_pos: usize) -> bool {
        if let [Operation::Retain(move_pos), Operation::Insert(ref inserted_str), Operation::Retain(_)] =
            changes
        {
            let mut graphemes = inserted_str.graphemes(true);
            move_pos + inserted_str.len() == pos
                && graphemes.next().is_some_and(str_is_line_ending)
                && graphemes.all(|g| g.chars().all(char_is_whitespace))
                && pos == line_end_pos // ensure no characters exists after current position
        } else {
            false
        }
    }

    let doc_changes = doc.changes().changes();
    let text = doc.text().slice(..);
    let range = doc.selection(view.id).primary();
    let pos = range.cursor(text);
    let line_end_pos = line_end_char_index(&text, range.cursor_line(text));

    if inserted_a_new_blank_line(doc_changes, pos, line_end_pos) {
        // Removes tailing whitespaces for the primary selection only, preserving existing behavior
        let line_start_pos = text.line_to_char(range.cursor_line(text));
        let transaction =
            Transaction::change(doc.text(), [(line_start_pos, pos, None)].into_iter());
        doc.apply(&transaction, view.id);
    }
}

#[derive(Default)]
pub struct CursorCache(Cell<Option<Option<Position>>>);

impl CursorCache {
    pub fn get(&self, view: &View, doc: &Document) -> Option<Position> {
        if let Some(pos) = self.0.get() {
            return pos;
        }

        let text = doc.text().slice(..);
        let cursor = doc.selection(view.id).primary().cursor(text);
        let res = view.screen_coords_at_pos(doc, text, cursor);
        self.set(res);
        res
    }

    pub fn set(&self, cursor_pos: Option<Position>) {
        self.0.set(Some(cursor_pos))
    }

    pub fn reset(&self) {
        self.0.set(None)
    }
}

#[cfg(test)]
mod cursor_shape_tests {
    use super::*;

    fn shapes(toml: &str) -> CursorShapeConfig {
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn visual_alone_is_the_shape_of_the_three_visual_modes() {
        let config = shapes("visual = \"underline\"\ninsert = \"bar\"\n");
        assert_eq!(config.from_mode(Mode::Normal), CursorKind::Block);
        assert_eq!(config.from_mode(Mode::Insert), CursorKind::Bar);
        for mode in [Mode::Visual, Mode::VisualLine, Mode::VisualBlock] {
            assert_eq!(config.from_mode(mode), CursorKind::Underline);
        }
    }

    #[test]
    fn a_visual_mode_can_have_a_shape_of_its_own() {
        let config = shapes("visual = \"underline\"\nvisual-block = \"bar\"\n");
        assert_eq!(config.from_mode(Mode::VisualLine), CursorKind::Underline);
        assert_eq!(config.from_mode(Mode::VisualBlock), CursorKind::Bar);
        assert_eq!(
            CursorShapeConfig::default().from_mode(Mode::VisualBlock),
            CursorKind::Block
        );
    }

    #[test]
    fn helix_select_mode_is_refused_by_name() {
        let error = toml::from_str::<CursorShapeConfig>("select = \"bar\"\n").unwrap_err();
        assert!(error.to_string().contains("Invalid mode 'select'"));
    }
}
