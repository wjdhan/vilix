# Language servers

vilix has built-in support for the [Language Server Protocol][lsp], providing
IDE-like features — diagnostics, completion, goto-definition, rename and more,
for any language that has a server configured. Language servers are separate
programs you install yourself: the [language support](./lang-support.md) page
lists which languages ship with a server configured, and the
[language server configuration wiki][wiki] has per-server installation notes.

Run `vx --health <language>` to check whether vilix found the configured server
for a language. After changing a server's configuration, `:lsp-restart` reloads
it and `:lsp-stop` stops it; `:lsp-workspace-command` runs a command the server
exposes for the workspace.

## Features

Use `K` for hover, `grn` to rename and `gra` for code actions. In Insert mode the server's [completion menu](#completion) opens as you type, and `Ctrl-s` shows signature help. Move between diagnostics with `[d` and `]d`. The [Leader menu](./mappings.md#the-leader-menu) lists mappings for server navigation and pickers. In particular, `gd` is a textual declaration search; use `<Leader>gd` for the server's definition jump. `<Leader>h` opens the references in the current document as [editable ranges](./usage.md#edit-references-in-this-document).

## Completion

While you type in Insert mode, the server's completion menu opens by itself (`auto-completion`, on by default). Nothing in it is selected, and no key changes meaning: Enter is still a line break and Tab a tab. Use these keys to act on the menu:

| Key | Effect |
| --- | --- |
| `Ctrl-n`, `Ctrl-p` | Select the next or previous item. Its text is previewed in the buffer and its documentation is shown beside the menu. |
| `Ctrl-y` | Accept the selected item. |
| `Ctrl-e` | Close the menu and restore what you typed. |

An accepted item is applied the way the server describes it. It can replace a range that is wider than the word you typed, edit another place in the file (an import, for example), or insert a snippet.

To open the same menu on request, type `Ctrl-x Ctrl-u`. Use it when `auto-completion` is off, or after you closed the menu. Without a language server it reports `E764`.

The two Vim completions are separate from the menu. `Ctrl-x Ctrl-o` asks the server too, but completes the keyword before the cursor with plain words: an item whose text does not begin with that keyword is not offered, and no extra edit or snippet is applied. `Ctrl-n` and `Ctrl-p` with no menu open complete with words from your buffers and ask no server.

### Snippet placeholders

When an accepted item is a snippet, the cursor is on its first placeholder. Type to replace the placeholder. Press Tab to go to the next placeholder and Shift-Tab to go back. After the last one the snippet is finished, and Tab inserts a tab again. A snippet also ends when you move the cursor out of it.

### Signature help

When you type the opening bracket of a call, the server's signature appears above the cursor (`auto-signature-help`). `Ctrl-s` asks for it at any time in Insert mode. If the server knows several signatures, `Alt-n` and `Alt-p` cycle through them.

## Formatting

| Task | Route |
| --- | --- |
| Format the file | `:format` (`:fmt`). The [formatter program](./languages.md#configuring-the-formatter-command) of the language is used when one is configured, otherwise the language server. |
| Format when saving | Set `auto-format = true` for the language. `:w --no-format` writes once without formatting. If the formatter fails, the file is still written. |
| Format whole lines | `gq` with a motion, or `gq` in Visual mode. This asks the server for range formatting when it offers that; otherwise it wraps the lines as in Vim. |
| Format exact pieces of text | Open [`:ranges`](./usage.md#format-only-the-targets) and use the `format` operation. |

`=` is not a formatter: it reindents lines, as in Vim, and asks no server. `gw` and `:reflow` only wrap text to a width. `:reflow` works on the current line, or on a range such as the Visual lines.

When no formatter and no server can do the job, the command says so. A failure of the formatter or the server is reported as a failure and leaves the buffer unchanged.

## Configuration

The [`[editor.lsp]`](./editor.md#editorlsp-section) section of `config.toml`
toggles LSP behaviour — `display-inlay-hints`, `auto-signature-help`,
`auto-document-highlight`, `snippets`, and `enable` to disable LSP entirely. How
much diagnostic detail is shown inline at the cursor is configured separately in
[`[editor.inline-diagnostics]`](./editor.md#editorinline-diagnostics-section).

Which server(s) a language uses, the server's command and arguments, and any
language-specific settings are configured in `languages.toml` (see
[Language Server configuration](./languages.md#language-server-configuration)). A
language may use [several servers](./languages.md#configuring-language-servers-for-a-language):
for each request the first server in the list that supports it is used, and a
server's features can be limited with `only-features` / `except-features`.

[lsp]: https://microsoft.github.io/language-server-protocol/
[wiki]: https://github.com/helix-editor/helix/wiki/Language-Server-Configurations
