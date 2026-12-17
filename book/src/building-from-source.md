# Building from source

Use the Rust toolchain pinned in this checkout, Git and a C/C++ compiler (with C++14 support). Run this from the repository root:

```sh
cargo install --locked --path helix-term
export VILIX_RUNTIME="$PWD/runtime"
vx --health
vx path/to/file
```

Cargo installs `vx` in its binary directory (normally `~/.cargo/bin`). The build fetches and compiles tree-sitter grammars in the checkout. Keep the runtime directory: it contains those grammars, queries and themes. To keep using this checkout's runtime from other shells, set `VILIX_RUNTIME` to its absolute path in your shell profile. On PowerShell use `$env:VILIX_RUNTIME = (Resolve-Path runtime).Path` from the checkout.
