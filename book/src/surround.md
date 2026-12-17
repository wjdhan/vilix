# Surround

To wrap a word in parentheses, place the cursor in the word and type `ysiw)`: `ys` takes a Motion or Text object, followed by the delimiter. Use `yss)` to wrap the current line. Inside a pair, `cs)]` changes parentheses to brackets; `ds]` removes the brackets. Each edit can be undone with `u` or repeated with `.`.

To wrap a Visual area, use `<Leader>s` followed by the delimiter.

A bracket names its pair from either side. `m` in place of the old delimiter stands for the nearest pair (`dsm`, `csm"`), and a count for the pair that many out (`2ds(`). With a grammar the nearest pair is the one the syntax tree has. `<CR>` as the new delimiter puts a line break before and after the text. The same pairs are the Text objects `am` and `im`: see [Text objects](./textobjects.md).
