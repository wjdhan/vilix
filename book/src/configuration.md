# Configuration

vilix reads its configuration from `config.toml` in your configuration directory:

- Linux and Mac: `~/.config/vilix/config.toml`
- Windows: `%AppData%\vilix\config.toml`

The file is TOML. vilix reads no vimrc, and no Vimscript or Lua: what a vimrc would do with `set` and `map` is written as the options and tables described here.

> 💡 `:config-open` opens the file from within the editor.

Example config:

```toml
theme = "onedark"
mapleader = "<Space>"

[editor]
relativenumber = true
tabstop = 4
expandtab = true
ignorecase = true
smartcase = true
mouse = false

[editor.cursor-shape]
insert = "bar"

[nnoremap]
"<Leader>w" = "<Cmd>write<CR>"
"Y" = "y$"

[inoremap]
"jk" = "<Esc>"
```

## What the file holds

| Key or table | What it is |
| --- | --- |
| `theme` | The theme. See [Themes](./themes.md). |
| `[editor]` | The options of vim under their vim names, and the other settings of the editor. See [Editor](./editor.md). |
| `mapleader` | The keys `<Leader>` stands for in a mapping. See [Mappings](./mappings.md#mapleader). |
| `[map]`, `[nnoremap]`, `[imap]`, … | Mappings, in one table for each of vim's map commands. See [Mappings](./mappings.md). |

Any other key or table at the top of the file is an error, and so is a value that an option does not take. When the file has an error, vilix prints it when it starts and, after Enter, runs with its defaults.

`mapleader` and `theme` are keys at the top of the file. TOML reads a key as part of the table whose `[header]` is above it, so write them before the first table.

## Vim options

An option of vim is written in `[editor]` under its long or its short name, with a TOML value: `true` or `false` for a boolean option, a number, or a string.

```toml
[editor]
number = true
sw = 2
colorcolumn = "80,120"
```

These are the options `:set` knows, and `:set` changes them while the editor runs. [Vim options](./editor.md#vim-options) lists all of them with their defaults.

## Mappings

A mapping is an entry `"{lhs}" = "{rhs}"` in the table named after the vim command that would define it: `[nnoremap]` holds what `:nnoremap {lhs} {rhs}` defines. Both sides are keys in vim key notation.

vilix starts with a set of mappings of its own, the [Leader menu](./mappings.md#the-leader-menu): the pickers, the debugger and the other features vim has no key for, all after `<Leader>`.

[Mappings](./mappings.md) describes the tables, the key notation and `mapleader`.

## Coming from a Helix configuration

vilix is a fork of Helix and reads most of what Helix's `[editor]` table holds. Two things changed:

- **`[keys]` is gone.** A file with a `[keys]` section does not load, and the error names the tables to write instead. See [Migrating a `[keys]` section](./mappings.md#migrating-a-keys-section).
- **A setting that a vim option covers has the vim name only.** `line-number`, `rulers`, `text-width`, `insert-final-newline`, `search.smart-case`, `search.wrap-around` and `soft-wrap.enable` are errors that name the option to write instead. See [Vim options](./editor.md#vim-options).

## Other configuration files

You can use another configuration file with the `-c` or `--config` command line argument, for example `vx -c path/to/custom-config.toml`.

`:config-reload` reads the file again. On Unix operating systems, sending the USR1 signal to the vilix process does the same, for example `pkill -USR1 vx`.

A project can have a `config.toml` and a `languages.toml` of its own in a `.vilix` directory at its root. Their settings are merged over those of the configuration directory, which are merged over the built-in ones; a mapping of the project replaces the mapping of the same keys in the same table. `:config-open-workspace` opens the project's file. vilix reads a project's files only when the workspace is trusted; see [Workspace trust](./workspace-trust.md).
