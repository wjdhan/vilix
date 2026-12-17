#!/usr/bin/env python3
"""Compare real vx (private tmux) with nvim --clean, emitting one JSON record per case."""
import argparse
import concurrent.futures
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
ORACLE = '''
vim.o.columns, vim.o.lines = 80, 24
local keys = vim.api.nvim_replace_termcodes(vim.env.PROBE_KEYS, true, false, true)
vim.api.nvim_feedkeys(keys, 'mxt', false)
vim.cmd('write! snapshot')
local p = {vim.fn.line('.'), vim.fn.charcol('.')}
vim.fn.writefile({vim.json.encode(p)}, 'cursor.json')
vim.cmd('qa!')
'''
CONFIG = '''[editor.statusline]
left = ['mode', 'position', 'file-name']
right = []
mode.normal = 'PROBE'
'''
SPECIAL = {'cr': 'Enter', 'bs': 'BSpace', 'lt': '<', 'del': 'DC'}


def run(argv, **kwargs):
    return subprocess.run(argv, check=True, capture_output=True, timeout=8, **kwargs).stdout


def probe(task, vx):
    family, keys = task
    record = {'family': family, 'keys': keys}
    with tempfile.TemporaryDirectory(prefix='vx-probe-') as tmp:
        for side in ('nvim', 'vx'):
            root = Path(tmp, side)
            root.mkdir()
            (root / 'seed.txt').write_bytes((HERE / 'seed.txt').read_bytes())
            (root / 'second.txt').write_text('other file\nsecond two\n')
            env = {k: v for k, v in os.environ.items() if not k.startswith(('XDG_', 'TMUX', 'VILIX_'))}
            env.update(HOME=str(root), VILIX_RUNTIME=str(HERE.parents[1] / 'runtime'), PROBE_KEYS=keys+'<Esc>')
            try:
                if side == 'nvim':
                    (root / 'drive.lua').write_text(ORACLE)
                    run(['nvim', '--clean', '-i', 'NONE', '--headless', 'seed.txt', '-c', 'luafile drive.lua'], cwd=root, env=env)
                    cursor = json.loads((root / 'cursor.json').read_text())
                else:
                    cursor = terminal(vx, root, env, keys)
                record[side] = {'cursor': cursor, 'text': (root / 'snapshot').read_bytes().decode()}
            except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
                record[side] = {'error': str(error)}
    record['result'] = ('error' if any('error' in record[s] for s in ('nvim', 'vx')) else
                        'match' if record['vx'] == record['nvim'] else 'mismatch')
    return record


def terminal(vx, root, env, keys):
    cmd = ['tmux', '-f', '/dev/null', '-S', str(root / 'socket')]

    def tmux(*args):
        return run(cmd + list(args), cwd=root, env=env).decode()

    def wait(predicate, description):
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline:
            result = predicate()
            if result:
                return result
            time.sleep(.04)
        raise RuntimeError(f'No {description}: {tmux("capture-pane", "-p").strip()}')

    def position():
        m = re.search(r'\bPROBE +(\d+):(\d+) ', tmux('capture-pane', '-p'))
        return [int(i) for i in m.groups()] if m else None

    (root / 'probe.toml').write_text(CONFIG)
    try:
        tmux('new-session', '-d', '-x', '80', '-y', '24', vx, '-c', 'probe.toml', 'seed.txt')
        wait(position, 'initial statusline')
        tmux('set-option', '-s', 'escape-time', '0')
        for token in re.findall(r'<[^<>]+>|[^<]+|<', keys+'<Esc>'):
            if token.startswith('<') and token.endswith('>'):
                key = token[1:-1].lower()
                if key == 'esc':
                    # CSI 27 u is an unambiguous Escape key event. A lone ESC
                    # can fuse with the next key if the reader is descheduled.
                    tmux('send-keys', '-H', '1b', '5b', '32', '37', '75')
                else:
                    tmux('send-keys', SPECIAL.get(key, key))
            else:
                tmux('send-keys', '-l', '--', token)
        # Window and buffer switches finish on a later event-loop turn.
        # Give that turn time to settle before opening the write prompt.
        time.sleep(.15)
        tmux('send-keys', '-l', ':w! snapshot')
        wait(lambda: ':w! snapshot' in tmux('capture-pane', '-p').splitlines()[-1], 'write prompt')
        tmux('send-keys', 'Enter')
        wait((root / 'snapshot').exists, 'snapshot')
        return wait(position, 'final statusline')
    finally:
        subprocess.run(cmd + ['kill-server'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('vx', type=Path, help='binary from the checkout under test')
    p.add_argument('--family', help='only run this section of sequences.txt')
    p.add_argument('--jobs', type=int, default=2)
    args = p.parse_args()
    if run(['nvim', '--version']).splitlines()[0] != b'NVIM v0.11.5':
        p.error('requires Neovim 0.11.5')
    tasks = []
    for line in (HERE / 'sequences.txt').read_text().splitlines():
        if re.fullmatch(r'\[[a-z-]+\]', line):
            family = line[1:-1]
        elif line and not line.startswith('# ') and args.family in (None, family):
            tasks.append((family, line))
    if not tasks:
        p.error('no matching sequences')
    ok = True
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for record in pool.map(probe, tasks, itertools.repeat(str(args.vx.resolve(strict=True)))):
            print(json.dumps(record, ensure_ascii=False), flush=True)
            ok &= record['result'] == 'match'
    return 0 if ok else 1


if __name__ == '__main__':
    raise SystemExit(main())
