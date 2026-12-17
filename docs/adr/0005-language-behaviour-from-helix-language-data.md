# Language-dependent behaviour comes from Helix's language data, not Vim runtime files

Neovim takes indentation, comment strings and keyword pairs for `%` from Vimscript filetype, indent and matchit plugins, which vilix cannot run. Vilix fills the same roles from the data Helix already ships: tree-sitter indent queries for `=` and for the indent of new lines, comment tokens from `languages.toml` for `gc` and comment leaders. `%` follows only vim's built-in bracket rule; matchit's keyword pairs are excluded. Motions that vim defines textually (`[[`, `]m`, `{`, `gd` and the like) stay textual and never use tree-sitter.

## Consequences

- With a language set, these keys may give a different result from Neovim. Conformance cases for them run on plain text with no language, where both sides use only `autoindent` and Neovim's default `comments` value, which vilix carries as a fixed built-in rule.
- `gd` is the textual declaration search; the language server's definition jump is on `CTRL-]`, as in Neovim.
