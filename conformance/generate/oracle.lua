-- Runs Conformance cases in the Oracle and reports the state each one leaves.
--
--   nvim --clean --headless -l oracle.lua <jobs.json> <results.json>
--
-- Called by generate.py, which owns the case and Golden formats. This file
-- only knows how to ask Neovim: every job runs in a fresh `nvim --clean`
-- child, so no register, mark or jump leaks from one case into the next.
--
-- jobs.json:    [{ "buffer": "…\n", "cursor": [line, col], "keys": "…",
--                  "options": { name: value }, "size": [columns, lines] }]
-- results.json: one object per job, in order: either { "error": "…" } or the
--               raw state: text, cursor, mode, registers and marks before and
--               after the keys, topline, windows, window, tabs, folds.

local jobs_path, results_path = arg[1], arg[2]
if not jobs_path or not results_path then
  io.stderr:write('usage: nvim --clean --headless -l oracle.lua <jobs.json> <results.json>\n')
  os.exit(2)
end

-- Runs in the child before the keys: buffer, options, cursor, clean slate.
local SETUP = [[
  local job = ...
  -- ADR 0005 specifies built-in %, not the bundled matchit plugin.
  for _, mode in ipairs({ 'n', 'x', 'o' }) do
    if vim.fn.maparg('%', mode):match('^<Plug>%(Matchit') then
      vim.keymap.del(mode, '%')
    end
  end
  -- a screen of a fixed size, so that scrolling and window sizes are the same everywhere
  vim.o.columns = job.size[1]
  vim.o.lines = job.size[2]

  local lines = vim.split(job.buffer, '\n', { plain = true })
  table.remove(lines) -- the buffer text ends with a newline

  -- no undo step for the initial text: `u` in a case must not undo it
  local undolevels = vim.o.undolevels
  vim.bo.undolevels = -1
  vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
  vim.bo.undolevels = undolevels
  vim.bo.modified = false

  local names = vim.tbl_keys(job.options)
  table.sort(names)
  for _, name in ipairs(names) do
    vim.api.nvim_set_option_value(name, job.options[name], {})
  end

  vim.api.nvim_win_set_cursor(0, { job.cursor[1], job.cursor[2] })
  -- setting the text set marks; the case starts with none
  vim.cmd([=[delmarks! | delmarks A-Z0-9 | delmarks \"[]^.<>]=])
  vim.cmd('clearjumps')

  function _G.conformance_registers()
    local out = vim.empty_dict()
    for name in ('"0123456789abcdefghijklmnopqrstuvwxyz-.:/'):gmatch('.') do
      local lines = vim.fn.getreg(name, 1, true)
      if #lines > 0 then
        local regtype = vim.fn.getregtype(name)
        local text = table.concat(lines, '\n')
        if name == '.' then
          -- the inserted text is kept as typeahead, where the byte 0x80 is
          -- escaped (as K_SPECIAL KS_SPECIAL KE_FILLER)
          text = text:gsub('\128\254X', '\128')
        end
        local entry = { text = text, type = 'charwise' }
        if regtype == 'V' then
          entry.type = 'linewise'
          entry.text = text .. '\n'
        elseif regtype:byte(1) == 22 then
          entry.type = 'blockwise'
          entry.width = tonumber(regtype:sub(2))
        end
        out[name] = entry
      end
    end
    return out
  end

  function _G.conformance_marks()
    local out = vim.empty_dict()
    local function add(list)
      for _, mark in ipairs(list) do
        if mark.pos[2] > 0 then
          out[mark.mark:sub(2)] = { mark.pos[2], mark.pos[3] - 1 }
        end
      end
    end
    add(vim.fn.getmarklist(vim.api.nvim_get_current_buf()))
    add(vim.fn.getmarklist())
    add({ { mark = "''", pos = vim.fn.getpos("''") } })
    return out
  end

  _G.conformance_before = {
    registers = _G.conformance_registers(),
    marks = _G.conformance_marks(),
  }
]]

-- Runs in the child after the keys. It must not change the state it reads.
local OBSERVE = [[
  local cursor = vim.api.nvim_win_get_cursor(0)

  local windows, current = {}, 0
  local here = vim.api.nvim_get_current_win()
  local ids = vim.api.nvim_tabpage_list_wins(0)
  local rows = {}
  for _, id in ipairs(ids) do
    if vim.api.nvim_win_get_config(id).relative == '' then
      local pos = vim.fn.win_screenpos(id)
      rows[#rows + 1] = {
        id = id,
        at = { pos[1] - 1, pos[2] - 1, vim.api.nvim_win_get_width(id), vim.api.nvim_win_get_height(id) },
      }
    end
  end
  table.sort(rows, function(a, b)
    if a.at[1] ~= b.at[1] then return a.at[1] < b.at[1] end
    return a.at[2] < b.at[2]
  end)
  for index, row in ipairs(rows) do
    windows[index] = row.at
    if row.id == here then current = index - 1 end
  end

  local folds = {}
  local line, last = 1, vim.api.nvim_buf_line_count(0)
  while line <= last do
    local first = vim.fn.foldclosed(line)
    if first ~= -1 then
      local final = vim.fn.foldclosedend(line)
      folds[#folds + 1] = { first, final }
      line = final + 1
    else
      line = line + 1
    end
  end

  return {
    text = table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), '\n') .. '\n',
    cursor = { cursor[1], cursor[2] },
    mode = vim.api.nvim_get_mode().mode,
    before = _G.conformance_before,
    registers = _G.conformance_registers(),
    marks = _G.conformance_marks(),
    topline = vim.fn.line('w0'),
    windows = windows,
    window = current,
    tabs = { vim.fn.tabpagenr('$'), vim.fn.tabpagenr() },
    folds = folds,
  }
]]

local function read(path)
  local file = assert(io.open(path, 'rb'))
  local content = file:read('*a')
  file:close()
  return content
end

local home = vim.fn.tempname()
vim.fn.mkdir(home, 'p')

local function run(job)
  local channel = vim.fn.jobstart({ vim.v.progpath, '--clean', '--embed', '--headless', '-n' }, {
    rpc = true,
    cwd = home,
    env = { HOME = home, XDG_CONFIG_HOME = home, XDG_DATA_HOME = home, XDG_STATE_HOME = home, LC_ALL = 'C.UTF-8', TZ = 'UTC' },
  })
  if channel <= 0 then
    return { error = 'could not start ' .. vim.v.progpath }
  end

  local ok, result = pcall(function()
    vim.rpcrequest(channel, 'nvim_exec_lua', SETUP, { job })

    local keys = job.keys
    while #keys > 0 do
      -- CTRL-C discards unread input. Let the Oracle consume the command
      -- before the interrupt just as it would when a user types the keys.
      local interrupt = keys:lower():find('<c-c>', 1, true)
      local chunk = interrupt and interrupt > 1 and keys:sub(1, interrupt - 1) or keys
      local written = vim.rpcrequest(channel, 'nvim_input', chunk)
      if written == 0 then
        -- a `<` at the end that could begin a key name is never read
        error('the keys end in an unfinished key name: write `<lt>` for the key `<`')
      end
      keys = keys:sub(written + 1)
      if interrupt and interrupt > 1 and written == #chunk and not vim.rpcrequest(channel, 'nvim_get_mode').blocking then
        vim.rpcrequest(channel, 'nvim_eval', '0')
      end
    end

    -- A request that is not "fast" is answered once the keys are consumed.
    -- If Neovim sits at a prompt it would never be: ask the fast way first.
    local waited = 0
    while vim.rpcrequest(channel, 'nvim_get_mode').blocking do
      if waited >= 2000 then
        error('the keys leave Neovim waiting at a prompt')
      end
      vim.wait(20)
      waited = waited + 20
    end
    return vim.rpcrequest(channel, 'nvim_exec_lua', OBSERVE, {})
  end)

  vim.fn.jobstop(channel)
  if not ok then
    return { error = tostring(result) }
  end
  return result
end

local jobs = vim.json.decode(read(jobs_path))
local results = {}
for index, job in ipairs(jobs) do
  results[index] = run(job)
end
vim.fn.delete(home, 'rf')

local out = assert(io.open(results_path, 'wb'))
out:write(vim.json.encode(results))
out:close()
