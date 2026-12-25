use crate::vim::mapping::{self, TABLES};
use helix_loader::merge_toml_values;
use helix_view::{mappings::Mappings, theme};
use serde::Deserialize;
use std::fmt::Display;
use std::fs;
use std::io::Error as IOError;
use toml::de::Error as TomlError;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Config {
    pub theme: Option<theme::Config>,
    pub editor: helix_view::editor::Config,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigRaw {
    pub theme: Option<theme::Config>,
    pub editor: Option<toml::Value>,
}

#[derive(Debug)]
pub enum ConfigLoadError {
    BadConfig(TomlError),
    Error(IOError),
}

impl Default for ConfigLoadError {
    fn default() -> Self {
        ConfigLoadError::Error(IOError::new(std::io::ErrorKind::NotFound, "place holder"))
    }
}

impl Display for ConfigLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigLoadError::BadConfig(err) => err.fmt(f),
            ConfigLoadError::Error(err) => err.fmt(f),
        }
    }
}

/// The Helix settings that a vim option replaced, as `[editor]` keys, with
/// the option to write instead.
const REPLACED: &[(&str, &str)] = &[
    (
        "line-number",
        "`number` and `relativenumber` (true or false)",
    ),
    ("rulers", "`colorcolumn` (a string such as \"80,120\")"),
    ("text-width", "`textwidth`"),
    ("insert-final-newline", "`fixendofline`"),
    (
        "search.smart-case",
        "`ignorecase` and `smartcase` (both true for Helix's smart case)",
    ),
    ("search.wrap-around", "`wrapscan`"),
    ("soft-wrap.enable", "`wrap`"),
    (
        "default-yank-register",
        "`clipboard` (\"unnamedplus\" for `+`, \"unnamed\" for `*`)",
    ),
    (
        "continue-comments",
        "`formatoptions` with the flags `r` and `o` (such as \"tcqjro\")",
    ),
];

fn bad_config(message: String) -> ConfigLoadError {
    ConfigLoadError::BadConfig(<TomlError as serde::de::Error>::custom(message))
}

/// Reads the `[editor]` table: the vim options, which are written flat in it
/// under their vim names (short names are taken too), and Helix's settings.
///
/// A Helix setting that a vim option replaced is an error that names the
/// option.
fn editor_config(mut editor: toml::Value) -> Result<helix_view::editor::Config, ConfigLoadError> {
    use helix_view::options::{Opt, Options, Value};

    let mut options = Options::default();
    if let Some(table) = editor.as_table_mut() {
        for (old, new) in REPLACED {
            let found = match old.split_once('.') {
                Some((section, key)) => table
                    .get(section)
                    .and_then(|section| section.get(key))
                    .is_some(),
                None => table.contains_key(*old),
            };
            if found {
                return Err(bad_config(format!(
                    "`editor.{old}` is no longer a setting: write the vim option {new} in `[editor]`"
                )));
            }
        }
        if table.contains_key("search") {
            return Err(bad_config(
                "`editor.search` is no longer a section: write the vim options `ignorecase`, \
                 `smartcase` and `wrapscan` in `[editor]`"
                    .into(),
            ));
        }

        let names: Vec<String> = table
            .keys()
            .filter(|key| Opt::named(key).is_some())
            .cloned()
            .collect();
        for name in names {
            let value = match table.remove(&name) {
                Some(toml::Value::Boolean(value)) => Value::Bool(value),
                Some(toml::Value::Integer(value)) => Value::Number(value),
                Some(toml::Value::String(value)) => Value::String(value),
                _ => {
                    return Err(bad_config(format!(
                        "`editor.{name}`: a vim option takes true or false, a number or a string"
                    )))
                }
            };
            if Opt::named(&name) == Some(Opt::Filetype) {
                return Err(bad_config(
                    "`editor.filetype`: the file type belongs to a buffer; it is set with \
                     `:set filetype=` or detected by `languages.toml`"
                        .into(),
                ));
            }
            let (opt, value) = crate::vim::options::checked(&name, value)
                .map_err(|error| bad_config(format!("`editor.{name}`: {error}")))?;
            options.set(opt, value);
        }
    }

    let mut config: helix_view::editor::Config =
        editor.try_into().map_err(ConfigLoadError::BadConfig)?;
    config.options = options;
    Ok(config)
}

/// What a configuration file says about mappings: `mapleader` and the
/// tables named after vim's map commands, as they are written.
#[derive(Debug, Default)]
struct MappingsRaw {
    leader: Option<String>,
    /// The entries of each table of [`TABLES`], in its order.
    tables: [toml::Table; TABLES.len()],
}

impl MappingsRaw {
    /// Takes what is about mappings out of a configuration file.
    fn take(file: &mut toml::Table) -> Result<Self, ConfigLoadError> {
        if file.contains_key("keys") {
            return Err(bad_config(
                "`[keys]` is no longer a section: vilix has no Helix keymap. Mappings are \
                 written in tables named after vim's map commands, such as `[nnoremap]`, \
                 `[imap]` or `[map]`, with entries `\"{lhs}\" = \"{rhs}\"` in vim key notation"
                    .into(),
            ));
        }
        let mut raw = MappingsRaw::default();
        match file.remove("mapleader") {
            Some(toml::Value::String(leader)) => raw.leader = Some(leader),
            Some(_) => return Err(bad_config("`mapleader` takes a string of keys".into())),
            None => {}
        }
        for (command, table) in TABLES.iter().zip(&mut raw.tables) {
            match file.remove(command.name) {
                Some(toml::Value::Table(entries)) => *table = entries,
                Some(_) => {
                    return Err(bad_config(format!(
                        "`{}` is a table of mappings: write `[{0}]` and entries \
                         `\"{{lhs}}\" = \"{{rhs}}\"` under it",
                        command.name
                    )))
                }
                None => {}
            }
        }
        Ok(raw)
    }

    /// Adds the mappings of the workspace configuration, which win.
    fn merge(mut self, local: MappingsRaw) -> Self {
        self.leader = local.leader.or(self.leader);
        for (table, local) in self.tables.iter_mut().zip(local.tables) {
            table.extend(local);
        }
        self
    }

    /// Reads the mappings: `mapleader` first, then the tables in the order
    /// of [`TABLES`], so that a table for one mode beats `[map]` and
    /// `[noremap]`.
    fn mappings(self) -> Result<Mappings, ConfigLoadError> {
        // the Leader menu is where `mapleader` puts it; the tables come
        // after it, so a mapping of theirs replaces one of the menu
        let mut mappings = match &self.leader {
            Some(leader) => Mappings::with_leader(
                mapping::parse_lhs(leader, &[])
                    .map_err(|error| bad_config(format!("`mapleader`: {error}")))?,
            ),
            None => Mappings::default(),
        };

        // The generic pair and each mode-specific pair have their own
        // precedence. vmap and xmap both bind Visual keys in Vilix.
        let mut defined = std::collections::HashMap::new();
        for (command, table) in TABLES.iter().zip(&self.tables) {
            for (lhs, rhs) in table {
                let keys = mapping::parse_lhs(lhs, &mappings.leader).map_err(|error| {
                    bad_config(format!("`[{}]` `{lhs}`: {error}", command.name))
                })?;
                if let Some((old, noremap)) = defined.insert(
                    (command.modes.bits(), keys),
                    (command.name, command.noremap),
                ) {
                    if command.noremap != noremap {
                        return Err(bad_config(format!(
                            "`{lhs}` is mapped in both `[{old}]` and `[{}]`",
                            command.name
                        )));
                    }
                }
                let rhs = rhs.as_str().ok_or_else(|| {
                    bad_config(format!(
                        "`[{}]` `{lhs}`: the right-hand side of a mapping is a string of keys",
                        command.name
                    ))
                })?;
                mapping::define(&mut mappings, command.modes, command.noremap, lhs, rhs).map_err(
                    |error| bad_config(format!("`[{}]` `{lhs}`: {error}", command.name)),
                )?;
            }
        }
        Ok(mappings)
    }
}

/// Reads one configuration file: what it says about mappings, and the rest.
fn parse(file: &str) -> Result<(ConfigRaw, MappingsRaw), ConfigLoadError> {
    let mut file: toml::Table = toml::from_str(file).map_err(ConfigLoadError::BadConfig)?;
    let mappings = MappingsRaw::take(&mut file)?;
    let raw = toml::Value::Table(file)
        .try_into()
        .map_err(ConfigLoadError::BadConfig)?;
    Ok((raw, mappings))
}

impl Config {
    pub fn load(
        global: Result<&String, ConfigLoadError>,
        local: Result<String, ConfigLoadError>,
    ) -> Result<Config, ConfigLoadError> {
        let global_config = global.and_then(|file| parse(file));
        let local_config = local.and_then(|file| parse(&file));
        let res = match (global_config, local_config) {
            (Ok((global, global_mappings)), Ok((local, local_mappings))) => {
                let mut editor = match (global.editor, local.editor) {
                    (None, None) => helix_view::editor::Config::default(),
                    (None, Some(val)) | (Some(val), None) => editor_config(val)?,
                    (Some(global), Some(local)) => {
                        editor_config(merge_toml_values(global, local, 3))?
                    }
                };
                editor.mappings = global_mappings.merge(local_mappings).mappings()?;

                Config {
                    theme: local.theme.or(global.theme),
                    editor,
                }
            }
            // if any configs are invalid return that first
            (_, Err(ConfigLoadError::BadConfig(err)))
            | (Err(ConfigLoadError::BadConfig(err)), _) => {
                return Err(ConfigLoadError::BadConfig(err))
            }
            (Ok((config, mappings)), Err(_)) | (Err(_), Ok((config, mappings))) => {
                let mut editor = config
                    .editor
                    .map_or_else(|| Ok(helix_view::editor::Config::default()), editor_config)?;
                editor.mappings = mappings.mappings()?;
                Config {
                    theme: config.theme,
                    editor,
                }
            }

            // these are just two io errors return the one for the global config
            (Err(err), Err(_)) => return Err(err),
        };

        Ok(res)
    }

    pub fn load_default() -> Result<Config, ConfigLoadError> {
        let global_config =
            fs::read_to_string(helix_loader::config_file()).map_err(ConfigLoadError::Error)?;
        let local_config = fs::read_to_string(helix_loader::workspace_config_file())
            .map_err(ConfigLoadError::Error);

        let phony_config = ConfigLoadError::Error(IOError::other("hacky placeholder"));
        let global_parsed = Config::load(Ok(&global_config), Err(phony_config))?;

        // We need to build a transient `WorkspaceTrust` just to ask whether the workspace is
        // trusted enough to load its `.vilix/config.toml`. The persisted-trust file on disk is the
        // source of truth either way; this transient instance has an empty cache and is dropped
        // after the check.
        let trust = helix_loader::workspace_trust::WorkspaceTrust::new(
            (&global_parsed.editor.workspace_trust).into(),
        );
        if trust
            .query_current(helix_loader::workspace_trust::TrustQuery::LocalConfig)
            .is_trusted()
        {
            let mut merged = Config::load(Ok(&global_config), local_config)?;
            // editor.workspace-trust is global/user-scope only. Without this override, a
            // workspace's `.vilix/config.toml` could set `level = "insecure"`; once the user trusted
            // *that* workspace, refresh_config would re-load with the override merged in and from
            // then on every subsequent workspace in the session would be implicitly trusted. Pin
            // the gate's own configuration to the global file.
            merged.editor.workspace_trust = global_parsed.editor.workspace_trust;
            Ok(merged)
        } else {
            Ok(global_parsed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Config {
        fn load_test(config: &str) -> Config {
            Config::load(Ok(&config.to_owned()), Err(ConfigLoadError::default())).unwrap()
        }
    }

    #[test]
    fn an_empty_config_file_gives_the_defaults() {
        assert_eq!(Config::load_test(""), Config::default());
    }

    fn load_error(config: &str) -> String {
        match Config::load(Ok(&config.to_owned()), Err(ConfigLoadError::default())) {
            Err(error @ ConfigLoadError::BadConfig(_)) => error.to_string(),
            other => panic!("expected a load error, got {other:?}"),
        }
    }

    #[test]
    fn vim_options_are_written_in_the_editor_table_under_their_vim_names() {
        let config = Config::load_test(
            r#"
            [editor]
            tabstop = 8
            ignorecase = true
            colorcolumn = "80,120"
            auto-format = false
            "#,
        );
        let options = &config.editor.options;
        assert_eq!(options.tabstop, 8);
        assert!(options.ignorecase);
        assert_eq!(options.colorcolumn, "80,120");
        // the options the file does not name keep their defaults
        assert_eq!(options.shiftwidth, 4);
        assert!(options.number);
        // and Helix's settings are read as before
        assert!(!config.editor.auto_format);
    }

    #[test]
    fn a_short_option_name_is_read_as_the_long_one() {
        let config = Config::load_test("[editor]\nts = 2\net = false\n");
        assert_eq!(config.editor.options.tabstop, 2);
        assert!(!config.editor.options.expandtab);
    }

    #[test]
    fn the_workspace_configuration_overrides_single_options() {
        let global = "[editor]\ntabstop = 4\nscrolloff = 0\n".to_string();
        let local = "[editor]\ntabstop = 2\n".to_string();
        let config = Config::load(Ok(&global), Ok(local)).unwrap();
        assert_eq!(config.editor.options.tabstop, 2);
        assert_eq!(config.editor.options.scrolloff, 0);
    }

    #[test]
    fn a_helix_setting_that_a_vim_option_replaced_is_a_load_error_naming_the_option() {
        for (old, new) in [
            ("line-number = \"relative\"", "`relativenumber`"),
            ("rulers = [80]", "`colorcolumn`"),
            ("text-width = 100", "`textwidth`"),
            ("insert-final-newline = false", "`fixendofline`"),
            ("search = { smart-case = false }", "`smartcase`"),
            ("search = { wrap-around = false }", "`wrapscan`"),
            ("soft-wrap = { enable = true }", "`wrap`"),
            ("default-yank-register = \"+\"", "`clipboard`"),
            ("continue-comments = false", "`formatoptions`"),
        ] {
            let error = load_error(&format!("[editor]\n{old}\n"));
            assert!(error.contains(new), "{old}: {error}");
        }
        // the rest of a section that lost one key is still read
        let config = Config::load_test("[editor.soft-wrap]\nmax-wrap = 10\n");
        assert_eq!(config.editor.soft_wrap.max_wrap, Some(10));
    }

    #[test]
    fn an_option_value_vim_refuses_is_a_load_error() {
        for (line, problem) in [
            ("tabstop = 0", "E487"),
            ("scrolloff = -1", "E474"),
            ("tabstop = \"4\"", "takes a number"),
            ("number = 1", "takes true or false"),
            ("fileformat = \"amiga\"", "E474"),
            ("formatoptions = \"tZ\"", "E539"),
            ("filetype = \"rust\"", "belongs to a buffer"),
            // neither a vim option of the list nor a Helix setting
            ("listchars = \"tab:> \"", "unknown field `listchars`"),
        ] {
            let error = load_error(&format!("[editor]\n{line}\n"));
            assert!(error.contains(problem), "{line}: {error}");
            assert!(error.contains(line.split(' ').next().unwrap()), "{error}");
        }
    }

    /// Helix's `[keys]` tables are gone with its keymap.
    #[test]
    fn a_keys_section_is_a_load_error() {
        let toml = "[keys.normal]\ny = \"move_line_down\"\n".to_string();
        assert!(matches!(
            Config::load(Ok(&toml), Err(ConfigLoadError::default())),
            Err(ConfigLoadError::BadConfig(_))
        ));
    }

    #[test]
    fn a_keys_section_is_a_load_error_that_names_the_mapping_tables() {
        let error = load_error("[keys.normal]\ny = \"move_line_down\"\n");
        assert!(error.contains("`[keys]`"), "{error}");
        assert!(error.contains("`[nnoremap]`"), "{error}");
        assert!(error.contains("vim key notation"), "{error}");
    }

    #[test]
    fn the_same_keys_in_a_map_table_and_its_noremap_table_are_a_load_error() {
        let error = load_error("[nmap]\nQ = \"x\"\n[nnoremap]\nQ = \"y\"\n");
        assert!(error.contains("`[nmap]`"), "{error}");
        assert!(error.contains("`[nnoremap]`"), "{error}");
        assert!(error.contains("`Q`"), "{error}");

        // the same keys, written differently
        let error = load_error("[map]\n\"<Leader>a\" = \"x\"\n[noremap]\n\"\\\\a\" = \"y\"\n");
        assert!(error.contains("`[map]`"), "{error}");

        // another mode is another mapping
        Config::load_test("[nmap]\nQ = \"x\"\n[inoremap]\nQ = \"y\"\n");
    }

    #[test]
    fn a_mapping_that_cannot_be_read_is_a_load_error() {
        for (config, problem) in [
            ("[nmap]\nQ = 3\n", "string of keys"),
            ("[nmap]\nQ = \"<Cmd>write\"\n", "E1255"),
            ("nmap = \"Q x\"\n", "table of mappings"),
            ("mapleader = 1\n", "`mapleader`"),
            ("[nmapp]\nQ = \"x\"\n", "unknown field `nmapp`"),
        ] {
            let error = load_error(config);
            assert!(error.contains(problem), "{config}: {error}");
        }
    }
}
