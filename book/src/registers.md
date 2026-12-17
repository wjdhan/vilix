# Registers

Yanks and deletes put text in registers. Prefix an Operator or put with a double quote and a register name: `"ayy` yanks the line into register a; `"ap` puts its contents after the cursor. Text retains its characterwise, linewise or blockwise type. Use `:registers` to inspect the contents.

To record keys in register a, type `qa`, perform the edit and press `q` in Normal mode. Play the recorded keys with `@a`; `@@` plays them again.

## Special registers

These registers hold what Vim puts in them. A put or Insert-mode `Ctrl-R` reads them by name.

| Register | Holds | Written by |
| --- | --- | --- |
| `"` | The register written last by a yank or a delete | every yank and delete |
| `0`, `1`–`9`, `-` | The last yank; the last deleted lines, oldest in `9`; the last delete inside a line | yanks and deletes that name no register |
| `/` | The last search pattern | a search, `:set-register / PATTERN`, `:copy-register a /` |
| `:` | The last command line, without its colon | entering a command line |
| `.` | The text inserted last | Insert mode |
| `%` | The name of the current file | read-only |
| `#` | The name of the alternate file | read-only |
| `_` | Nothing | whatever goes there is discarded |
| `+`, `*` | The system clipboard and the primary selection | need a clipboard provider |

A macro is recorded in the register you name (`qa`) and is the text of that register: `"ap` puts its keys. No register is always the last recorded macro: `Q` plays the register recorded last, and `@@` the one played last.

To number several places, or to put the text of each of several places next to it again, use the sources `indices` and `targets` of a [range session](usage.md).

## Commands on registers

| Command | Effect |
| --- | --- |
| `:registers`, `:display` | List the registers that hold something, with their type. |
| `:set-register a TEXT` | Give register a the text. `:set-register / PATTERN` makes the pattern the one `n` searches for. |
| `:copy-register a b` | Give register b the text and the type of register a. An uppercase second name appends. Any register can be copied from, for instance `:copy-register % +` copies the file name to the system clipboard. `%`, `#`, `.` and `:` cannot be copied to. |
| `:clear-register a` | Empty register a. With no name, empty every register, both clipboards included, and forget the last search pattern. |
| `:yank-diagnostic a` | Put the messages of the diagnostics under the cursor into register a, one per line; with no name, into the system clipboard. |
| `:show-clipboard-provider` | Show which clipboard provider the `+` and `*` registers use. |

`:set-register`, `:copy-register` and `:clear-register` leave the unnamed register showing the register it showed, unless they name `"` or the register it shows.
