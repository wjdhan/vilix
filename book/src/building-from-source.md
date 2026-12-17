# Building from source

## 1. Get the source

Install [rustup](https://rustup.rs/), Git and a C/C++ compiler with C++14
support, such as GCC or Clang. The checkout pins Rust 1.90.0 in
`rust-toolchain.toml`. The first build needs network access.

Choose a directory where you can keep the source and its runtime:

```sh
git clone https://github.com/wjdhan/vilix.git
cd vilix
```

By default you get the latest `main`. To build a specific source version,
run `git switch --detach 26.12` before installing. Use `git switch main`
to return to the development branch.

## 2. Build and install

From the repository root, run:

```sh
cargo install --locked --path helix-term
```

- `--locked` uses the dependency versions recorded in `Cargo.lock`.
- `--path helix-term` selects the local package that builds the editor.
  Cargo installs the executable as `vx`, normally in `~/.cargo/bin`.
- The build also fetches and compiles Tree-sitter grammars in the checkout.
  Cargo does **not** install the `runtime/` directory alongside the executable.

## 3. Tell Vilix where to find its runtime

The runtime contains compiled grammars, queries, themes, help and the tutor.
Choose **one** of the following options. Run the commands from the repository
root. If you move the checkout later, update the link or path.

### Linux: set up a link once

This lets you run `vx` from any directory without setting an environment
variable in each shell. The command refuses to replace an existing runtime.

```sh
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/vilix"
mkdir -p "$config_dir"
ln -sT "$PWD/runtime" "$config_dir/runtime"
```

If the link already exists, inspect it with `ls -ld "$config_dir/runtime"`
before making changes. Vilix looks in the user configuration directory
**before** it checks `VILIX_RUNTIME`.

### Linux or macOS: use an environment variable instead

For the current terminal:

```sh
export VILIX_RUNTIME="$PWD/runtime"
```

For future terminals, use `pwd` to find the checkout's absolute path. Add a
line like this to `~/.bashrc` or `~/.zshrc`, adjusting the path to match:

```sh
export VILIX_RUNTIME="$HOME/src/vilix/runtime"
```

Do not put `$PWD/runtime` in your shell profile: it would depend on the
directory where each new shell starts.

### Windows PowerShell: use an environment variable

For the current session:

```powershell
$env:VILIX_RUNTIME = (Resolve-Path .\runtime).Path
```

To persist this path for your user account, run the following in the same
session, then open a new terminal:

```powershell
[Environment]::SetEnvironmentVariable('VILIX_RUNTIME', $env:VILIX_RUNTIME, 'User')
```

## 4. Check the installation

```sh
vx --version
vx --health
vx README.md
```

To quit without editing, type `:q` and press Enter.

- **Command not found:** check that Cargo's binary directory is on your
  `PATH`. If you just installed Rust, reopen the terminal.
- **Missing themes or syntax highlighting:** look for the checkout's
  `runtime/` or a link to it under **Runtime directories** in `vx --health`.
  Not every fallback directory needs to exist. Check that the selected
  directory contains `themes/`, `queries/` and `grammars/`.
- **Grammar build failed:** check that Git, a C/C++ compiler and network
  access are available, then rerun the install command.

After changing source versions, rerun the install command and verify that
the binary and runtime come from the same checkout.
