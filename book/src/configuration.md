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
| `[editor]` | The options of vim under their vim names, and the other settings of the editor. See [Editor](./editor.md), including [how to switch hints and Ex help to Korean](./editor.md#infobox-guidance). |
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

## Upgrading

Omitted keys get the current defaults, including on upgrade. vilix does not rewrite your configuration or convert indentation when you open a file. Explicit values stay in effect, but can interact with new defaults for other keys.

To restore the old [indentation fallback](./editor.md#indentation-and-tabs), [vertical scrolling](./editor.md#vertical-scrolling), [line numbers](./editor.md#line-numbers) and [delimiter input](./editor.md#editorauto-pairs-section), open your configuration with `:config-open`, set the following values and restart. Update existing entries (including short names) rather than adding a second table or duplicate keys. File-specific rules still apply.

```toml
[editor]
expandtab = false
tabstop = 8
shiftwidth = 8
softtabstop = 0
scrolloff = 0
relativenumber = false
auto-pairs = false
```

Use just `scrolloff = 0` under `[editor]` if you only want to remove the margin.

For absolute numbers only, keep `number = true` and set `relativenumber = false`. If you used `number = false` to hide the column, set **both** options to false. Otherwise the current line shows zero and the other lines show distances.

To turn off pairing alone, use just `auto-pairs = false`. Replace any `[editor.auto-pairs]` table rather than keeping both. This also disables language-specific pairs. For this session only, use `:set-option auto-pairs false`.

Resetting is different: `:set et& ts& sw& so& rnu&` restores the built-ins (expansion on, widths four, margin three, relative numbers on), not your configuration. With no arguments, `:set` lists differences from those built-ins.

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

`:config-reload` reads the file again. Changed Vim options are applied like `:set`; unchanged values leave runtime overrides in place. On Unix operating systems, sending the USR1 signal to the vilix process does the same, for example `pkill -USR1 vx`.

A [trusted workspace](./workspace-trust.md) can have its own `.vilix/config.toml`. Its settings override the user file (or the file selected with `-c`), which overrides the built-ins. A project mapping replaces one for the same keys in the same table. `:config-open-workspace` opens the project's file.

If the user file is missing, startup falls back to built-ins **without** merging the project configuration. An empty user file allows the merge. `languages.toml` is merged separately: built-in, user, then trusted `.vilix/languages.toml`.
