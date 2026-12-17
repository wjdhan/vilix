# Native vim engine replaces the selection-first model

Vilix must match Neovim's key behaviour completely, including counts, registers with a type, operator-pending mode, dot-repeat of whole changes and macros. We rebuild the editing core as a vim state machine (count, register, operator, motion or text object; Normal, Insert, Replace, Visual, Operator-pending and Command-line modes) and delete Helix's selection-first keymap and its Select mode, rather than translating vim keys onto Helix's selection commands.

## Considered Options

- **Key translation layer over Helix commands** (what evil-helix does). Rejected: selection-first commands cannot express operator-pending behaviour, typed registers or whole-change repeat, so the result stays incomplete by construction.
- **Toggle between a Helix mode and a vim mode.** Rejected: two editing models double the surface and keep the vim one a second-class layer.

## Consequences

- Merging from upstream Helix is given up; this is a hard fork.
- User-facing multiple cursors are gone. The multi-range `Selection` type survives only as an internal mechanism (blockwise Visual mode, LSP edits).
- Helix's existing integration tests for key behaviour are rewritten to vim keys or deleted.
