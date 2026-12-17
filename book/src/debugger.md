# Debugger

vilix can drive a debugger through the [Debug Adapter Protocol][dap]: set breakpoints, start or attach to a program, follow it line by line, and look at its variables. This support is experimental, as it is in Helix.

The debug adapter is a separate program that you install yourself. No adapter ships with vilix and none is downloaded. `vx --health` lists the adapter configured for each language and shows whether vilix found it.

## A session

The commands are Ex commands. Each has a key in the [Leader menu](./mappings.md#the-leader-menu) under `<Leader>G` (`\G` by default), in Normal mode.

| Task | Keys | Ex command |
| --- | --- | --- |
| Set or remove a breakpoint on the cursor line | `<Leader>Gb`, or click the gutter | `:debug-toggle-breakpoint` |
| Start a program from a template | `<Leader>Gl` | `:debug-launch`, `:debug-start {template} {arguments}` |
| Connect to an adapter that is already listening | | `:debug-remote {address:port} {template} {arguments}` |
| Continue | `<Leader>Gc` | `:debug-continue` |
| Step over, into, out | `<Leader>Gn`, `<Leader>Gi`, `<Leader>Go` | `:debug-step-over`, `:debug-step-in`, `:debug-step-out` |
| Pause a running thread | `<Leader>Gh` | `:debug-pause` |
| Show the variables of the current frame | `<Leader>Gv` | `:debug-variables` |
| Evaluate an expression in the current frame | | `:debug-eval {expression}` |
| Switch to another stack frame or thread | `<Leader>Gsf`, `<Leader>Gst` | `:debug-switch-frame`, `:debug-switch-thread` |
| Restart | `<Leader>Gr` | `:debug-restart` |
| End the session | `<Leader>Gt` | `:debug-terminate` |

A breakpoint can be set before a session starts. It is shown as `◯` in the gutter and is sent to the adapter when the session starts; once the adapter has accepted it, it is shown as `●`.

When the program stops, the message line says which thread stopped and why, the cursor moves to the line of the top stack frame, opening its file if needed, and `▶` marks that line in the gutter. `<Leader>Gv` and `:debug-eval` then work on that frame. After `<Leader>Gsf` they work on the frame you chose.

`<Leader>Gl` opens a picker of the templates of the language. A template that takes parameters prompts for each one. `:debug-start` takes them as arguments instead, and without a template name it uses the first template.

`:debug-eval` takes one argument: quote an expression that contains spaces, as in `:debug-eval "total + 1"`.

To step several times, type `:debug-step-over` once and repeat it with `@:`, then `@@`. Or map a key of your own to the command:

```toml
[nnoremap]
"<F10>" = "<Cmd>debug-step-over<CR>"
```

The keys of the menu are Normal-mode mappings. In Visual mode, press `<Esc>` first.

## Conditions, log messages and exceptions

| Task | Keys | Ex command |
| --- | --- | --- |
| Edit the condition of the breakpoint on the cursor line | `<Leader>GC` | `:debug-edit-condition` |
| Edit its log message | `<Leader>GL` | `:debug-edit-log` |
| Stop on every kind of exception the adapter offers | `<Leader>Ge` | `:debug-enable-exceptions` |
| Stop on none | `<Leader>GE` | `:debug-disable-exceptions` |

A condition or a log message needs an adapter that supports it. If the adapter does not, the breakpoint is refused with a message that says so.

## When something is missing

A command that cannot do its job says why:

| Situation | Message |
| --- | --- |
| The language has no adapter configured | `No debug adapter available for language` |
| The adapter program is not installed | `Failed to start debug client: command '…' not found` |
| The workspace is not [trusted](./workspace-trust.md) | ``Workspace is not trusted. Run `:workspace-trust` to enable the debug adapter.`` |
| No session is running | `Debugger is not running` |
| The thread is running, not stopped | `Currently active thread is not stopped. Switch the thread.` |
| The cursor line has no breakpoint to edit | `No breakpoint on the current line` |
| The adapter offers no exception breakpoints | `Debugger offers no exception breakpoints` |
| The adapter cannot restart | `Debugger does not support session restarts` |
| The adapter refuses a request | The adapter's own message |

## Known limits

- `<Leader>Gt` asks the adapter to terminate the program. An adapter that has no terminate request is not told anything: vilix forgets the session, and the adapter keeps running until you quit vilix.
- `:debug-start` and `:debug-remote` do not check for a running session. Starting a second one leaves the first adapter running.
- Variables are listed one level deep.

## Configuration

An adapter and its templates are configured per language in `languages.toml`:

```toml
[language.debugger]
name = "lldb-dap"
transport = "stdio"
command = "lldb-dap"

[[language.debugger.templates]]
name = "binary"
request = "launch"
completion = [ { name = "binary", completion = "filename" } ]
args = { program = "{0}" }
```

`transport` is `stdio`, or `tcp` with a `port-arg` such as `"--port {}"`: vilix then picks a free port, starts the adapter with that argument and connects to it. `request` is `launch` or `attach`. In `args`, `{0}`, `{1}` and so on stand for the parameters, and `completion` names them in order. A parameter with `completion = "filename"` or `"directory"` is completed in the prompt and sent as an absolute path.

[dap]: https://microsoft.github.io/debug-adapter-protocol/
