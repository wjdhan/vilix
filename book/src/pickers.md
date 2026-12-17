## Using pickers

vilix has a variety of pickers, which are interactive windows used to select various kinds of items. These include a file picker, global search picker, and more. Most pickers are opened by a mapping of the [Leader menu](./mappings.md#the-leader-menu). Pickers have their own [keys](#picker-keys) for navigation.

### Filtering Picker Results

Most pickers perform fuzzy matching using [fzf syntax](https://github.com/junegunn/fzf?tab=readme-ov-file#search-syntax). Two exceptions are the global search picker, which uses regex, and the workspace symbol picker, which passes search terms to the language server. Note that OR operations (`|`) are not currently supported.

If a picker shows multiple columns, you may apply the filter to a specific column by prefixing the column name with `%`. Column names can be shortened to any prefix, so `%p`, `%pa` or `%pat` all mean the same as `%path`. For example, a query of `vilix %p .toml !lang` in the global search picker searches for the term "vilix" within files with paths ending in ".toml" but not including "lang".


### File explorer

`<Leader>e` opens an interactive file explorer for browsing and opening files, rooted at the workspace; `<Leader>E` opens one rooted at the current buffer's directory. Unlike the file picker, the explorer does not ignore most files by default; its ignore behaviour is configured separately in the [`[editor.file-explorer]`](./editor.md#editorfile-explorer-section) section.

### Choosing the root and returning to a search

`<Leader>f` searches files recursively from the workspace; `<Leader>F` starts at the current working directory. Use `:file-picker-buffer-directory` to search from the open file's directory instead, or `:file-explorer-cwd` to browse the working directory one level at a time. Both commands can be found in `:command-palette`. A buffer without a path uses the working directory.

`<Leader>/` searches file contents. Press Enter on an empty query to use the search register, or type a query such as `needle %p second` to restrict the paths. Open a hit with Enter or a split key below. `<Leader>'` returns to that picker with its filter intact.

### Picker keys

Keys to use within a picker. They cannot be mapped. The keys of [command-line editing](./keymap.md#command-line-editing) also work in the prompt of a picker, except where a picker key takes them.

| Key                          | Description                                                |
| -----                        | -------------                                              |
| `Shift-Tab`, `Up`, `Ctrl-p`  | Previous entry                                             |
| `Tab`, `Down`, `Ctrl-n`      | Next entry                                                 |
| `PageUp`, `Ctrl-u`           | Page up                                                    |
| `PageDown`, `Ctrl-d`         | Page down                                                  |
| `Home`                       | Go to first entry                                          |
| `End`                        | Go to last entry                                           |
| `Enter`                      | Open selected                                              |
| `Alt-Enter`                  | Open selected in the background without closing the picker |
| `Ctrl-s`                     | Open horizontally                                          |
| `Ctrl-v`                     | Open vertically                                            |
| `Ctrl-t`                     | Toggle preview                                             |
| `Escape`, `Ctrl-c`           | Close picker                                               |
