# Neovim 0.11 is the oracle, pinned by committed goldens

"Complete vim support" is only checkable against a closed list and a single reference. The reference is Neovim 0.11 started with `nvim --clean` (where Vim and Neovim differ, Neovim wins), the closed list is a conformance matrix over Neovim's `:help index`, and behaviour is pinned by differential tests: a generator runs each case in headless Neovim and commits the outcome as a golden, which vilix's own test suite must reproduce.

## Consequences

- The repository check never needs Neovim installed; only regenerating goldens does.
- A matrix entry is either supported with a test or excluded with a written reason; there is no third state.
