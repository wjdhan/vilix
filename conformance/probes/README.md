# Differential probes

From the worktree root, with its grammar sources seeded as for `scripts/check.sh`:

```sh
export CARGO_TARGET_DIR="$PWD/target"
cargo build --bin vx
python3 conformance/probes/drive.py "$CARGO_TARGET_DIR/debug/vx" > probe-results.jsonl
```

Needs tmux and `nvim` 0.11.5 on `PATH`. This is an exploratory tool, not part of the repo check. Each JSON line names the section and the keys, and records both written texts and cursor positions (1-based line and character column). The process exits nonzero on a difference **or** a failure to observe either editor. `--family mapping` runs just one section; `--jobs 1` runs serially.

Each editor starts from `seed.txt` in its own temporary directory, with a fresh home and a second file for file navigation. Each `vx` gets its own tmux socket; the statusline marks the focused view and reports the buffer position rather than a screen coordinate. The driver finishes each sequence with Escape, writes the current buffer to `snapshot` and compares the outcomes. The fixture is ASCII so byte, character and grapheme indices agree. There is no language server; LSP probes here cover no-server behavior. The `leader` and `surround` matrix families contain no Oracle bindings: their probes cancel the inherited command before comparing the next edit, not its UI.

## First run (ticket 70)

Of 300 sequences on `4d9f1a7ad`, eight differed. The seven uppercase mapping probes define `Q` or `QQ`, then use it with a count, a Text object, dot, in Insert, Visual or Operator-pending mode, or after a register prefix. The terminal can send the capital letter with Shift still set. `cases/mapping/terminal-uppercase.toml` pins the differences; the ordinary `Q` in a replay does not reproduce the terminal event, `<S-Q>` does.

The eighth difference was `:3,5sort! u<CR>u` on three identical lines. Both binaries restored the text, but the Oracle put the cursor on line four rather than three. See `cases/ex/sort-duplicates.toml` for undo and redo with an unchanged prefix.

One initial **driver error** is not a product difference: in `3G3<<`, the tokenizer consumed `<<<Esc>` as a special key and the driver never obtained a snapshot. After limiting a special key to a single pair of angle brackets, the unchanged binaries matched. Two later runs exposed another driver error, once each on `:set expandtab shiftwidth=3<CR>3G>>` and ``Gma2GJGu`a``: Escape could fuse with the `:` of the observation command, even with an 80 ms delay. The resulting `! snapshot` filter reported `snapshot: not found` instead of writing the observation. The driver sends Escape as the unambiguous CSI 27 u sequence and waits for the displayed write prompt before submitting it. Replacing the Escape delay also revealed a separate observation race in all 24 `windows`, `tabs` and `files` probes: the view switch could dismiss the write prompt. A short settling interval before opening that prompt keeps the switch and the observation separate. No probe was removed.
