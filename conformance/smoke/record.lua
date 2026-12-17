-- Runs the smoke cases in the Oracle and reports the file and the cursor each
-- one leaves.
--
--   nvim --clean --headless -l record.lua <jobs.json> <results.json>
--
-- Called by record.py, which owns the formats. A job is one smoke case: the
-- text of a file and the keys of each run of the editor on it. Every run is a
-- fresh `nvim --clean` child on that file, with a ShaDa file that only the
-- runs of this case share. After its keys a run is told `:w`, asked for its
-- cursor and told `:qa`, as `vx-smoke.sh` does with `vx`.
--
-- jobs.json:    [{ "buffer": "…\n", "sessions": ["…"], "size": [columns, lines] }]
-- results.json: one object per job, in order: either { "error": "…" } or
--               { "text": "…\n", "cursor": [line, byte column] } of the last run.

local jobs_path, results_path = arg[1], arg[2]
if not jobs_path or not results_path then
  io.stderr:write('usage: nvim --clean --headless -l record.lua <jobs.json> <results.json>\n')
  os.exit(2)
end

-- Runs in the child before the keys.
local SETUP = [[
  local size = ...
  -- ADR 0005 specifies built-in %, not the bundled matchit plugin.
  for _, mode in ipairs({ 'n', 'x', 'o' }) do
    if vim.fn.maparg('%', mode):match('^<Plug>%(Matchit') then
      vim.keymap.del(mode, '%')
    end
  end
  vim.o.columns = size[1]
  vim.o.lines = size[2]
]]

local function read(path)
  local file = assert(io.open(path, 'rb'))
  local content = file:read('*a')
  file:close()
  return content
end

local function write(path, content)
  local file = assert(io.open(path, 'wb'))
  file:write(content)
  file:close()
end

-- Types `keys` into the child and returns once it has read them all.
local function type_keys(channel, keys)
  while #keys > 0 do
    local written = vim.rpcrequest(channel, 'nvim_input', keys)
    if written == 0 then
      -- a `<` at the end that could begin a key name is never read
      error('the keys end in an unfinished key name: write `<lt>` for the key `<`')
    end
    keys = keys:sub(written + 1)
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
  vim.rpcrequest(channel, 'nvim_eval', '0')
end

-- One run of the editor in `home` on its file: the cursor after `:w`.
local function session(home, keys, size)
  local channel = vim.fn.jobstart(
    { vim.v.progpath, '--clean', '--embed', '--headless', '-n', '-i', home .. '/shada', 'file.txt' },
    {
      rpc = true,
      cwd = home,
      env = { HOME = home, XDG_CONFIG_HOME = home, XDG_DATA_HOME = home, XDG_STATE_HOME = home, LC_ALL = 'C.UTF-8', TZ = 'UTC' },
    }
  )
  if channel <= 0 then
    error('could not start ' .. vim.v.progpath)
  end

  local ok, result = pcall(function()
    vim.rpcrequest(channel, 'nvim_exec_lua', SETUP, { size })
    type_keys(channel, keys)
    local mode = vim.rpcrequest(channel, 'nvim_get_mode').mode
    if mode ~= 'n' then
      error('the keys `' .. keys .. '` end in mode `' .. mode .. '`, not in Normal mode')
    end
    type_keys(channel, ':w<CR>')
    if vim.rpcrequest(channel, 'nvim_get_option_value', 'modified', {}) then
      error('`:w` did not write the file')
    end
    local cursor = vim.rpcrequest(channel, 'nvim_win_get_cursor', 0)
    -- the run ends as a user ends it, so that it writes its ShaDa file
    vim.rpcrequest(channel, 'nvim_input', ':qa<CR>')
    if vim.fn.jobwait({ channel }, 5000)[1] == -1 then
      error('`:qa` did not end Neovim')
    end
    return cursor
  end)

  vim.fn.jobstop(channel)
  if not ok then
    error(result, 0)
  end
  return result
end

local function run(job)
  local home = vim.fn.tempname()
  vim.fn.mkdir(home, 'p')
  local ok, result = pcall(function()
    write(home .. '/file.txt', job.buffer)
    local cursor
    for _, keys in ipairs(job.sessions) do
      cursor = session(home, keys, job.size)
    end
    return { text = read(home .. '/file.txt'), cursor = cursor }
  end)
  vim.fn.delete(home, 'rf')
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
write(results_path, vim.json.encode(results))
