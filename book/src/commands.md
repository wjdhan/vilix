# Commands

Ex commands are typed on the command line, which `:` opens in Normal and Visual mode. A command may take a range of lines before its name and arguments after it, as in `:10,20s/old/new/g`.

The table below lists every Ex command with its shorter names: a vim command by its whole name and by the shortest abbreviation the command line takes. It is generated from the command table of the editor. The same list is in the editor as `:help commands.txt`, and `:help :{name}` goes to one command.

A mapping runs an Ex command with `<Cmd>{command}<CR>`; see [Mappings](./mappings.md).

{{#include ./generated/typable-cmd.md}}
