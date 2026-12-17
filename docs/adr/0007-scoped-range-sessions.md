# Permit a bounded range session, not a second editing model

[ADR-0001](0001-native-vim-engine.md) rejected persistent multiple cursors because Vim input must have one interpretation. Qualify its internal-only restriction: a user may explicitly open a range session in one document, inspect and refine its visible targets, then choose an operation on those ranges. A file substitution alone cannot, for example, split a region, discard nonmatching pieces, preview the survivors and rotate their contents.

The session owns its prompts, not the Normal or Insert keymaps. Ordinary Vim input never broadcasts, and users do not have to choose between two default editors. Keep ADR-0001 for normal editing; do not restore Helix Select mode.
