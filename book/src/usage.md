# Usage

Open a file with `vx notes.txt`. You start in Normal mode. Press `i`, type a line, then press Escape to return to Normal mode. Type `:w` and press Enter to save.

### Learn by doing

From a shell, run `vx --tutor` for the English Tutor or `vx --tutor-ko` for the Korean Tutor. Both open just the lesson, not any files named alongside it. The directions differ, but the practice text and keys are the same.

Already in Vilix? Type `:tutor` and press Enter. This always opens the English edition in a new tab page, leaving your windows in place. To start over in Korean, run `vx --tutor-ko` again from a shell. Each time you get a fresh, unnamed copy you can edit as you read.

Hold `j` to reach the introduction. In thirteen chapters you'll go from fixing a letter to combining Vim commands, changing several places in a Range session and working in splits. Edit each arrow line and compare it with the answer underneath. Other exercises use plain lines or temporary windows. You can skip the workspace pickers and the JSON exercise if you don't have files to search or a JSON grammar.

The keys here are the defaults. If you've changed `mapleader`, use your Leader instead of `\`. The Leader menu shows what comes next, but by default you have one second to type the next key. Type the keys in quick succession. If the menu disappears, press Escape and start again with Leader.

Check Normal mode mappings with `:nmap` and Visual mode mappings with `:vmap`. Long lists can be clipped at the top. Try a prefix: type `:nmap <Leader>f` (including the angle brackets) and press Enter. Look for `file-picker` by default. Press Escape to clear the list without moving. Use `:command-palette` to find Ex commands by name.

There's no need to save. In the lesson window, type `:q!` and press Enter to leave without saving. To keep your work, give `:w` a new path first, for example `:w practice.txt` if that file doesn't exist. This names your copy and leaves the installed lesson alone.

### Edit as in Vim

An Operator acts on the text crossed by a Motion. For example, move to the start of a word with `b`, then type `dw` to delete through the start of the next word. A count changes how far you go: `d2w` deletes two words. Use `u` to undo or `.` to repeat the last change. To change a word from anywhere inside it, type `ciw`, type the replacement, then press Escape.

Use `v` to start a characterwise Visual area, `V` for whole lines or `Ctrl-v` for a block. Move to extend the area, then press `y` to yank it. Move elsewhere and press `p` to put it after the cursor. There is one cursor, not a list of selections.

For a disjoint edit, open `:ranges` or type `<Leader>m`. Normal mode starts with the document; Visual mode uses only the area (one slice per block row). Press `m`, type a regex, and press Enter to keep the highlighted matches. `Ranges 1/3` means the first of three targets is primary. Press `r`, type or paste a literal replacement (including multiple lines), and press Enter to apply once. An empty replacement deletes; `i` inserts before each target instead. Escape discards the prompt; Escape again closes the session without changing your selection. `u` undoes one applied edit, and Ctrl-R redoes it. Neither your registers nor your previous `.` change are replaced.

### Edit syntax nodes

In a buffer with a working grammar, start with a Visual selection: `v` on a character, or `<Leader>to` to expand to its syntax node (repeat to select its parent). `<Leader>ti` shrinks it. `<Leader>tn` / `<Leader>tp` select the next / previous sibling, which can be punctuation. `<Leader>te` / `<Leader>tb` move the cursor to the last / first character of the surrounding node, or extend the Visual endpoint there.

To edit **all named** siblings, open `:ranges` on the selection, press `f`, type `siblings`, and press Enter. `children` instead takes the named children of each selected node. For example, on the `1` in `[10, 222, 34]`, `v` then `<Leader>m`, `fsiblings` Enter previews **three numbers**, not the brackets or commas. `r0` Enter writes `[0, 0, 0]`. Siblings deliberately reach outside the starting selection. The grammar determines what counts as a node, including in an injected language. Targets without relatives contribute nothing; if there are no results or no syntax tree the refinement cannot be confirmed. No language server or text-object query is required for these tree operations.

### Edit references in this document

With a language server attached, put the cursor on a symbol and type `<Leader>h` or `:reference-ranges`. The session opens on the places **in this document** that the server reports for that symbol, with the one under the cursor as primary. Vilix asks for document highlights (`textDocument/documentHighlight`); a server that does not offer those is asked for references (`textDocument/references`), and places in other files are dropped. Inspect the count, then press `r`, type the new text and press Enter, or refine first as in any range session.

This is a different result from the two reference lists. `grr` fills the quickfix list and `<Leader>gr` opens a picker; both include other files and take you to one place at a time. Neither changes text. To rename a symbol across files, use the server's own rename with `grn`.

The keys you type after `<Leader>h` belong to the session, so the editor waits up to two seconds for the answer. An answer that fails, is empty or arrives late opens nothing and says why. Without a server that offers either request, the command says so and stops. A replayed register does not query the server: `:reference-ranges` stops the replay with a message.

### Replay a range edit

For example, type `qa:ranges` Enter, `mcat` Enter, `rZ` Enter, then `q`. Now `@a` replaces the `cat` matches in the **current** document, even if they moved. The register holds entry and prompt keys, not target positions. `.` still repeats your last ordinary Vim Change. Use the Ex entry if you want the recipe independent of your Leader mapping.

During replay a failed confirmation (including no matches) closes the session and stops the remaining register keys. External clipboard transfers are refused during range replay. An expired session never applies. When recording, paste in a prompt can include tabs and line feeds (type Tab or Ctrl-J for these); other pasted control bytes cancel the session rather than becoming commands on replay.

### Refine before applying

Inside the range session, `s` splits each target on a regex, excluding the delimiters. `k` keeps entire targets containing a match; `d` removes those containing a match. Enter accepts the preview. Invalid regexes or empty result sets leave the last accepted targets visible and the prompt open: correct it or press Escape. For example, select a line with `V`, open `<Leader>m`, split with `s,` Enter, keep with `kcat` Enter, then `rZ` Enter replaces only the matching comma-separated fields.

Press `f`, type one of the displayed refinement names, inspect the preview, then Enter:

| Name | Effect |
| --- | --- |
| `lines`, `trim` | Split at line endings (exclude the ending), or trim surrounding whitespace and drop blank targets. |
| `extend`, `shrink` | Extend to whole line bounds, or discard partial edge lines of a multiline target. |
| `merge`, `consecutive` | Take one span including the gaps, or merge only touching spans. |
| `flip`, `forward`, `collapse` | Reverse direction, ensure forward direction, or collapse each target to its head's insertion site. |
| `above`, `below` | Add copies at the same display columns on preceding/following rows, skipping short rows. The copy of the primary becomes primary. |
| `only`, `drop` | Keep only the primary or discard it (never discard the last target). |
| `next`, `prev`, `first`, `last` | Choose primary in document order. Next/previous wrap; none moves text. |

Inside a range session, press `t` for transfer. Enter confirms; Escape backs out without publishing anything. Name the destination explicitly: a lowercase letter, digit, `+` (system clipboard), or `*` (primary selection). `main a` copies just the primary into register a; `join a` joins target text in document order, using a newline between fragments. Supply a literal separator after another space (e.g. `join a ,`; a trailing space alone joins without a separator). Registers use Vim's LF representation; a result ending in a newline is linewise, otherwise charwise. These writes neither retarget the unnamed register nor rotate numbered registers.

Use `store` to keep the separate fragments until the next store or editor exit, including across documents and range sessions. `store +` or `store *` also writes the newline-joined text to that clipboard. Use `before fragments`, `after fragments` or `replace fragments` on the next targets: surplus source fragments are ignored; extra targets reuse the final fragment. Name a register instead of `fragments` to broadcast its single value. Before/after linewise text inserts above/below the target lines; replace always replaces the target. Clipboard reads require a readable provider for the requested selection, read its **current** text, and never silently substitute old fragments. Only clipboard routes require provider setup.

Two sources need no register and no store. `indices` gives each target its number in document order, from 1: `replace indices` turns three targets into `1`, `2` and `3`, and `before indices` or `after indices` numbers them where they are. `targets` gives each target its own text again: `after targets` and `before targets` double every target, and whole lines are doubled as lines. Neither reads nor writes a register or the stored fragments. The registers `#` and `.` keep their Vim meaning: the alternate file name and the text inserted last.

Press `x` in the range session for a shell command. Type `pipe COMMAND` to replace each target with stdout, `send COMMAND` to discard output, or `before COMMAND` / `after COMMAND` to insert stdout beside each target. `keep COMMAND` keeps targets where the shell exits zero and returns to the root of the session. Every invocation receives one target on stdin, in document order. Enter confirms the whole batch; preview, Escape and macro replay never start it. For example, `xpipe tr a-z A-Z` then Enter uppercases only your targets. Use your configured shell and local tools. An edit is committed only if every process succeeds; undo cannot reverse a command’s external effects. Ordinary Vim line filters are unchanged.

Split and filter stay within their input ranges. Extending bounds, merging across gaps and adding rows deliberately change the extent; inspect the new highlights before editing.

### Save targets and come back to them

To keep a set of targets, press `f` in the range session, type `save` and press Enter. The session goes on and the bottom line says how many targets were saved. Saved are the targets as shown: their order, the direction of each and which one is primary. No text, no register and no jump is written.

`<Leader>M` or `:saved-ranges` opens a session on the set saved last in this document; inspect the count and the highlights, then edit as in any range session. For example, on `cat bee cat` and `dog cat`: `<Leader>m`, `mcat` Enter, `fsave` Enter and Escape; move anywhere; `<Leader>M` shows `Ranges 1/3` again and `rZ` Enter writes `Z bee Z` and `dog Z`. Inside a session, `f` `saved` Enter takes the saved set in place of the present targets, with a preview before Enter.

Every save is a set of its own, up to thirty. A count before `<Leader>M`, or a number after `saved`, goes back that many: `2<Leader>M` and `fsaved 2` are the set saved before the last. Saving the set that is the newest already adds nothing.

A set belongs to the text it was saved on. Once the document changes in any way (an edit, an undo, a reload) its saved sets are refused with `Saved ranges expired: document changed`, and they do not come back when the change is undone: positions are never carried over to other text. Another document is offered only its own sets; where it has none the message is `Saved ranges are of another document`. A refused restore opens nothing and stops a register that is being replayed. A register that records both the save and the restore saves anew on the text it is replayed on.

`CTRL-O`, `CTRL-I`, `:jumps` and the jumplist picker are Vim's: they move the one cursor and neither store nor restore targets.

### Apply a transformation

Use `a` to append literal input after each target. To choose a named operation, press `o`, type its name and inspect the output sample before Enter. Escape backs out without editing.

| Operation | Effect |
| --- | --- |
| `align` | Pad before each single-line target with spaces. Align the first heads on each row, then the second heads, and so on. Flip targets first to align their starts instead of their ends. |
| `left`, `right`, `reverse` | Move the selected contents, leaving gaps untouched. The cursor follows the primary fragment. Add a space and a positive count to rotate more than one place or reverse repeatedly (count capped at target count). |
| `sort` | Sort the fragments in document order, not whole lines. Add `desc`, `fold` or `fold-desc` for descending and/or case-insensitive comparison. The primary slot stays primary. |
| `upper`, `lower`, `toggle` | Change case within each target. |
| `fill X` | Replace each selected grapheme with X, unlike `rX` which replaces an entire target with one X. |
| `surround X` | Put a pair around each target, as `ys` does around a motion: `surround (` and `surround )` both give `(`…`)`, and any other character pairs with itself. |
| `format` | Ask the language server to format each target. See [Format only the targets](#format-only-the-targets). |
| `join`, `join select` | Make one line of the lines each target is in. See [Join and comment the lines of the targets](#join-and-comment-the-lines-of-the-targets). |
| `comment`, `comment line`, `comment block` | Toggle comments with the tokens of the language. |

### Join and comment the lines of the targets

`join` makes one line of the lines each target reaches into; a target inside one line takes the line after it. The line break and the indent of the joined line become one space, or nothing where the joined line has no text. A comment token goes with the indent where the line before starts with the same token, so two `///` lines become one. Two targets in one line join it once. For example, on

```
name:
    Ada
name:
    Grace
```

`<Leader>m`, `mname:` Enter, `ojoin` Enter gives `name: Ada` and `name: Grace`.

`join select` joins the same way and then **keeps the session open on the spaces it put in**: one target per space, the first one of the primary target as primary. Choose the next operation on them, for example `r, ` Enter to make `name:, Ada`, or `r` Enter to take the spaces out. The join and the operation after it are two changes, and `u` undoes them one at a time. Escape keeps the join and leaves the session. Where no space was put in, the session ends with the join. A recorded register replays both steps.

`comment` toggles comments on the targets with the comment tokens of the buffer's language (the language around the primary target, where languages are nested):

| Operation | Effect |
| --- | --- |
| `comment line` | Put the line token (`//`, `#`, …) before every line a target is in, in one column, or take it away where every such line has it. |
| `comment block` | Put the block tokens (`/*` and `*/`, …) around each target alone, or take them away where every target is in them. Target the tokens too to take them away: after `m/\* .*? \*/` Enter the targets are whole block comments. |
| `comment` | Choose for you: where the lines or the targets are in block comments, those go; otherwise line tokens where the language has them, else block tokens around each line of the targets. |

A language with only one kind of token uses that kind whichever you name: `comment block` in Python writes `#`, and `comment line` in CSS puts `/*` and `*/` around each line. A buffer with no language gets `#` for a line and `/*` and `*/` for a block. The whole toggle is one change. Vim's `gc` and `J` are unchanged: they work on whole lines from the cursor or the Visual area, and `gc` does nothing in a buffer with no language.

### Format only the targets

With a language server that formats ranges, press `o`, type `format` and press Enter. The server is asked to format each target as its own range, so you can format one expression or several separate pieces without touching the lines around them. All answers are applied as one change, which one `u` undoes.

Typing the name asks nothing; only Enter does. The editor waits up to two seconds. If the server refuses a target, does not answer in time, or returns an edit that reaches outside a target, nothing is changed and the session stays open with the reason. Without such a server the operation says so. A replayed register does not ask the server: the operation stops the replay with a message.

To format whole lines, `gq` is shorter. `=` reindents and never asks the server.

### Review changes

In a file that git tracks, the gutter marks every line that differs from the last commit. `<Leader>c` lists the changed files of the repository; Enter opens the one you choose.

| To | Type | Ex command |
|---|---|---|
| Go to the next or previous change | `<Leader>]g`, `<Leader>[g` | `:goto-next-change`, `:goto-previous-change` |
| Go to the first or last change | `<Leader>[G`, `<Leader>]G` | `:goto-first-change`, `:goto-last-change` |
| Put the committed lines back in place of the change under the cursor | | `:reset-diff-change` |

The cursor lands on the first line of the change, and `Ctrl-o` takes you back. A count goes that many changes on. Lines that were removed count as a change on the line that follows them. In Visual mode a move forward extends the area to the last line of the change, so `V<Leader>]g` from the line above selects through it.

`:reset-diff-change` changes only the buffer, as one edit that `u` undoes. It resets the change on the line of the cursor and leaves the others. With a range it resets every change that has a line in the range: typed from Visual mode those of the area, and `:%reset-diff-change` all of them. Nothing is written to the repository. In a file that git does not track, these commands say that there is no diff.

### Write into a new directory

`:w {file}` writes a copy and `:saveas {file}` moves the buffer to the file, as in Vim. Neither creates a directory. Add `++p` to create the missing directories first: `:w ++p notes/2024/todo.txt`, `:saveas ++p src/new/mod.rs`. A buffer that was opened with a name in a directory that does not exist yet is written with `:w!` or `:w ++p`.

`:mv {file}` renames the file of the buffer on disk, and `:mv! {file}` creates the directories for it. `:move` is Vim's command that moves lines.

`:pushd {directory}` changes the current directory and remembers the one you leave; `:popd` goes back, and `:show-directory-stack` lists what is remembered. `:rl` reads the buffer again from its file and drops your changes, and `:rla` does so for every buffer.

### Arrange windows

The `Ctrl-w` keys are Vim's. Two commands that Vim does not have are in the Leader menu:

| To | Type | Ex command |
|---|---|---|
| Exchange this window with the one next to it | `<Leader>wx` then `h`, `j`, `k` or `l` | `:window-swap-left`, `:window-swap-down`, `:window-swap-up`, `:window-swap-right` |
| Turn a row of windows into a column, or back | `<Leader>wt` | `:window-transpose` |

An exchange moves only the two windows, where `Ctrl-w L` moves this one to the far right past all others. `:set splitbelow splitright` opens new windows below and to the right.

`<Leader>gm` returns to the buffer you changed last before the window showed another one. With `wrap` off, `:align-view-middle` scrolls sideways until the cursor is in the middle column of the window.

### Move where Vim's keys do not

`w` goes by words and `f` stays in its line, as in Vim. The Leader menu has the motions that Helix had besides:

| To | Type | Ex command |
|---|---|---|
| Go to the next or previous part of a name such as `fooBar` or `foo_bar` | `<Leader>uw`, `<Leader>ub` | `:goto-next-sub-word-start`, `:goto-previous-sub-word-start` |
| Go to the end of this part or of the one before | `<Leader>ue`, `<Leader>uge` | `:goto-next-sub-word-end`, `:goto-previous-sub-word-end` |
| Find a character on whichever line it is | `<Leader>af`, `<Leader>aF`, then the character | `:find-next-char`, `:find-previous-char` |
| Stop just before it | `<Leader>at`, `<Leader>aT`, then the character | `:till-next-char`, `:till-previous-char` |
| Find it again, or the other way | `<Leader>a;`, `<Leader>a,` | `:repeat-find-char`, `:repeat-find-char-reverse` |
| Do the last motion of the Leader menu again | `<Leader>.` | `:repeat-last-motion` |

The keys after `<Leader>u` and `<Leader>a` are the ones Vim has for words and for `f`. A count works as with those: `3<Leader>uw`. After `<Leader>af`, Enter finds the end of a line. `;` and `,` still repeat only `f`, `F`, `t` and `T`.

These are not motions for an Operator. To change or delete up to one, select first: `v<Leader>ued` deletes to the end of the part of the name the cursor is in, and `v<Leader>af)d` deletes through the next `)` even if it is lines away. `<Leader>.` repeats sub-word motions, finds across lines, the tree-sitter motions (`<Leader>]f` and the like), the motions in the syntax tree and the motions to a change.

In Visual mode you can also type the name: `:` writes the range of the area, and a command that has a Leader key for Visual mode then works on the area as its key does.

### Search for what is selected, as a whole word

In Visual mode `*` searches for the selected text as it is, so `a.c` does not find `abc`. In Normal mode `*` searches for the word under the cursor as a whole word and `g*` also finds it inside longer words. `:search-word-bounded` turns the last search pattern, however you gave it, into one that matches whole words only; `n` and `N` continue with it.

To edit a match together with the ones that follow, search, press `gn` to select the match, and `gn` again for each further match the area should reach. Then `<Leader>m`, `m`, the pattern and Enter makes each match in the area a target of [`:ranges`](#refine-before-applying).

### Count a date or a time on

`Ctrl-a` and `Ctrl-x` change the number under or after the cursor, as in Vim, which reads the `-11` of `2021-11-30` as a number. `<Leader>+` and `<Leader>-` (`:increment`, `:decrement`) change the date or the time the cursor is in instead: a date by days, a time by minutes, a date with a time by minutes. `30<Leader>+` on `2021-11-30` gives `2021-12-30`. Where the cursor is in neither, they do what `Ctrl-a` and `Ctrl-x` do.

The formats are `2021-11-30`, `2021/11/30`, `Nov 30, 2021`, `30-Nov-2021`, `2021 Nov 30`, `Tue Nov 30 2021`, `23:59`, `23:59:01`, `7:21 am`, `7:21:53 AM`, and a date in the first two forms followed by a time. Of several that fit, the longest one around the cursor is taken. In Visual mode exactly the selected text is counted on, which can be a number written as Helix reads them, such as `0x0f` or `1_000`.

### File names with spaces

After `:w`, `:e`, `:saveas` and `:r` the rest of the line is the file name, so a space in it needs nothing. A backslash before the space, as in Vim and as completion writes the name, is not part of the name: `:e my\ notes.txt` opens `my notes.txt`. In `%sh{…}` a `|` must be written `\|`, because a bar ends an Ex command.

For a file picker, type `\f` in Normal mode (backslash is the default Leader). See the [Leader menu](./mappings.md#the-leader-menu) for other language and workspace tools. Use `:help` for the built-in reference and `:q` to quit.
