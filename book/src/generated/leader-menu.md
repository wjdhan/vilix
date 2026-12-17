| Keys | Modes | Ex command | Description |
| --- | --- | --- | --- |
| `<Leader>f` | Normal | `:file-picker` | Open the file picker in the workspace. |
| `<Leader>F` | Normal | `:file-picker-cwd` | Open the file picker in the current working directory. |
| `<Leader>e` | Normal | `:file-explorer` | Explore files in the workspace. The file explorer opens at the workspace root. |
| `<Leader>E` | Normal | `:file-explorer-buffer-directory` | Explore files beside the buffer. The file explorer opens in the directory of the current buffer. |
| `<Leader>b` | Normal | `:buffer-picker` | Open the buffer picker. |
| `<Leader>j` | Normal | `:jumplist-picker` | Open the picker of the jumplist. |
| `<Leader>s` | Normal | `:symbol-picker` | Pick a symbol of the buffer. The picker lists symbols from the language server or else the syntax tree. |
| `<Leader>S` | Normal | `:workspace-symbol-picker` | Pick a symbol of the workspace. The picker lists symbols from the language server or else the syntax tree. |
| `<Leader>d` | Normal | `:diagnostics-picker` | Pick a diagnostic of the buffer. The picker lists only diagnostics for the current buffer. |
| `<Leader>D` | Normal | `:workspace-diagnostics-picker` | Pick a workspace diagnostic. The picker lists diagnostics across the workspace with their file paths. |
| `<Leader>c` | Normal | `:changed-file-picker` | Open the picker of the files changed since the last commit. |
| `<Leader>m` | Normal, Visual | `:ranges` | Inspect and edit ranges in the document or Visual area. Use m to match, s to split, k/d to keep/remove, f to refine (save there keeps the targets for `:saved-ranges`). Edit with r (replace/delete), i/a (insert before/after) or o (named operation; surround puts a pair around each target; format asks the language server to format each target; join makes one line of the lines of each target, and join select goes on with the spaces it put in as the targets; comment, comment line and comment block toggle comments with the tokens of the language). Use t to transfer: main REG, join REG [separator], store [+ or *], or before/after/replace REG, fragments, indices (the number of each target) or targets (their own text again). Use x for per-target shell: pipe/send/before/after/keep COMMAND. Enter confirms; Escape cancels. |
| `<Leader>h` | Normal | `:reference-ranges` | Inspect and edit the references to the symbol under the cursor. Those in this document become the ranges of `:ranges`. The language server is asked for its document highlights, or else for its references. Places in other files are left to `:goto-reference` and `grr`. |
| `<Leader>M` | Normal | `:saved-ranges` | Inspect and edit a target set that a range session saved. Its targets become the ranges of `:ranges`: their order, their directions and the primary one are those saved. In a session `f`, `save` and Enter saves its targets; `saved` there takes them instead of the present ones. The newest set of this document is taken, or with a count before the key, or a number after `saved`, that many back. Text that changed since has no saved targets and neither has another document: both are refused. Jumps (`CTRL-O`, `CTRL-I`) move the cursor only and know nothing of these. |
| `<Leader>/` | Normal | `:global-search` | Search the files of the workspace for a pattern and open the picker of the matches. |
| `<Leader>?` | Normal | `:command-palette` | Open the picker of the Ex commands. |
| `<Leader>'` | Normal | `:last-picker` | Open the picker that was open last. |
| `<Leader>gd` | Normal | `:goto-definition` | Go to the definition of the symbol under the cursor. Several definitions are listed in a picker. |
| `<Leader>gD` | Normal | `:goto-declaration` | Go to the declaration of the symbol under the cursor. Several declarations are listed in a picker. |
| `<Leader>gy` | Normal | `:goto-type-definition` | Go to the definition of the type of the symbol under the cursor. Several are listed in a picker. |
| `<Leader>gi` | Normal | `:goto-implementation` | Go to the implementation of the symbol under the cursor. Several implementations are listed in a picker. |
| `<Leader>gr` | Normal | `:goto-reference` | Go to the reference to the symbol under the cursor. Several references are listed in a picker. |
| `<Leader>gm` | Normal | `:goto-last-modified-file` | Go to the buffer that was changed last. That is the one changed before the window showed another. |
| `<Leader>Gl` | Normal | `:debug-launch` | Launch the debug target. |
| `<Leader>Gr` | Normal | `:debug-restart` | Restart the debugging session. |
| `<Leader>Gb` | Normal | `:debug-toggle-breakpoint` | Toggle the breakpoint on the current line. |
| `<Leader>Gc` | Normal | `:debug-continue` | Continue the program being debugged. |
| `<Leader>Gh` | Normal | `:debug-pause` | Pause the program being debugged. |
| `<Leader>Gi` | Normal | `:debug-step-in` | Step into the function called on the current line. |
| `<Leader>Go` | Normal | `:debug-step-out` | Step out of the current function. |
| `<Leader>Gn` | Normal | `:debug-step-over` | Step to the next line. |
| `<Leader>Gv` | Normal | `:debug-variables` | List the variables of the current stack frame. |
| `<Leader>Gt` | Normal | `:debug-terminate` | End the debugging session. |
| `<Leader>GC` | Normal | `:debug-edit-condition` | Edit the condition of the breakpoint on the current line. |
| `<Leader>GL` | Normal | `:debug-edit-log` | Edit the log message of the breakpoint on the current line. |
| `<Leader>Gst` | Normal | `:debug-switch-thread` | Switch to another thread of the program being debugged. |
| `<Leader>Gsf` | Normal | `:debug-switch-frame` | Switch to another stack frame. |
| `<Leader>Ge` | Normal | `:debug-enable-exceptions` | Enable the exception breakpoints. |
| `<Leader>GE` | Normal | `:debug-disable-exceptions` | Disable the exception breakpoints. |
| `<Leader>to` | Normal, Visual | `:syntax-expand` | Select the syntax node around the cursor or the Visual area, in Visual mode. |
| `<Leader>ti` | Normal, Visual | `:syntax-shrink` | Select the syntax node selected before `:syntax-expand`, or else the first child node, in Visual mode. |
| `<Leader>tn` | Normal, Visual | `:syntax-next-sibling` | Select the next sibling of the syntax node, in Visual mode. |
| `<Leader>tp` | Normal, Visual | `:syntax-previous-sibling` | Select the previous sibling of the syntax node, in Visual mode. |
| `<Leader>te` | Normal, Visual | `:syntax-parent-end` | Go to the end of the syntax node around the cursor. |
| `<Leader>tb` | Normal, Visual | `:syntax-parent-start` | Go to the start of the syntax node around the cursor. |
| `<Leader>tm` | Normal, Visual | `:match-brackets` | Go to the matching bracket of the syntax tree. A bracket in a string or a comment matches none; from inside a pair the cursor goes to the bracket that closes it. `%` matches by the text. |
| `<Leader>]f` | Normal, Visual | `:goto-next-function` | Go to the start of the next function. A count goes that many functions on. In Visual mode the area takes the function in: it reaches to its last character, or, going back, gives up the function it took last. |
| `<Leader>[f` | Normal, Visual | `:goto-previous-function` | Go to the start of the previous function. A count goes that many functions back. |
| `<Leader>]t` | Normal, Visual | `:goto-next-class` | Go to the start of the next class or type definition. A count goes that many on. |
| `<Leader>[t` | Normal, Visual | `:goto-previous-class` | Go to the start of the previous class or type definition. A count goes that many back. |
| `<Leader>]a` | Normal, Visual | `:goto-next-argument` | Go to the start of the next argument or parameter. A count goes that many on. |
| `<Leader>[a` | Normal, Visual | `:goto-previous-argument` | Go to the start of the previous argument or parameter. A count goes that many back. |
| `<Leader>]c` | Normal, Visual | `:goto-next-comment` | Go to the start of the next comment. A count goes that many comments on. |
| `<Leader>[c` | Normal, Visual | `:goto-previous-comment` | Go to the start of the previous comment. A count goes that many comments back. |
| `<Leader>]T` | Normal, Visual | `:goto-next-test` | Go to the start of the next test. A count goes that many tests on. |
| `<Leader>[T` | Normal, Visual | `:goto-previous-test` | Go to the start of the previous test. A count goes that many tests back. |
| `<Leader>]e` | Normal, Visual | `:goto-next-entry` | Go to the start of the next entry of a data structure. An entry is a member of an object or an element of an array. A count goes that many entries on. |
| `<Leader>[e` | Normal, Visual | `:goto-previous-entry` | Go to the start of the previous entry of a data structure. A count goes that many entries back. |
| `<Leader>]x` | Normal, Visual | `:goto-next-xml-element` | Go to the start of the next (X)HTML element. A count goes that many elements on. |
| `<Leader>[x` | Normal, Visual | `:goto-previous-xml-element` | Go to the start of the previous (X)HTML element. A count goes that many elements back. |
| `<Leader>]g` | Normal, Visual | `:goto-next-change` | Go to the first line of the next change against the last commit. A count goes that many changes on. In Visual mode the area reaches to the last line of the change. |
| `<Leader>[g` | Normal, Visual | `:goto-previous-change` | Go to the first line of the previous change against the last commit. A count goes that many changes back. |
| `<Leader>]G` | Normal, Visual | `:goto-last-change` | Go to the first line of the last change against the last commit. |
| `<Leader>[G` | Normal, Visual | `:goto-first-change` | Go to the first line of the first change against the last commit. |
| `<Leader>uw` | Normal, Visual | `:goto-next-sub-word-start` | Go to the start of the next sub-word. That is a part of a word that begins with a capital after a small letter (`fooBar`) or after an underscore. A count goes that many sub-words on. In Visual mode the area reaches there. |
| `<Leader>ub` | Normal, Visual | `:goto-previous-sub-word-start` | Go to the start of the sub-word the cursor is in, or of the one before it. A count goes that many sub-words back. |
| `<Leader>ue` | Normal, Visual | `:goto-next-sub-word-end` | Go to the last character of this sub-word, or of the next one. A count goes that many sub-words on. |
| `<Leader>uge` | Normal, Visual | `:goto-previous-sub-word-end` | Go to the last character of the sub-word before the cursor. A count goes that many sub-words back. |
| `<Leader>af` | Normal, Visual | `:find-next-char` | Wait for a character and go to the next one, on whichever line it is. `<CR>` is the end of a line. A count goes to that many of them on. `f` stays in its line. |
| `<Leader>aF` | Normal, Visual | `:find-previous-char` | Wait for a character and go back to it, on whichever line it is. A count goes that many of them back. `F` stays in its line. |
| `<Leader>at` | Normal, Visual | `:till-next-char` | Wait for a character and go to just before the next one, on any line. `t` stays in its line. |
| `<Leader>aT` | Normal, Visual | `:till-previous-char` | Wait for a character and go back to just after it, on any line. `T` stays in its line. |
| `<Leader>a;` | Normal, Visual | `:repeat-find-char` | Do the last find of a character across lines again. That is `:find-next-char` and its like. `;` repeats `f`, `F`, `t` and `T` only. |
| `<Leader>a,` | Normal, Visual | `:repeat-find-char-reverse` | Do the last find of a character across lines again in the other direction. |
| `<Leader>.` | Normal, Visual | `:repeat-last-motion` | Do the last motion of the Leader menu again. That is one to a sub-word, to a character across lines, to a function, class, argument, comment, test, entry, element or change, to the matching bracket, or in the syntax tree. A count goes that many on. |
| `<Leader>+` | Normal, Visual | `:increment` | Count on the date or the time the cursor is in. A date goes on by days and a time by minutes, as many as the count. Where there is none it is `CTRL-A`. In Visual mode what is selected is counted on: a date, a time or a number. |
| `<Leader>-` | Normal, Visual | `:decrement` | Count back the date or the time the cursor is in, by the count. Where there is none it is `CTRL-X`. In Visual mode what is selected is counted back. |
| `<Leader>l` | Normal, Visual | `:jump-label` | Jump to a word by its label. Every word in the window gets a label of two characters, and typing one goes to its word. |
| `<Leader>s` | Visual | `:surround-add` | Surround the Visual area with a pair. The character typed next names the pair, as after `ys`. |
| `<Leader>ww` | Normal | `:window-next` | Go to the next window, as `CTRL-W w`. |
| `<Leader>ws` | Normal | `:split` | Split the current window in two, one above the other. With a file name, edit that file in the new window. `:{N}split` makes the new window N lines high. |
| `<Leader>wv` | Normal | `:vsplit` | Open the file in a vertical split. |
| `<Leader>wq` | Normal | `:close` | Close the current window, unless it is the last one. With the option `hidden` off, a window that holds the only view of a changed buffer stays. `:{N}close` closes window N. |
| `<Leader>wo` | Normal | `:only` | Close all windows but the current one. With the option `hidden` off, a window that holds the only view of a changed buffer stays. `:{N}only` keeps window N. |
| `<Leader>wh` | Normal | `:window-left` | Go to the window on the left, as `CTRL-W h`. |
| `<Leader>wj` | Normal | `:window-down` | Go to the window below, as `CTRL-W j`. |
| `<Leader>wk` | Normal | `:window-up` | Go to the window above, as `CTRL-W k`. |
| `<Leader>wl` | Normal | `:window-right` | Go to the window on the right, as `CTRL-W l`. |
| `<Leader>wH` | Normal | `:window-move-left` | Move the window to the far left, as `CTRL-W H`. |
| `<Leader>wJ` | Normal | `:window-move-down` | Move the window to the very bottom, as `CTRL-W J`. |
| `<Leader>wK` | Normal | `:window-move-up` | Move the window to the very top, as `CTRL-W K`. |
| `<Leader>wL` | Normal | `:window-move-right` | Move the window to the far right, as `CTRL-W L`. |
| `<Leader>wxh` | Normal | `:window-swap-left` | Exchange the window with the one on its left. Each takes the place and the size of the other. |
| `<Leader>wxj` | Normal | `:window-swap-down` | Exchange the window with the one below it. Each takes the place and the size of the other. |
| `<Leader>wxk` | Normal | `:window-swap-up` | Exchange the window with the one above it. Each takes the place and the size of the other. |
| `<Leader>wxl` | Normal | `:window-swap-right` | Exchange the window with the one on its right. Each takes the place and the size of the other. |
| `<Leader>wt` | Normal | `:window-transpose` | Turn the windows beside this one. Windows side by side are put one above the other, and the reverse. |
| `<Leader>wns` | Normal | `:new` | Split the current window and edit a new, empty buffer in the new window. `:{N}new` makes the new window N lines high. |
| `<Leader>wnv` | Normal | `:vnew` | Like `:new`, but split the window into two side by side. `:{N}vnew` makes the new window N columns wide. |
| `<Leader>y` | Visual | `:clipboard-yank` | Yank the Visual area, or else the current line, into the system clipboard: the register `+`. |
| `<Leader>Y` | Normal | `:clipboard-yank` | Yank the Visual area, or else the current line, into the system clipboard: the register `+`. |
| `<Leader>p` | Normal | `:clipboard-paste-after` | Put the system clipboard after the cursor, as `"+p`. |
| `<Leader>P` | Normal | `:clipboard-paste-before` | Put the system clipboard before the cursor, as `"+P`. |
| `<Leader>R` | Visual | `:clipboard-paste-replace` | Replace the Visual area with the system clipboard. |
