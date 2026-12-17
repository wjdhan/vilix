# Command line

From Normal mode type `:`, an [Ex command](./commands.md), then Enter. Escape abandons the command. For example, `:w` writes the current buffer and `:%s/old/new/g` replaces every match in the buffer. From Visual mode, `:` starts with the range of the Visual area.

Type `/` or `?` to search forwards or backwards with a Vim pattern; `n` repeats the search. See [Stated deviations](./deviations.md) for unsupported pattern constructs.
