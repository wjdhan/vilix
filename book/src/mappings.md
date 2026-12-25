# Mappings

A mapping makes vilix read one key sequence as another, as `:map` does in vim. Mappings are written in `config.toml`, or defined while the editor runs with the map commands of the command line.

- [The mapping tables](#the-mapping-tables)
- [Key notation](#key-notation)
- [The right-hand side](#the-right-hand-side)
- [`mapleader`](#mapleader)
- [Next-input hints](#next-input-hints)
- [The Leader menu](#the-leader-menu)
- [Map commands](#map-commands)
- [Migrating a `[keys]` section](#migrating-a-keys-section)

## The mapping tables

There is one table for each of vim's map commands. An entry `"{lhs}" = "{rhs}"` in a table is what the command of that name would define: `{lhs}` is the key sequence that is typed, `{rhs}` the keys vilix reads instead.

```toml
[nnoremap]
"Y" = "y$"
"<C-l>" = "<Cmd>nohlsearch<CR>"

[inoremap]
"jk" = "<Esc>"

[vnoremap]
"<" = "<gv"
">" = ">gv"
```

| Table | Modes | Keys of `{rhs}` are mapped again |
| --- | --- | --- |
| `[map]` | Normal, Visual, Operator-pending | yes |
| `[noremap]` | Normal, Visual, Operator-pending | no |
| `[nmap]` | Normal | yes |
| `[nnoremap]` | Normal | no |
| `[vmap]`, `[xmap]` | Visual | yes |
| `[vnoremap]`, `[xnoremap]` | Visual | no |
| `[omap]` | Operator-pending | yes |
| `[onoremap]` | Operator-pending | no |
| `[imap]` | Insert | yes |
| `[inoremap]` | Insert | no |
| `[cmap]` | Command-line | yes |
| `[cnoremap]` | Command-line | no |

vilix has no Select mode, so `[vmap]` and `[xmap]` map the same keys, and so do `[vnoremap]` and `[xnoremap]`.

Use a `noremap` table unless the right-hand side is meant to run another mapping: its keys always do what they do in vim.

The same `{lhs}` may be in several tables:

- A table for one mode beats `[map]` and `[noremap]`: with `"Q"` in both `[map]` and `[nnoremap]`, Normal mode has the mapping of `[nnoremap]`, and Visual and Operator-pending mode have that of `[map]`.
- The same `{lhs}` for the same mode in a `map` table and in its `noremap` table, such as `[nmap]` and `[nnoremap]`, is an error: the file does not load.

A key that contains `<`, a space or another character TOML does not take in a bare key is written in quotes. It is simplest to quote every key. A backslash in a `"…"` string is written twice; in a `'…'` string it is written once:

```toml
[nnoremap]
'\q' = "<Cmd>quit<CR>"
"\\x" = "<Cmd>xit<CR>"
```

## Key notation

Both sides of a mapping are keys in vim key notation. A character stands for itself. Other keys have a name between `<` and `>`; the names are read without regard to case.

| Notation | Key |
| --- | --- |
| `<CR>`, `<Return>`, `<Enter>` | Enter |
| `<Esc>` | Escape |
| `<Tab>` | Tab |
| `<BS>` | Backspace |
| `<Del>`, `<Insert>` | Delete, Insert |
| `<Space>` | Space |
| `<lt>`, `<gt>` | `<`, `>` |
| `<Bar>` | <code>&#124;</code> |
| `<Bslash>` | `\` |
| `<Up>`, `<Down>`, `<Left>`, `<Right>` | The arrow keys |
| `<Home>`, `<End>`, `<PageUp>`, `<PageDown>` | |
| `<F1>` to `<F12>` | The function keys |
| `<C-x>` | CTRL with `x` |
| `<S-x>` | SHIFT with `x`, as in `<S-Tab>` |
| `<M-x>`, `<A-x>` | ALT with `x` |
| `<Leader>` | The keys of [`mapleader`](#mapleader) |

Modifiers combine, as in `<C-S-Left>`. A `<` that begins no key name is the character itself, so `"<<"` is two keys.

## The right-hand side

The right-hand side has one form: keys. Two notations are read only there:

- `<Cmd>{command}<CR>` runs the Ex command `{command}`. This is how a mapping runs a command by name; any command of the [Commands](./commands.md) page can be used.
- `<Nop>` is no key. A mapping to `<Nop>` alone makes its `{lhs}` do nothing.

```toml
[nnoremap]
"<Leader>w" = "<Cmd>write<CR>"
"<Leader>n" = "<Cmd>set relativenumber!<CR>"
"Q" = "<Nop>"
```

A `<Cmd>` that no `<CR>` ends is an error (`E1255`).

## `mapleader`

`<Leader>` in a mapping stands for the keys of `mapleader`, a key at the top of the file. The default is `\`.

```toml
mapleader = "<Space>"

[nnoremap]
"<Leader>w" = "<Cmd>write<CR>"
```

Write `mapleader` before the first table of the file; below a `[header]` TOML would read it as a key of that table. It applies to every table of the file, and to the [Leader menu](#the-leader-menu). `<Space>` is a Motion in vim (the same as `l`); with it as the leader, vilix waits after `<Space>` for the rest of a mapping before it moves the cursor.

While the keys typed so far are the beginning of a mapping, vilix waits for the rest. After `timeoutlen` milliseconds (1000 by default) it stops waiting, taking a shorter matching mapping if there is one, otherwise reading the keys as they are. `:set notimeout` makes it wait without end.

## Next-input hints

In Normal mode, type `g` and pause. The box at the bottom right tells you what to type next: `g` goes to the first line (or the line given by a count); `d` finds the local textual declaration of the word under the cursor. This `gd` is a Vim motion, not a language-server lookup. Type the suffix in the editor as usual. You don't have to wait for the box, select a row, or dismiss it.

Try `d` to see motions and text objects, or `f` for a reminder that the next key is the character to find. The choices follow the current mode and mappings. If the box ends with `… 36 more`, another 36 rows did not fit. Enlarge the window to see more. The box doesn't scroll.

Hints appear on the next redraw while a command is unfinished. A built-in `g` by itself has no deadline: mapping `timeoutlen` is not a display delay. To hide the hints, set `auto-info = false` under `[editor]`; the same keys still work.

To see hints and the Leader menu in Korean, set [`info-language = "ko"`](./editor.md#infobox-guidance) under `[editor]`. The description of a single recognized `<Cmd>` command follows the language setting. When a hint shows the mapping's right-hand side instead, it stays exactly as written.

Ordinary typing, paste and printable-first text mappings stay quiet. Explicit control sequences in Insert, Replace and the Ex or search line can show hints. Pickers, completion lists and prompts that already explain their input keep their own display.

## The Leader menu

vilix keeps the features of Helix that vim has no key for: the pickers, the debugger, the syntax tree, tree-sitter motions, jump labels and more. They are not on keys of their own, since every key does what it does in vim. Each of them is an Ex command, and vilix starts with a mapping from `<Leader>` and a few keys to that command. These default mappings are the Leader menu.

Type `<Leader>` (`\` by default): an info box lists the keys that can follow, each with what it does or with the name of the group of mappings it begins. The box only shows them. It changes no key.

The menu is nothing but mappings, so everything that holds for a mapping holds for it:

- `mapleader` moves the whole menu.
- A mapping of yours on the same keys in the same mode replaces one of the menu.
- `:unmap` removes one while the editor runs. In the configuration file, a mapping of its keys to `<Nop>` makes them do nothing.

```toml
[nnoremap]
# the buffer picker on <Leader>f instead of the file picker
"<Leader>f" = "<Cmd>buffer-picker<CR>"
# no key for the debugger's launch
"<Leader>Gl" = "<Nop>"
```

The mappings vilix starts with:

{{#include ./generated/leader-menu.md}}

## Map commands

The same mappings can be defined while the editor runs, with vim's commands: `:map`, `:nmap`, `:vmap`, `:xmap`, `:omap`, `:imap`, `:cmap` and the `noremap` form of each. Without a `{rhs}` a map command lists the mappings; `:unmap` and `:mapclear`, and their forms for one mode, remove them. Abbreviations are defined with `:abbreviate`. The [Commands](./commands.md) page lists them all.

## Migrating a `[keys]` section

Helix binds keys in `[keys.normal]`, `[keys.insert]` and `[keys.select]`, to the names of its commands. vilix has no Helix keymap, so a configuration file that still has a `[keys]` section does not load. The error says what to write instead:

```
`[keys]` is no longer a section: vilix has no Helix keymap. Mappings are written in tables named after vim's map commands, such as `[nnoremap]`, `[imap]` or `[map]`, with entries `"{lhs}" = "{rhs}"` in vim key notation
```

To migrate, remove the section and write each binding you still want as a mapping:

| In `[keys]` | As a mapping |
| --- | --- |
| The table: `[keys.normal]`, `[keys.insert]`, `[keys.select]` | `[nnoremap]`, `[inoremap]`, `[vnoremap]` |
| The key: `C-s`, `A-x`, `ret`, `space`, `esc` | `"<C-s>"`, `"<M-x>"`, `"<CR>"`, `"<Space>"`, `"<Esc>"` |
| A nested table: `g = { a = … }` | The keys in a row: `"ga"` |
| A typable command: `":write"` | `"<Cmd>write<CR>"` |
| A macro: `"@miw"` | The keys themselves, in vim's keys |
| A static command: `"move_char_left"` | The vim keys that do it: `"h"` |
| `"no_op"` | `"<Nop>"` |

A Helix configuration such as

```
[keys.normal]
C-s = ":write"
space = { q = ":quit" }

[keys.insert]
j = { k = "normal_mode" }
```

becomes

```toml
[nnoremap]
"<C-s>" = "<Cmd>write<CR>"
"<Leader>q" = "<Cmd>quit<CR>"

[inoremap]
"jk" = "<Esc>"
```

What Helix had after `space` has its place after `<Leader>`. Helix's static commands have no names in vilix. Most of what they did is a vim key, listed in the [Keymap](./keymap.md); the rest is an Ex command of the [Leader menu](#the-leader-menu).
