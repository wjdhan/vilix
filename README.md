# vilix

vilix is a terminal editor with Vim's operator-first editing model and Helix's tree-sitter grammars, language-server client, pickers and debugger client. It is a **hard fork** of [Helix](https://github.com/helix-editor/helix), an editor by Blaž Hrastnik and contributors. It is not a keymap for Helix or a frontend for Neovim. vilix retains the [Mozilla Public License 2.0](LICENSE).

## Source versions

Patch notes for each Vilix source snapshot, newest first:

- [26.12.2](patch-notes/26.12.2.md)
- [26.12.1](patch-notes/26.12.1.md)
- [26.12](patch-notes/26.12.md)

The `26.12` tag identifies a source snapshot, not a binary release. Its parent
is the [Helix fork point](https://github.com/helix-editor/helix/commit/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4).
This repository includes the editor, runtime, build files and conformance tests.
Private development records and historical comparison runs are not included.

## Install from source

On Linux or macOS, install [Rust via rustup](https://rustup.rs/), Git and a
C/C++ compiler with C++14 support. The first build needs internet access
to download dependencies and compile the Tree-sitter grammars.

```sh
git clone https://github.com/wjdhan/vilix.git
cd vilix
cargo install --locked --path helix-term
```

`helix-term` is the directory containing the editor package. The command
installs **`vx`**, not `hx`. Its themes, queries and compiled grammars stay
in the checkout's `runtime/` directory.

**Try it now** from the repository root:

```sh
export VILIX_RUNTIME="$PWD/runtime"
vx --health
vx README.md
```

Type `:q` and press Enter to quit. The export lasts only for this shell.
For a [one-time setup, version selection and troubleshooting](book/src/building-from-source.md),
see the build guide. Keep the checkout in place while using its runtime.

To practise, run `vx --tutor` for English or `vx --tutor-ko` for Korean.
Inside Vilix, `:tutor` always opens the English lesson in a new tab page.

See the [book](book/src/title-page.md) for editing examples, configuration and the command reference.

Contributors can [check patch notes offline](docs/agents/patch-notes.md) without building the editor.

## What “complete” means

The **Oracle** is Neovim 0.11.5 running `nvim --clean`. The [Conformance matrix](conformance/README.md) accounts for the keys in its help index and default mappings. Complete means every entry is either Supported with passing evidence (an Oracle Golden replay or a named hand-written test), or Excluded for a reason allowed by the spec. No entry can remain pending. It does not mean running Vimscript or supporting every Neovim plugin.

The [keymap](book/src/keymap.md) and [stated deviations](book/src/deviations.md) describe the boundary.
