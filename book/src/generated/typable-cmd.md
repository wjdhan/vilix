| Name | Description |
| --- | --- |
| `:file-picker` | Open the file picker in the workspace. |
| `:file-picker-cwd` | Open the file picker in the current working directory. |
| `:file-explorer` | Explore files in the workspace. The file explorer opens at the workspace root. |
| `:file-explorer-buffer-directory` | Explore files beside the buffer. The file explorer opens in the directory of the current buffer. |
| `:file-picker-buffer-directory` | Open the file picker in the directory of the current buffer. |
| `:file-explorer-cwd` | Open the file explorer in the current working directory. |
| `:buffer-picker` | Open the buffer picker. |
| `:jumplist-picker` | Open the picker of the jumplist. |
| `:symbol-picker` | Pick a symbol of the buffer. The picker lists symbols from the language server or else the syntax tree. |
| `:workspace-symbol-picker` | Pick a symbol of the workspace. The picker lists symbols from the language server or else the syntax tree. |
| `:syntax-symbol-picker` | Open the picker of the symbols of the buffer that the syntax tree has, whether or not a language server lists symbols. |
| `:syntax-workspace-symbol-picker` | Open the picker of the symbols of the workspace that the syntax trees of its files have, whether or not a language server lists symbols. |
| `:diagnostics-picker` | Pick a diagnostic of the buffer. The picker lists only diagnostics for the current buffer. |
| `:workspace-diagnostics-picker` | Pick a workspace diagnostic. The picker lists diagnostics across the workspace with their file paths. |
| `:changed-file-picker` | Open the picker of the files changed since the last commit. |
| `:global-search` | Search the files of the workspace for a pattern and open the picker of the matches. |
| `:command-palette` | Open the picker of the Ex commands. |
| `:last-picker` | Open the picker that was open last. |
| `:goto-definition` | Go to the definition of the symbol under the cursor. Several definitions are listed in a picker. |
| `:goto-declaration` | Go to the declaration of the symbol under the cursor. Several declarations are listed in a picker. |
| `:goto-type-definition` | Go to the definition of the type of the symbol under the cursor. Several are listed in a picker. |
| `:goto-implementation` | Go to the implementation of the symbol under the cursor. Several implementations are listed in a picker. |
| `:goto-reference` | Go to the reference to the symbol under the cursor. Several references are listed in a picker. |
| `:debug-launch` | Launch the debug target. |
| `:debug-restart` | Restart the debugging session. |
| `:debug-toggle-breakpoint` | Toggle the breakpoint on the current line. |
| `:debug-continue` | Continue the program being debugged. |
| `:debug-pause` | Pause the program being debugged. |
| `:debug-step-in` | Step into the function called on the current line. |
| `:debug-step-out` | Step out of the current function. |
| `:debug-step-over` | Step to the next line. |
| `:debug-variables` | List the variables of the current stack frame. |
| `:debug-terminate` | End the debugging session. |
| `:debug-edit-condition` | Edit the condition of the breakpoint on the current line. |
| `:debug-edit-log` | Edit the log message of the breakpoint on the current line. |
| `:debug-switch-thread` | Switch to another thread of the program being debugged. |
| `:debug-switch-frame` | Switch to another stack frame. |
| `:debug-enable-exceptions` | Enable the exception breakpoints. |
| `:debug-disable-exceptions` | Disable the exception breakpoints. |
| `:syntax-expand` | Select the syntax node around the cursor or the Visual area, in Visual mode. |
| `:syntax-shrink` | Select the syntax node selected before `:syntax-expand`, or else the first child node, in Visual mode. |
| `:syntax-next-sibling` | Select the next sibling of the syntax node, in Visual mode. |
| `:syntax-previous-sibling` | Select the previous sibling of the syntax node, in Visual mode. |
| `:syntax-parent-end` | Go to the end of the syntax node around the cursor. |
| `:syntax-parent-start` | Go to the start of the syntax node around the cursor. |
| `:match-brackets` | Go to the matching bracket of the syntax tree. A bracket in a string or a comment matches none; from inside a pair the cursor goes to the bracket that closes it. `%` matches by the text. |
| `:goto-next-function` | Go to the start of the next function. A count goes that many functions on. In Visual mode the area takes the function in: it reaches to its last character, or, going back, gives up the function it took last. |
| `:goto-previous-function` | Go to the start of the previous function. A count goes that many functions back. |
| `:goto-next-class` | Go to the start of the next class or type definition. A count goes that many on. |
| `:goto-previous-class` | Go to the start of the previous class or type definition. A count goes that many back. |
| `:goto-next-argument` | Go to the start of the next argument or parameter. A count goes that many on. |
| `:goto-previous-argument` | Go to the start of the previous argument or parameter. A count goes that many back. |
| `:goto-next-comment` | Go to the start of the next comment. A count goes that many comments on. |
| `:goto-previous-comment` | Go to the start of the previous comment. A count goes that many comments back. |
| `:goto-next-test` | Go to the start of the next test. A count goes that many tests on. |
| `:goto-previous-test` | Go to the start of the previous test. A count goes that many tests back. |
| `:goto-next-entry` | Go to the start of the next entry of a data structure. An entry is a member of an object or an element of an array. A count goes that many entries on. |
| `:goto-previous-entry` | Go to the start of the previous entry of a data structure. A count goes that many entries back. |
| `:goto-next-xml-element` | Go to the start of the next (X)HTML element. A count goes that many elements on. |
| `:goto-previous-xml-element` | Go to the start of the previous (X)HTML element. A count goes that many elements back. |
| `:goto-next-change` | Go to the first line of the next change against the last commit. A count goes that many changes on. In Visual mode the area reaches to the last line of the change. |
| `:goto-previous-change` | Go to the first line of the previous change against the last commit. A count goes that many changes back. |
| `:goto-first-change` | Go to the first line of the first change against the last commit. |
| `:goto-last-change` | Go to the first line of the last change against the last commit. |
| `:goto-last-modified-file` | Go to the buffer that was changed last. That is the one changed before the window showed another. |
| `:goto-next-sub-word-start` | Go to the start of the next sub-word. That is a part of a word that begins with a capital after a small letter (`fooBar`) or after an underscore. A count goes that many sub-words on. In Visual mode the area reaches there. |
| `:goto-previous-sub-word-start` | Go to the start of the sub-word the cursor is in, or of the one before it. A count goes that many sub-words back. |
| `:goto-next-sub-word-end` | Go to the last character of this sub-word, or of the next one. A count goes that many sub-words on. |
| `:goto-previous-sub-word-end` | Go to the last character of the sub-word before the cursor. A count goes that many sub-words back. |
| `:find-next-char` | Wait for a character and go to the next one, on whichever line it is. `<CR>` is the end of a line. A count goes to that many of them on. `f` stays in its line. |
| `:find-previous-char` | Wait for a character and go back to it, on whichever line it is. A count goes that many of them back. `F` stays in its line. |
| `:till-next-char` | Wait for a character and go to just before the next one, on any line. `t` stays in its line. |
| `:till-previous-char` | Wait for a character and go back to just after it, on any line. `T` stays in its line. |
| `:repeat-find-char` | Do the last find of a character across lines again. That is `:find-next-char` and its like. `;` repeats `f`, `F`, `t` and `T` only. |
| `:repeat-find-char-reverse` | Do the last find of a character across lines again in the other direction. |
| `:repeat-last-motion` | Do the last motion of the Leader menu again. That is one to a sub-word, to a character across lines, to a function, class, argument, comment, test, entry, element or change, to the matching bracket, or in the syntax tree. A count goes that many on. |
| `:search-word-bounded` | Make the last search pattern match whole words only, by `\<` and `\>` around it. `n` and `N` go on with it. |
| `:increment` | Count on the date or the time the cursor is in. A date goes on by days and a time by minutes, as many as the count. Where there is none it is `CTRL-A`. In Visual mode what is selected is counted on: a date, a time or a number. |
| `:decrement` | Count back the date or the time the cursor is in, by the count. Where there is none it is `CTRL-X`. In Visual mode what is selected is counted back. |
| `:ranges` | Inspect and edit ranges in the document or Visual area. Use m to match, s to split, k/d to keep/remove, f to refine (save there keeps the targets for `:saved-ranges`). Edit with r (replace/delete), i/a (insert before/after) or o (named operation; surround puts a pair around each target; format asks the language server to format each target; join makes one line of the lines of each target, and join select goes on with the spaces it put in as the targets; comment, comment line and comment block toggle comments with the tokens of the language). Use t to transfer: main REG, join REG [separator], store [+ or *], or before/after/replace REG, fragments, indices (the number of each target) or targets (their own text again). Use x for per-target shell: pipe/send/before/after/keep COMMAND. Enter confirms; Escape cancels. |
| `:reference-ranges` | Inspect and edit the references to the symbol under the cursor. Those in this document become the ranges of `:ranges`. The language server is asked for its document highlights, or else for its references. Places in other files are left to `:goto-reference` and `grr`. |
| `:saved-ranges` | Inspect and edit a target set that a range session saved. Its targets become the ranges of `:ranges`: their order, their directions and the primary one are those saved. In a session `f`, `save` and Enter saves its targets; `saved` there takes them instead of the present ones. The newest set of this document is taken, or with a count before the key, or a number after `saved`, that many back. Text that changed since has no saved targets and neither has another document: both are refused. Jumps (`CTRL-O`, `CTRL-I`) move the cursor only and know nothing of these. |
| `:jump-label` | Jump to a word by its label. Every word in the window gets a label of two characters, and typing one goes to its word. |
| `:surround-add` | Surround the Visual area with a pair. The character typed next names the pair, as after `ys`. |
| `:window-next` | Go to the next window, as `CTRL-W w`. |
| `:window-left` | Go to the window on the left, as `CTRL-W h`. |
| `:window-down` | Go to the window below, as `CTRL-W j`. |
| `:window-up` | Go to the window above, as `CTRL-W k`. |
| `:window-right` | Go to the window on the right, as `CTRL-W l`. |
| `:window-move-left` | Move the window to the far left, as `CTRL-W H`. |
| `:window-move-down` | Move the window to the very bottom, as `CTRL-W J`. |
| `:window-move-up` | Move the window to the very top, as `CTRL-W K`. |
| `:window-move-right` | Move the window to the far right, as `CTRL-W L`. |
| `:window-swap-left` | Exchange the window with the one on its left. Each takes the place and the size of the other. |
| `:window-swap-down` | Exchange the window with the one below it. Each takes the place and the size of the other. |
| `:window-swap-up` | Exchange the window with the one above it. Each takes the place and the size of the other. |
| `:window-swap-right` | Exchange the window with the one on its right. Each takes the place and the size of the other. |
| `:window-transpose` | Turn the windows beside this one. Windows side by side are put one above the other, and the reverse. |
| `:align-view-middle` | Scroll the window sideways until the cursor is in its middle column. With `wrap` on nothing is scrolled. |
| `:tag`, `:ta` | Jump to a language-server definition. |
| `:tselect`, `:ts` | Select a language-server definition. |
| `:tjump`, `:tj` | Jump to a definition or choose among matches. |
| `:tags` | List the current window's tag stack. |
| `:pop`, `:po` | Return to an earlier tag origin. |
| `:diagnostics` | Put the diagnostics of the workspace in the quickfix list `Diagnostics`, and open the quickfix window if there are any: `:diagnostics [severity ...]`. With severities (`error`, `warning`, `info`, `hint`) only the diagnostics of those are put there. The list is made anew in its place among the quickfix lists. `]q` and `[q` go through the entries. |
| `:tab` | Run a command, opening any new window in a new tab page. |
| `:tabs` | List the tab pages and their windows. |
| `:tabnew` | Open a new tab page with an empty buffer or a file. |
| `:tabedit`, `:tabe` | Edit a file in a new tab page. |
| `:tabclose`, `:tabc` | Close a tab page. |
| `:tabonly`, `:tabo` | Close the other tab pages. |
| `:tabnext`, `:tabn` | Go to the next or numbered tab page. |
| `:tabNext`, `:tabN` | Go back one or more tab pages. |
| `:tabprevious`, `:tabp` | Go back one or more tab pages. |
| `:tabfirst`, `:tabfir` | Go to the first tab page. |
| `:tabrewind`, `:tabr` | Go to the first tab page. |
| `:tablast`, `:tabl` | Go to the last tab page. |
| `:tabmove`, `:tabm` | Move the current tab page. |
| `:tabdo`, `:tabd` | Run a command in the current window of each addressed tab page. |
| `:>` | Shift the lines of the range one `shiftwidth` to the right. `:>>` shifts twice, and so on; `:> {count}` shifts {count} lines from the last line of the range. |
| `:<` | Shift the lines of the range one `shiftwidth` to the left. `:<<` shifts twice, and so on; `:< {count}` shifts {count} lines from the last line of the range. |
| `:delete`, `:d` | Delete the lines of the range into a register: `:[range]d [x] [count]`. With {count}, delete {count} lines from the last line of the range. |
| `:yank`, `:y` | Yank the lines of the range into a register: `:[range]y [x] [count]`. With {count}, yank {count} lines from the last line of the range. |
| `:put`, `:pu` | Put the text of a register as lines below the line: `:[line]pu [x]`. `:0put` puts above the first line. |
| `:put!` | Put the text of a register as lines above the line. |
| `:m`, `:move` | Move the lines of the range below the line of the address: `:[range]m {address}`. `:m 0` moves them above the first line. |
| `:t`, `:copy`, `:co` | Copy the lines of the range below the line of the address (`:copy`): `:[range]t {address}`. `:t 0` copies them above the first line. |
| `:join`, `:j` | Join the lines of the range as `J` does: `:[range]j [count]`. One line is joined with the next; with {count}, {count} lines from the last line of the range are joined. |
| `:join!` | Join the lines of the range as `gJ` does: no blanks are put in or taken away. |
| `:sort`, `:sor` | Sort the lines of the range, or of the buffer: `:[range]sort [b][f][i][n][o][r][u][x] [/{pattern}/]`. `n`, `x`, `o`, `b` and `f` sort by the first decimal, hexadecimal, octal, binary or floating point number of a line, `i` ignores case, `u` keeps one of equal lines. With a pattern the lines are sorted by what follows its match, with `r` by the match. |
| `:sort!` | Sort the lines of the range, or of the buffer, in reverse order. |
| `:normal`, `:norm` | Read {keys} as if they were typed in Normal mode: `:[range]norm[al] {keys}`. With a range they are typed once at the start of each of its lines. A command the keys do not finish is given up. |
| `:normal!` | As `:normal`, without mappings. |
| `:!` | Run a shell command: `:!{cmd}`; with a range, filter the lines of the range through it: `:{range}!{filter}`. A `!` in the command is the shell command run last, and `%` the name of the file. |
| `:read`, `:r` | Put the lines of a file below the line: `:[line]read {file}`; `:[line]read !{cmd}` puts there what a shell command writes. `:0read` puts them above the first line. |
| `:retab`, `:ret` | Recalculate tab spacing and set `tabstop` to the new value: `:[range]retab [new_tabstop]`. With `expandtab` they become spaces. |
| `:retab!` | As `:retab`, for the runs of spaces as well. |
| `:fold`, `:fo` | Make a closed fold of the lines of the range: `:{range}fold`. |
| `:foldopen`, `:foldo` | Open one level of the folds at the lines of the range: `:{range}foldopen`. |
| `:foldopen!` | As `:foldopen`, for every fold at the lines of the range. |
| `:foldclose`, `:foldc` | Close one level of the folds at the lines of the range: `:{range}foldclose`. |
| `:foldclose!` | As `:foldclose`, for every fold at the lines of the range. |
| `:folddoopen`, `:foldd` | Run an Ex command at every line of the range (the buffer, if none is given) that is not in a closed fold: `:[range]folddoopen {cmd}`. |
| `:folddoclosed`, `:folddoc` | Run an Ex command at every line of the range (the buffer, if none is given) that is in a closed fold: `:[range]folddoclosed {cmd}`. |
| `:global`, `:g` | Run an Ex command on each matching line in the range or buffer: `:[range]g/{pattern}/[cmd]`, with any delimiter. The lines are marked first; the command then runs at each of them that is still there, and all it changes is one undo step. Without a command the lines are shown. `:normal` types keys at each line. |
| `:global!` | As `:global`, at the lines in which no match begins. |
| `:vglobal`, `:v` | As `:global!`: `:[range]v/{pattern}/[cmd]`. |
| `:substitute`, `:s` | Replace a pattern match on each line of the range: `:[range]s/{pattern}/{string}/[flags] [count]`, with any delimiter. The flags are `g` (every match of a line), `i` and `I` (ignore case or do not), `n` (count the matches), `e` (no match is no error), `&` (the flags of the last substitute), `r`, `p`, `#`, `l` and `c`. In {string}, `&` and `\0` are the match, `\1` to `\9` its groups, `\u \U \l \L \e \E` change case, `\r` breaks the line, and `~` is the last substitute string. Without arguments, `:s [flags] [count]` repeats the last substitute. |
| `:&` | Repeat the last substitute with its pattern and string, without its flags: `:[range]&[flags] [count]`. |
| `:&&` | Repeat the last substitute with its flags. The key `&` does this. |
| `:~` | Repeat the last substitute with its string and the last search pattern. |
| `:=` | Say the number of the last line of the range, or of the buffer. |
| `:nohlsearch`, `:noh` | Hide search highlights until the next search. |
| `:exit`, `:x`, `:xit`, `:exi` | Write the buffer if it has changes, then close the window (`ZZ`): `:[range]x [file]`. The last window quits the editor. |
| `:exit!`, `:x!`, `:xit!` | As `:exit`, writing a `readonly` buffer too. |
| `:help`, `:h` | Open the help index or jump to a topic with `:help {topic}`. Examples: `:help dw`, `:help i_CTRL-R`, `:help 'scrolloff'`, `:help :s`. |
| `:helpclose`, `:helpc` | Close the help window, if there is one. |
| `:quit`, `:q` | Close the current window. Closing the last window quits the editor unless a buffer has unsaved changes (`E37` for this buffer, `E162` for another). |
| `:quit!`, `:q!` | Close the current window and discard changes to its buffer (`ZQ`). The editor does not quit while another buffer has changes. |
| `:open`, `:o` | Open a file from disk into the current view. |
| `:buffer-close`, `:bc`, `:bclose` | Close the current buffer. |
| `:buffer-close!`, `:bc!`, `:bclose!` | Close the current buffer forcefully, ignoring unsaved changes. |
| `:buffer-close-others`, `:bco`, `:bcloseother` | Close all buffers but the currently focused one. |
| `:buffer-close-others!`, `:bco!`, `:bcloseother!` | Force close all buffers but the currently focused one. |
| `:buffer-close-all`, `:bca`, `:bcloseall` | Close all buffers without quitting. |
| `:buffer-close-all!`, `:bca!`, `:bcloseall!` | Force close all buffers ignoring unsaved changes without quitting. |
| `:buffer-next` | Goto next buffer. |
| `:buffer-previous` | Goto previous buffer. |
| `:buffer`, `:b` | Switch buffers in the current window: `:b {N}` or `:{N}b` by its number, `:b {name}` by its name or a part of it that only one name has, `:b #` the alternate file. With the option `hidden` off the changes of the current buffer are `E37`, unless `autowrite` writes them or `!` hides the buffer. |
| `:sbuffer`, `:sb` | Open a buffer in a split window: `:sb {N}`, `:sb {name}`. After `:vertical` the windows are side by side. |
| `:bnext`, `:bn` | Go to the next buffer: `:{N}bn` and `:bn {N}` go N buffers on, around the end of the list. The key `]b` does this. |
| `:sbnext`, `:sbn` | Open the next buffer in a split window. |
| `:bNext`, `:bN` | Go to the previous buffer. |
| `:sbNext`, `:sbN` | Open the previous buffer in a split window. |
| `:bprevious`, `:bp` | Go to the previous buffer: `:{N}bp` and `:bp {N}` go N buffers back, around the start of the list. The key `[b` does this. |
| `:sbprevious`, `:sbp` | Open the previous buffer in a split window. |
| `:bfirst`, `:bf` | Go to the first buffer. |
| `:sbfirst`, `:sbf` | Open the first buffer in a split window. |
| `:brewind`, `:br` | Go to the first buffer. The key `[B` does this. |
| `:sbrewind`, `:sbr` | Open the first buffer in a split window. |
| `:blast`, `:bl` | Go to the last buffer. The key `]B` does this. |
| `:sblast`, `:sbl` | Open the last buffer in a split window. |
| `:bdelete`, `:bd` | Delete buffers from the buffer list: the current one, `:bd {N} ...` or `:{N},{M}bd` by number, `:bd {name}` by name. The windows that show a deleted buffer close. Changes are `E89`, and `:bd!` gives them up. A deleted buffer is forgotten, as after `:bwipeout`. |
| `:bwipeout`, `:bw` | Delete buffers and forget them. |
| `:buffers` | List the buffers: number, `%` for the current buffer and `#` for the alternate one, `a` if a window shows the buffer and `h` if none does, `=` for `readonly`, `+` for changes, the name and the line of the cursor. |
| `:files` | List the buffers, as `:buffers`. |
| `:ls` | List the buffers, as `:buffers`. |
| `:args`, `:ar` | Print the argument list with the current file in brackets; `:args {files}` makes the files the argument list and edits the first one. |
| `:next`, `:n` | Edit the next file of the argument list: `:{N}next` goes N files on, `:next {files}` is `:args {files}`. With the option `hidden` off the changes of the current buffer are `E37`, and `:next!` gives them up. The key `]a` does this. |
| `:Next`, `:N` | Edit the previous file of the argument list. |
| `:previous`, `:prev` | Edit the previous file of the argument list: `:{N}prev` and `:prev {N}` go N files back. The key `[a` does this. |
| `:first`, `:fir` | Edit the first file of the argument list. |
| `:rewind`, `:rew` | Edit the first file of the argument list. The key `[A` does this. |
| `:last`, `:la` | Edit the last file of the argument list. The key `]A` does this. |
| `:vimgrep`, `:vim` | Search files for a pattern and put the matches in the quickfix list: `:vim[grep][!] /{pattern}/[g][j] {file} ...`. One entry is made for each line with a match, and with the flag `g` one for each match. The first match is gone to unless the flag `j` is given. A file is a name, `%` for the file of the buffer, `#` for the alternate file, or a pattern with `*`, `?`, `[...]` and `**`. A file that is in a buffer is searched as the buffer has it. No match is `E480`. |
| `:vimgrepadd`, `:vimgrepa` | As `:vimgrep`, adding the matches to the current quickfix list. |
| `:grep`, `:gr` | Search files with the searcher built into vilix and make the quickfix list of the matches: `:gr[ep][!] [-i] [-w] [-F] {pattern} [{file or directory} ...]`. The pattern is a regular expression as the global search takes one; `-i` ignores case, `-w` matches whole words, `-F` takes the pattern as plain text. A directory is searched with all below it that the global search would search, and without a file the current directory is. The first match is gone to unless a `!` is given. |
| `:grepadd`, `:grepa` | As `:grep`, adding the matches to the current quickfix list. |
| `:copen`, `:cope` | Open the quickfix window at the bottom with `:copen [height]`. Entries appear as `file\|line col\| text`. It is 10 lines high unless a height is given. `<CR>` in it goes to the entry under the cursor; its text cannot be changed. |
| `:cclose`, `:ccl` | Close the quickfix window. |
| `:cwindow`, `:cw` | Open the quickfix window when the quickfix list has entries and close it when it has none: `:cwindow [height]`. |
| `:cc` | Jump to quickfix entry N or revisit the current entry: `:cc[!] [N]`. An empty list is `E42`. |
| `:cnext`, `:cn` | Go to the next entry of the quickfix list: `:[count]cnext[!]`. After the last entry it is `E553`. The key `]q` does this. |
| `:cprevious`, `:cp` | Go to the previous entry of the quickfix list: `:[count]cprevious[!]`. Before the first entry it is `E553`. The key `[q` does this. |
| `:cNext`, `:cN` | Go to the previous entry of the quickfix list, as `:cprevious`. |
| `:cfirst`, `:cfir` | Go to the first entry of the quickfix list, or to entry N: `:cfirst[!] [N]`. |
| `:crewind`, `:cr` | Go to the first entry of the quickfix list, or to entry N, as `:cfirst`. The key `[Q` does this. |
| `:clast`, `:cla` | Go to the last entry of the quickfix list, or to entry N: `:clast[!] [N]`. The key `]Q` does this. |
| `:cnfile`, `:cnf` | Go to the first entry of the quickfix list that is in the next file: `:[count]cnfile[!]`. In the last file it is `E553`. The key `] CTRL-Q` does this. |
| `:cpfile`, `:cpf` | Go to the last entry of the quickfix list that is in the previous file: `:[count]cpfile[!]`. In the first file it is `E553`. The key `[ CTRL-Q` does this. |
| `:cNfile`, `:cNf` | Go to the last entry of the quickfix list that is in the previous file, as `:cpfile`. |
| `:colder`, `:col` | Go to an older quickfix list: `:colder [count]`. The ten lists made last are kept. At the oldest list it is `E380`. |
| `:cnewer`, `:cnew` | Go to a newer quickfix list: `:cnewer [count]`. At the newest list it is `E381`. |
| `:chistory`, `:chi` | List the quickfix lists that are kept, with `>` before the current one. |
| `:cdo` | Run an Ex command at each quickfix entry: `:[range]cdo[!] {cmd}`. Visit each entry with `:cc` before running the command. A range takes the entries of those numbers only. An entry that cannot be gone to ends it. |
| `:cfdo`, `:cfd` | Run an Ex command at the first entry of each file in the quickfix list: `:[range]cfdo[!] {cmd}`. A range takes the files of those numbers only. |
| `:lvimgrep`, `:lv` | Search files for a pattern and put the matches in the current window's location list. A window that is split off another gets a copy of its location lists. |
| `:lvimgrepadd`, `:lvimgrepa` | As `:lvimgrep`, adding the matches to the current location list, as `:vimgrepadd` does with the quickfix list. |
| `:lgrep`, `:lgr` | Search files with the searcher built into vilix and make a location list of the matches for the current window, as `:grep` does with the quickfix list. |
| `:lgrepadd`, `:lgrepa` | As `:lgrep`, adding the matches to the current location list, as `:grepadd` does with the quickfix list. |
| `:lopen`, `:lop` | Open the window that shows the location list of the current window, below it, as `:copen` does with the quickfix list. |
| `:lclose`, `:lcl` | Close the window that shows the location list of the current window, as `:cclose` does with the quickfix list. |
| `:lwindow`, `:lw` | Open the window of the location list of the current window when the list has entries and close it when it has none, as `:cwindow` does with the quickfix list. |
| `:ll` | Go to an entry of the location list of the current window, as `:cc` does with the quickfix list. |
| `:lnext`, `:lne` | Go to the next entry of the location list of the current window. The key `]l` does this, as `:cnext` does with the quickfix list. |
| `:lprevious`, `:lp` | Go to the previous entry of the location list of the current window. The key `[l` does this, as `:cprevious` does with the quickfix list. |
| `:lNext`, `:lN` | Go to the previous entry of the location list of the current window, as `:cNext` does with the quickfix list. |
| `:lfirst`, `:lfir` | Go to the first entry of the location list of the current window, as `:cfirst` does with the quickfix list. |
| `:lrewind`, `:lr` | Go to the first entry of the location list of the current window. The key `[L` does this, as `:crewind` does with the quickfix list. |
| `:llast`, `:lla` | Go to the last entry of the location list of the current window. The key `]L` does this, as `:clast` does with the quickfix list. |
| `:lnfile`, `:lnf` | Go to the first entry of the location list that is in the next file. The key `] CTRL-L` does this, as `:cnfile` does with the quickfix list. |
| `:lpfile`, `:lpf` | Go to the last entry of the location list that is in the previous file. The key `[ CTRL-L` does this, as `:cpfile` does with the quickfix list. |
| `:lNfile`, `:lNf` | Go to the last entry of the location list that is in the previous file, as `:cNfile` does with the quickfix list. |
| `:lolder`, `:lol` | Go to the location list of the current window that was made before the current one, as `:colder` does with the quickfix list. |
| `:lnewer`, `:lnew` | Go to the location list of the current window that was made after the current one, as `:cnewer` does with the quickfix list. |
| `:lhistory`, `:lhi` | List the location lists of the current window that are kept, as `:chistory` does with the quickfix list. |
| `:ldo`, `:ld` | Run an Ex command at every entry of the location list of the current window, as `:cdo` does with the quickfix list. |
| `:lfdo` | Run an Ex command in every file of the location list of the current window, as `:cfdo` does with the quickfix list. |
| `:write`, `:w` | Write the buffer to disk: `:[range]w [file]`. A range writes only those lines. A different filename writes a copy unless the buffer is unnamed. Use `:w >> [file]` to append or `:w ++p {file}` to create missing directories. Errors: `E13` (file exists), `E45` (read-only), `E140` (partial write to the current file). |
| `:saveas`, `:sav` | Save the buffer under a new name and use it for future writes: `:saveas {file}`. `:saveas ++p {file}` first makes the directories of the file that are not there. |
| `:saveas!`, `:sav!` | As `:saveas`, over a file that exists. |
| `:edit`, `:e` | Edit a file in the current window: `:e {file}`, `:e #` for the alternate file, `:e #{N}` for buffer N. Without a file the buffer is read from its file again. Changes that would be lost are `E37`. |
| `:edit!`, `:e!` | As `:edit`, giving up the changes of the current buffer. |
| `:write!`, `:w!` | As `:write`, over a file that exists, for a `readonly` buffer, and for a part of the buffer to its own file. |
| `:write-buffer-close`, `:wbc` | Write changes to disk and closes the buffer. Accepts an optional path (:write-buffer-close some/path.txt) |
| `:write-buffer-close!`, `:wbc!` | Force write changes to disk creating necessary subdirectories and closes the buffer. Accepts an optional path (:write-buffer-close! some/path.txt) |
| `:enew`, `:ene` | Edit a new, empty buffer in the current window. |
| `:enew!`, `:ene!` | As `:enew`, giving up the changes of the current buffer. |
| `:split`, `:sp` | Split the current window in two, one above the other. With a file name, edit that file in the new window. `:{N}split` makes the new window N lines high. |
| `:new` | Split the current window and edit a new, empty buffer in the new window. `:{N}new` makes the new window N lines high. |
| `:vnew`, `:vne` | Like `:new`, but split the window into two side by side. `:{N}vnew` makes the new window N columns wide. |
| `:only`, `:on` | Close all windows but the current one. With the option `hidden` off, a window that holds the only view of a changed buffer stays. `:{N}only` keeps window N. |
| `:only!`, `:on!` | Close all windows but the current one, hiding changed buffers. |
| `:close`, `:clo` | Close the current window, unless it is the last one. With the option `hidden` off, a window that holds the only view of a changed buffer stays. `:{N}close` closes window N. |
| `:close!`, `:clo!` | Close the current window, unless it is the last one, hiding a changed buffer. |
| `:hide`, `:hid` | Close the current window, unless it is the last one, and keep its buffer hidden. `:{N}hide` closes window N. |
| `:resize`, `:res` | Set the height of the current window: `:resize N` to N lines, `:resize +N` and `:resize -N` by N lines, `:resize` to the largest height possible. After `:vertical` it sets the width. |
| `:vertical`, `:vert` | Run a window command for windows side by side: `:vertical split`, `:vertical new`, `:vertical resize N`. |
| `:format`, `:fmt` | Format the file using an external formatter or language server. |
| `:indent-style` | Set the indentation style for editing. ('t' for tabs or 1-16 for number of spaces.) |
| `:line-ending` | Set the document's default line ending. Options: crlf, lf. |
| `:undo`, `:u`, `:un`, `:und` | Undo one change, or go to the text state after change {N} (`:undo 0`: the text before the first change). |
| `:undo!`, `:u!`, `:un!`, `:und!` | As `:undo`, and forget the changes undone. |
| `:redo`, `:red` | Redo one change that was undone. |
| `:earlier`, `:ea`, `:ear`, `:earl`, `:earli`, `:earlie` | Go to an earlier text state: {N} states, {N}s, {N}m, {N}h or {N}d back in time, or {N}f file writes back. |
| `:later`, `:lat`, `:late` | Go to a later text state: {N} states, {N}s, {N}m, {N}h or {N}d on in time, or {N}f file writes on. |
| `:write-quit`, `:wq` | Write the buffer and close the window: `:[range]wq [file]`. |
| `:write-quit!`, `:wq!` | As `:wq`, writing a `readonly` buffer too. |
| `:write-all`, `:wa`, `:wall` | Write every buffer that has changes. A buffer with no file is `E141`. |
| `:write-all!`, `:wa!`, `:wall!` | As `:wall`, writing `readonly` buffers too. |
| `:write-quit-all`, `:wqa`, `:xa`, `:wqall`, `:xall` | Write every buffer that has changes and quit. |
| `:write-quit-all!`, `:wqa!`, `:xa!` | As `:wqall`, writing `readonly` buffers too. |
| `:quit-all`, `:qa`, `:qall`, `:quitall`, `:quita` | Quit unless a buffer has unsaved changes. |
| `:quit-all!`, `:qa!` | Quit and discard all unsaved changes. |
| `:cquit`, `:cq` | Quit with exit code (default 1). Accepts an optional integer exit code (:cq 2). |
| `:cquit!`, `:cq!` | Force quit with exit code (default 1) ignoring unsaved changes. Accepts an optional integer exit code (:cq! 2). |
| `:theme` | Change the editor theme (show current theme if no name specified). |
| `:yank-join` | Yank joined selections. A separator can be provided as first argument. Default value is newline. |
| `:clipboard-yank` | Yank the Visual area, or else the current line, into the system clipboard: the register `+`. |
| `:clipboard-yank-join` | Yank joined selections into system clipboard. A separator can be provided as first argument. Default value is newline. |
| `:primary-clipboard-yank` | Yank main selection into system primary clipboard. |
| `:primary-clipboard-yank-join` | Yank joined selections into system primary clipboard. A separator can be provided as first argument. Default value is newline. |
| `:clipboard-paste-after` | Put the system clipboard after the cursor, as `"+p`. |
| `:clipboard-paste-before` | Put the system clipboard before the cursor, as `"+P`. |
| `:clipboard-paste-replace` | Replace the Visual area with the system clipboard. |
| `:primary-clipboard-paste-after` | Paste primary clipboard after selections. |
| `:primary-clipboard-paste-before` | Paste primary clipboard before selections. |
| `:primary-clipboard-paste-replace` | Replace selections with content of system primary clipboard. |
| `:show-clipboard-provider` | Show clipboard provider name in status bar. |
| `:change-current-directory`, `:cd` | Change the current directory: `:cd {directory}`, `:cd` for the home directory, `:cd -` for the directory before. |
| `:change-current-directory!`, `:cd!` | As `:cd`. |
| `:show-directory-stack` | Show the directory stack as a \<space> delimited string. |
| `:push-directory`, `:pushd` | Save and then change the current directory. |
| `:pop-directory`, `:popd` | Remove the top entry from the directory stack, and cd to the new top directory.. |
| `:show-directory`, `:pwd` | Print the current directory. |
| `:encoding` | Set encoding. Based on `https://encoding.spec.whatwg.org`. |
| `:character-info`, `:char` | Get info about the character under the primary cursor. |
| `:reload`, `:rl` | Discard changes and reload from the source file. |
| `:reload-all`, `:rla` | Discard changes and reload all documents from the source files. |
| `:update`, `:up` | Write the buffer if it has changes. |
| `:update!`, `:up!` | As `:update`, as `:write!` writes. |
| `:lsp-workspace-command` | Open workspace command picker |
| `:lsp-restart` | Restarts the given language servers, or all language servers that are used by the current file if no arguments are supplied |
| `:lsp-stop` | Stops the given language servers, or all language servers that are used by the current file if no arguments are supplied |
| `:tree-sitter-scopes` | Display tree sitter scopes, primarily for theming and development. |
| `:tree-sitter-highlight-name` | Display name of tree-sitter highlight scope under the cursor. |
| `:tree-sitter-layers` | Display language names of tree-sitter injection layers under the cursor. |
| `:debug-start`, `:dbg` | Start a debug session from a given template with given parameters. |
| `:debug-remote`, `:dbg-tcp` | Connect to a debug adapter by TCP address and start a debugging session from a given template with given parameters. |
| `:debug-eval` | Evaluate expression in current debug context. |
| `:vsplit`, `:vs` | Open the file in a vertical split. |
| `:vsplit-new` | Open a scratch buffer in a vertical split. |
| `:hsplit`, `:hs` | Open the file in a horizontal split. |
| `:hsplit-new`, `:hnew` | Open a scratch buffer in a horizontal split. |
| `:goto`, `:g` | Goto line number. |
| `:set-language`, `:lang` | Set the language of current buffer (show current language if no value specified). |
| `:set`, `:se` | Set or query editor options: `:set number`, `:set nonumber`, `:set number!`, `:set tabstop?`, `:set tabstop&`, `:set tabstop=4 shiftwidth=4`, `:set formatoptions+=r`. With no argument, show the options that differ from their default. |
| `:setfiletype`, `:setf` | Set the buffer language (`filetype`): `:setfiletype rust`. |
| `:map` | Map the key sequence {lhs} to {rhs} in Normal, Visual and Operator-pending mode: `:map {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:nmap`, `:nm` | Map the key sequence {lhs} to {rhs} in Normal mode: `:nmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:vmap`, `:vm` | Map the key sequence {lhs} to {rhs} in Visual mode: `:vmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:xmap`, `:xm` | Map the key sequence {lhs} to {rhs} in Visual mode: `:xmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:omap`, `:om` | Map the key sequence {lhs} to {rhs} in Operator-pending mode: `:omap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:imap`, `:im` | Map the key sequence {lhs} to {rhs} in Insert mode: `:imap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:cmap`, `:cm` | Map the key sequence {lhs} to {rhs} in Command-line mode: `:cmap {lhs} {rhs}`. The keys of {rhs} are mapped again. With {lhs} only, or no argument, list the mappings. |
| `:map!` | Like `:map`, for Insert and Command-line mode. |
| `:noremap`, `:no` | Like `:map`, but the keys of {rhs} are not mapped again. |
| `:nnoremap`, `:nn` | Like `:nmap`, but the keys of {rhs} are not mapped again. |
| `:vnoremap`, `:vn` | Like `:vmap`, but the keys of {rhs} are not mapped again. |
| `:xnoremap`, `:xn` | Like `:xmap`, but the keys of {rhs} are not mapped again. |
| `:onoremap`, `:ono` | Like `:omap`, but the keys of {rhs} are not mapped again. |
| `:inoremap`, `:ino` | Like `:imap`, but the keys of {rhs} are not mapped again. |
| `:cnoremap`, `:cno` | Like `:cmap`, but the keys of {rhs} are not mapped again. |
| `:noremap!`, `:no!` | Like `:map!`, but the keys of {rhs} are not mapped again. |
| `:unmap`, `:unm` | Remove the mapping of {lhs} in Normal, Visual and Operator-pending mode. |
| `:nunmap`, `:nun` | Remove the mapping of {lhs} in Normal mode. |
| `:vunmap`, `:vu` | Remove the mapping of {lhs} in Visual mode. |
| `:xunmap`, `:xu` | Remove the mapping of {lhs} in Visual mode. |
| `:ounmap`, `:ou` | Remove the mapping of {lhs} in Operator-pending mode. |
| `:iunmap`, `:iu` | Remove the mapping of {lhs} in Insert mode. |
| `:cunmap`, `:cu` | Remove the mapping of {lhs} in Command-line mode. |
| `:unmap!`, `:unm!` | Remove the mapping of {lhs} in Insert and Command-line mode. |
| `:mapclear`, `:mapc` | Remove all mappings of Normal, Visual and Operator-pending mode. |
| `:nmapclear`, `:nmapc` | Remove all mappings of Normal mode. |
| `:vmapclear`, `:vmapc` | Remove all mappings of Visual mode. |
| `:xmapclear`, `:xmapc` | Remove all mappings of Visual mode. |
| `:omapclear`, `:omapc` | Remove all mappings of Operator-pending mode. |
| `:imapclear`, `:imapc` | Remove all mappings of Insert mode. |
| `:cmapclear`, `:cmapc` | Remove all mappings of Command-line mode. |
| `:mapclear!`, `:mapc!` | Remove all mappings of Insert and Command-line mode. |
| `:abbreviate`, `:ab`, `:abbr`, `:abbrev` | Add an abbreviation for Insert and Command-line mode: `:abbreviate {lhs} {rhs}`. It expands when a character that is no keyword character is typed after {lhs}. With {lhs} only, or no argument, list the abbreviations. |
| `:iabbrev`, `:ia`, `:iab`, `:iabbr` | Add an abbreviation for Insert mode: `:iabbrev {lhs} {rhs}`. It expands when a character that is no keyword character is typed after {lhs}. With {lhs} only, or no argument, list the abbreviations. |
| `:cabbrev`, `:ca`, `:cab`, `:cabbr` | Add an abbreviation for Command-line mode: `:cabbrev {lhs} {rhs}`. It expands when a character that is no keyword character is typed after {lhs}. With {lhs} only, or no argument, list the abbreviations. |
| `:noreabbrev`, `:norea`, `:noreab` | Like `:abbreviate`, but the keys of {rhs} are not mapped. |
| `:inoreabbrev`, `:inorea`, `:inoreab` | Like `:iabbrev`, but the keys of {rhs} are not mapped. |
| `:cnoreabbrev`, `:cnorea`, `:cnoreab` | Like `:cabbrev`, but the keys of {rhs} are not mapped. |
| `:unabbreviate`, `:una`, `:unab` | Remove the abbreviation {lhs} of Insert and Command-line mode. |
| `:iunabbrev`, `:iuna`, `:iunab` | Remove the abbreviation {lhs} of Insert mode. |
| `:cunabbrev`, `:cuna`, `:cunab` | Remove the abbreviation {lhs} of Command-line mode. |
| `:abclear`, `:abc` | Remove all abbreviations of Insert and Command-line mode. |
| `:iabclear`, `:iabc` | Remove all abbreviations of Insert mode. |
| `:cabclear`, `:cabc` | Remove all abbreviations of Command-line mode. |
| `:history`, `:his`, `:hist`, `:histo`, `:histor` | List the lines that were entered on the command line: `:history [{name}] [{first}][, [{last}]]`. |
| `:digraphs`, `:dig`, `:digr`, `:digra`, `:digrap`, `:digraph` | List the digraphs, or define some: `:digraphs {char1}{char2} {number} ...`. |
| `:digraphs!`, `:dig!`, `:digr!`, `:digra!`, `:digrap!`, `:digraph!` | List the digraphs under headers that name each kind of character. |
| `:mark`, `:k`, `:ma` | Set a mark at the cursor. |
| `:marks` | List the marks that are set: all of them, or those named (`:marks aB`). |
| `:delmarks`, `:delm` | Delete the marks named: single marks and ranges (`:delmarks a b-d X`). |
| `:delmarks!`, `:delm!` | Delete all marks of the current buffer except `A`-`Z` and `0`-`9`. |
| `:jumps`, `:ju` | List the jumplist of the current window. |
| `:clearjumps`, `:cle` | Clear the jumplist of the current window. |
| `:changes` | List the changelist of the current buffer. |
| `:registers`, `:reg`, `:display`, `:di` | List the registers with their type and text: all that hold something, or those named (`:registers a b`). |
| `:setlocal`, `:setl` | Like `:set`, but set only the value of the current buffer or window. |
| `:setglobal`, `:setg` | Like `:set`, but set only the global value, which new buffers and windows start from. |
| `:set-option` | Set a config option at runtime. Use `:set` for options such as `number`.<br>For example to enable auto-pairs, use `:set-option auto-pairs true`. |
| `:toggle-option`, `:toggle` | Toggle a config option at runtime. Use `:set {option}!` for options such as `number`.<br>For example to toggle auto-pairs, use `:toggle auto-pairs`. |
| `:get-option`, `:get` | Get the current value of a config option. Use `:set {option}?` for options such as `number`. |
| `:reflow` | Hard-wrap the lines of the range, or the current line, to a given width. |
| `:tree-sitter-subtree`, `:ts-subtree` | Display the smallest tree-sitter subtree that spans the primary selection, primarily for debugging queries. |
| `:config-reload` | Refresh user config. |
| `:tutor` | Open a fresh, unnamed copy of the English Tutor in a new tab page. Edit it and leave with `:q!` without changing the installed lesson. From a shell, run `vx --tutor` for English or `vx --tutor-ko` for Korean. |
| `:config-open` | Open the user config.toml file. |
| `:config-open-workspace` | Open the workspace config.toml file. |
| `:log-open` | Open the vilix log file. |
| `:insert-output` | Run shell command, inserting output before each selection. |
| `:append-output` | Run shell command, appending output after each selection. |
| `:pipe`, `:\|` | Pipe each selection to the shell command. |
| `:pipe-to` | Pipe each selection to the shell command, ignoring output. |
| `:run-shell-command`, `:sh` | Run a shell command |
| `:reset-diff-change`, `:diffget`, `:diffg` | Reset the diff change at the cursor position: the lines of the last commit are put back. With a range, every change that has a line in the range: `:%reset-diff-change` resets them all. |
| `:clear-register` | Clear given register. If no argument is provided, clear all registers. |
| `:set-register` | Set contents of the given register. |
| `:copy-register` | Copy the text and the type of the first register into the second. An uppercase second name appends. |
| `:redraw` | Clear and re-render the whole UI |
| `:move`, `:mv` | Move the current buffer and its corresponding file to a different path |
| `:move!`, `:mv!` | Move the current buffer and its corresponding file to a different path creating necessary subdirectories |
| `:yank-diagnostic` | Yank diagnostic(s) under primary cursor to register, or clipboard by default |
| `:echo` | Prints the given arguments to the statusline. |
| `:noop` | Does nothing. |
| `:workspace-trust` | Allow language servers and local config for the current workspace. |
| `:workspace-untrust` | Revoke the current workspace's trust grant or exclusion. |
| `:workspace-exclude` | Mark the current workspace as never-prompt. Never prompts for trust again. |
