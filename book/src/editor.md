## Editor

- [Vim options](#vim-options)
  - [Indentation and tabs](#indentation-and-tabs)
  - [Vertical scrolling](#vertical-scrolling)
  - [Line numbers](#line-numbers)
- [`[editor]` Section](#editor-section)
- [`[editor.clipboard-provider]` Section](#editorclipboard-provider-section)
- [`[editor.statusline]` Section](#editorstatusline-section)
- [`[editor.lsp]` Section](#editorlsp-section)
- [`[editor.cursor-shape]` Section](#editorcursor-shape-section)
- [`[editor.file-picker]` Section](#editorfile-picker-section)
- [`[editor.file-explorer]` Section](#editorfile-explorer-section)
- [`[editor.buffer-picker]` Section](#editorbuffer-picker-section)
- [`[editor.auto-pairs]` Section](#editorauto-pairs-section)
- [`[editor.smart-tab]` Section](#editorsmart-tab-section)
- [`[editor.auto-save]` Section](#editorauto-save-section)
- [`[editor.whitespace]` Section](#editorwhitespace-section)
- [`[editor.indent-guides]` Section](#editorindent-guides-section)
- [`[editor.gutters]` Section](#editorgutters-section)
  - [`[editor.gutters.line-numbers]` Section](#editorguttersline-numbers-section)
  - [`[editor.gutters.diagnostics]` Section](#editorguttersdiagnostics-section)
  - [`[editor.gutters.diff]` Section](#editorguttersdiff-section)
  - [`[editor.gutters.spacer]` Section](#editorguttersspacer-section)
  - [`[editor.gutters.code-action-hint]` Section](#editorgutterscode-action-hint-section)
- [`[editor.soft-wrap]` Section](#editorsoft-wrap-section)
- [`[editor.inline-diagnostics]` Section](#editorinline-diagnostics-section)
- [`[editor.word-completion]` Section](#editorword-completion-section)
- [`[editor.workspace-trust]` Section](#editorworkspace-trust-section)

### Vim options

The options of vim are written in `[editor]` under their vim names, next to the settings of the following sections. The table below is generated from the option list of the editor; the same list is in the editor as `:help options.txt`.

```toml
[editor]
number = true
relativenumber = true
tabstop = 4
expandtab = true
ignorecase = true
smartcase = true
colorcolumn = "80,120"
```

At runtime they are changed with `:set`, `:setlocal` and `:setglobal`, in all of vim's forms: `:set number`, `:set nonumber`, `:set number!`, `:set tabstop?`, `:set tabstop&`, `:set tabstop=4 shiftwidth=4`, `:set formatoptions+=r`. The short names are accepted too. Any other name is `E518: Unknown option`. The other settings of this chapter are changed with `:set-option`, `:toggle-option` and `:get-option`.

The table gives the built-in values, not necessarily the values in the current buffer. See [differences from Neovim](./deviations.md) and [indentation and tabs](#indentation-and-tabs). A language may also give `textwidth` (`text-width`), `colorcolumn` (`rulers`) and `wrap` (`soft-wrap.enable`). A value set with `:set` in a buffer wins over these.

{{#include ./generated/options.md}}

`fileformat` is `unix` or `dos`; a new buffer gets its line ending from `default-line-ending`. `foldmethod` is `manual` or `indent`. `formatoptions` takes the flags `t c q j r o n l 1 2`. Some options are registered ahead of the keys that read them.

The Helix settings these options replaced are no longer read; `config.toml` fails to load with a message that names the option to write instead:

| Old key | Vim option |
|--|--|
| `line-number` | `number`, `relativenumber` |
| `rulers` | `colorcolumn` |
| `text-width` | `textwidth` |
| `insert-final-newline` | `fixendofline` |
| `search.smart-case` | `ignorecase` and `smartcase` |
| `search.wrap-around` | `wrapscan` |
| `soft-wrap.enable` | `wrap` |
| `default-yank-register` | `clipboard`: `"unnamedplus"` for the register `+`, `"unnamed"` for `*` |
| `continue-comments` | `formatoptions` with the flags `r` (Enter) and `o` (`o` and `O`), such as `"tcqjro"` |

#### Indentation and tabs

With no file rule or override, Insert-mode Tab at the start of a line inserts four spaces. After `a` it inserts three, not four. In Normal mode `>>` shifts a line of text four columns to the right.

- In leading whitespace, `smarttab` takes Tab to the next `shiftwidth` boundary. Backspace immediately afterwards removes that step.
- In text, `softtabstop=0` and `expandtab` make Tab fill to the next `tabstop` with spaces. Backspace removes just one space.
- To insert one literal tab without changing the next Tab, press Ctrl-v then Tab.

EditorConfig's indent style takes priority. With a language, vilix next tries to detect the style from the text, then uses the language's `indent` in `languages.toml`. For example, empty Rust and JavaScript files use four and two spaces respectively; Go files and Makefiles use tabs. Without a language, vilix does not infer the style from the text. New spaces can mix with old tabs.

Tab display width is separate: EditorConfig's `tab_width`, then numeric `indent_size`, then the language's `tab-width`, then the buffer's inherited `tabstop`. An indent made of spaces sets the step to the number of spaces. For tabs, the step follows the display width if EditorConfig supplies a width or the language supplies `indent`; otherwise it keeps the inherited `shiftwidth`.

Changing `tabstop` moves no bytes, but can misalign tables and change vertical motion. From the `X` after a leading tab, `j` onto `abcdefghij` lands on `e` at width four, not `i` as at width eight.

Compare `:set et? sw? ts? sts?` with `:setglobal et? sw? ts? sts?`. Setting any of `et`, `sw` or `ts` locally fixes the other two at their current values too. `:setglobal` changes the starting values for new buffers; `:set` changes both the current buffer and the global values.

| To change only this buffer | Command |
| --- | --- |
| Use four-column hard tabs | `:setlocal noexpandtab tabstop=4 shiftwidth=4 softtabstop=0` |
| Restore eight-column hard tabs | `:setlocal noexpandtab tabstop=8 shiftwidth=8 softtabstop=0` |

With the other defaults, `:setlocal noet` alone gives hard tabs. Setting just `ts=8` leaves the leading step at four and moves inline stops to multiples of eight. Even with `noet`, that first four-column step needs spaces. [Restore the earlier defaults across restarts](./configuration.md#upgrading).

#### Vertical scrolling

With `scrolloff=3`, the window starts scrolling before the cursor reaches the edge, keeping three lines in sight above and below it when possible. For example, with 22 rows of short lines, moving from line 19 to 20 brings line 23 into view and moves line 1 off the screen. A short split or the start or end of the file can leave less room. This does not change wrapping or the horizontal margin (`sidescrolloff=0`).

Compare `:set so?` (this window) with `:setglobal so?`. To scroll only at the edge:

- `:setlocal scrolloff=0` changes just this window. Use `:setlocal so<` to follow the global value again.
- `:set scrolloff=0` changes the global value and clears this window's override. Other windows keep their own overrides.
- To keep zero across restarts, set `scrolloff = 0` in [your configuration](./configuration.md#upgrading).

#### Line numbers

By default, `number` and `relativenumber` are both on. The current line shows its absolute line number. Other lines show their distance from it, so you can use the number as a motion count. In a three-line file, the middle line gives you `1, 2, 1` in the gutter. Press `j` and you see `2, 1, 3`. Press `2k` to reach the first line.

| In this window | Command | With the cursor on line 3 |
| --- | --- | --- |
| Current number and distances | `:setlocal number relativenumber` | `2, 1, 3` |
| Absolute numbers only | `:setlocal number norelativenumber` | `1, 2, 3` |
| Distances only | `:setlocal nonumber relativenumber` | `2, 1, 0` |
| Hide the number column | `:setlocal nonumber norelativenumber` | No numbers |

Compare `:set nu? rnu?` (this window) with `:setglobal nu? rnu?`. Use `:set` instead of `:setlocal` to change both values in this window and globally. Neither option adds a column if your [gutter layout](#editorgutters-section) omits `line-numbers`.

### `[editor]` Section

| Key | Description | Default |
|--|--|---------|
| `mouse` | Enable mouse mode | `true` |
| `mouse-yank-register` | Which register to use for mouse yanks. | `*` |
| `middle-click-paste` | Middle click paste support | `true` |
| `scroll-lines` | Number of lines to scroll per scroll wheel step | `3` |
| `shell` | Shell to use when running external commands | Unix: `["sh", "-c"]`<br/>Windows: `["cmd", "/C"]` |
| `cursorcolumn` | Highlight all columns with a cursor | `false` |
| `gutters` | Gutters to display: Available are `diagnostics` and `diff` and `line-numbers` and `spacer` and `code-action-hint`, note that `diagnostics` also includes other features like breakpoints, 1-width padding will be inserted if gutters is non-empty | `["diagnostics", "spacer", "line-numbers", "spacer", "diff"]` |
| `auto-completion` | Enable automatic pop up of auto-completion | `true` |
| `path-completion` | Enable filepath completion. Show files and directories if an existing path at the cursor was recognized, either absolute or relative to the current opened document or current working directory (if the buffer is not yet saved). Defaults to true. | `true` |
| `auto-format` | Enable automatic formatting on save[^3] | `true` |
| `idle-timeout` | Time in milliseconds since last keypress before idle timers trigger. | `250` |
| `completion-timeout` | Time in milliseconds after typing a word character before completions are shown, set to 5 for instant.  | `250` |
| `preview-completion-insert` | Whether to apply completion item instantly when selected | `true` |
| `completion-trigger-len` | The min-length of word under cursor to trigger autocompletion | `2` |
| `completion-replace` | Whether to make completions always replace the entire word and not just the part before the cursor | `false` |
| `auto-info` | Show Next-input hints and boxes for matches and command results. Does not hide Ex line help. | `true` |
| `info-language` | [Infobox guidance](#infobox-guidance) language: `"en"` (English) or `"ko"` (Korean) | `"en"` |
| `true-color` | Whether to override automatic detection of terminal truecolor support in the event of a false negative | `false` |
| `undercurl` | Whether to override automatic detection of terminal undercurl support in the event of a false negative | `false` |
| `bufferline` | Renders a line at the top of the editor displaying open buffers. Can be `always`, `never` or `multiple` (only shown if more than one buffer is in use). The tab line of the vim option `showtabline` comes first: while it is shown, with more than one tab page by default, the line lists the tab pages instead | `"never"` |
| `color-modes` | Whether to color the mode indicator with different colors depending on the mode itself | `false` |
| `workspace-lsp-roots` | Directories relative to the workspace root that are treated as LSP roots. Should only be set in `.vilix/config.toml` | `[]` |
| `default-line-ending` | The line ending to use for new documents. Can be `native`, `lf`, `crlf`, `ff`, `cr` or `nel`. `native` uses the platform's native line ending (`crlf` on Windows, otherwise `lf`). | `"native"` |
| `atomic-save` | Whether to use atomic operations to write documents to disk. This prevents data loss if the editor is interrupted while writing the file, but may confuse some file watching/hot reloading programs. | `true` |
| `trim-final-newlines` | Whether to automatically remove line-endings after the final one on write | `false` |
| `trim-trailing-whitespace` | Whether to automatically remove whitespace preceding line endings on write | `false` |
| `popup-border` | Draw border around `popup`, `menu`, `all`, or `none` | `"none"` |
| `indent-heuristic` | How the indentation for a newly inserted line is computed: `simple` just copies the indentation level from the previous line, `tree-sitter` computes the indentation based on the syntax tree and `hybrid` combines both approaches. If the chosen heuristic is not available, a different one will be used as a fallback (the fallback order being `hybrid` -> `tree-sitter` -> `simple`). | `"hybrid"` |
| `jump-label-alphabet` | The characters that are used to generate two character jump labels. Characters at the start of the alphabet are used first. | `"abcdefghijklmnopqrstuvwxyz"` |
| `end-of-line-diagnostics` | Minimum severity of diagnostics to render at the end of the line. Set to `disable` to disable entirely. Refer to the setting about `inline-diagnostics` for more details | `"hint"` |
| `clipboard-provider` | Which API to use for clipboard interaction. One of `pasteboard` (MacOS), `wayland`, `x-clip`, `x-sel`, `win32-yank`, `termux`, `tmux`, `windows`, `termcode`, `none`, or a custom command set. | Platform and environment specific. |
| `editor-config` | Whether to read settings from [EditorConfig](https://editorconfig.org) files | `true` |
| `rainbow-brackets` | Whether to render rainbow colors for matching brackets. Requires tree-sitter `rainbows.scm` queries for the language. | `false` |
| `kitty-keyboard-protocol` | Whether to enable Kitty Keyboard Protocol. Can be `enabled`, `disabled` or `auto` | `"auto"` |

[^3]: In most cases, you also need to enable the `auto-format` setting under `languages.toml`. You can find the reasoning [here](https://github.com/helix-editor/helix/discussions/9043#discussioncomment-7811497).

#### Infobox guidance

To read hints and command help in Korean, put this in `config.toml`:

```toml
[editor]
info-language = "ko"
```

Save the file and run `:config-reload`. The only other value is `"en"` (English), the default regardless of your system language or Tutor edition.

To try Korean without editing the file, run `:set-option info-language ko`. Check the current value with `:get-option info-language` and switch back with `:set-option info-language en`.

- In Normal mode, type `d` and pause. The [Next-input hint](./mappings.md#next-input-hints) explains the motions and text objects you can use. Another `d` still deletes the line. Press Escape to cancel instead.
- Type `:` followed by `reg`. Before you press Enter, the Ex line help explains `:registers` in the same language. Press Enter to see the translated headings above the original Register contents. After a language change, `g<` recalls the result in its original language.

The setting also covers the Leader menu and headings above completion matches. Keys, command names, flags, example input, candidates and output data stay as written. The rest of the editor, including status messages and the command palette, is unchanged.

`info-language` doesn't change when boxes appear. With `auto-info = false`, Next-input hints and result boxes are hidden, but you still get help while typing an Ex line.

### `[editor.clipboard-provider]` Section

vilix can be configured either to use a builtin clipboard configuration or to use
a provided command.

For instance, setting it to use OSC 52 termcodes, the configuration would be:
```toml
[editor]
clipboard-provider = "termcode"
```

Alternatively, vilix can be configured to use arbitrary commands for clipboard integration:

```toml
[editor.clipboard-provider.custom]
yank = { command = "cat",  args = ["test.txt"] }
paste = { command = "tee",  args = ["test.txt"] }
yank-primary = { command = "cat",  args = ["test-primary.txt"] } # optional
paste-primary = { command = "tee",  args = ["test-primary.txt"] } # optional
```

For custom commands the contents of the yank/paste is communicated over stdin/stdout.

### `[editor.statusline]` Section

Allows configuring the statusline at the bottom of the editor.

The configuration distinguishes between three areas of the status line:

`[ ... ... LEFT ... ... | ... ... ... CENTER ... ... ... | ... ... RIGHT ... ... ]`

Statusline elements can be defined as follows:

```toml
[editor.statusline]
left = ["mode", "spinner"]
center = ["file-name"]
right = ["diagnostics", "selections", "position", "file-encoding", "file-line-ending", "file-type"]
separator = "│"
mode.normal = "NORMAL"
mode.insert = "INSERT"
mode.operator-pending = "O-PENDING"
diagnostics = ["warning", "error"]
workspace-diagnostics = ["warning", "error"]
```
The `[editor.statusline]` key takes the following sub-keys:

| Key           | Description | Default |
| ---           | ---         | ---     |
| `left`        | A list of elements aligned to the left of the statusline | `["mode", "spinner", "file-name", "read-only-indicator", "file-modification-indicator"]` |
| `center`      | A list of elements aligned to the middle of the statusline | `[]` |
| `right`       | A list of elements aligned to the right of the statusline | `["diagnostics", "selections", "pending-keys", "position", "file-encoding"]` |
| `separator`   | The character used to separate elements in the statusline | `"│"` |
| `mode.normal` | The text shown in the `mode` element for Normal mode | `"NORMAL"` |
| `mode.insert` | The text shown in the `mode` element for Insert mode | `"INSERT"` |
| `mode.replace` | The text shown in the `mode` element for Replace mode | `"REPLACE"` |
| `mode.operator-pending` | The text shown in the `mode` element for Operator-pending mode | `"O-PENDING"` |
| `mode.visual` | The text shown in the `mode` element for Visual mode | `"VISUAL"` |
| `mode.visual-line` | The text shown in the `mode` element for linewise Visual mode | `"V-LINE"` |
| `mode.visual-block` | The text shown in the `mode` element for blockwise Visual mode | `"V-BLOCK"` |
| `diagnostics` | A list of severities which are displayed for the current buffer | `["warning", "error"]` |
| `workspace-diagnostics` | A list of severities which are displayed for the workspace | `["warning", "error"]` |

The following statusline elements can be configured:

| Key    | Description |
| ------ | ----------- |
| `mode` | The current editor mode (`mode.normal`/`mode.insert`/`mode.replace`/`mode.operator-pending`/`mode.visual`/`mode.visual-line`/`mode.visual-block`) |
| `pending-keys` | The count and keys of a command that is not complete yet |
| `spinner` | A progress spinner indicating LSP activity |
| `file-name` | The path/name of the opened file |
| `file-absolute-path` | The absolute path/name of the opened file |
| `file-base-name` | The basename of the opened file |
| `current-working-directory` | The current working directory  |
| `file-modification-indicator` | The indicator to show whether the file is modified (a `[+]` appears when there are unsaved changes) |
| `file-encoding` | The encoding of the opened file if it differs from UTF-8 |
| `file-line-ending` | The file line endings (CRLF or LF) |
| `file-indent-style` | The file indentation style |
| `read-only-indicator` | An indicator that shows `[readonly]` when a file cannot be written |
| `total-line-numbers` | The total line numbers of the opened file |
| `file-type` | The type of the opened file |
| `diagnostics` | The number of warnings and/or errors |
| `workspace-diagnostics` | The number of warnings and/or errors on workspace |
| `selections` | The primary selection index out of the number of active selections |
| `primary-selection-length` | The number of characters currently in primary selection |
| `position` | The cursor position |
| `position-percentage` | The cursor position as a percentage of the total number of lines |
| `separator` | The string defined in `editor.statusline.separator` (defaults to `"│"`) |
| `spacer` | Inserts a space between elements (multiple/contiguous spacers may be specified) |
| `version-control` | The current branch name or detached commit hash of the opened workspace |
| `register` | The register named with `"` for the command being typed, as `reg=a`. Not in the default list: `pending-keys` shows it with the other keys |
| `code-action-hint` | Indicator for when code actions are available |

### `[editor.lsp]` Section

| Key                   | Description                                                 | Default |
| ---                   | -----------                                                 | ------- |
| `enable`              | Enables LSP integration. Setting to false will completely disable language servers regardless of language settings.| `true` |
| `display-messages`    | Display LSP `window/showMessage` messages below statusline[^1] | `true` |
| `display-progress-messages` | Display LSP progress messages below statusline[^1]    | `false` |
| `auto-signature-help` | Enable automatic popup of signature help (parameter hints)  | `true`  |
| `auto-document-highlight` | Automatically highlight symbol references at the cursor | `false` |
| `display-inlay-hints` | Display inlay hints[^2]                                     | `false` |
| `inlay-hints-length-limit` | Maximum displayed length (non-zero number) of inlay hints | Unset by default  |
| `display-color-swatches` | Show color swatches next to colors | `true` |
| `display-signature-help-docs` | Display docs under signature help popup             | `true`  |
| `snippets`      | Enables snippet completions. Requires a server restart (`:lsp-restart`) to take effect after `:config-reload`/`:set`. | `true`  |
| `goto-reference-include-declaration` | Include declaration in the goto references popup. | `true`  |

[^1]: By default, a progress spinner is shown in the statusline beside the file path.

[^2]: You may also have to activate them in the language server config for them to appear, not just in vilix. Inlay hints in vilix are still being improved on and may be a little bit laggy/janky under some circumstances. Please report any bugs you see so we can fix them!

### `[editor.cursor-shape]` Section

Defines the shape of cursor in each mode.
Valid values for these options are `block`, `bar`, `underline`, or `hidden`.

> 💡 Due to limitations of the terminal environment, only the primary cursor can
> change shape.

| Key      | Description                                | Default   |
| ---      | -----------                                | -------   |
| `normal` | Cursor shape in [Normal mode][normal mode] | `"block"` |
| `operator-pending` | Cursor shape in [Operator-pending mode][operator-pending mode] | `"block"` |
| `insert` | Cursor shape in [Insert mode][insert mode] | `"block"` |
| `visual` | Cursor shape in Visual mode, and in the linewise and blockwise Visual modes unless they have their own | `"block"` |
| `visual-line` | Cursor shape in linewise Visual mode | that of `visual` |
| `visual-block` | Cursor shape in blockwise Visual mode | that of `visual` |

[normal mode]: ./keymap.md#normal-mode
[operator-pending mode]: ./keymap.md#operator-pending-mode
[insert mode]: ./keymap.md#insert-mode

### `[editor.file-picker]` Section

Set options for file picker and global search. Ignoring a file means it is
not visible in the vilix file picker and global search.

All git related options are only enabled in a git repository.

| Key | Description | Default |
|--|--|---------|
|`hidden` | Enables ignoring hidden files | `true`
|`follow-symlinks` | Follow symlinks instead of ignoring them | `true`
|`deduplicate-links` | Ignore symlinks that point at files already shown in the picker | `true`
|`parents` | Enables reading ignore files from parent directories | `true`
|`ignore` | Enables reading `.ignore` files | `true`
|`git-ignore` | Enables reading `.gitignore` files | `true`
|`git-global` | Enables reading global `.gitignore`, whose path is specified in git's config: `core.excludesfile` option | `true`
|`git-exclude` | Enables reading `.git/info/exclude` files | `true`
|`max-depth` | Set with an integer value for maximum depth to recurse | Unset by default

Ignore files can be placed locally as `.ignore` or put in your home directory as `~/.ignore`. They support the usual ignore and negative ignore (unignore) rules used in `.gitignore` files.

Additionally, you can use vilix-specific ignore files by creating a local `.vilix/ignore` file in the current workspace or a global `ignore` file located in your vilix config directory:
- Linux and Mac: `~/.config/vilix/ignore`
- Windows: `%AppData%\vilix\ignore`

Example:

```ini
# unignore in file picker and global search
!.github/
!.gitignore
!.gitattributes
```

### `[editor.file-explorer]` Section

In addition to the options for the file picker and global search, a similar set of options is presented to configure the file explorer separately. However, unlike the file picker, the defaults are set to avoid ignoring most files.

Note that the ignore files consulted by the file explorer when `ignore` is set to true are the same ones used by the file picker, including the aforementioned vilix-specific ignore files.


| Key | Description | Default |
|--|--|---------|
|`hidden` | Enables ignoring hidden files | `false`
|`follow-symlinks` | Follow symlinks instead of ignoring them | `false`
|`parents` | Enables reading ignore files from parent directories | `false`
|`ignore` | Enables reading `.ignore` files | `false`
|`git-ignore` | Enables reading `.gitignore` files | `false`
|`git-global` | Enables reading global `.gitignore`, whose path is specified in git's config: `core.excludesfile` option | `false`
|`git-exclude` | Enables reading `.git/info/exclude` files | `false`
|`flatten-dirs` | Enables flattening single child directories | `true`

### `[editor.buffer-picker]` Section

Set options for buffer picker.

| Key | Description | Default |
|--|--|---------|
|`start-position` | Controls behavior for which buffer is initially selected | `current` |

Example

```toml
[editor.buffer-picker]
start-position = "previous"
```

### `[editor.auto-pairs]` Section

Auto-pairs are on by default. In an empty buffer, type `i(` to get `()` with the cursor between the parentheses. Type `)` to step past the closer or press Backspace to remove both. To insert just `(` once, press `Ctrl-v` before it in Insert mode.

To turn pairing off for **all** languages, even those with their own pairs:

```toml
[editor]
auto-pairs = false
```

The default pairs are <code>(){}[]''""``</code>, unless a language supplies its own list. To replace the editor list, use a table of single characters **instead of** the boolean:

```toml
[editor.auto-pairs]
'(' = ')'
'{' = '}'
'[' = ']'
'"' = '"'
'`' = '`'
'<' = '>'
```

With auto-pairs on, in Insert mode:

| You type | Result |
|--|--|
| an opener | The opener and its closer, with the cursor between them. In front of a letter or a digit the opener comes alone. A quote typed after a letter or a digit comes alone too: it is an apostrophe. |
| the closer that is after the cursor | Nothing is inserted: the cursor moves past the closer. |
| Space between the two | A space on each side of the cursor. |
| Backspace between the two | Both are deleted, and both spaces of `( | )`. |
| Enter between the two | The closer goes to a line of its own and the cursor to a new line between the two, one `shiftwidth` deeper. |

Only keys make pairs: keys you type, keys of a mapping and keys of an executed register (`@a`). Text that is not typed is inserted as it is: a paste, `Ctrl-r`, a character after `Ctrl-v`, `Ctrl-y` and `Ctrl-e`, an accepted completion or snippet, and everything typed in Replace mode. Pairing does not make Tab jump past a closer. That is a separate [smart-tab](#editorsmart-tab-section) setting, off by default.

The dot command, a count (`3i(`) and `Ctrl-a` insert again what the insert left, whatever is around the cursor then: after `i(x<Esc>`, `.` inserts `(x)` in front of a word too, where a typed `(` would come alone.

Use `:get-option auto-pairs` to inspect the editor setting, not the language's list. Use `:set-option auto-pairs false` to disable pairing for this session and `:set-option auto-pairs true` to return to the default list. You can also toggle a boolean with `:toggle-option auto-pairs` or read the configuration again with `:config-reload`. This is not a Vim option: `:set all&` leaves it alone.

When pairing is on, a language's table replaces the editor list, including a custom one. Set `auto-pairs = false` under `[[language]]` to disable pairing for just that language. With no language rule, the editor list applies.

Example `languages.toml` that adds `<>` and removes `''` from the default list for Rust:

```toml
[[language]]
name = "rust"

[language.auto-pairs]
'(' = ')'
'{' = '}'
'[' = ']'
'"' = '"'
'`' = '`'
'<' = '>'
```

### `[editor.smart-tab]` Section

Off by default: Tab in Insert mode inserts a tab or indents, as in Vim. Turn it on to leave the bracket, string or other syntax node the cursor is in with Tab:

```toml
[editor.smart-tab]
enable = true
```

| Key | Description | Default |
|--|--|---------|
| `enable` | Tab typed after text moves the cursor behind the end of the syntax node it is in, and inserts nothing. Typed again, it moves behind the node around that one. With only blanks before the cursor in the line, Tab indents as before. | `false` |
| `supersede-menu` | Accepted and without effect: Tab is never a key of the completion menu here, which is moved in with `Ctrl-n` and `Ctrl-p`. | `false` |

This needs a syntax tree: in a file whose language has no grammar, Tab is the Tab it was. While a snippet has placeholders left, Tab goes to the next placeholder first. To insert a tab after text, press `Ctrl-v` and then Tab. The cursor movement ends the insert, as an arrow key does: text typed after it is a new undo step, and is what the dot command repeats.

### `[editor.auto-save]` Section

Control auto save behavior.

| Key | Description | Default |
|--|--|---------|
| `focus-lost` | Enable automatic saving on the focus moving away from vilix. Requires [focus event support](https://github.com/helix-editor/helix/wiki/Terminal-Support) from your terminal | `false` |
| `after-delay.enable` | Enable automatic saving after `auto-save.after-delay.timeout` milliseconds have passed since last edit. | `false` |
| `after-delay.timeout` | Time in milliseconds since last edit before auto save timer triggers. | `3000` |

### `[editor.whitespace]` Section

Options for rendering whitespace with visible characters. Whitespace is drawn only while the vim option `list` is on (`list = true` in `[editor]`, or `:set list`); `render` says which kinds are drawn then.

| Key | Description | Default |
|-----|-------------|---------|
| `render` | Whether to render whitespace. May either be `all` or `none`, or a table with sub-keys `space`, `nbsp`, `nnbsp`, `tab`, and `newline` | `{ tab = "all", nbsp = "all" }` |
| `characters` | Literal characters to use when rendering whitespace. Sub-keys may be any of `tab`, `space`, `nbsp`, `nnbsp`, `newline` or `tabpad` | See example below |

Example

```toml
[editor.whitespace]
render = "all"
```

Or control each character:

```toml
[editor.whitespace.render]
space = "all"
tab = "all"
nbsp = "none"
nnbsp = "none"
newline = "none"

[editor.whitespace.characters]
space = "·"
nbsp = "⍽"
nnbsp = "␣"
tab = "→"
newline = "⏎"
tabpad = "·" # Tabs will look like "→···" (depending on tab width)
```

### `[editor.indent-guides]` Section

Options for rendering vertical indent guides.

| Key           | Description                                             | Default |
| ---           | ---                                                     | ---     |
| `render`      | Whether to render indent guides                         | `false` |
| `character`   | Literal character to use for rendering the indent guide | `"│"`   |
| `skip-levels` | Number of indent levels to skip                         | `0`     |

Example:

```toml
[editor.indent-guides]
render = true
character = "╎" # Some characters that work well: "▏", "┆", "┊", "⸽"
skip-levels = 1
```

### `[editor.gutters]` Section

For simplicity, `editor.gutters` accepts an array of gutter types, which will
use default settings for all gutter components.

```toml
[editor]
gutters = ["diff", "diagnostics", "line-numbers", "spacer"]
```

To customize the behavior of gutters, the `[editor.gutters]` section must
be used. This section contains top level settings, as well as settings for
specific gutter components as subsections.

| Key      | Description                    | Default                                                       |
| ---      | ---                            | ---                                                           |
| `layout` | A vector of gutters to display | `["diagnostics", "spacer", "line-numbers", "spacer", "diff"]` |

Example:

```toml
[editor.gutters]
layout = ["diff", "diagnostics", "line-numbers", "spacer"]
```

#### `[editor.gutters.line-numbers]` Section

Options for the line number gutter

| Key         | Description                             | Default |
| ---         | ---                                     | ---     |
| `min-width` | The minimum number of characters to use | `3`     |

Example:

```toml
[editor.gutters.line-numbers]
min-width = 1
```

#### `[editor.gutters.diagnostics]` Section

Currently unused

#### `[editor.gutters.diff]` Section

The `diff` gutter option displays colored bars indicating whether a `git` diff represents that a line was added, removed or changed.
These colors are controlled by the theme attributes `diff.plus`, `diff.minus` and `diff.delta`.

Other diff providers will eventually be supported by a future plugin system.

There are currently no options for this section.

#### `[editor.gutters.spacer]` Section

Currently unused

#### `[editor.gutters.code-action-hint]` Section

The `code-action-hint` gutter option displays an indicator for whether a code action is available at current selection.

There are currently no options for this section.

### `[editor.soft-wrap]` Section

Options for soft wrapping lines that exceed the view width. Whether lines are wrapped is the vim option `wrap`; with the vim option `linebreak` off a line is broken at the edge of the window and `max-wrap` is not used.

| Key                  | Description                                                  | Default |
| ---                  | ---                                                          | ---     |
| `max-wrap`           | Maximum free space left at the end of the line.              | `20`    |
| `max-indent-retain`  | Maximum indentation to carry over when soft wrapping a line. | `40`    |
| `wrap-indicator`     | Text inserted before soft wrapped lines, highlighted with `ui.virtual.wrap` | `"↪ "`    |
| `wrap-at-text-width` | Soft wrap at `textwidth` instead of using the full viewport size. | `false` |

Example:

```toml
[editor.soft-wrap]
max-wrap = 25 # increase value to reduce forced mid-word wrapping
max-indent-retain = 0
wrap-indicator = ""  # set wrap-indicator to "" to hide it
```

### `[editor.inline-diagnostics]` Section

Options for rendering diagnostics inside the text like shown below

```text
fn main() {
  let foo = bar;
            └─ no such value in this scope
}
```

| Key        | Description | Default |
|------------|-------------|---------|
| `cursor-line` | The minimum severity that a diagnostic must have to be shown inline on the line that contains the primary cursor. Set to `disable` to not show any diagnostics inline. This option does not have any effect when in insert-mode and will only take effect 350ms after moving the cursor to a different line. | `"warning"` |
| `other-lines` | The minimum severity that a diagnostic must have to be shown inline on a line that does not contain the cursor-line. Set to `disable` to not show any diagnostics inline. | `"disable"` |
| `prefix-len` | How many horizontal bars `─` are rendered before the diagnostic text.  | `1` |
| `max-wrap` | Equivalent of the `editor.soft-wrap.max-wrap` option for diagnostics.  | `20` |
| `max-diagnostics` | Maximum number of diagnostics to render inline for a given line  | `10` |

The allowed values for `cursor-line` and `other-lines` are: `error`, `warning`, `info`, `hint`.

The (first) diagnostic with the highest severity that is not shown inline is rendered at the end of the line (as long as its severity is higher than the `end-of-line-diagnostics` config option):

```text
fn main() {
  let baz = 1;
  let foo = bar; a local variable with a similar name exists: baz
            └─ no such value in this scope
}
```

### `[editor.word-completion]` Section

Options for controlling completion of words from open buffers.

| Key                  | Description                                                    | Default  |
| ---                  | ---                                                            | ---      |
| `enable`             | Whether word completion is enabled                             | `true`   |
| `trigger-length`     | Number of word characters to type before triggering completion | `7`      |

Example:

```toml
[editor.word-completion]
enable = true
# Set the trigger length lower so that words are completed more often
trigger-length = 4
```

### `[editor.workspace-trust]` Section

Controls implicit workspace trust. See the [workspace
trust](./workspace-trust.md) chapter for the full feature.

| Key       | Description                                                              | Default     |
| ---       | ---                                                                      | ---         |
| `level`   | The default level of trust for every workspace.                         | `"servers"` |
| `prompt`  | Whether to show a modal when opening a file in an untrusted workspace.   | `true`      |
| `trusted` | Glob patterns whose matching workspaces are trusted without a grant.     | `[]`        |

Example:

```toml
[editor.workspace-trust]
# Even if `false`, the statusline `[⚠]` indicator is still shown.
prompt = false

# "none":     prompt for every workspace.
# "servers":  trust LSP and DAP launches but still gate local config and git;
#             .vilix/config.toml, .vilix/languages.toml, etc. need :workspace-trust.
# "insecure": trust everything (discouraged).
level = "servers"

# Discouraged: skips .vilix/ change detection and trusts anything that lands
# under a matching path. `~` and environment variables are expanded.
trusted = ["~/src/github.com/me/*"]
```
