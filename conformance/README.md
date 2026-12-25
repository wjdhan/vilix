# Conformance

This directory holds the Conformance matrix and what pins it. Vocabulary follows `GLOSSARY.md`.

```
conformance/
  matrix/<family>.toml         the Conformance matrix, one file per key family
  matrix/extract.py            derives the entry list from the Neovim runtime docs
  options.toml                 the Hand-written tests of the options of the `:set` list
  cases/<family>/<file>.toml   Conformance cases of a family
  goldens/<family>/<file>.json their Goldens, written by the generator
  generate/generate.py         the Golden generator (needs Neovim; never run by the check)
  generate/oracle.lua          the part of it that runs inside Neovim
  generate/cross.py            writes the case files of the cross product and of wide characters, cases/cross/
  smoke/vx-smoke.sh            the smoke script: the real `vx` binary in tmux (never run by the check)
  smoke/record.py              records what the smoke cases leave in Neovim, with smoke/record.lua
  smoke/restart.toml           the smoke cases that start the editor more than once
  smoke/expected.txt           what the recorder wrote
```

The replay harness is `helix-term/tests/test/conformance.rs`. It runs under `cargo integration-test` and needs no Neovim.

## The matrix

Every Oracle binding in scope is one `[[entry]]` in exactly one family file. The same keys in two modes are two entries. An entry lives in the file of the ticket that owns it.

```toml
[[entry]]
mode = 'normal'
keys = 'dw'
tag = 'dw'                     # the vim help tag; '' for the few index rows that have none
description = 'delete a word'  # the Oracle's one-line description
ticket = 5                     # the ticket that classifies the entry
status = "supported"           # supported | excluded
cases = ['engine/dw.toml']     # supported: Conformance cases …
hand_written = 'helix-term/tests/test/vim/misc.rs::ga_prints_the_value_of_the_character_under_the_cursor'
                               # … or its Hand-written test
reason = '…'                   # excluded: why, traceable to the spec
```

- `mode` is one of `insert`, `insert-completion` (the popup-menu keys of Insert completion), `normal`, `operator-pending` (Text objects and the keys that force a Motion's type), `visual`, `cmdline`, `cmdline-wildmenu`.
- `keys` are written as `:help index` writes them: `CTRL-W s`, `d{motion}`, `<Space>`. The `["x]` register prefix is left off; it is its own entry, `"{register}`. `other` stands for any key the sub-table does not list.
- Each string in `cases` is the path of a case file under `cases/`. Its Golden is the file with the same path and stem under `goldens/`, with any extension: `cases/engine/dw.toml` has its Golden at `goldens/engine/dw.*`. One case file may hold several Conformance cases; the replay harness checks that each has its Golden.
- `hand_written` names the Hand-written test of the entry as `<test file>::<test name>`: the file relative to the repository, and a test function in it. An entry may have both `cases` and `hand_written`.

To classify an entry, change its `status` and add `cases`, the name of its test as `hand_written`, or `reason`.

## The matrix check

`cargo xtask matrix-check` validates the matrix. It also runs under `cargo test --workspace`. It reads the matrix and asks the compiled integration test binary to list its tests (including its separate ignored list). A test present only in source is not evidence. No Neovim is needed. It fails when:

- an entry has no classification, or lacks its mode, keys, tag, description or ticket;
- an Excluded entry has no reason;
- a Supported entry has neither Conformance cases nor a Hand-written test;
- `hand_written` is not of the form `<test file>::<test name>`;
- a case an entry references, or the Golden of that case, is missing;
- an entry is listed twice.
- a page of the `:help` reference under `runtime/doc/` is not what `cargo xtask helpgen` would write from the matrix, the option list and the Ex command table, or an entry is neither Supported nor Excluded, which the reference cannot state (see "The `:help` reference");
- a generated page of the book under `book/src/generated/` (the keymap, the Ex commands, the option table, the Leader menu) is not what `cargo xtask docgen` would write from the matrix, the Ex command table, the option list and the Leader menu;
- a line of a file under a `helix-*/src` directory says it was adapted from Neovim, or names Neovim's source tree (`src/nvim`): the fork matches the Oracle's behaviour and holds none of its source (ADR 0006).

### The gates

Four gates say what a passing check would otherwise hide. Gates 1, 2 and 4 are rules of the matrix check; gate 3 is a rule of the replay harness (see "Fields vilix lacks").

1. **A Hand-written entry names a test that runs.** Reported: an entry whose `hand_written` test does not exist or is `#[ignore]`d, and an entry that still says `hand_written = true`.
2. **Nothing is left out without a reason.** Reported: every integration test under `helix-term/tests/` that is `#[ignore]`d, and every `skip` in a case file whose table has no `skip_reason`.
3. **A Golden field vilix does not produce fails.**
4. **Every option of the `:set` list is pinned.** Reported: an option that has neither a Conformance case under a non-default value (in the `options` of the case or of its file's `[defaults]`; the default is the Oracle's) nor a Hand-written test that exists and is not ignored. The test of an option is named in `options.toml`:

   ```toml
   [hand_written]
   filetype = 'helix-term/tests/test/vim/options.rs::set_filetype_switches_the_language_of_the_buffer'
   ```

Violations of gates 1, 2 and 4 fail `cargo xtask matrix-check`.

## The `:help` reference

`:help` shows vilix's own reference: four pages under `runtime/doc/`, built into the binary and shown as one buffer.

| Page | What it lists | Written from |
| --- | --- | --- |
| `help.txt` | how to use the reference | the generator |
| `index.txt` | every matrix entry by mode and family: keys, tag, description, and `Supported` or `Excluded:` with the reason | `matrix/*.toml` |
| `options.txt` | the options of the `:set` list: names, type, default, scope | the options store |
| `commands.txt` | the Ex commands: the names the Ex line takes, and what each does | the command table and vim's names of the Ex line |

```sh
cargo xtask helpgen        # write the pages; commit them with the change that caused them
```

A tag is written `*tag*` at the end of a line and a link `|tag|`. A matrix entry has the tag of its `tag` key; a tag that an earlier entry has is written once, there. An option has the tags `'name'` and `'short'`, an Ex command `:name` for each of its names. The generator fails when the binary would not read the tags as they were written.

The pages are generated, never edited by hand. The matrix check compares them with what the generator would write, so a change of the matrix, of an option or of an Ex command fails `cargo test --workspace` until the pages are written again.

## Conformance cases

A case file is TOML and holds any number of cases. Every case of every `.toml` file under `cases/` is replayed; a new file needs no registration.

```toml
[defaults]                     # optional: what the cases of this file share
buffer = """
one two three
four
"""
options = { shiftwidth = 4 }

[[case]]
name = 'dw'                    # unique in the file
keys = 'dw'

[[case]]
name = 'dw at the end of a line'
cursor = [1, 8]
keys = 'dw'
options = { expandtab = true } # added to the defaults; same name wins
skip = ['registers.q']
```

| Key | Meaning | Default |
| --- | --- | --- |
| `name` | Names the case in its file and in the Golden. | required |
| `keys` | The key sequence, in vim key notation. | no keys |
| `buffer` | The initial buffer text. A final newline is added if it is missing, so `""` is a buffer of one empty line. | `[defaults]`, else `""` |
| `cursor` | The initial cursor as `[line, column]`: line from 1, column as a **byte** offset from 0, as Neovim counts. It must be on a character. | `[defaults]`, else `[1, 0]` |
| `options` | Option values the case pins: vim option name → boolean, integer or string. | `[defaults]`, merged |
| `skip` | Golden fields the case does not compare (see below). | `[defaults]`, appended |
| `skip_reason` | Why the fields in the `skip` of this table are not compared. Gate 2 reports a `skip` without one. | none |

An unknown key is an error in both the generator and the harness.

**Keys** are written as Neovim's `nvim_input()` reads them: `<Esc>`, `<CR>`, `<BS>`, `<Tab>`, `<Space>`, `<Del>`, `<Up>`, `<F5>`, `<C-v>`, `<S-Tab>`, `<M-x>`, `<C-S-Left>`. A `<` that does not start a key name is itself a key (`<<` shifts a line), but write `<lt>` when the text that follows could be read as a name: typing the text `<tab>` is `<lt>tab>`.

**Options.** Replay and matrix gate 4 share the Oracle's `nvim --clean` defaults, even where [Product defaults differ](../docs/adr/0009-product-defaults-and-the-oracle.md): `number`, `relativenumber` and `expandtab` off, `shiftwidth` and `tabstop` eight, `scrolloff` zero. A case's `options` override startup only. Resets and difference lists still use the Oracle's values: with `tabstop = 4`, `:set` lists `tabstop=4` and `:set ts&` restores eight.

The generator sets the pinned options in the Oracle (in name order); the harness sets the same ones in the application's options store. Every option `:set` accepts can be pinned except `filetype`, which belongs to a buffer; a case that needs a file type types `:set ft=…<CR>` in its keys. An option the store does not have, or a value it refuses, fails the case and names the option. Separately, the harness disables auto-pairs and draws wrapped lines with no indicator and no carried-over indent for every case.

**Built-in `%`.** The generator removes only the bundled matchit plugin's `%` maps in Normal, Visual and Operator-pending mode. ADR 0005 specifies Neovim's built-in bracket, comment and conditional matching; matchit changes even some non-keyword matches.

**The screen** is 80 columns by 24 lines for every case, in the Oracle and in the application. A case that depends on another size is not expressible.

### The compact form

Cross-product cases are written as a `[[product]]`: one case per combination of one point from each axis. A point is a table of placeholder values; `{placeholder}` in `name` and `keys` is replaced by the value. A `{` that is not followed by the name of a placeholder and `}` stays a key, so `d{` and `y}` need no escape. `buffer`, `cursor`, `options`, `skip` and `skip_reason` are shared by all the cases of the product.

```toml
[[product]]
name = '{op}{motion}{then}'
keys = '{op}{motion}{finish}{then}'
buffer = "one two three\n"
axes = [
  [{ op = 'd', finish = '' }, { op = 'c', finish = 'X<Esc>' }],   # Operators
  [{ motion = 'w' }, { motion = '2e' }, { motion = 'iw' }],       # Motions and Text objects
  [{ then = '' }, { then = '.' }, { then = 'u' }],                # alone, repeated, undone
]
```

This is 2 × 3 × 3 = 18 cases, named `dw`, `dw.`, `dwu`, `d2e`, … with the first axis outermost. Their Goldens are one line each in one Golden file. A file may mix `[[case]]` and `[[product]]`; names must be unique across both.

### The cross product

`cases/cross/<operator>.toml` holds the cross product of one Operator: the Operator with every Supported Motion and Text object, each case three ways: alone, followed by `.`, followed by `u`. There are thirteen files: `d`, `c`, `y`, `shift-left` (`<`), `shift-right` (`>`), `lower` (`gu`), `upper` (`gU`), `swap-case` (`g~`), `rot13` (`g?`), `gq`, `gw`, `indent` (`=`) and `filter` (`!`). `c` types the fixed replacement `XY`; `!` types the fixed filter `tr a-z b-za`, a command of every POSIX system that changes the text again when it is repeated. The files are written by a generator and are not edited by hand:

```sh
python3.11 conformance/generate/cross.py           # write cases/cross/<operator>.toml and wide.toml
python3.11 conformance/generate/cross.py --check   # fail if a file is not what would be written
python3.11 conformance/generate/generate.py cases/cross/*.toml
```

`cross.py` holds the table of points: for each matrix entry that is a Motion or a Text object, the keys that stand for it (`f{char}` is `fe` and `2fe`), the keys typed before the Operator where the Motion needs a state (a mark, a search pattern, a fold), and the cursors it runs from. All cases share one buffer of 22 lines; every Motion runs from two cursors, a Text object from one of them and from where it has something to select. A file has one `[[product]]` for each cursor. `cross.py` needs no Neovim. It reads the matrix and writes nothing when

- an entry of `matrix/motions.toml`, or an entry of Operator-pending mode other than the three keys that force a Motion's type (`v`, `V`, `CTRL-V`), is Supported and has no point;
- a point names an entry that is not in the matrix or not Supported.

The Motions of other families (`h j k l w b e 0 $`, the searches, the marks, the folds) are in the table by name. Three things are not in it: the mouse clicks, which a case file cannot express and Hand-written tests pin; `<Tab>` and `CTRL-O`, which are no Motions; and the doubled Operators (`dd`), which have their own cases.

Two points are not repeated as the others: `.` after `dg'a` or ``dg`b`` waits for the name of a mark in the Oracle, so their `.` case types one (`.b`, `.a`).

A `<` that is a key is written `<lt>` in the generated files. The Golden generator fails on keys that end in an unfinished key name instead of waiting for ever.

### Wide characters

`cases/cross/wide.toml` holds the cases over text whose characters are not one byte, one cell and one code point each. `cross.py` writes it too, from three tables:

- a buffer with one line for each kind of text: Hangul, CJK, letters with combining marks, ZWJ emoji, flag pairs, emoji with a skin tone, and a line that mixes them. Every key sequence of the list runs from the start of every line: `l` and `h`, `x`, `r`, `|`, `gm`, the word motions alone and under an Operator, and yanks, case Operators and puts for the mark `]`;
- blocks over all seven lines, each selection with each Operator of blockwise Visual mode;
- a buffer of lines longer than half the screen, where `gm` and the columns round it land inside a wide character.

The Oracle and vilix agree on what one character is in every one of these cases, so no character sequence is left out for a difference between their Unicode tables. If a later Oracle or a later Unicode table makes them disagree on a sequence, that sequence is taken out of the tables and named here as a stated deviation; nothing else is taken out.

## Goldens

`goldens/<family>/<file>.json` holds the Goldens of `cases/<family>/<file>.toml`, one per line, in the order of the cases:

```json
{
  "oracle": "nvim 0.11",
  "cases": [
    {"name":"dw","input":"0123456789abcdef","text":"two three\nfour\n","cursor":[1,0],"registers":{"\"":{"text":"one ","type":"charwise"},"-":{"text":"one ","type":"charwise"}},"marks":{"[":[1,0],"]":[1,0]}}
  ]
}
```

| Field | What it records | Left out when |
| --- | --- | --- |
| `name` | The case. | never |
| `input` | A digest of the case's buffer, cursor, keys and options. If the case changes, the harness reports the Golden as stale. | never |
| `text` | The buffer text of the current window, ending with a newline. | never |
| `cursor` | `[line, column]`, line from 1, byte column from 0. | never |
| `mode` | `normal`, `insert`, `replace`, `virtual-replace`, `visual`, `visual-line`, `visual-block`, `operator-pending`, `cmdline`, `insert-normal` (after Insert-mode `CTRL-O`), `select`, `select-line`, `select-block`, `prompt`. | `normal` |
| `registers` | The registers the case touched (those whose text or type differs from before the keys), among `" 0`–`9 a`–`z - . : /`. Each has `text` and `type`: `charwise`, `linewise` (the text ends with a newline) or `blockwise` with `width`. | none touched |
| `marks` | The marks the case set or moved, as `[line, column]`: `a`–`z`, `A`–`Z`, `0`–`9` and `' " [ ] ^ . < >`. | none set |
| `topline` | The first buffer line the current window shows. | `1` |
| `layout` | The windows of the current tab page: `windows` is the `[row, column, width, height]` of each window's text area on the screen (without its status line), sorted by row then column; `current` is the index of the current window. | one window filling the screen |
| `tabs` | `[count, current]`, the current tab page from 1. | `[1, 1]` |
| `folds` | The closed folds of the current window as `[first line, last line]`. | none |

A field left out of a Golden is still compared, against the value in the last column. Messages are never part of a Golden.

### Fields not compared

`skip` lists the Golden fields a case does not compare: a field name of the table above, or `registers.<name>` or `marks.<name>` for one register or mark. The intended use is the stated deviation of the spec: a macro that contains a key with no character form is stored by vilix as `<Name>` notation and by Neovim as internal key codes, so the case skips that register and still compares buffer, cursor and mode.

```toml
[[case]]
name = 'macro with an arrow key'
keys = 'qqi<Up>x<Esc>q'
skip = ['registers.q']
skip_reason = 'a key with no character form is stored as its name'
```

Every table with a `skip` gives its own `skip_reason`: the `[defaults]`, a `[[case]]`, a `[[product]]`.

In a Golden, bytes of register text that are not UTF-8 (those internal key codes) are written as U+FFFD.

**A byte that is no text.** One byte of the Oracle's buffer that is no UTF-8 is U+FFFD in vilix, and the byte columns behind it in its line are two higher: a stated deviation, since vilix text is UTF-8 only. The one place known is blockwise `A` on a block that cuts a wide character in its first line: in the lines below, the Oracle puts the last byte of that character in front of the appended text. A Golden writes the byte as U+FFFD too, so the text is compared; `cases/repeat/dot-block-append-cut.toml` holds the cases, 33 of which skip exactly the cursor and marks whose column is behind the character, and `helix-term/tests/test/vim/visual_block.rs::the_byte_that_is_no_text_is_the_replacement_character` pins vilix's own columns.

### Fields vilix lacks

Gate 3: a field a Golden records and vilix does not produce fails the case, with the field named and `not produced by vilix` as the actual value. A Golden records every field, the ones it leaves out too. Vilix does not produce a field when `observe` in the harness has no state to read it from.

An unobserved field fails replay; there is no allowance list.

## The Golden generator

```sh
conformance/generate/generate.py                        # regenerate every Golden
conformance/generate/generate.py cases/engine/dw.toml   # only these case files
```

It needs Python 3.11 or newer: run it as `python3.11 conformance/generate/generate.py` where the system `python3` is older. It also needs Neovim 0.11 as `nvim` on the `PATH`, or the binary named by `$NVIM`. It refuses to run against any other Neovim minor version, because the Goldens define the Oracle. Each case runs in a fresh headless `nvim --clean` with an empty home directory, so the output depends only on the case: running it twice gives no diff. With no arguments it also deletes Golden files whose case file is gone. Commit the Goldens together with the cases.

If a case cannot run in the Oracle (an unknown option, a cursor off the buffer) the generator names the case and writes nothing.

The generator is tooling. Nothing in the repo check runs it or Neovim: `cargo test --workspace` and `cargo integration-test` read the committed Goldens.

## The replay harness

`cargo integration-test conformance` runs it. For each case it builds an in-memory application, sets the buffer, the cursor and the pinned options, feeds the keys through the application key seam, and compares the state with the Golden. A disagreement is reported per case:

```
cases/engine/dw.toml: case `dw at the end of a line` differs from its Golden
  keys: dw
  text:
    expected "one two\nfour\n"
    actual   "one twofour\n"
  registers.-:
    expected "three" (charwise)
    actual   untouched
```

`expected` is the Oracle's value, `actual` the application's. The harness also fails when a case has no Golden, a Golden is stale or has no case, or the Goldens were not generated from the Oracle's version; the fix for each is to run the generator.

The cases are replayed in parallel, one thread per core. The unit is a run of at most 100 cases of one case file, each run in a Tokio runtime of its own, because a few case files hold most of the cases; every case of every case file is still replayed and compared. With `-- --nocapture` the harness prints how many cases it replayed.

Two things keep a case short. All cases share one language loader: building one reads the configuration of every language and took longer than the rest of a case. And the application of a case reports that it is idle after 10 ms without an event, not after the editor's 250 ms: the keys of a case are all queued before its event loop starts, and no case leaves work running in the background. The whole replay of 54825 cases takes about three minutes on the build machine (16 cores).

### Replaying one family

`VILIX_CONFORMANCE=<glob>` replays only the case files the glob matches. Unset or empty, everything is replayed, and the check never sets it.

```sh
VILIX_CONFORMANCE='motions/*' cargo integration-test conformance        # one family
VILIX_CONFORMANCE='cases/engine/dw.toml' cargo integration-test conformance   # one case file
```

The glob is matched against the whole path of a case file under `cases/`, written with or without the leading `cases/` and the `.toml`. `*` stands for any run of characters, `/` included, and `?` for one character. A glob that matches no case file fails. In a worktree, export `CARGO_TARGET_DIR` first, as `scripts/check.sh` does.

`cases/selftest/` holds cases that pin the generator and the harness themselves, not an Oracle binding; no matrix entry refers to them.

## The smoke script

Everything above runs the application in memory. `smoke/vx-smoke.sh` runs the real `vx` binary, for a small number of cases: macros, dot-repeat, and one case each of search, `:s`, a fold, a tab page and a restart that restores a register and a mark.

```sh
conformance/smoke/vx-smoke.sh          # build vx, run every smoke case
conformance/smoke/vx-smoke.sh macro    # only the cases with `macro` in their name
```

For each case it writes the buffer to a temporary file, starts `vx` on it in a private tmux server (its own socket, an 80 by 24 screen, an empty home directory), types the keys, then `:w`, reads the cursor off the status line, and types `:qa`. It compares the written file and the cursor with `smoke/expected.txt`, prints each case with `pass` or `FAIL`, and exits non-zero when a case differs. A failing case keeps its files and names the directory.

The script is tooling outside the check: nothing in `scripts/check.sh` runs it. It needs tmux and cargo. It needs no Neovim; Neovim is needed only for recording. `VX=<binary>` runs a binary that is already built.

**The cases** are in two files:

- `cases/smoke/smoke.toml` holds the cases of one run of the editor. They are Conformance cases with Goldens, so the replay harness pins every one of them at the application key seam as well.
- `smoke/restart.toml` holds the cases of several runs, which a Conformance case cannot say: each string of `sessions` is typed into one run, on the same file and the same state directory. The Hand-written test `helix-term/tests/test/vim/persist.rs::the_restart_cases_of_the_smoke_script_end_as_recorded` types the same keys through the application key seam and compares with the same `expected.txt`.

A smoke case starts at the first character, pins no option, ends in Normal mode, and holds printable ASCII only, with the keys `<Esc>`, `<CR>`, `<Tab>`, `<BS>`, `<Space>`, `<lt>` and `<C-x>`: that is what the script can type through tmux and read off a status line. The recorder refuses anything else.

**The recorder.** `smoke/expected.txt` is written by `smoke/record.py` and is never edited by hand. Where `vx` differs from it, `vx` is wrong: the fix is in `vx`, and the case stays as it is.

```sh
python3.11 conformance/smoke/record.py           # write expected.txt
python3.11 conformance/smoke/record.py --check   # fail if it is not what Neovim leaves
python3.11 conformance/generate/generate.py cases/smoke/smoke.toml   # the Goldens of the same cases
```

The recorder needs Python 3.11 or newer and Neovim 0.11.5 exactly, as `nvim` on the `PATH` or named by `$NVIM`. It runs each case as the script does: a headless `nvim --clean` on a temporary file, the keys, `:w`, the cursor, `:qa`; a case of several runs shares one ShaDa file (`-i`) between them. After changing a smoke case run both the recorder and the Golden generator, and commit what they write with the case.

## How the list was derived

The list comes from the runtime docs of Neovim 0.11 (0.11.5: `share/nvim/runtime/doc`), by `matrix/extract.py`:

```sh
python3 conformance/matrix/extract.py <nvim-runtime>/doc            # print the list
python3 conformance/matrix/extract.py <nvim-runtime>/doc --verify   # compare it with the matrix
```

`--verify` reports entries missing from the matrix, entries the docs do not have, and tags or descriptions that differ.

The rules, with the counts for 0.11.5:

1. **`index.txt`, sections 1 to 4.** Every row of the tables is read: 1 Insert mode (with its `CTRL-X` and completion sub-tables), 2 Normal mode, 2.1 Text objects, 2.2 Window commands, 2.3 Square bracket commands, 2.4 `g`, 2.5 `z`, 2.6 Operator-pending mode, 3 Visual mode, 4 Command-line editing (with its wildmenu sub-tables). That is 764 rows. Section 2.1 gives `operator-pending` entries; section 3 lists the same Text objects again for Visual mode, which gives the `visual` ones.
2. **Rows that are not bindings are dropped.** A row whose description starts with "not used" or "reserved for" says the Oracle leaves the key unbound: 23 rows, such as Normal-mode `\` and `CTRL-K`. 741 rows remain.
3. **`vim_diff.txt`, `*default-mappings*`.** Every tag of the list is an entry: 55 entries. The list names tags only, so the mode, keys and description of each tag are written down in `extract.py` from the help text at the tag; the script fails if the list of tags changes.
4. **A default mapping replaces the index row with the same mode and keys**, because the mapping is what the key does in `nvim --clean`: 11 rows (`Y`, `&`, `K`, `CTRL-L`, `[d`, `]d`, `[D`, `]D`, `CTRL-W d`, Insert-mode `CTRL-U` and `CTRL-W`).

741 − 11 + 55 = **785 entries**.

The ownership tables in `extract.py` assign unclaimed entries to the miscellaneous category (36).
