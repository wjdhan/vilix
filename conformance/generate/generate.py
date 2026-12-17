#!/usr/bin/env python3
"""Regenerate the Goldens from the Oracle.

    conformance/generate/generate.py                 # every case file
    conformance/generate/generate.py cases/x/y.toml  # only these

Reads the case files under conformance/cases/, runs every Conformance case in
headless `nvim --clean` (through oracle.lua) and writes one Golden file per
case file under conformance/goldens/. With no arguments it also removes Golden
files whose case file is gone.

This is tooling: the repo check never runs it. It needs Neovim 0.11 (set $NVIM
to pick a binary) and Python 3.11 or newer. The formats are documented in
conformance/README.md; the replay harness
(helix-term/tests/test/conformance.rs) reads the same files and must expand
and digest cases exactly as this script does.
"""

import itertools
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

if sys.version_info < (3, 11):
    sys.exit("generate.py needs Python 3.11 or newer (for tomllib)")

import tomllib

ROOT = Path(__file__).resolve().parent.parent
CASES = ROOT / "cases"
GOLDENS = ROOT / "goldens"
ORACLE_LUA = Path(__file__).resolve().parent / "oracle.lua"

# The Oracle: Neovim of this minor version, and the screen it runs on.
ORACLE_VERSION = (0, 11)
ORACLE = "nvim %d.%d" % ORACLE_VERSION
SIZE = [80, 24]

# `skip_reason` says why a `skip` is there; the matrix check asks for it.
SHARED_KEYS = {"buffer", "cursor", "options", "skip", "skip_reason"}
CASE_KEYS = SHARED_KEYS | {"name", "keys"}
PRODUCT_KEYS = CASE_KEYS | {"axes"}

# What a Golden leaves out: the state of a case that only edits text.
DEFAULTS = {
    "mode": "normal",
    "registers": {},
    "marks": {},
    "topline": 1,
    "layout": {"current": 0, "windows": [[0, 0, SIZE[0], SIZE[1] - 2]]},
    "tabs": [1, 1],
    "folds": [],
}
FIELDS = ["text", "cursor", "mode", "registers", "marks", "topline", "layout", "tabs", "folds"]


class CaseError(Exception):
    pass


def check_keys(table, allowed, what):
    unknown = sorted(set(table) - allowed)
    if unknown:
        raise CaseError(f"{what}: unknown key `{unknown[0]}`")


def resolve(raw, defaults, what):
    """One case with the file's defaults applied."""
    for key in ("name", "keys"):
        if not isinstance(raw.get(key, ""), str):
            raise CaseError(f"{what}: `{key}` must be a string")
    name = raw.get("name")
    if not name:
        raise CaseError(f"{what}: a case needs a name")

    buffer = raw.get("buffer", defaults.get("buffer", ""))
    if not isinstance(buffer, str):
        raise CaseError(f"case `{name}`: `buffer` must be a string")
    if not buffer.endswith("\n"):
        buffer += "\n"

    cursor = raw.get("cursor", defaults.get("cursor", [1, 0]))
    if not (
        isinstance(cursor, list)
        and len(cursor) == 2
        and all(type(n) is int for n in cursor)
        and cursor[0] >= 1
        and cursor[1] >= 0
    ):
        raise CaseError(f"case `{name}`: `cursor` must be [line, column], line from 1, column from 0")

    lines = buffer.split("\n")[:-1]
    line = lines[cursor[0] - 1].encode() if cursor[0] <= len(lines) else None
    if line is None or cursor[1] > max(len(line) - 1, 0) or (line[cursor[1] : cursor[1] + 1] or b"a")[0] & 0xC0 == 0x80:
        raise CaseError(f"case `{name}`: the cursor {cursor} is not on a character of the buffer")

    options = {**defaults.get("options", {}), **raw.get("options", {})}
    for option, value in options.items():
        if type(value) not in (bool, int, str):
            raise CaseError(f"case `{name}`: option `{option}` must be a boolean, an integer or a string")

    return {"name": name, "buffer": buffer, "cursor": cursor, "keys": raw.get("keys", ""), "options": options}


def substitute(template, values):
    """Replace `{word}` where `word` is a placeholder; any other `{` is a key."""
    return re.sub(r"\{([A-Za-z0-9_]+)\}", lambda m: values.get(m.group(1), m.group(0)), template)


def expand(product, what):
    """The cases of a `[[product]]`: one per combination, first axis outermost."""
    axes = product.get("axes")
    if not (
        isinstance(axes, list)
        and axes
        and all(isinstance(axis, list) and axis for axis in axes)
        and all(isinstance(point, dict) for axis in axes for point in axis)
        and all(isinstance(v, str) for axis in axes for point in axis for v in point.values())
    ):
        raise CaseError(f"{what}: `axes` must be a list of axes, each a non-empty list of tables of strings")
    for combination in itertools.product(*axes):
        values = {}
        for point in combination:
            values.update(point)
        raw = {key: value for key, value in product.items() if key != "axes"}
        raw["name"] = substitute(product.get("name", ""), values)
        raw["keys"] = substitute(product.get("keys", ""), values)
        yield raw


def load(path):
    """The Conformance cases of a case file, in order."""
    relative = path.relative_to(CASES).as_posix()
    try:
        # as the harness: a line break in the file is a newline, whatever the checkout
        document = tomllib.loads(path.read_bytes().decode("utf-8").replace("\r\n", "\n"))
        check_keys(document, {"defaults", "case", "product"}, "file")
        defaults = document.get("defaults", {})
        check_keys(defaults, SHARED_KEYS, "[defaults]")

        raws = []
        for index, raw in enumerate(document.get("case", []), 1):
            check_keys(raw, CASE_KEYS, f"[[case]] {index}")
            raws.append((raw, f"[[case]] {index}"))
        for index, product in enumerate(document.get("product", []), 1):
            check_keys(product, PRODUCT_KEYS, f"[[product]] {index}")
            raws.extend((raw, f"[[product]] {index}") for raw in expand(product, f"[[product]] {index}"))

        cases, seen = [], set()
        for raw, what in raws:
            case = resolve(raw, defaults, what)
            if case["name"] in seen:
                raise CaseError(f"two cases are named `{case['name']}`")
            seen.add(case["name"])
            cases.append(case)
        if not cases:
            raise CaseError("the file has no case")
        return cases
    except (CaseError, tomllib.TOMLDecodeError) as error:
        sys.exit(f"cases/{relative}: {error}")


def digest(case):
    """Identifies the input a Golden was generated from (FNV-1a, 64 bit)."""

    def text(value):
        if isinstance(value, bool):
            return "true" if value else "false"
        return str(value)

    parts = [case["buffer"], str(case["cursor"][0]), str(case["cursor"][1]), case["keys"]]
    parts += [f"{name}={text(value)}" for name, value in sorted(case["options"].items())]
    value = 0xCBF29CE484222325
    for byte in "\0".join(parts).encode():
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{value:016x}"


def mode_name(mode):
    """A readable name for what Neovim's mode() returns."""
    if mode.startswith("no"):
        return "operator-pending"
    if mode.startswith("ni"):
        return "insert-normal"
    if mode.startswith("Rv"):
        return "virtual-replace"
    names = {
        "n": "normal",
        "v": "visual",
        "V": "visual-line",
        "\x16": "visual-block",
        "s": "select",
        "S": "select-line",
        "\x13": "select-block",
        "i": "insert",
        "R": "replace",
        "c": "cmdline",
        "r": "prompt",
        "t": "terminal",
    }
    return names.get(mode[:1], mode)


def changed(before, after):
    """The entries a case touched: new, or different from before the keys."""
    before, after = before or {}, after or {}
    return {name: value for name, value in after.items() if before.get(name) != value}


def golden(case, raw):
    """The Golden of a case: its state in the Oracle, defaults left out."""
    state = {
        "text": raw["text"],
        "cursor": raw["cursor"],
        "mode": mode_name(raw["mode"]),
        "registers": changed(raw["before"]["registers"], raw["registers"]),
        "marks": changed(raw["before"]["marks"], raw["marks"]),
        "topline": raw["topline"],
        "layout": {"current": raw["window"], "windows": raw["windows"]},
        "tabs": raw["tabs"],
        "folds": raw["folds"] or [],
    }
    entry = {"name": case["name"], "input": digest(case)}
    for field in FIELDS:
        if state[field] != DEFAULTS.get(field):
            entry[field] = state[field]
    return entry


def render(entries):
    """A Golden file: one case per line, keys in a fixed order."""

    def line(entry):
        fields = [
            json.dumps(key) + ":" + json.dumps(entry[key], ensure_ascii=False, sort_keys=True, separators=(",", ":"))
            for key in ["name", "input"] + FIELDS
            if key in entry
        ]
        return "{" + ",".join(fields) + "}"

    lines = ",\n".join("    " + line(entry) for entry in entries)
    return '{\n  "oracle": %s,\n  "cases": [\n%s\n  ]\n}\n' % (json.dumps(ORACLE), lines)


def check_oracle(nvim):
    try:
        out = subprocess.run([nvim, "--version"], capture_output=True, text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"cannot run `{nvim}`: {error}. Install Neovim {ORACLE_VERSION[0]}.{ORACLE_VERSION[1]} or set $NVIM.")
    first = out.splitlines()[0] if out else ""
    match = re.match(r"NVIM v(\d+)\.(\d+)\.", first)
    if not match or (int(match.group(1)), int(match.group(2))) != ORACLE_VERSION:
        sys.exit(
            f"the Oracle is Neovim {ORACLE_VERSION[0]}.{ORACLE_VERSION[1]}, but `{nvim}` is `{first}`: "
            "refusing to generate Goldens from another version"
        )


def main(arguments):
    nvim = os.environ.get("NVIM", "nvim")
    check_oracle(nvim)

    everything = not arguments
    if everything:
        paths = sorted(CASES.rglob("*.toml"))
    else:
        paths = [Path(argument).resolve() for argument in arguments]
        for path in paths:
            if not path.is_file() or CASES not in path.parents:
                sys.exit(f"{path} is not a case file under {CASES}")

    files = [(path, load(path)) for path in paths]
    jobs = [
        {"buffer": c["buffer"], "cursor": c["cursor"], "keys": c["keys"], "options": c["options"], "size": SIZE}
        for _, cases in files
        for c in cases
    ]

    with tempfile.TemporaryDirectory() as directory:
        jobs_path, results_path = Path(directory, "jobs.json"), Path(directory, "results.json")
        jobs_path.write_text(json.dumps(jobs), encoding="utf-8")
        subprocess.run(
            [nvim, "--clean", "--headless", "-l", str(ORACLE_LUA), str(jobs_path), str(results_path)], check=True
        )
        # Register text can hold Neovim's internal key codes, which are not
        # UTF-8: such bytes become U+FFFD.
        results = iter(json.loads(results_path.read_text(encoding="utf-8", errors="replace")))

    failed = False
    goldens = {}
    for path, cases in files:
        relative = path.relative_to(CASES)
        entries = []
        for case in cases:
            raw = next(results)
            if "error" in raw:
                print(f"cases/{relative.as_posix()}: case `{case['name']}`: {raw['error']}", file=sys.stderr)
                failed = True
            else:
                entries.append(golden(case, raw))
        goldens[(GOLDENS / relative).with_suffix(".json")] = render(entries)
    if failed:
        sys.exit("no Golden was written")

    for target, content in goldens.items():
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8", newline="\n")

    if everything and GOLDENS.is_dir():
        for stale in sorted(set(GOLDENS.rglob("*.json")) - set(goldens)):
            stale.unlink()
            print(f"removed goldens/{stale.relative_to(GOLDENS).as_posix()}: its case file is gone")

    count = sum(len(cases) for _, cases in files)
    print(f"{count} cases in {len(files)} files: Goldens written from {ORACLE}")


if __name__ == "__main__":
    main(sys.argv[1:])
