# Syntax navigation

Vim motions such as `{` remain textual. To navigate by syntax tree instead, use the [Leader menu](./mappings.md#the-leader-menu). For example, `<Leader>]f` jumps to the next function and `<Leader>[f` to the previous one. `<Leader>to` selects the enclosing syntax node in Visual mode; `<Leader>ti` shrinks the area again. These commands need a grammar for the buffer's language.

## To the next or previous object

| Keys | Ex command | Goes to the start of the next / previous |
| --- | --- | --- |
| `<Leader>]f`, `<Leader>[f` | `:goto-next-function`, `:goto-previous-function` | function |
| `<Leader>]t`, `<Leader>[t` | `:goto-next-class`, `:goto-previous-class` | class or type definition |
| `<Leader>]a`, `<Leader>[a` | `:goto-next-argument`, `:goto-previous-argument` | argument or parameter |
| `<Leader>]c`, `<Leader>[c` | `:goto-next-comment`, `:goto-previous-comment` | comment |
| `<Leader>]T`, `<Leader>[T` | `:goto-next-test`, `:goto-previous-test` | test |
| `<Leader>]e`, `<Leader>[e` | `:goto-next-entry`, `:goto-previous-entry` | entry of a data structure |
| `<Leader>]x`, `<Leader>[x` | `:goto-next-xml-element`, `:goto-previous-xml-element` | (X)HTML element |

A count goes that many objects on, `Ctrl-o` goes back, and `<Leader>.` repeats the motion. The objects are the ones the textobject query of the language captures, the same as for the [Text objects](./textobjects.md) `af`, `ac`, `aa`, `aC`, `aT`, `ae` and `ax`: so `<Leader>]f` followed by `vaf` selects the function the cursor went to.

In Visual mode these motions take whole objects in. Going forward, the area reaches to the last character of the next object: `v<Leader>]f<Leader>]f` selects from the cursor through the second function after it. Going back from there gives the last function up again, and the area ends with the one before it. An object that ends before the place the area was started from is gone backwards to: the area then reaches from that place back to the first character of the object.

## The matching bracket

`%` is Vim's and matches brackets by the text. `<Leader>tm` (`:match-brackets`) asks the syntax tree: a bracket in a string or a comment matches none, and from inside a pair the cursor goes to the bracket that closes it. In a buffer with no grammar it matches by the text, from a bracket only.

## Symbols of the syntax tree

`<Leader>s` and `<Leader>S` list the symbols a language server reports, and those of the syntax tree where no server does. `:syntax-symbol-picker` and `:syntax-workspace-symbol-picker` always ask the syntax tree: they list what the tags query of the grammar finds, in the buffer and in the files of the workspace.
