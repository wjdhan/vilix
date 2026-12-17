# vilix

vilix is a terminal editor with Vim's operator-first editing model and Helix's tree-sitter grammars, language-server client, pickers and debugger client. It is a **hard fork** of [Helix](https://github.com/helix-editor/helix), not a keymap for Helix or a frontend for Neovim. Credit for the editor it builds on belongs to the Helix contributors. vilix retains the [Mozilla Public License 2.0](LICENSE).

## Source versions

The `26.12` tag identifies a source snapshot, not a binary release. Its parent
is the [Helix fork point](https://github.com/helix-editor/helix/commit/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4).
This repository includes the editor, runtime, build files and conformance tests.
Private development records and historical comparison runs are not included.

## Build and start

From this checkout, with Rust, Git and a C/C++ compiler installed:

```sh
cargo install --locked --path helix-term
export VILIX_RUNTIME="$PWD/runtime"
vx README.md
```

Type `:q` and press Enter to quit. See the [book](book/src/title-page.md) for editing examples, configuration and the command reference.

## What “complete” means

The **Oracle** is Neovim 0.11.5 running `nvim --clean`. The [Conformance matrix](conformance/README.md) accounts for the keys in its help index and default mappings. Complete means every entry is either Supported with passing evidence (an Oracle Golden replay or a named hand-written test), or Excluded for a reason allowed by the spec. No entry can remain pending. It does not mean running Vimscript or supporting every Neovim plugin.

The [keymap](book/src/keymap.md) and [stated deviations](book/src/deviations.md) describe the boundary.
