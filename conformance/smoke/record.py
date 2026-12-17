#!/usr/bin/env python3
"""Record what the smoke cases leave in the Oracle.

    conformance/smoke/record.py           # write conformance/smoke/expected.txt
    conformance/smoke/record.py --check   # fail if it is not what would be written

Reads the smoke cases (conformance/cases/smoke/*.toml and
conformance/smoke/restart.toml), runs each in headless `nvim --clean` on a
temporary file (through record.lua) and writes the file and the cursor it
leaves to expected.txt, which vx-smoke.sh compares the real `vx` with.

This is tooling: the repo check never runs it. It needs Neovim 0.11.5 (set
$NVIM to pick a binary) and Python 3.11 or newer. expected.txt is never edited
by hand: where `vx` differs from it, `vx` is wrong.
"""

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

if sys.version_info < (3, 11):
    sys.exit("record.py needs Python 3.11 or newer (for tomllib)")

import tomllib

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "generate"))
import generate  # noqa: E402  the case format and the screen size are the generator's

RECORD_LUA = HERE / "record.lua"
RESTART = HERE / "restart.toml"
EXPECTED = HERE / "expected.txt"

# The Oracle of the smoke script, to the patch version.
ORACLE = "NVIM v0.11.5"

# What vx-smoke.sh can type, and read in a status line: one cell and one byte a character.
KEY_NAMES = {"esc", "cr", "lt", "space", "tab", "bs"}
PLAIN = re.compile(r"[ -~]*")


def fail(message):
    sys.exit(f"record.py: {message}")


def check_text(name, what, text):
    for line in text.split("\n"):
        if not PLAIN.fullmatch(line):
            fail(f"case `{name}`: {what} has a character that is not printable ASCII: {line!r}")


def check_keys(name, keys):
    """The keys must be ones vx-smoke.sh knows how to type."""
    check_text(name, "the keys", keys)
    for key in re.findall(r"<([A-Za-z][A-Za-z0-9-]*)>", keys):
        lower = key.lower()
        if lower not in KEY_NAMES and not re.fullmatch(r"c-[a-z\[\]\\^_]", lower):
            fail(f"case `{name}`: vx-smoke.sh cannot type `<{key}>`")


def conformance_cases():
    """The smoke cases that are Conformance cases: one run of the editor each."""
    for path in sorted((generate.CASES / "smoke").glob("*.toml")):
        for case in generate.load(path):
            name = case["name"]
            if case["cursor"] != [1, 0] or case["options"]:
                fail(f"case `{name}`: a smoke case starts at the first character and pins no option")
            yield {"name": name, "buffer": case["buffer"], "sessions": [case["keys"]]}


def restart_cases():
    """The smoke cases of restart.toml: several runs of the editor each."""
    document = tomllib.loads(RESTART.read_text(encoding="utf-8"))
    if set(document) != {"case"}:
        fail("restart.toml holds `[[case]]` tables only")
    for raw in document["case"]:
        if set(raw) != {"name", "buffer", "sessions"}:
            fail(f"restart.toml: a case has `name`, `buffer` and `sessions`, not {sorted(raw)}")
        name, buffer, sessions = raw["name"], raw["buffer"], raw["sessions"]
        if not (
            isinstance(name, str)
            and isinstance(buffer, str)
            and isinstance(sessions, list)
            and len(sessions) > 1
            and all(isinstance(keys, str) for keys in sessions)
        ):
            fail(f"restart.toml: case `{name}`: `sessions` is a list of two or more strings of keys")
        if not buffer.endswith("\n"):
            buffer += "\n"
        yield {"name": name, "buffer": buffer, "sessions": sessions}


def render(cases, results):
    """expected.txt: `key:value` lines, one `buffer:` or `text:` line for each line of text."""
    out = [
        f"# Written by conformance/smoke/record.py from {ORACLE} (`nvim --clean`). Never edit by hand.",
        "# buffer: the file before; keys: one run of the editor; text, cursor: the file and",
        "# the cursor [line from 1, byte column from 0] after `:w` in the last run.",
    ]
    for case, result in zip(cases, results, strict=True):
        out.append("")
        out.append(f"case:{case['name']}")
        out.extend(f"buffer:{line}" for line in case["buffer"].split("\n")[:-1])
        out.extend(f"keys:{keys}" for keys in case["sessions"])
        out.extend(f"text:{line}" for line in result["text"].split("\n")[:-1])
        out.append("cursor:%d %d" % tuple(result["cursor"]))
    return "\n".join(out) + "\n"


def main(arguments):
    if arguments not in ([], ["--check"]):
        sys.exit(__doc__.strip())

    nvim = os.environ.get("NVIM", "nvim")
    try:
        version = subprocess.run([nvim, "--version"], capture_output=True, text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        fail(f"cannot run `{nvim}`: {error}. Install Neovim 0.11.5 or set $NVIM.")
    first = version.splitlines()[0] if version else ""
    if first != ORACLE:
        fail(f"the Oracle of the smoke script is `{ORACLE}`, but `{nvim}` is `{first}`")

    cases = [*conformance_cases(), *restart_cases()]
    names = [case["name"] for case in cases]
    for name in names:
        if names.count(name) > 1:
            fail(f"two smoke cases are named `{name}`")
    for case in cases:
        if "\n" in case["name"] or not case["name"].strip():
            fail(f"a smoke case needs a name of one line, not {case['name']!r}")
        check_text(case["name"], "the buffer", case["buffer"])
        for keys in case["sessions"]:
            check_keys(case["name"], keys)

    jobs = [{"buffer": c["buffer"], "sessions": c["sessions"], "size": generate.SIZE} for c in cases]
    with tempfile.TemporaryDirectory() as directory:
        jobs_path, results_path = Path(directory, "jobs.json"), Path(directory, "results.json")
        jobs_path.write_text(json.dumps(jobs), encoding="utf-8")
        subprocess.run(
            [nvim, "--clean", "--headless", "-l", str(RECORD_LUA), str(jobs_path), str(results_path)], check=True
        )
        results = json.loads(results_path.read_text(encoding="utf-8"))

    failed = False
    for case, result in zip(cases, results, strict=True):
        if "error" in result:
            print(f"case `{case['name']}`: {result['error']}", file=sys.stderr)
            failed = True
        else:
            # the cursor is read off the status line of `vx`, which counts cells
            check_text(case["name"], "the text the Oracle leaves", result["text"])
    if failed:
        fail("nothing was written")

    content = render(cases, results)
    if arguments:
        if not EXPECTED.is_file() or EXPECTED.read_text(encoding="utf-8") != content:
            fail("expected.txt is not what the Oracle leaves: run conformance/smoke/record.py")
        print(f"{len(cases)} smoke cases: expected.txt is what {ORACLE} leaves")
    else:
        EXPECTED.write_text(content, encoding="utf-8", newline="\n")
        print(f"{len(cases)} smoke cases: expected.txt written from {ORACLE}")


if __name__ == "__main__":
    main(sys.argv[1:])
