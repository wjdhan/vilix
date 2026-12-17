785 key bindings: 743 Supported, 42 Excluded.

## Normal mode

### Normal mode: cmdline

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `q:` | edit : command-line in command-line window | Supported | `q:` |
| `q/` | edit / command-line in command-line window | Supported | `q/` |
| `q?` | edit ? command-line in command-line window | Supported | `q?` |

### Normal mode: completion

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-W CTRL-I` | same as "CTRL-W i" | Supported | `CTRL-W_CTRL-I` |
| `CTRL-W i` | split window and jump to declaration of identifier under the cursor | Supported | `CTRL-W_i` |
| `[ CTRL-I` | jump to first line in current and included files that contains the word under the cursor, start searching at beginning of current file | Supported | `[_CTRL-I` |
| `[I` | list all lines found in current and included files that contain the word under the cursor, start searching at beginning of current file | Supported | `[I` |
| `[i` | show first line found in current and included files that contains the word under the cursor, start searching at beginning of current file | Supported | `[i` |
| `] CTRL-I` | jump to first line in current and included files that contains the word under the cursor, start searching at cursor position | Supported | `]_CTRL-I` |
| `]I` | list all lines found in current and included files that contain the word under the cursor, start searching at cursor position | Supported | `]I` |
| `]i` | show first line found in current and included files that contains the word under the cursor, start searching at cursor position | Supported | `]i` |

### Normal mode: engine

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-R` | redo changes which were undone with 'u' | Supported | `CTRL-R` |
| `$` | cursor to the end of Nth next line | Supported | `$` |
| `.` | repeat last change with count replaced with N | Supported | `.` |
| `0` | cursor to the first char of the line | Supported | `0` |
| `1` | prepend to command to give a count | Supported | `count` |
| `2` | prepend to command to give a count | Supported | `count` |
| `3` | prepend to command to give a count | Supported | `count` |
| `4` | prepend to command to give a count | Supported | `count` |
| `5` | prepend to command to give a count | Supported | `count` |
| `6` | prepend to command to give a count | Supported | `count` |
| `7` | prepend to command to give a count | Supported | `count` |
| `8` | prepend to command to give a count | Supported | `count` |
| `9` | prepend to command to give a count | Supported | `count` |
| `:` | start entering an Ex command | Supported | `:` |
| `a` | append text after the cursor N times | Supported | `a` |
| `b` | cursor N words backward | Supported | `b` |
| `d{motion}` | delete Nmove text \[into register x\] | Supported | `d` |
| `dd` | delete N lines \[into register x\] | Supported | `dd` |
| `e` | cursor forward to the end of word N | Supported | `e` |
| `h` | cursor N chars to the left | Supported | `h` |
| `i` | insert text before the cursor N times | Supported | `i` |
| `j` | cursor N lines downward | Supported | `j` |
| `k` | cursor N lines upward | Supported | `k` |
| `l` | cursor N chars to the right | Supported | `l` |
| `u` | undo changes | Supported | `u` |
| `w` | cursor N words forward | Supported | `w` |
| `x` | delete N characters under and after the cursor \[into register x\] | Supported | `x` |

### Normal mode: ex

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `{count}:` | start entering an Ex command with range from current line to N-1 lines down | Supported | `N:` |

### Normal mode: files

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-^` | edit Nth alternate file (equivalent to ":e #N") | Supported | `CTRL-^` |
| `ZZ` | write if buffer changed and close window | Supported | `ZZ` |
| `ZQ` | close window without writing | Supported | `ZQ` |
| `CTRL-W CTRL-F` | same as "CTRL-W f" | Supported | `CTRL-W_CTRL-F` |
| `CTRL-W f` | split window and edit file name under the cursor | Supported | `CTRL-W_f` |
| `CTRL-W F` | split window and edit file name under the cursor and jump to the line number following the file name. | Supported | `CTRL-W_F` |
| `CTRL-W g f` | edit file name under the cursor in a new tab page | Supported | `CTRL-W_gf` |
| `CTRL-W g F` | edit file name under the cursor in a new tab page and jump to the line number following the file name. | Supported | `CTRL-W_gF` |
| `[f` | same as "gf" | Supported | `[f` |
| `]f` | same as "gf" | Supported | `]f` |
| `gf` | start editing the file whose name is under the cursor | Supported | `gf` |
| `gF` | start editing the file whose name is under the cursor and jump to the line number following the filename. | Supported | `gF` |
| `[a` | mapped to :previous | Supported | `[a` |
| `]a` | mapped to :next | Supported | `]a` |
| `[A` | mapped to :rewind | Supported | `[A` |
| `]A` | mapped to :last | Supported | `]A` |
| `[b` | mapped to :bprevious | Supported | `[b` |
| `]b` | mapped to :bnext | Supported | `]b` |
| `[B` | mapped to :brewind | Supported | `[B` |
| `]B` | mapped to :blast | Supported | `]B` |

### Normal mode: fold

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `[z` | move to start of open fold | Supported | `[z` |
| `]z` | move to end of open fold | Supported | `]z` |
| `zA` | open a closed fold or close an open fold recursively | Supported | `zA` |
| `zC` | close folds recursively | Supported | `zC` |
| `zD` | delete folds recursively | Supported | `zD` |
| `zE` | eliminate all folds | Supported | `zE` |
| `zF` | create a fold for N lines | Supported | `zF` |
| `zM` | set 'foldlevel' to zero | Supported | `zM` |
| `zN` | set 'foldenable' | Supported | `zN` |
| `zO` | open folds recursively | Supported | `zO` |
| `zR` | set 'foldlevel' to the deepest fold | Supported | `zR` |
| `zX` | re-apply 'foldlevel' | Supported | `zX` |
| `za` | open a closed fold, close an open fold | Supported | `za` |
| `zc` | close a fold | Supported | `zc` |
| `zd` | delete a fold | Supported | `zd` |
| `zf{motion}` | create a fold for Nmove text | Supported | `zf` |
| `zi` | toggle 'foldenable' | Supported | `zi` |
| `zj` | move to the start of the next fold | Supported | `zj` |
| `zk` | move to the end of the previous fold | Supported | `zk` |
| `zm` | subtract one from 'foldlevel' | Supported | `zm` |
| `zn` | reset 'foldenable' | Supported | `zn` |
| `zo` | open fold | Supported | `zo` |
| `zr` | add one to 'foldlevel' | Supported | `zr` |
| `zv` | open enough folds to view the cursor line | Supported | `zv` |
| `zx` | re-apply 'foldlevel' and do "zv" | Supported | `zx` |

### Normal mode: help

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<F1>` | same as \<Help\> | Supported | `<F1>` |
| `<Help>` | open a help window | Supported | `<Help>` |

### Normal mode: insert

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `A` | append text after the end of the line N times | Supported | `A` |
| `I` | insert text before the first CHAR on the line N times | Supported | `I` |
| `O` | begin a new line above the cursor and insert text, repeat N times | Supported | `O` |
| `o` | begin a new line below the cursor and insert text, repeat N times | Supported | `o` |
| `<Insert>` | same as "i" | Supported | `<Insert>` |
| `gI` | like "I", but always start in column 1 | Supported | `gI` |
| `gi` | like "i", but first move to the \|'^\| mark | Supported | `gi` |

### Normal mode: language

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `gc{motion}` | comment or uncomment lines covered by \{motion\} | Supported | `gc-default` |
| `gcc` | comment or uncomment N lines starting at cursor | Supported | `gcc-default` |

### Normal mode: lsp-lists

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `grr` | list all references to the symbol under the cursor in the quickfix window (vim.lsp.buf.references()) | Supported | `grr` |
| `gri` | list all implementations of the symbol under the cursor in the quickfix window (vim.lsp.buf.implementation()) | Supported | `gri` |
| `gO` | list all symbols of the current buffer in the location list (vim.lsp.buf.document\_symbol()) | Supported | `gO` |

### Normal mode: lsp

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-T` | jump to N older Tag in tag list | Supported | `CTRL-T` |
| `CTRL-]` | :ta to ident under cursor | Supported | `CTRL-]` |
| `CTRL-W CTRL-D` | same as "CTRL-W d" | Supported | `CTRL-W_CTRL-D` |
| `CTRL-W CTRL-]` | same as "CTRL-W \]" | Supported | `CTRL-W_CTRL-]` |
| `CTRL-W ]` | split window and jump to tag under cursor | Supported | `CTRL-W_]` |
| `CTRL-W g CTRL-]` | split window and do \|:tjump\| to tag under cursor | Supported | `CTRL-W_g_CTRL-]` |
| `CTRL-W g ]` | split window and do \|:tselect\| for tag under cursor | Supported | `CTRL-W_g]` |
| `g CTRL-]` | \|:tjump\| to the tag under the cursor | Supported | `g_CTRL-]` |
| `g]` | :tselect on the tag under the cursor | Supported | `g]` |
| `grn` | rename all references to the symbol under the cursor (vim.lsp.buf.rename()) | Supported | `grn` |
| `gra` | select a code action available at the cursor (vim.lsp.buf.code\_action()) | Supported | `gra` |
| `grt` | jump to the definition of the type of the symbol under the cursor (vim.lsp.buf.type\_definition()) | Supported | `grt` |
| `]d` | jump to the next diagnostic in the current buffer | Supported | `]d-default` |
| `[d` | jump to the previous diagnostic in the current buffer | Supported | `[d-default` |
| `[D` | jump to the first diagnostic in the current buffer | Supported | `[D-default` |
| `]D` | jump to the last diagnostic in the current buffer | Supported | `]D-default` |
| `CTRL-W d` | show diagnostics under the cursor in a floating window (vim.diagnostic.open\_float()) | Supported | `CTRL-W_d-default` |
| `[t` | mapped to :tprevious | Supported | `[t` |
| `]t` | mapped to :tnext | Supported | `]t` |
| `[T` | mapped to :trewind | Supported | `[T` |
| `]T` | mapped to :tlast | Supported | `]T` |
| `[ CTRL-T` | mapped to :ptprevious | Excluded: A preview-window tag key. Spec, New subsystems, Window sizes: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." Out of Scope: "ctags files and the `tags` option; the preview window." (design-04/A3, design-04/A5) | `[CTRL-T` |
| `] CTRL-T` | mapped to :ptnext | Excluded: A preview-window tag key. Spec, New subsystems, Window sizes: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." Out of Scope: "ctags files and the `tags` option; the preview window." (design-04/A3, design-04/A5) | `]CTRL-T` |
| `K` | show LSP "hover" information about the symbol under the cursor | Supported | `K-lsp-default` |

### Normal mode: macros

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `@{a-z}` | execute the contents of register \{a-z\} N times | Supported | `@` |
| `@:` | repeat the previous ":" command N times | Supported | `@:` |
| `@@` | repeat the previous @\{a-z\} N times | Supported | `@@` |
| `q{0-9a-zA-Z"}` | record typed characters into named register \{0-9a-zA-Z"\} (uppercase to append) | Supported | `q` |
| `q` | (while recording) stops recording | Supported | `q` |
| `Q` | replay last recorded register | Supported | `Q` |

### Normal mode: marks

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<Tab>` | go to N newer entry in jump list | Supported | `<Tab>` |
| `CTRL-I` | same as \<Tab\> | Supported | `CTRL-I` |
| `CTRL-O` | go to N older entry in jump list | Supported | `CTRL-O` |
| `'{a-zA-Z0-9}` | cursor to the first CHAR on the line with mark \{a-zA-Z0-9\} | Supported | `'` |
| `''` | cursor to the first CHAR of the line where the cursor was before the latest jump. | Supported | `''` |
| `'(` | cursor to the first CHAR on the line of the start of the current sentence | Supported | `'(` |
| `')` | cursor to the first CHAR on the line of the end of the current sentence | Supported | `')` |
| `'<` | cursor to the first CHAR of the line where highlighted area starts/started in the current buffer. | Supported | `'<` |
| `'>` | cursor to the first CHAR of the line where highlighted area ends/ended in the current buffer. | Supported | `'>` |
| `'[` | cursor to the first CHAR on the line of the start of last operated text or start of put text | Supported | `'[` |
| `']` | cursor to the first CHAR on the line of the end of last operated text or end of put text | Supported | `']` |
| `'{` | cursor to the first CHAR on the line of the start of the current paragraph | Supported | `'{` |
| `'}` | cursor to the first CHAR on the line of the end of the current paragraph | Supported | `'}` |
| `` `{a-zA-Z0-9} `` | cursor to the mark \{a-zA-Z0-9\} | Supported | `` ` `` |
| `` `( `` | cursor to the start of the current sentence | Supported | `` `( `` |
| `` `) `` | cursor to the end of the current sentence | Supported | `` `) `` |
| `` `< `` | cursor to the start of the highlighted area | Supported | `` `< `` |
| `` `> `` | cursor to the end of the highlighted area | Supported | `` `> `` |
| `` `[ `` | cursor to the start of last operated text or start of putted text | Supported | `` `[ `` |
| `` `] `` | cursor to the end of last operated text or end of putted text | Supported | `` `] `` |
| ``` `` ``` | cursor to the position before latest jump | Supported | ``` `` ``` |
| `` `{ `` | cursor to the start of the current paragraph | Supported | `` `{ `` |
| `` `} `` | cursor to the end of the current paragraph | Supported | `` `} `` |
| `m{A-Za-z}` | set mark \{A-Za-z\} at cursor position | Supported | `m` |
| `['` | cursor to previous lowercase mark, on first non-blank | Supported | `['` |
| `` [` `` | cursor to previous lowercase mark | Supported | `` [` `` |
| `]'` | cursor to next lowercase mark, on first non-blank | Supported | `]'` |
| `` ]` `` | cursor to next lowercase mark | Supported | `` ]` `` |
| `g'{mark}` | like \|'\| but without changing the jumplist | Supported | `g'` |
| ``g`{mark}`` | like \|\`\| but without changing the jumplist | Supported | `` g` `` |
| `g,` | go to N newer position in change list | Supported | `g,` |
| `g;` | go to N older position in change list | Supported | `g;` |

### Normal mode: misc

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-C` | interrupt current (search) command | Supported | `CTRL-C` |
| `CTRL-G` | display current file name and position | Supported | `CTRL-G` |
| `CTRL-Z` | suspend program (or start new shell) | Supported | `CTRL-Z` |
| `CTRL-\ CTRL-N` | go to Normal mode (no-op) | Supported | `CTRL-\_CTRL-N` |
| `CTRL-\ CTRL-G` | go to Normal mode (no-op) | Supported | `CTRL-\_CTRL-G` |
| `[{char}` | square bracket command (see \|\[\| below) | Supported | `[` |
| `]{char}` | square bracket command (see \|\]\| below) | Supported | `]` |
| `do` | same as ":diffget" | Excluded: Gets the difference under the cursor from the other buffer of diff mode, as `:diffget` does (`:help do`). The spec's Out of Scope covers it with diff mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `do` |
| `dp` | same as ":diffput" | Excluded: Puts the difference under the cursor into the other buffer of diff mode, as `:diffput` does (`:help dp`). The spec's Out of Scope covers it with diff mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `dp` |
| `g{char}` | extended commands, see \|g\| below | Supported | `g` |
| `z{char}` | commands starting with 'z', see \|z\| below | Supported | `z` |
| `<C-LeftMouse>` | ":ta" to the keyword at the mouse click | Supported | `<C-LeftMouse>` |
| `<C-RightMouse>` | same as "CTRL-T" | Supported | `<C-RightMouse>` |
| `{count}<Del>` | remove the last digit from \{count\} | Supported | `N<Del>` |
| `<LeftMouse>` | move cursor to the mouse click position | Supported | `<LeftMouse>` |
| `<MiddleMouse>` | same as "gP" at the mouse click position | Supported | `<MiddleMouse>` |
| `<RightMouse>` | start Visual mode, move cursor to the mouse click position | Excluded: under `nvim --clean` the right button opens a popup menu that Lua defaults and `:menu` define, and Lua and Vimscript are out of scope (spec, Out of Scope: "Vimscript, Lua, plugins, reading a vimrc or `init.lua`, autocommands, the expression register"; Recovery, Exclusion audit; design-01/A9) | `<RightMouse>` |
| `<S-LeftMouse>` | same as "\*" at the mouse click position | Supported | `<S-LeftMouse>` |
| `<S-RightMouse>` | same as "#" at the mouse click position | Supported | `<S-RightMouse>` |
| `<ScrollWheelDown>` | move window three lines down | Supported | `<ScrollWheelDown>` |
| `<S-ScrollWheelDown>` | move window one page down | Supported | `<S-ScrollWheelDown>` |
| `<ScrollWheelUp>` | move window three lines up | Supported | `<ScrollWheelUp>` |
| `<S-ScrollWheelUp>` | move window one page up | Supported | `<S-ScrollWheelUp>` |
| `<ScrollWheelLeft>` | move window six columns left | Supported | `<ScrollWheelLeft>` |
| `<S-ScrollWheelLeft>` | move window one page left | Supported | `<S-ScrollWheelLeft>` |
| `<ScrollWheelRight>` | move window six columns right | Supported | `<ScrollWheelRight>` |
| `<S-ScrollWheelRight>` | move window one page right | Supported | `<S-ScrollWheelRight>` |
| `[ CTRL-D` | jump to first #define found in current and included files matching the word under the cursor, start searching at beginning of current file | Supported | `[_CTRL-D` |
| `[c` | cursor N times backwards to start of change | Excluded: Moves back to the start of a change between the buffers of diff mode (`:help [c`). The spec's Out of Scope covers it with diff mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `[c` |
| `[s` | move to the previous misspelled word | Excluded: Moves to the misspelled word before the cursor (`:help [s`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `[s` |
| `[<MiddleMouse>` | same as "\[p" | Supported | `[<MiddleMouse>` |
| `] CTRL-D` | jump to first #define found in current and included files matching the word under the cursor, start searching at cursor position | Supported | `]_CTRL-D` |
| `]c` | cursor N times forward to start of change | Excluded: Moves forward to the start of a change between the buffers of diff mode (`:help ]c`). The spec's Out of Scope covers it with diff mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `]c` |
| `]s` | move to next misspelled word | Excluded: Moves to the misspelled word after the cursor (`:help ]s`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `]s` |
| `]<MiddleMouse>` | same as "\]p" | Supported | `]<MiddleMouse>` |
| `g CTRL-G` | show information about current cursor position | Supported | `g_CTRL-G` |
| `g CTRL-H` | start Select block mode | Excluded: Starts blockwise Select mode (`:help g_CTRL-H`). The spec's Out of Scope covers it with Select mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `g_CTRL-H` |
| `g8` | print hex value of bytes used in UTF-8 character under the cursor | Supported | `g8` |
| `g<` | display previous command output | Supported | `g<` |
| `gH` | start Select line mode | Excluded: Starts linewise Select mode (`:help gH`). The spec's Out of Scope covers it with Select mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `gH` |
| `gQ` | switch to "Ex" mode with Vim editing | Excluded: Switches to Ex mode (`:help gQ`). The spec's Out of Scope covers it with Ex mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `gQ` |
| `gV` | don't reselect the previous Visual area when executing a mapping or menu in Select mode | Excluded: Only keeps a mapping or menu that was run in Select mode from selecting the Visual area again when it ends (`:help gV`). The spec's Out of Scope covers it with Select mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `gV` |
| `ga` | print ascii value of character under the cursor | Supported | `ga` |
| `gh` | start Select mode | Excluded: Starts charwise Select mode (`:help gh`). The spec's Out of Scope covers it with Select mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `gh` |
| `gs` | go to sleep for N seconds (default 1) | Supported | `gs` |
| `gx` | execute application for filepath at cursor | Supported | `gx` |
| `g@{motion}` | call 'operatorfunc' | Excluded: Calls the function that the `operatorfunc` option names (`:help g@`). The spec's Implementation Decisions exclude it by name: "Vimscript is excluded: `:let`, `:if`, `:function`, `:autocmd`, `:source` of a vimrc, expressions, the `"=` register, `g@`/`operatorfunc`, `CTRL-\ e`." (design-02/A7). | `g@` |
| `g<LeftMouse>` | same as \<C-LeftMouse\> | Supported | `g<LeftMouse>` |
| `g<MiddleMouse>` | same as \<C-MiddleMouse\> | Supported |  |
| `g<RightMouse>` | same as \<C-RightMouse\> | Supported | `g<RightMouse>` |
| `z=` | give spelling suggestions | Excluded: Suggests correctly spelled words for the word under the cursor (`:help z=`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `z=` |
| `zG` | temporarily mark word as correctly spelled | Excluded: Adds the word under the cursor as a good word to the internal word list of spell checking (`:help zG`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zG` |
| `zW` | temporarily mark word as incorrectly spelled | Excluded: Adds the word under the cursor as a wrong word to the internal word list of spell checking (`:help zW`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zW` |
| `zg` | permanently mark word as correctly spelled | Excluded: Adds the word under the cursor as a good word to the spell file (`:help zg`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zg` |
| `zuw` | undo \|zw\| | Excluded: Undoes `zw`: takes the word out of the spell file (`:help zuw`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zuw` |
| `zug` | undo \|zg\| | Excluded: Undoes `zg`: takes the word out of the spell file (`:help zug`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zug` |
| `zuW` | undo \|zW\| | Excluded: Undoes `zW`: takes the word out of the internal word list of spell checking (`:help zuW`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zuW` |
| `zuG` | undo \|zG\| | Excluded: Undoes `zG`: takes the word out of the internal word list of spell checking (`:help zuG`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zuG` |
| `zw` | permanently mark word as incorrectly spelled | Excluded: Adds the word under the cursor as a wrong word to the spell file (`:help zw`). The spec's Out of Scope covers it with spell checking: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `zw` |
| `CTRL-L` | redraw screen; also clears search highlighting (:nohlsearch) and updates diffs (:diffupdate) | Supported | `CTRL-L-default` |
| `[<Space>` | insert an empty line above the cursor without leaving Normal mode, repeat N times | Supported | `[<Space>` |
| `]<Space>` | insert an empty line below the cursor without leaving Normal mode, repeat N times | Supported | `]<Space>` |

### Normal mode: motions

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<BS>` | same as "h" | Supported | `<BS>` |
| `CTRL-H` | same as "h" | Supported | `CTRL-H` |
| `<NL>` | same as "j" | Supported | `<NL>` |
| `CTRL-J` | same as "j" | Supported | `CTRL-J` |
| `<CR>` | cursor to the first CHAR N lines lower | Supported | `<CR>` |
| `CTRL-M` | same as \<CR\> | Supported | `CTRL-M` |
| `CTRL-N` | same as "j" | Supported | `CTRL-N` |
| `CTRL-P` | same as "k" | Supported | `CTRL-P` |
| `<Space>` | same as "l" | Supported | `<Space>` |
| `%` | find the next (curly/square) bracket on this line and go to its match, or go to matching comment bracket, or go to matching preprocessor directive. | Supported | `%` |
| `{count}%` | go to N percentage in the file | Supported | `N%` |
| `(` | cursor N sentences backward | Supported | `(` |
| `)` | cursor N sentences forward | Supported | `)` |
| `+` | same as \<CR\> | Supported | `+` |
| `,` | repeat latest f, t, F or T in opposite direction N times | Supported | `,` |
| `-` | cursor to the first CHAR N lines higher | Supported | `-` |
| `;` | repeat latest f, t, F or T N times | Supported | `;` |
| `B` | cursor N WORDS backward | Supported | `B` |
| `E` | cursor forward to the end of WORD N | Supported | `E` |
| `F{char}` | cursor to the Nth occurrence of \{char\} to the left | Supported | `F` |
| `G` | cursor to line N, default last line | Supported | `G` |
| `H` | cursor to line N from top of screen | Supported | `H` |
| `L` | cursor to line N from bottom of screen | Supported | `L` |
| `M` | cursor to middle line of screen | Supported | `M` |
| `T{char}` | cursor till after Nth occurrence of \{char\} to the left | Supported | `T` |
| `W` | cursor N WORDS forward | Supported | `W` |
| `^` | cursor to the first CHAR of the line | Supported | `^` |
| `_` | cursor to the first CHAR N - 1 lines lower | Supported | `_` |
| `f{char}` | cursor to Nth occurrence of \{char\} to the right | Supported | `f` |
| `t{char}` | cursor till before Nth occurrence of \{char\} to the right | Supported | `t` |
| `{` | cursor N paragraphs backward | Supported | `{` |
| `\|` | cursor to column N | Supported | `bar` |
| `}` | cursor N paragraphs forward | Supported | `}` |
| `<C-End>` | same as "G" | Supported | `<C-End>` |
| `<C-Home>` | same as "gg" | Supported | `<C-Home>` |
| `<C-Left>` | same as "b" | Supported | `<C-Left>` |
| `<C-Right>` | same as "w" | Supported | `<C-Right>` |
| `<Down>` | same as "j" | Supported | `<Down>` |
| `<End>` | same as "$" | Supported | `<End>` |
| `<Home>` | same as "0" | Supported | `<Home>` |
| `<Left>` | same as "h" | Supported | `<Left>` |
| `<Right>` | same as "l" | Supported | `<Right>` |
| `<S-Left>` | same as "b" | Supported | `<S-Left>` |
| `<S-Right>` | same as "w" | Supported | `<S-Right>` |
| `<Up>` | same as "k" | Supported | `<Up>` |
| `[#` | cursor to N previous unmatched #if, #else or #ifdef | Supported | `[#` |
| `[(` | cursor N times back to unmatched '(' | Supported | `[(` |
| `[*` | same as "\[/" | Supported | `[star` |
| `[/` | cursor to N previous start of a C comment | Supported | `[/` |
| `[[` | cursor N sections backward | Supported | `[[` |
| `[]` | cursor N SECTIONS backward | Supported | `[]` |
| `[m` | cursor N times back to start of member function | Supported | `[m` |
| `[{` | cursor N times back to unmatched '\{' | Supported | `[{` |
| `]#` | cursor to N next unmatched #endif or #else | Supported | `]#` |
| `])` | cursor N times forward to unmatched ')' | Supported | `])` |
| `]*` | same as "\]/" | Supported | `]star` |
| `]/` | cursor to N next end of a C comment | Supported | `]/` |
| `][` | cursor N SECTIONS forward | Supported | `][` |
| `]]` | cursor N sections forward | Supported | `]]` |
| `]m` | cursor N times forward to end of member function | Supported | `]m` |
| `]}` | cursor N times forward to unmatched '\}' | Supported | `]}` |
| `g$` | when 'wrap' off go to rightmost character of the current line that is on the screen; when 'wrap' on go to the rightmost character of the current screen line | Supported | `g$` |
| `g0` | when 'wrap' off go to leftmost character of the current line that is on the screen; when 'wrap' on go to the leftmost character of the current screen line | Supported | `g0` |
| `gE` | go backwards to the end of the previous WORD | Supported | `gE` |
| `g^` | when 'wrap' off go to leftmost non-white character of the current line that is on the screen; when 'wrap' on go to the leftmost non-white character of the current screen line | Supported | `g^` |
| `g_` | cursor to the last CHAR N - 1 lines lower | Supported | `g_` |
| `ge` | go backwards to the end of the previous word | Supported | `ge` |
| `gg` | cursor to line N, default first line | Supported | `gg` |
| `gj` | like "j", but when 'wrap' on go N screen lines down | Supported | `gj` |
| `gk` | like "k", but when 'wrap' on go N screen lines up | Supported | `gk` |
| `gm` | go to character at middle of the screenline | Supported | `gm` |
| `gM` | go to character at middle of the text line | Supported | `gM` |
| `go` | cursor to byte N in the buffer | Supported | `go` |
| `g<Down>` | same as "gj" | Supported | `g<Down>` |
| `g<End>` | same as "g$" but go to the rightmost non-blank character instead | Supported | `g<End>` |
| `g<Home>` | same as "g0" | Supported | `g<Home>` |
| `g<Up>` | same as "gk" | Supported | `g<Up>` |

### Normal mode: operators

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-A` | add N to number at/after cursor | Supported | `CTRL-A` |
| `CTRL-X` | subtract N from number at/after cursor | Supported | `CTRL-X` |
| `!{motion}{filter}` | 2 filter Nmove text through the \{filter\} command | Supported | `!` |
| `!!{filter}` | filter N lines through the \{filter\} command | Supported | `!!` |
| `<{motion}` | shift Nmove lines one 'shiftwidth' leftwards | Supported | `<` |
| `<<` | shift N lines one 'shiftwidth' leftwards | Supported | `<<` |
| `={motion}` | filter Nmove lines through "indent" | Supported | `=` |
| `==` | filter N lines through "indent" | Supported | `==` |
| `>{motion}` | shift Nmove lines one 'shiftwidth' rightwards | Supported | `>` |
| `>>` | shift N lines one 'shiftwidth' rightwards | Supported | `>>` |
| `J` | Join N lines; default is 2 | Supported | `J` |
| `r{char}` | replace N chars with \{char\} | Supported | `r` |
| `~` | 'tildeop' off: switch case of N characters under cursor and move the cursor N characters to the right | Supported | `~` |
| `~{motion}` | 'tildeop' on: switch case of Nmove text | Supported | `~` |
| `g?` | Rot13 encoding operator | Supported | `g?` |
| `g??` | Rot13 encode current line | Supported | `g?g?` |
| `g?g?` | Rot13 encode current line | Supported | `g?g?` |
| `gJ` | join lines without inserting space | Supported | `gJ` |
| `gU{motion}` | make Nmove text uppercase | Supported | `gU` |
| `gq{motion}` | format Nmove text | Supported | `gq` |
| `gu{motion}` | make Nmove text lowercase | Supported | `gu` |
| `gw{motion}` | format Nmove text and keep cursor | Supported | `gw` |
| `g~{motion}` | swap case for Nmove text | Supported | `g~` |

### Normal mode: quickfix

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `[q` | mapped to :cprevious | Supported | `[q` |
| `]q` | mapped to :cnext | Supported | `]q` |
| `[Q` | mapped to :crewind | Supported | `[Q` |
| `]Q` | mapped to :clast | Supported | `]Q` |
| `[ CTRL-Q` | mapped to :cpfile | Supported | `[CTRL-Q` |
| `] CTRL-Q` | mapped to :cnfile | Supported | `]CTRL-Q` |
| `[l` | mapped to :lprevious | Supported | `[l` |
| `]l` | mapped to :lnext | Supported | `]l` |
| `[L` | mapped to :lrewind | Supported | `[L` |
| `]L` | mapped to :llast | Supported | `]L` |
| `[ CTRL-L` | mapped to :lpfile | Supported | `[CTRL-L` |
| `] CTRL-L` | mapped to :lnfile | Supported | `]CTRL-L` |

### Normal mode: registers

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `"{register}` | use \{register\} for next delete, yank or put (\{.%#:\} only work with put) | Supported | `quote` |
| `C` | change from the cursor position to the end of the line, and N-1 more lines \[into register x\]; synonym for "c$" | Supported | `C` |
| `D` | delete the characters under the cursor until the end of the line and N-1 more lines \[into register x\]; synonym for "d$" | Supported | `D` |
| `P` | put the text \[from register x\] before the cursor N times | Supported | `P` |
| `S` | delete N lines \[into register x\] and start insert; synonym for "cc". | Supported | `S` |
| `X` | delete N characters before the cursor \[into register x\] | Supported | `X` |
| `c{motion}` | delete Nmove text \[into register x\] and start insert | Supported | `c` |
| `cc` | delete N lines \[into register x\] and start insert | Supported | `cc` |
| `p` | put the text \[from register x\] after the cursor N times | Supported | `p` |
| `s` | (substitute) delete N characters \[into register x\] and start insert | Supported | `s` |
| `y{motion}` | yank Nmove text \[into register x\] | Supported | `y` |
| `yy` | yank N lines \[into register x\] | Supported | `yy` |
| `<Del>` | same as "x" | Supported | `<Del>` |
| `[P` | same as "\[p" | Supported | `[P` |
| `[p` | like "P", but adjust indent to current line | Supported | `[p` |
| `]P` | same as "\[p" | Supported | `]P` |
| `]p` | like "p", but adjust indent to current line | Supported | `]p` |
| `gP` | put the text \[from register x\] before the cursor N times, leave the cursor after it | Supported | `gP` |
| `gp` | put the text \[from register x\] after the cursor N times, leave the cursor after it | Supported | `gp` |
| `Y` | yank to the end of the line; mapped to "y$" | Supported | `Y-default` |

### Normal mode: repeat

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `U` | undo all latest changes on one line | Supported | `U` |
| `<Undo>` | same as "u" | Supported | `<Undo>` |
| `g+` | go to newer text state N times | Supported | `g+` |
| `g-` | go to older text state N times | Supported | `g-` |

### Normal mode: replace

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `R` | enter replace mode: overtype existing characters, repeat the entered text N-1 times | Supported | `R` |
| `gR` | enter Virtual Replace mode | Supported | `gR` |
| `gr{char}` | virtual replace N chars with \{char\} | Supported | `gr` |

### Normal mode: scroll

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-B` | scroll N screens Backwards | Supported | `CTRL-B` |
| `CTRL-D` | scroll Down N lines (default: half a screen) | Supported | `CTRL-D` |
| `CTRL-E` | scroll N lines upwards (N lines Extra) | Supported | `CTRL-E` |
| `CTRL-F` | scroll N screens Forward | Supported | `CTRL-F` |
| `<S-NL>` | same as CTRL-F | Supported | `<S-NL>` |
| `<S-CR>` | same as CTRL-F | Supported | `<S-CR>` |
| `CTRL-U` | scroll N lines Upwards (default: half a screen) | Supported | `CTRL-U` |
| `CTRL-Y` | scroll N lines downwards | Supported | `CTRL-Y` |
| `<S-+>` | same as CTRL-F | Supported | `<S-Plus>` |
| `<S-->` | same as CTRL-B | Supported | `<S-Minus>` |
| `<PageDown>` | same as CTRL-F | Supported | `<PageDown>` |
| `<PageUp>` | same as CTRL-B | Supported | `<PageUp>` |
| `<S-Down>` | same as CTRL-F | Supported | `<S-Down>` |
| `<S-Up>` | same as CTRL-B | Supported | `<S-Up>` |
| `z<CR>` | redraw, cursor line to top of window, cursor on first non-blank | Supported | `z<CR>` |
| `z+` | cursor on line N (default line below window), otherwise like "z\<CR\>" | Supported | `z+` |
| `z-` | redraw, cursor line at bottom of window, cursor on first non-blank | Supported | `z-` |
| `z.` | redraw, cursor line to center of window, cursor on first non-blank | Supported | `z.` |
| `zH` | when 'wrap' off scroll half a screenwidth to the right | Supported | `zH` |
| `zL` | when 'wrap' off scroll half a screenwidth to the left | Supported | `zL` |
| `z^` | cursor on line N (default line above window), otherwise like "z-" | Supported | `z^` |
| `zb` | redraw, cursor line at bottom of window | Supported | `zb` |
| `ze` | when 'wrap' off scroll horizontally to position the cursor at the end (right side) of the screen | Supported | `ze` |
| `zh` | when 'wrap' off scroll screen N characters to the right | Supported | `zh` |
| `zl` | when 'wrap' off scroll screen N characters to the left | Supported | `zl` |
| `zs` | when 'wrap' off scroll horizontally to position the cursor at the start (left side) of the screen | Supported | `zs` |
| `zt` | redraw, cursor line at top of window | Supported | `zt` |
| `zz` | redraw, cursor line at center of window | Supported | `zz` |
| `z<Left>` | same as "zh" | Supported | `z<Left>` |
| `z<Right>` | same as "zl" | Supported | `z<Right>` |

### Normal mode: search

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `#` | search backward for the Nth occurrence of the ident under the cursor | Supported | `#` |
| `*` | search forward for the Nth occurrence of the ident under the cursor | Supported | `star` |
| `/{pattern}<CR>` | search forward for the Nth occurrence of \{pattern\} | Supported | `/` |
| `/<CR>` | search forward for \{pattern\} of last search | Supported | `/<CR>` |
| `?{pattern}<CR>` | search backward for the Nth previous occurrence of \{pattern\} | Supported | `?` |
| `?<CR>` | search backward for \{pattern\} of last search | Supported | `?<CR>` |
| `N` | repeat the latest '/' or '?' N times in opposite direction | Supported | `N` |
| `n` | repeat the latest '/' or '?' N times | Supported | `n` |
| `g#` | like "#", but without using "\\\<" and "\\\>" | Supported | `g#` |
| `g*` | like "\*", but without using "\\\<" and "\\\>" | Supported | `gstar` |
| `gD` | go to definition of word under the cursor in current file | Supported | `gD` |
| `gN` | find the previous match with the last used search pattern and Visually select it | Supported | `gN` |
| `gd` | go to definition of word under the cursor in current function | Supported | `gd` |
| `gn` | find the next match with the last used search pattern and Visually select it | Supported | `gn` |

### Normal mode: substitute

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `g&` | repeat last ":s" on all lines | Supported | `g&` |
| `&` | repeat last :s with the same flags; mapped to ":\&\&\<CR\>" | Supported | `&-default` |

### Normal mode: tabs

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-<Tab>` | same as \`g\<Tab\>\` : go to last accessed tab page | Supported | `CTRL-<Tab>` |
| `<C-Tab>` | same as "g\<Tab\>" | Supported | `<C-Tab>` |
| `CTRL-W T` | move current window to a new tab page | Supported | `CTRL-W_T` |
| `CTRL-W g t` | same as \`gt\`: go to next tab page | Supported | `CTRL-W_gt` |
| `CTRL-W g T` | same as \`gT\`: go to previous tab page | Supported | `CTRL-W_gT` |
| `CTRL-W g <Tab>` | same as \|g\<Tab\>\|: go to last accessed tab page | Supported | `CTRL-W_g<Tab>` |
| `gT` | go to the previous tab page | Supported | `gT` |
| `gt` | go to the next tab page | Supported | `gt` |
| `g<Tab>` | go to last accessed tab page | Supported | `g<Tab>` |

### Normal mode: visual-block

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-V` | start blockwise Visual mode | Supported | `CTRL-V` |
| `zp` | paste in block-mode without trailing spaces | Supported | `zp` |
| `zP` | paste in block-mode without trailing spaces | Supported | `zP` |
| `zy` | yank without trailing spaces | Supported | `zy` |

### Normal mode: visual

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `V` | start linewise Visual mode | Supported | `V` |
| `v` | start charwise Visual mode | Supported | `v` |
| `gv` | reselect the previous Visual area | Supported | `gv` |

### Normal mode: windows

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-W {char}` | window commands, see \|CTRL-W\| | Supported | `CTRL-W` |
| `CTRL-W CTRL-B` | same as "CTRL-W b" | Supported | `CTRL-W_CTRL-B` |
| `CTRL-W CTRL-C` | same as "CTRL-W c" | Supported | `CTRL-W_CTRL-C` |
| `CTRL-W CTRL-G` | same as "CTRL-W g .." | Supported |  |
| `CTRL-W CTRL-H` | same as "CTRL-W h" | Supported | `CTRL-W_CTRL-H` |
| `CTRL-W CTRL-J` | same as "CTRL-W j" | Supported | `CTRL-W_CTRL-J` |
| `CTRL-W CTRL-K` | same as "CTRL-W k" | Supported | `CTRL-W_CTRL-K` |
| `CTRL-W CTRL-L` | same as "CTRL-W l" | Supported | `CTRL-W_CTRL-L` |
| `CTRL-W CTRL-N` | same as "CTRL-W n" | Supported | `CTRL-W_CTRL-N` |
| `CTRL-W CTRL-O` | same as "CTRL-W o" | Supported | `CTRL-W_CTRL-O` |
| `CTRL-W CTRL-P` | same as "CTRL-W p" | Supported | `CTRL-W_CTRL-P` |
| `CTRL-W CTRL-Q` | same as "CTRL-W q" | Supported | `CTRL-W_CTRL-Q` |
| `CTRL-W CTRL-R` | same as "CTRL-W r" | Supported | `CTRL-W_CTRL-R` |
| `CTRL-W CTRL-S` | same as "CTRL-W s" | Supported | `CTRL-W_CTRL-S` |
| `CTRL-W CTRL-T` | same as "CTRL-W t" | Supported | `CTRL-W_CTRL-T` |
| `CTRL-W CTRL-V` | same as "CTRL-W v" | Supported | `CTRL-W_CTRL-V` |
| `CTRL-W CTRL-W` | same as "CTRL-W w" | Supported | `CTRL-W_CTRL-W` |
| `CTRL-W CTRL-X` | same as "CTRL-W x" | Supported | `CTRL-W_CTRL-X` |
| `CTRL-W CTRL-Z` | same as "CTRL-W z" | Excluded: Closes the preview window, the same as `CTRL-W z` (`:help CTRL-W_CTRL-Z`). The spec's Implementation Decisions exclude the preview window by name: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." (design-04/A5). | `CTRL-W_CTRL-Z` |
| `CTRL-W CTRL-^` | same as "CTRL-W ^" | Supported | `CTRL-W_CTRL-^` |
| `CTRL-W CTRL-_` | same as "CTRL-W \_" | Supported | `CTRL-W_CTRL-_` |
| `CTRL-W +` | increase current window height N lines | Supported | `CTRL-W_+` |
| `CTRL-W -` | decrease current window height N lines | Supported | `CTRL-W_-` |
| `CTRL-W <` | decrease current window width N columns | Supported | `CTRL-W_<` |
| `CTRL-W =` | make all windows the same height \& width | Supported | `CTRL-W_=` |
| `CTRL-W >` | increase current window width N columns | Supported | `CTRL-W_>` |
| `CTRL-W H` | move current window to the far left | Supported | `CTRL-W_H` |
| `CTRL-W J` | move current window to the very bottom | Supported | `CTRL-W_J` |
| `CTRL-W K` | move current window to the very top | Supported | `CTRL-W_K` |
| `CTRL-W L` | move current window to the far right | Supported | `CTRL-W_L` |
| `CTRL-W P` | go to preview window | Excluded: Goes to the preview window (`:help CTRL-W_P`). The spec's Implementation Decisions exclude the preview window by name: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." (design-04/A5). | `CTRL-W_P` |
| `CTRL-W R` | rotate windows upwards N times | Supported | `CTRL-W_R` |
| `CTRL-W S` | same as "CTRL-W s" | Supported | `CTRL-W_S` |
| `CTRL-W W` | go to N previous window (wrap around) | Supported | `CTRL-W_W` |
| `CTRL-W ^` | split current window and edit alternate file N | Supported | `CTRL-W_^` |
| `CTRL-W _` | set current window height to N (default: very high) | Supported | `CTRL-W__` |
| `CTRL-W b` | go to bottom window | Supported | `CTRL-W_b` |
| `CTRL-W c` | close current window (like \|:close\|) | Supported | `CTRL-W_c` |
| `CTRL-W g }` | do a \|:ptjump\| to the tag under the cursor | Excluded: Shows the tag under the cursor in the preview window, as `:ptjump` does (`:help CTRL-W_g}`). The spec's Implementation Decisions exclude the preview window by name: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." (design-04/A5). | `CTRL-W_g}` |
| `CTRL-W h` | go to Nth left window (stop at first window) | Supported | `CTRL-W_h` |
| `CTRL-W j` | go N windows down (stop at last window) | Supported | `CTRL-W_j` |
| `CTRL-W k` | go N windows up (stop at first window) | Supported | `CTRL-W_k` |
| `CTRL-W l` | go to Nth right window (stop at last window) | Supported | `CTRL-W_l` |
| `CTRL-W n` | open new window, N lines high | Supported | `CTRL-W_n` |
| `CTRL-W o` | close all but current window (like \|:only\|) | Supported | `CTRL-W_o` |
| `CTRL-W p` | go to previous (last accessed) window | Supported | `CTRL-W_p` |
| `CTRL-W q` | quit current window (like \|:quit\|) | Supported | `CTRL-W_q` |
| `CTRL-W r` | rotate windows downwards N times | Supported | `CTRL-W_r` |
| `CTRL-W s` | split current window in two parts, new window N lines high | Supported | `CTRL-W_s` |
| `CTRL-W t` | go to top window | Supported | `CTRL-W_t` |
| `CTRL-W v` | split current window vertically, new window N columns wide | Supported | `CTRL-W_v` |
| `CTRL-W w` | go to N next window (wrap around) | Supported | `CTRL-W_w` |
| `CTRL-W x` | exchange current window with window N (default: next window) | Supported | `CTRL-W_x` |
| `CTRL-W z` | close preview window | Excluded: Closes the preview window (`:help CTRL-W_z`). The spec's Implementation Decisions exclude the preview window by name: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." (design-04/A5). | `CTRL-W_z` |
| `CTRL-W \|` | set window width to N columns | Supported | `CTRL-W_bar` |
| `CTRL-W }` | show tag under cursor in preview window | Excluded: Shows the tag under the cursor in the preview window, as `:ptag` does (`:help CTRL-W_}`). The spec's Implementation Decisions exclude the preview window by name: "The preview window (`CTRL-W z`, `P`, `}`, `g }`, `:pclose`, `:ptag`) is Excluded." (design-04/A5). | `CTRL-W_}` |
| `CTRL-W <Down>` | same as "CTRL-W j" | Supported | `CTRL-W_<Down>` |
| `CTRL-W <Up>` | same as "CTRL-W k" | Supported | `CTRL-W_<Up>` |
| `CTRL-W <Left>` | same as "CTRL-W h" | Supported | `CTRL-W_<Left>` |
| `CTRL-W <Right>` | same as "CTRL-W l" | Supported | `CTRL-W_<Right>` |
| `z{height}<CR>` | redraw, make window \{height\} lines high | Supported | `zN<CR>` |

## Operator-pending mode

### Operator-pending mode: language

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `gc` | text object for the largest contiguous block of non-blank commented lines around the cursor | Supported | `o_gc-default` |

### Operator-pending mode: textobjects

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `a"` | double quoted string | Supported | `v_aquote` |
| `a'` | single quoted string | Supported | `v_a'` |
| `a(` | same as ab | Supported | `v_a(` |
| `a)` | same as ab | Supported | `v_a)` |
| `a<` | "a \<\>" from '\<' to the matching '\>' | Supported | `v_a<` |
| `a>` | same as a\< | Supported | `v_a>` |
| `aB` | "a Block" from \`\[\{\` to \`\]\}\` (with brackets) | Supported | `v_aB` |
| `aW` | "a WORD" (with white space) | Supported | `v_aW` |
| `a[` | "a \[\]" from '\[' to the matching '\]' | Supported | `v_a[` |
| `a]` | same as a\[ | Supported | `v_a]` |
| `` a` `` | string in backticks | Supported | `` v_a` `` |
| `ab` | "a block" from "\[(" to "\])" (with braces) | Supported | `v_ab` |
| `ap` | "a paragraph" (with white space) | Supported | `v_ap` |
| `as` | "a sentence" (with white space) | Supported | `v_as` |
| `at` | "a tag block" (with white space) | Supported | `v_at` |
| `aw` | "a word" (with white space) | Supported | `v_aw` |
| `a{` | same as aB | Supported | `v_a{` |
| `a}` | same as aB | Supported | `v_a}` |
| `i"` | double quoted string without the quotes | Supported | `v_iquote` |
| `i'` | single quoted string without the quotes | Supported | `v_i'` |
| `i(` | same as ib | Supported | `v_i(` |
| `i)` | same as ib | Supported | `v_i)` |
| `i<` | "inner \<\>" from '\<' to the matching '\>' | Supported | `v_i<` |
| `i>` | same as i\< | Supported | `v_i>` |
| `iB` | "inner Block" from \`\[\{\` and \`\]\}\` | Supported | `v_iB` |
| `iW` | "inner WORD" | Supported | `v_iW` |
| `i[` | "inner \[\]" from '\[' to the matching '\]' | Supported | `v_i[` |
| `i]` | same as i\[ | Supported | `v_i]` |
| `` i` `` | string in backticks without the backticks | Supported | `` v_i` `` |
| `ib` | "inner block" from "\[(" to "\])" | Supported | `v_ib` |
| `ip` | "inner paragraph" | Supported | `v_ip` |
| `is` | "inner sentence" | Supported | `v_is` |
| `it` | "inner tag block" | Supported | `v_it` |
| `iw` | "inner word" | Supported | `v_iw` |
| `i{` | same as iB | Supported | `v_i{` |
| `i}` | same as iB | Supported | `v_i}` |

### Operator-pending mode: visual-block

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-V` | force operator to work blockwise | Supported | `o_CTRL-V` |

### Operator-pending mode: visual

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `v` | force operator to work charwise | Supported | `o_v` |
| `V` | force operator to work linewise | Supported | `o_V` |

## Visual mode

### Visual mode: ex

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `:` | start a command-line with the highlighted lines as a range | Supported | `v_:` |

### Visual mode: language

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `gc` | comment or uncomment the selected line(s) | Supported | `v_gc-default` |

### Visual mode: lsp

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-]` | jump to highlighted tag | Supported | `v_CTRL-]` |
| `K` | run 'keywordprg' on the highlighted area | Supported | `v_K` |
| `gra` | select a code action available for the highlighted area (vim.lsp.buf.code\_action()) | Supported | `gra` |

### Visual mode: macros

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `Q` | in linewise Visual mode, repeat the last recorded register for each selected line | Supported | `v_Q-default` |
| `@{0-9a-z".=*+}` | in linewise Visual mode, execute the contents of the register for each selected line | Supported | `v_@-default` |

### Visual mode: search

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `#` | search backward for the current selection | Supported | `v_#-default` |
| `*` | search forward for the current selection | Supported | `v_star-default` |

### Visual mode: visual-block

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-V` | make Visual mode blockwise or stop Visual mode | Supported | `v_CTRL-V` |
| `A` | block mode: append same text in all lines, after the highlighted area | Supported | `v_b_A` |
| `I` | block mode: insert same text in all lines, before the highlighted area | Supported | `v_b_I` |
| `O` | move horizontally to other corner of area | Supported | `v_O` |

### Visual mode: visual

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-\ CTRL-N` | stop Visual mode | Supported | `v_CTRL-\_CTRL-N` |
| `CTRL-\ CTRL-G` | go to Normal mode | Supported | `v_CTRL-\_CTRL-G` |
| `CTRL-A` | add N to number in highlighted text | Supported | `v_CTRL-A` |
| `CTRL-C` | stop Visual mode | Supported | `v_CTRL-C` |
| `CTRL-G` | toggle between Visual mode and Select mode | Excluded: Switches from Visual mode to Select mode (`:help v_CTRL-G`). The spec's Out of Scope covers it with Select mode: "Spell checking; diff mode; the built-in terminal and Terminal mode; Select mode; Ex mode; sessions and views; `langmap`, right-to-left, GUI-only keys; netrw." (design-02/A11). | `v_CTRL-G` |
| `<BS>` | Select mode: delete highlighted area | Supported | `v_<BS>` |
| `CTRL-H` | same as \<BS\> | Supported | `v_CTRL-H` |
| `CTRL-O` | switch from Select to Visual mode for one command | Supported | `v_CTRL-O` |
| `CTRL-X` | subtract N from number in highlighted text | Supported | `v_CTRL-X` |
| `<Esc>` | stop Visual mode | Supported | `v_<Esc>` |
| `!{filter}` | filter the highlighted lines through the external command \{filter\} | Supported | `v_!` |
| `<` | shift the highlighted lines one 'shiftwidth' left | Supported | `v_<` |
| `=` | filter the highlighted lines through the external program given with the 'equalprg' option | Supported | `v_=` |
| `>` | shift the highlighted lines one 'shiftwidth' right | Supported | `v_>` |
| `C` | delete the highlighted lines and start insert | Supported | `v_C` |
| `D` | delete the highlighted lines | Supported | `v_D` |
| `J` | join the highlighted lines | Supported | `v_J` |
| `P` | replace highlighted area with register contents; registers are unchanged | Supported | `v_P` |
| `R` | delete the highlighted lines and start insert | Supported | `v_R` |
| `S` | delete the highlighted lines and start insert | Supported | `v_S` |
| `U` | make highlighted area uppercase | Supported | `v_U` |
| `V` | make Visual mode linewise or stop Visual mode | Supported | `v_V` |
| `X` | delete the highlighted lines | Supported | `v_X` |
| `Y` | yank the highlighted lines | Supported | `v_Y` |
| `a"` | extend highlighted area with a double quoted string | Supported | `v_aquote` |
| `a'` | extend highlighted area with a single quoted string | Supported | `v_a'` |
| `a(` | same as ab | Supported | `v_a(` |
| `a)` | same as ab | Supported | `v_a)` |
| `a<` | extend highlighted area with a \<\> block | Supported | `v_a<` |
| `a>` | same as a\< | Supported | `v_a>` |
| `aB` | extend highlighted area with a \{\} block | Supported | `v_aB` |
| `aW` | extend highlighted area with "a WORD" | Supported | `v_aW` |
| `a[` | extend highlighted area with a \[\] block | Supported | `v_a[` |
| `a]` | same as a\[ | Supported | `v_a]` |
| `` a` `` | extend highlighted area with a backtick quoted string | Supported | `` v_a` `` |
| `ab` | extend highlighted area with a () block | Supported | `v_ab` |
| `ap` | extend highlighted area with a paragraph | Supported | `v_ap` |
| `as` | extend highlighted area with a sentence | Supported | `v_as` |
| `at` | extend highlighted area with a tag block | Supported | `v_at` |
| `aw` | extend highlighted area with "a word" | Supported | `v_aw` |
| `a{` | same as aB | Supported | `v_a{` |
| `a}` | same as aB | Supported | `v_a}` |
| `c` | delete highlighted area and start insert | Supported | `v_c` |
| `d` | delete highlighted area | Supported | `v_d` |
| `g CTRL-A` | add N to number in highlighted text | Supported | `v_g_CTRL-A` |
| `g CTRL-X` | subtract N from number in highlighted text | Supported | `v_g_CTRL-X` |
| `gJ` | join the highlighted lines without inserting spaces | Supported | `v_gJ` |
| `gq` | format the highlighted lines | Supported | `v_gq` |
| `gv` | exchange current and previous highlighted area | Supported | `v_gv` |
| `i"` | extend highlighted area with a double quoted string (without quotes) | Supported | `v_iquote` |
| `i'` | extend highlighted area with a single quoted string (without quotes) | Supported | `v_i'` |
| `i(` | same as ib | Supported | `v_i(` |
| `i)` | same as ib | Supported | `v_i)` |
| `i<` | extend highlighted area with inner \<\> block | Supported | `v_i<` |
| `i>` | same as i\< | Supported | `v_i>` |
| `iB` | extend highlighted area with inner \{\} block | Supported | `v_iB` |
| `iW` | extend highlighted area with "inner WORD" | Supported | `v_iW` |
| `i[` | extend highlighted area with inner \[\] block | Supported | `v_i[` |
| `i]` | same as i\[ | Supported | `v_i]` |
| `` i` `` | extend highlighted area with a backtick quoted string (without the backticks) | Supported | `` v_i` `` |
| `ib` | extend highlighted area with inner () block | Supported | `v_ib` |
| `ip` | extend highlighted area with inner paragraph | Supported | `v_ip` |
| `is` | extend highlighted area with inner sentence | Supported | `v_is` |
| `it` | extend highlighted area with inner tag block | Supported | `v_it` |
| `iw` | extend highlighted area with "inner word" | Supported | `v_iw` |
| `i{` | same as iB | Supported | `v_i{` |
| `i}` | same as iB | Supported | `v_i}` |
| `o` | move cursor to other corner of area | Supported | `v_o` |
| `p` | replace highlighted area with register contents; deleted text in unnamed register | Supported | `v_p` |
| `r` | replace highlighted area with a character | Supported | `v_r` |
| `s` | delete highlighted area and start insert | Supported | `v_s` |
| `u` | make highlighted area lowercase | Supported | `v_u` |
| `v` | make Visual mode charwise or stop Visual mode | Supported | `v_v` |
| `x` | delete the highlighted area | Supported | `v_x` |
| `y` | yank the highlighted area | Supported | `v_y` |
| `~` | swap case for the highlighted area | Supported | `v_~` |

## Insert mode

### Insert mode: completion

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-N` | find next match for keyword in front of the cursor | Supported | `i_CTRL-N` |
| `CTRL-P` | find previous match for keyword in front of the cursor | Supported | `i_CTRL-P` |
| `CTRL-X {mode}` | enter CTRL-X sub mode, see \|i\_CTRL-X\_index\| | Supported | `i_CTRL-X` |
| `CTRL-X CTRL-D` | complete defined identifiers | Excluded: Completes names of definitions found through the `define` and `include` options (`:help i_CTRL-X_CTRL-D`). The spec's Implementation Decisions exclude the define source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). After `CTRL-X` the key is taken and finds nothing, as the Oracle's finds nothing where its source is empty. | `i_CTRL-X_CTRL-D` |
| `CTRL-X CTRL-E` | scroll up | Supported | `i_CTRL-X_CTRL-E` |
| `CTRL-X CTRL-F` | complete file names | Supported | `i_CTRL-X_CTRL-F` |
| `CTRL-X CTRL-I` | complete identifiers | Excluded: The current-buffer keyword portion works, including with no include file. Traversing included files via `include` and `path` remains excluded (design-04/A4; fix1-01/A1). | `i_CTRL-X_CTRL-I` |
| `CTRL-X CTRL-K` | complete identifiers from dictionary | Excluded: Completes keywords of the files of the `dictionary` option (`:help i_CTRL-X_CTRL-K`). The spec's Implementation Decisions exclude the dictionary source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). After `CTRL-X` the key is taken and finds nothing, as the Oracle's finds nothing where its source is empty. | `i_CTRL-X_CTRL-K` |
| `CTRL-X CTRL-L` | complete whole lines | Supported | `i_CTRL-X_CTRL-L` |
| `CTRL-X CTRL-N` | next completion | Supported | `i_CTRL-X_CTRL-N` |
| `CTRL-X CTRL-O` | omni completion | Supported | `i_CTRL-X_CTRL-O` |
| `CTRL-X CTRL-P` | previous completion | Supported | `i_CTRL-X_CTRL-P` |
| `CTRL-X CTRL-S` | spelling suggestions | Excluded: Completes with spelling suggestions (`:help i_CTRL-X_s`). The spec's Implementation Decisions exclude the spell source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). After `CTRL-X` the key is taken and finds nothing, as the Oracle's finds nothing where its source is empty. | `i_CTRL-X_CTRL-S` |
| `CTRL-X CTRL-T` | complete identifiers from thesaurus | Excluded: Completes keywords of the files of the `thesaurus` option (`:help i_CTRL-X_CTRL-T`). The spec's Implementation Decisions exclude the thesaurus source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). After `CTRL-X` the key is taken and finds nothing, as the Oracle's finds nothing where its source is empty. | `i_CTRL-X_CTRL-T` |
| `CTRL-X CTRL-Y` | scroll down | Supported | `i_CTRL-X_CTRL-Y` |
| `CTRL-X CTRL-U` | complete with 'completefunc' | Excluded: Completes with the function of the `completefunc` option (`:help i_CTRL-X_CTRL-U`). The spec's Implementation Decisions exclude the user function source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). There is no such option. What the key completes with is the language server of the buffer: it opens the server's completion menu, whose items carry their edits and snippets (`helix-term/tests/test/vim/served.rs::ctrl_x_ctrl_u_opens_the_menu_of_the_language_server`). With no language server it is `E764: Option 'completefunc' is not set`, as in the Oracle with no function set. | `i_CTRL-X_CTRL-U` |
| `CTRL-X CTRL-V` | complete like in : command line | Excluded: Known Ex command names complete. The full context-sensitive Vim command-line source, including arguments, remains excluded (design-04/A4; fix1-01/A1). | `i_CTRL-X_CTRL-V` |
| `CTRL-X CTRL-Z` | stop completion, keeping the text as-is | Supported | `i_CTRL-X_CTRL-Z` |
| `CTRL-X CTRL-]` | complete tags | Excluded: Completes tags of the `tags` files (`:help i_CTRL-X_CTRL-]`). The spec's Implementation Decisions exclude the tag source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). After `CTRL-X` the key is taken and finds nothing, as the Oracle's finds nothing where its source is empty. | `i_CTRL-X_CTRL-]` |
| `CTRL-X s` | spelling suggestions | Excluded: Completes with spelling suggestions (`:help i_CTRL-X_s`). The spec's Implementation Decisions exclude the spell source by name: "Excluded: dictionary, thesaurus, include, define, tag, Vim command line, user function and spell sources." (design-04/A4). After `CTRL-X` the key is taken and finds nothing, as the Oracle's finds nothing where its source is empty. | `i_CTRL-X_s` |

### Insert mode: help

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<F1>` | same as \<Help\> | Supported | `i_<F1>` |
| `<Help>` | stop insert mode and display help window | Supported | `i_<Help>` |

### Insert mode: insert

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-@` | insert previously inserted text and stop insert | Supported | `i_CTRL-@` |
| `CTRL-A` | insert previously inserted text | Supported | `i_CTRL-A` |
| `CTRL-C` | quit insert mode, without checking for abbreviation | Supported | `i_CTRL-C` |
| `CTRL-D` | delete one shiftwidth of indent in the current line | Supported | `i_CTRL-D` |
| `CTRL-E` | insert the character which is below the cursor | Supported | `i_CTRL-E` |
| `CTRL-G CTRL-J` | line down, to column where inserting started | Supported | `i_CTRL-G_j` |
| `CTRL-G j` | line down, to column where inserting started | Supported | `i_CTRL-G_j` |
| `CTRL-G <Down>` | line down, to column where inserting started | Supported | `i_CTRL-G_j` |
| `CTRL-G CTRL-K` | line up, to column where inserting started | Supported | `i_CTRL-G_k` |
| `CTRL-G k` | line up, to column where inserting started | Supported | `i_CTRL-G_k` |
| `CTRL-G <Up>` | line up, to column where inserting started | Supported | `i_CTRL-G_k` |
| `CTRL-G u` | start new undoable edit | Supported | `i_CTRL-G_u` |
| `CTRL-G U` | don't break undo with next cursor movement | Supported | `i_CTRL-G_U` |
| `<BS>` | delete character before the cursor | Supported | `i_<BS>` |
| `CTRL-H` | same as \<BS\> | Supported | `i_CTRL-H` |
| `<Tab>` | insert a \<Tab\> character | Supported | `i_<Tab>` |
| `CTRL-I` | same as \<Tab\> | Supported | `i_CTRL-I` |
| `<NL>` | same as \<CR\> | Supported | `i_<NL>` |
| `CTRL-J` | same as \<CR\> | Supported | `i_CTRL-J` |
| `<CR>` | begin new line | Supported | `i_<CR>` |
| `CTRL-M` | same as \<CR\> | Supported | `i_CTRL-M` |
| `CTRL-O` | execute a single command and return to insert mode | Supported | `i_CTRL-O` |
| `CTRL-R {register}` | insert the contents of a register | Supported | `i_CTRL-R` |
| `CTRL-R CTRL-R {register}` | insert the contents of a register literally | Supported | `i_CTRL-R_CTRL-R` |
| `CTRL-R CTRL-O {register}` | insert the contents of a register literally and don't auto-indent | Supported | `i_CTRL-R_CTRL-O` |
| `CTRL-R CTRL-P {register}` | insert the contents of a register literally and fix indent. | Supported | `i_CTRL-R_CTRL-P` |
| `CTRL-T` | insert one shiftwidth of indent in current line | Supported | `i_CTRL-T` |
| `CTRL-Y` | insert the character which is above the cursor | Supported | `i_CTRL-Y` |
| `<Esc>` | end insert mode | Supported | `i_<Esc>` |
| `CTRL-[` | same as \<Esc\> | Supported | `i_CTRL-[` |
| `CTRL-\ CTRL-N` | go to Normal mode | Supported | `i_CTRL-\_CTRL-N` |
| `CTRL-\ CTRL-G` | go to Normal mode | Supported | `i_CTRL-\_CTRL-G` |
| `CTRL-^` | toggle use of \|:lmap\| mappings | Supported | `i_CTRL-^` |
| `CTRL-_` | When 'allowrevins' set: toggle 'revins' | Supported | `i_CTRL-_` |
| `0 CTRL-D` | delete all indent in the current line | Supported | `i_0_CTRL-D` |
| `^ CTRL-D` | delete all indent in the current line, restore it in the next line | Supported | `i_^_CTRL-D` |
| `<Del>` | delete character under the cursor | Supported | `i_<Del>` |
| `<Left>` | cursor one character left | Supported | `i_<Left>` |
| `<S-Left>` | cursor one word left | Supported | `i_<S-Left>` |
| `<C-Left>` | cursor one word left | Supported | `i_<C-Left>` |
| `<Right>` | cursor one character right | Supported | `i_<Right>` |
| `<S-Right>` | cursor one word right | Supported | `i_<S-Right>` |
| `<C-Right>` | cursor one word right | Supported | `i_<C-Right>` |
| `<Up>` | cursor one line up | Supported | `i_<Up>` |
| `<S-Up>` | same as \<PageUp\> | Supported | `i_<S-Up>` |
| `<Down>` | cursor one line down | Supported | `i_<Down>` |
| `<S-Down>` | same as \<PageDown\> | Supported | `i_<S-Down>` |
| `<Home>` | cursor to start of line | Supported | `i_<Home>` |
| `<C-Home>` | cursor to start of file | Supported | `i_<C-Home>` |
| `<End>` | cursor past end of line | Supported | `i_<End>` |
| `<C-End>` | cursor past end of file | Supported | `i_<C-End>` |
| `<PageUp>` | one screenful backward | Supported | `i_<PageUp>` |
| `<PageDown>` | one screenful forward | Supported | `i_<PageDown>` |
| `CTRL-U` | delete all entered characters in the current line; sets a new undo point before deleting | Supported | `i_CTRL-U-default` |
| `CTRL-W` | delete word before the cursor; sets a new undo point before deleting | Supported | `i_CTRL-W-default` |

### Insert mode: lsp

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-S` | display signature information about the symbol under the cursor (vim.lsp.buf.signature\_help()) | Supported | `i_CTRL-S` |

### Insert mode: mapping

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-]` | trigger abbreviation | Supported | `i_CTRL-]` |

### Insert mode: misc

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<LeftMouse>` | cursor at mouse click | Supported | `i_<LeftMouse>` |
| `<ScrollWheelDown>` | move window three lines down | Supported | `i_<ScrollWheelDown>` |
| `<S-ScrollWheelDown>` | move window one page down | Supported | `i_<S-ScrollWheelDown>` |
| `<ScrollWheelUp>` | move window three lines up | Supported | `i_<ScrollWheelUp>` |
| `<S-ScrollWheelUp>` | move window one page up | Supported | `i_<S-ScrollWheelUp>` |
| `<ScrollWheelLeft>` | move window six columns left | Supported | `i_<ScrollWheelLeft>` |
| `<S-ScrollWheelLeft>` | move window one page left | Supported | `i_<S-ScrollWheelLeft>` |
| `<ScrollWheelRight>` | move window six columns right | Supported | `i_<ScrollWheelRight>` |
| `<S-ScrollWheelRight>` | move window one page right | Supported | `i_<S-ScrollWheelRight>` |

### Insert mode: replace

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `{char1}<BS>{char2}` | enter digraph (only when 'digraph' option set) | Excluded: A digraph only while the option `digraph` is set (`:help i_digraph`); under `nvim --clean` it is off and `<BS>` between two characters deletes the first. The spec's list of options `:set` accepts does not have `digraph`, and its Implementation Decisions cover it: "Every other Oracle option that affects keys is fixed at its `nvim --clean` value and not settable (`completeopt`, `complete`, `jumpoptions`, `include`, `path`, `comments`, `cpoptions`, …)." (design-04/A6). `replace/digraph.toml` pins that the keys are no digraph; digraphs are typed with `CTRL-K`. | `i_digraph` |
| `CTRL-K {char1} {char2}` | enter digraph | Supported | `i_CTRL-K` |
| `CTRL-Q` | same as CTRL-V, unless used for terminal control flow | Supported | `i_CTRL-Q` |
| `CTRL-SHIFT-Q {char}` | like CTRL-Q unless \|tui-modifyOtherKeys\| is active | Supported | `i_CTRL-SHIFT-Q` |
| `CTRL-V {char}` | insert next non-digit literally | Supported | `i_CTRL-V` |
| `CTRL-SHIFT-V {char}` | like CTRL-V unless \|tui-modifyOtherKeys\| is active | Supported | `i_CTRL-SHIFT-V` |
| `CTRL-V {number}` | insert three digit decimal number as a single byte. | Supported | `i_CTRL-V_digit` |
| `<Insert>` | toggle Insert/Replace mode | Supported | `i_<Insert>` |

## Insert mode, with the popup menu shown

### Insert mode, with the popup menu shown: completion

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-E` | stop completion and go back to original text | Supported | `complete_CTRL-E` |
| `CTRL-Y` | accept selected match and stop completion | Supported | `complete_CTRL-Y` |
| `CTRL-L` | insert one character from the current match | Supported |  |
| `<CR>` | insert currently selected match | Supported |  |
| `<BS>` | delete one character and redo search | Supported |  |
| `CTRL-H` | same as \<BS\> | Supported |  |
| `<Up>` | select the previous match | Supported |  |
| `<Down>` | select the next match | Supported |  |
| `<PageUp>` | select a match several entries back | Supported |  |
| `<PageDown>` | select a match several entries forward | Supported |  |
| `other` | stop completion and insert the typed character | Supported |  |

## Command-line editing

### Command-line editing: cmdline

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-A` | do completion on the pattern in front of the cursor and insert all matches | Supported | `c_CTRL-A` |
| `CTRL-B` | cursor to begin of command-line | Supported | `c_CTRL-B` |
| `CTRL-C` | same as \<Esc\> | Supported | `c_CTRL-C` |
| `CTRL-D` | list completions that match the pattern in front of the cursor | Supported | `c_CTRL-D` |
| `CTRL-E` | cursor to end of command-line | Supported | `c_CTRL-E` |
| `CTRL-F` | default value for 'cedit': opens the command-line window; otherwise not used | Supported | `'cedit'` |
| `<BS>` | delete the character in front of the cursor | Supported | `c_<BS>` |
| `{char1} <BS> {char2}` | enter digraph when 'digraph' is on | Excluded: A digraph only while the option `digraph` is set (`:help c_digraph`); under `nvim --clean` it is off and `<BS>` between two characters deletes the first. The spec's list of options `:set` accepts does not have `digraph`, and its Implementation Decisions cover it: "Every other Oracle option that affects keys is fixed at its `nvim --clean` value and not settable (`completeopt`, `complete`, `jumpoptions`, `include`, `path`, `comments`, `cpoptions`, …)." (design-04/A6). `cmdline/delete.toml` pins what `<BS>` does between two characters; digraphs are typed with `CTRL-K`. | `c_digraph` |
| `CTRL-H` | same as \<BS\> | Supported | `c_CTRL-H` |
| `<Tab>` | if 'wildchar' is \<Tab\>: Do completion on the pattern in front of the cursor | Supported | `c_<Tab>` |
| `<S-Tab>` | same as CTRL-P | Supported | `c_<S-Tab>` |
| `'wildchar'` | Do completion on the pattern in front of the cursor (default: \<Tab\>) | Supported | `c_wildchar` |
| `CTRL-I` | same as \<Tab\> | Supported | `c_CTRL-I` |
| `<NL>` | same as \<CR\> | Supported | `c_<NL>` |
| `CTRL-J` | same as \<CR\> | Supported | `c_CTRL-J` |
| `CTRL-K {char1} {char2}` | enter digraph | Supported | `c_CTRL-K` |
| `CTRL-L` | do completion on the pattern in front of the cursor and insert the longest common part | Supported | `c_CTRL-L` |
| `<CR>` | execute entered command | Supported | `c_<CR>` |
| `CTRL-M` | same as \<CR\> | Supported | `c_CTRL-M` |
| `CTRL-N` | after using 'wildchar' with multiple matches: go to next match, otherwise: recall older command-line from history. | Supported | `c_CTRL-N` |
| `CTRL-P` | after using 'wildchar' with multiple matches: go to previous match, otherwise: recall older command-line from history. | Supported | `c_CTRL-P` |
| `CTRL-Q` | same as CTRL-V, unless it's used for terminal control flow | Supported | `c_CTRL-Q` |
| `CTRL-R {regname}` | insert the contents of a register or object under the cursor as if typed | Supported | `c_CTRL-R` |
| `CTRL-R CTRL-R {regname}` | insert the contents of a register or object under the cursor literally | Supported | `c_CTRL-R_CTRL-R` |
| `CTRL-R CTRL-O {regname}` | insert the contents of a register or object under the cursor literally | Supported | `c_CTRL-R_CTRL-O` |
| `CTRL-U` | remove all characters | Supported | `c_CTRL-U` |
| `CTRL-V` | insert next non-digit literally, insert three digit decimal number as a single byte. | Supported | `c_CTRL-V` |
| `CTRL-W` | delete the word in front of the cursor | Supported | `c_CTRL-W` |
| `CTRL-Y` | copy (yank) modeless selection | Supported |  |
| `<Esc>` | abandon command-line without executing it | Supported | `c_<Esc>` |
| `CTRL-[` | same as \<Esc\> | Supported | `c_CTRL-[` |
| `CTRL-\ CTRL-N` | go to Normal mode, abandon command-line | Supported | `c_CTRL-\_CTRL-N` |
| `CTRL-\ CTRL-G` | go to Normal mode, abandon command-line | Supported | `c_CTRL-\_CTRL-G` |
| `CTRL-\ e {expr}` | replace the command line with the result of \{expr\} | Excluded: Replaces the command line with the result of a Vimscript expression (`:help c_CTRL-\_e`). The spec's Implementation Decisions exclude it by name: "Vimscript is excluded: `:let`, `:if`, `:function`, `:autocmd`, `:source` of a vimrc, expressions, the `"=` register, `g@`/`operatorfunc`, `CTRL-\ e`." (design-02/A7). The same sentence covers `CTRL-R =`, the expression register, which is no entry of its own: `CTRL-R {regname}` is Supported for every other register and inserts nothing for `=`. | `c_CTRL-\_e` |
| `CTRL-^` | toggle use of \|:lmap\| mappings | Supported | `c_CTRL-^` |
| `<Del>` | delete the character under the cursor | Supported | `c_<Del>` |
| `<Left>` | cursor left | Supported | `c_<Left>` |
| `<S-Left>` | cursor one word left | Supported | `c_<S-Left>` |
| `<C-Left>` | cursor one word left | Supported | `c_<C-Left>` |
| `<Right>` | cursor right | Supported | `c_<Right>` |
| `<S-Right>` | cursor one word right | Supported | `c_<S-Right>` |
| `<C-Right>` | cursor one word right | Supported | `c_<C-Right>` |
| `<Up>` | recall previous command-line from history that matches pattern in front of the cursor | Supported | `c_<Up>` |
| `<S-Up>` | recall previous command-line from history | Supported | `c_<S-Up>` |
| `<Down>` | recall next command-line from history that matches pattern in front of the cursor | Supported | `c_<Down>` |
| `<S-Down>` | recall next command-line from history | Supported | `c_<S-Down>` |
| `<Home>` | cursor to start of command-line | Supported | `c_<Home>` |
| `<End>` | cursor to end of command-line | Supported | `c_<End>` |
| `<PageDown>` | same as \<S-Down\> | Supported | `c_<PageDown>` |
| `<PageUp>` | same as \<S-Up\> | Supported | `c_<PageUp>` |
| `<Insert>` | toggle insert/overstrike mode | Supported | `c_<Insert>` |

### Command-line editing: mapping

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-]` | trigger abbreviation | Supported | `c_CTRL-]` |

### Command-line editing: misc

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<LeftMouse>` | cursor at mouse click | Supported | `c_<LeftMouse>` |

### Command-line editing: search

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `CTRL-G` | next match when 'incsearch' is active | Supported | `c_CTRL-G` |
| `CTRL-T` | previous match when 'incsearch' is active | Supported | `c_CTRL-T` |

## Command-line, with the wildmenu shown

### Command-line, with the wildmenu shown: cmdline

| Keys | Description | Status | `:help` |
| --- | --- | --- | --- |
| `<Up>` | move up to parent | Supported |  |
| `<Down>` | move down to submenu | Supported |  |
| `<Left>` | select the previous match | Supported |  |
| `<Right>` | select the next match | Supported |  |
| `<CR>` | move into submenu when doing menu completion | Supported |  |
| `CTRL-E` | stop completion and go back to original text | Supported |  |
| `CTRL-Y` | accept selected match and stop completion | Supported |  |
| `other` | stop completion and insert the typed character | Supported |  |
| `<PageUp>` | select a match several entries back | Supported |  |
| `<PageDown>` | select a match several entries forward | Supported |  |
