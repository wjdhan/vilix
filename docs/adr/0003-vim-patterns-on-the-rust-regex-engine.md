# Vim patterns are translated onto the Rust regex engine

Search and substitute accept Vim pattern syntax, because vim muscle memory includes it and commands such as `*` generate it. We translate Vim patterns to the Rust regex engine Helix already uses instead of adding a backtracking engine. Constructs that engine cannot express (lookaround, backreferences inside a pattern, position atoms such as `\%V`) fail with an explicit "unsupported pattern" error and are recorded as exclusions.

## Considered Options

- **Keep Rust regex syntax for the user.** Rejected: breaks `*`, `\<word\>` and every substitute a vim user types from memory.
- **Add a second, backtracking regex engine.** Rejected for now: a large dependency and a second search path for a small set of constructs.
