# Configuration is TOML; there is no Vimscript, Lua or vimrc

Vilix reproduces vim's keys and core editing features, not its extension languages. Configuration stays in TOML: options under their vim names, key maps per vim mode in vim key notation with remap and noremap semantics. The Ex line supports `:set` and the `:map` families at runtime, but `:let`, `:if`, `:function`, `:autocmd`, expressions and the expression register are excluded, and no existing vimrc or `init.lua` is read.
