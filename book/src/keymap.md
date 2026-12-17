# Keymap

vilix has the keys of Neovim 0.11 as `nvim --clean` has them. This page lists every key binding of Neovim's `:help index` and `:help default-mappings` and says of each whether vilix has it:

- **Supported**: the key does what it does in Neovim, and tests pin that.
- **Excluded**: vilix leaves the key out, for the reason given with it.

The list is the Conformance matrix (`conformance/matrix/` in the repository), and this page is generated from it. The same list is in the editor as `:help index.txt`; the last column is the topic to give `:help` for a key, as in `:help i_CTRL-R`.

- [Normal mode](#normal-mode)
- [Operator-pending mode](#operator-pending-mode): Text objects, and the keys that force the type of a Motion
- [Visual mode](#visual-mode)
- [Insert mode](#insert-mode)
- [Insert mode, with the popup menu shown](#insert-mode-with-the-popup-menu-shown)
- [Command-line editing](#command-line-editing)
- [Command-line, with the wildmenu shown](#command-line-with-the-wildmenu-shown)

Keys are written as Neovim's index writes them: `CTRL-W s`, `d{motion}`, `<Space>`. The register prefix `"{register}` is an entry of its own and is left off the keys that take it. Within a mode, the keys are grouped by the family file of the matrix that holds them.

The keys of vilix's own features, such as the pickers and the debugger, are mappings that begin with `<Leader>`. They are listed under [the Leader menu](./mappings.md#the-leader-menu). A picker has keys of its own, listed under [Picker keys](./pickers.md#picker-keys).

{{#include ./generated/keymap.md}}
