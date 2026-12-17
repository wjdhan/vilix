#!/usr/bin/env python3
"""Real terminal input regression. Run: python3 scripts/test-terminal-input.py /path/to/vx"""
import argparse
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]


def exercise(binary, mode):
    with tempfile.TemporaryDirectory(prefix="vx-input-") as tmp:
        cwd = Path(tmp)
        file = cwd / "sample.txt"
        file.touch()
        env = dict(os.environ, SHELL="/bin/sh", HOME=tmp, XDG_CONFIG_HOME=tmp, XDG_CACHE_HOME=tmp,
                   XDG_DATA_HOME=tmp, XDG_STATE_HOME=tmp, VILIX_RUNTIME=str(ROOT / "runtime"))
        env.pop("TMUX", None)

        def tmux(*args, check=True):
            return subprocess.run(["tmux", "-S", str(cwd / "sock"), "-f", "/dev/null", *args],
                                  cwd=cwd, env=env, capture_output=True, text=True, check=check)

        def screen():
            return tmux("capture-pane", "-p", "-t", "test", check=False).stdout

        def wait_for(predicate, seconds=3):
            deadline = time.monotonic() + seconds
            while not predicate():
                if time.monotonic() >= deadline:
                    return False
                time.sleep(0.03)
            return True

        def send(keys, literal=True):
            tmux("send-keys", "-t", "test", *(["-l"] if literal else []), keys)

        def state(mode, pos, content=""):
            s = screen()
            return (mode in s and re.search(r"\b" + pos + r"\b", s) and
                    (not content or content in s.splitlines()[0]))

        try:
            command = f'{shlex.quote(str(binary))} sample.txt; echo $? > exit-status'
            tmux("new-session", "-d", "-s", "test", "-x", "100", "-y", "24", command)
            if not wait_for(lambda: state("NORMAL", "1:1")):
                raise AssertionError(f"UI not ready: {screen()}")
            if mode == "ahead":
                (cwd / "other.txt").write_text("other\n")
                (cwd / "third.txt").write_text("third\n")
                # No barrier between switching documents and opening the next
                # prompt. Delay only its final Enter so queued callbacks run.
                send(":edit other.txt\r:vsplit third.txt")
                if not wait_for(lambda: ":vsplit third.txt" in screen()):
                    raise AssertionError(f"missing typeahead prompt: {screen()}")
                time.sleep(.5)
                before = screen()
                if not before.rstrip().endswith(":vsplit third.txt"):
                    raise AssertionError(f"prompt dismissed after focus change: {before}")
                send("Enter", literal=False)

                def split():
                    frame = screen()
                    return re.search(r"NORMAL\s+third\.txt", frame) and "other.txt" in frame

                if not wait_for(split):
                    raise AssertionError(f"missing split: {screen()}")
                send(":qa\r")
                status_file = cwd / "exit-status"
                if not wait_for(lambda: status_file.exists() and status_file.read_text().strip() == "0"):
                    raise AssertionError(f"split editor did not exit cleanly: {screen()}")
                return
            burst = mode in ("burst", "rapid")
            send("iabc" if burst else "i")
            if not burst:
                if not wait_for(lambda: state("INSERT", "1:1")):
                    raise AssertionError(f"i not handled: {screen()}")
                for keys in (["abc"] if mode == "paced" else "abc"):
                    time.sleep(0.65)
                    send(keys)
            edited = wait_for(lambda: state("INSERT", "1:4", "abc"), 1.5)
            send("Escape", literal=False)
            # Rapid deliberately sends the next command without waiting for
            # a frame or sleeping. Exact bytes and exit prove it ran as Ex.
            normal = None
            last_screen = ""
            if mode != "rapid":
                time.sleep(2)
                normal = bool(state("NORMAL", "1:3", "abc"))
                last_screen = screen()
            send(":wq")
            send("Enter", literal=False)
            exit_file = cwd / "exit-status"
            exited = wait_for(lambda: exit_file.exists() and exit_file.read_text().strip())
            status = exit_file.read_text().strip() if exited else None
            saved = file.read_bytes()
            if not (edited and (mode == "rapid" or normal) and status == "0" and saved == b"abc\n"):
                raise AssertionError(
                    f"mode={mode}, edit/cursor={edited}, escape/cursor={normal}, exit={status}, "
                    f"saved={saved!r}\nlast frame:\n{(screen() or last_screen).rstrip()}")
        finally:
            tmux("kill-server", check=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    modes = ["paced", "slow", "burst", "rapid", "ahead"]
    parser.add_argument("--mode", choices=["all", *modes], default="all")
    args = parser.parse_args()
    for mode in modes if args.mode == "all" else [args.mode]:
        exercise(args.binary.resolve(strict=True), mode)
        detail = "prompt, split and exit" if mode == "ahead" else "mode, edit, cursor, save and exit"
        print(f"PASS {mode}: {detail}")
