# Behaviour comes from observing the Oracle, never from its source

Vilix must behave as Neovim does, and the shortest way there is to port Neovim's C. One family was built that way (the Text objects, adapted from `textobject.c` with a second licence file) before it was noticed. We decided against it for the whole fork: vilix code is written from what the Oracle is seen to do (probes, Goldens, the runtime help text), and nobody working on vilix opens Neovim or Vim source code. The fork stays under MPL-2.0 alone, and its implementation stays independent (decisions fix1-01/A1, t08-01/A1, design-01/A8 of the recovery).

## Considered Options

- **Port and carry the licences.** Fastest, and exact where no Golden looks. Rejected: every ported file brings the Apache 2.0 and Vim licences into an MPL-2.0 code base, and the port follows Neovim's internal model instead of the vilix engine's.
- **Read for understanding, write independently.** Rejected: one port came of exactly this in the first run, and "independent" cannot be checked afterwards.

## Consequences

- The adapted Text objects are rewritten from Goldens and probes, and the Neovim licence file is deleted.
- The matrix check fails on source that names Neovim's source tree or says it was adapted from Neovim.
- Where no Golden or probe looks, vilix may differ from the Oracle. The answer is a new Conformance case, not a look at the source.
