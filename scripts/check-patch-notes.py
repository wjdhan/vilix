"""Check Vilix patch notes from the checkout root (Python 3.11+)."""

import argparse
import json
import re
import stat
import sys
import tomllib
from datetime import date
from pathlib import Path


def read_file(path):
    if not stat.S_ISREG(path.lstat().st_mode):
        raise ValueError(f"{path}: expected a regular file")
    try:
        return path.read_text(encoding="utf-8")
    except UnicodeDecodeError as error:
        raise ValueError(f"{path}: expected UTF-8 text") from error


def source_version(manifest):
    try:
        data = tomllib.loads(manifest)
        version = data["workspace"]["package"]["version"]
    except tomllib.TOMLDecodeError as error:
        raise ValueError(f"Cargo.toml: {error}") from error
    except (KeyError, TypeError) as error:
        raise ValueError("Cargo.toml: missing workspace.package.version") from error
    if not isinstance(version, str) or not re.fullmatch(
        r"(0|[1-9][0-9]*)\.([1-9]|1[0-2])\.(0|[1-9][0-9]*)", version
    ):
        raise ValueError(
            'Cargo.toml: expected workspace.package.version = "year.month.patch" '
            '(month 1-12, no leading zeros or suffixes)'
        )
    year, month, patch = version.split(".")
    return f"{year}.{month:0>2}" + (f".{patch}" if patch != "0" else "")


def check_page(version):
    path = Path(f"patch-notes/{version}.md")
    lines = read_file(path).splitlines()
    heading = rf"# Vilix {re.escape(version)} \(([0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}})\)"
    match = re.fullmatch(heading, lines[0]) if lines else None
    if not match or lines[1:2] != [""]:
        raise ValueError(f"{path}: start with '# Vilix {version} (YYYY-MM-DD)' and a blank line")
    try:
        date.fromisoformat(match[1])
    except ValueError as error:
        raise ValueError(f"{path}: invalid date {match[1]}") from error

    # Deliberately small format: one plain "- " bullet per line, no raw HTML.
    bullets = [line for line in lines[2:] if line.strip()]
    if not bullets or any(not substantive_bullet(line) for line in bullets):
        raise ValueError(f"{path}: write visible '- ' bullets describing the changes, not placeholders")


def substantive_bullet(line):
    if not line.startswith("- ") or re.search(r"`{3}|~{3}", line):
        return False
    # A literal key such as `<Esc>` isn't raw HTML.
    prose = re.sub(r"(?<![\\`])(`{1,2})(?!`).+?(?<!`)\1(?!`)", " ", line)
    if re.search(r"<!--|</?[a-zA-Z]", prose):
        return False
    words = re.findall(r"[a-z]+", line.lower())
    if len(words) < 2:
        return False
    text = re.sub(r"^(?:(?:patch |release )?notes|details|changes)\b *(?:are )?", "", " ".join(words))
    if not text or text.split()[0] in {"todo", "tbd", "placeholder", "fixme", "wip"}:
        return False
    return text not in {
        "n a", "t b d", "to do", "coming soon", "no changes yet", "work in progress",
        "to be added", "to be written", "to be determined", "to be announced",
    }


def visible_lines(markdown):
    """Exclude fenced examples, comments and raw HTML containers, not general Markdown."""
    end_block = None
    in_comment = False
    for line in markdown.splitlines():
        if end_block:
            if end_block.search(line):
                end_block = None
            continue
        if not in_comment and (match := re.match(r" {0,3}(`{3,}|~{3,})", line)):
            fence = match[1]
            yield fence  # A code block interrupts a list, but its contents aren't entries.
            end_block = re.compile(r"^ {0,3}" + fence + fence[0] + r"*[ \t]*$")
            continue
        if in_comment or "<!--" in line:
            # A link followed by a comment is visible but not an exact list entry.
            if not in_comment and line.startswith("- "):
                yield line
            for marker in re.findall(r"<!--|-->", line):
                in_comment = marker == "<!--"
            continue
        if match := re.match(r" {0,3}<(pre|code|script|style|div|details|textarea)\b", line, re.I):
            closing = re.compile(rf"</{match[1]}>", re.I)
            if not closing.search(line):
                end_block = closing
            continue
        yield line


DISPLAY = re.compile(r"(0|[1-9][0-9]*)\.(0[1-9]|1[0-2])(\.[1-9][0-9]*)?")


def calendar(version):
    return tuple(map(int, version.split(".")))


def source_links(current, problems):
    lines = list(visible_lines(read_file(Path("README.md"))))
    heading = "## Source versions"
    if lines.count(heading) != 1:
        problems["heading"] = f"README.md: expected one visible '{heading}'"
    versions = []
    misplaced = set()
    in_section = False
    list_ended = False
    for line in lines:
        if re.match(r"^ {0,3}#{1,6}(?:\s|$)", line):
            in_section = line == heading
            continue
        link = re.fullmatch(r"- \[([0-9.]+)\]\(patch-notes/\1\.md\)", line)
        if not in_section:
            if line.startswith("- [") and "](patch-notes/" in line:
                problems[f"misplaced:{line}"] = f"README.md: put {line!r} only under {heading}"
                if link and DISPLAY.fullmatch(link[1]) and calendar(link[1]) <= calendar(current):
                    misplaced.add(link[1])
            continue
        if not line.startswith("- ") and "patch-notes/" not in line:
            if versions and line.strip():
                list_ended = True
            continue
        if list_ended:
            problems["list"] = "README.md: keep source versions together in one list"
        if not link:
            problems[f"link:{line}"] = f"README.md: expected '- [VERSION](patch-notes/VERSION.md)', got {line!r}"
            continue
        version = link[1]
        if not DISPLAY.fullmatch(version):
            problems[f"invalid:{version}"] = f"README.md: invalid version {version}; pad month, omit zero patch"
            continue
        if version in versions:
            problems[f"duplicate:{version}"] = f"README.md: duplicate link for {version}"
            continue
        versions.append(version)
    # Future entries fail a strict check, but don't mask lost coverage while drafting.
    required = []
    for version in versions:
        if calendar(version) > calendar(current):
            problems["draft"] = f"README.md: {version} is newer than Vilix {current}; finish the release or remove the draft"
        else:
            required.append(version)
    if current not in required:
        problems["current"] = f"README.md: link '- [{current}](patch-notes/{current}.md)' first under {heading}"
    elif required[0] != current:
        problems["first"] = f"README.md: move {current} to the start of the list under {heading}"
    if required != sorted(required, key=calendar, reverse=True):
        problems["order"] = "README.md: list source versions in descending numeric order"
    return set(required), misplaced


def note_problems(current):
    # Keep independent failures so a missing page cannot hide another regression.
    problems = {}
    try:
        linked, misplaced = source_links(current, problems)
    except (OSError, ValueError) as error:
        problems["index"] = str(error)
        linked, misplaced = set(), set()
    # Check pages even before their links move under the right heading.
    versions = linked | misplaced | {current}

    notes = Path("patch-notes")
    try:
        if not stat.S_ISDIR(notes.lstat().st_mode):
            raise ValueError("patch-notes: expected a directory, not a symlink")
        pages = list(notes.iterdir())
    except (OSError, ValueError) as error:
        problems["directory"] = str(error)
        pages = []

    for path in pages:
        version = path.stem if path.suffix == ".md" and DISPLAY.fullmatch(path.stem) else None
        if not version:
            problems[f"extra:{path.name}"] = f"{path}: remove unexpected entry"
        elif calendar(version) > calendar(current):
            problems.setdefault("draft", f"{path}: newer than Vilix {current}; finish the release or remove the draft")
        else:
            versions.add(version)
    for version in sorted(versions, key=calendar, reverse=True):
        if version != current and version not in linked:
            problems[f"missing:{version}"] = f"patch-notes/{version}.md: link this version from README.md"
        if "directory" in problems:
            problems[f"page:{version}"] = problems["directory"]
            continue
        try:
            check_page(version)
        except (OSError, ValueError) as error:
            problems[f"page:{version}"] = str(error)
    return problems


def check_notes(current):
    problems = note_problems(current)
    if problems:
        raise ValueError(next(iter(problems.values())))


def check_preview(manifest):
    proposed = source_version(manifest)
    try:
        original = read_file(Path("Cargo.toml"))
    except FileNotFoundError:
        original = ""
    try:
        current = source_version(original)
    except ValueError:
        current = None  # Allow repairs, but require complete coverage.
    if proposed != current:
        check_notes(proposed)


def observation():
    try:
        current = source_version(read_file(Path("Cargo.toml")))
    except (OSError, ValueError) as error:
        return {"version": None, "problem": str(error), "coverage": {}}
    problems = note_problems(current)
    strict = next(iter(problems.values()), None)
    problems.pop("draft", None)
    return {"version": current, "problem": strict, "coverage": problems}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--observe", action="store_true", help="report the current tree to Pi as JSON")
    mode.add_argument("--preview", action="store_true", help="check a proposed Cargo.toml from stdin")
    args = parser.parse_args()
    try:
        if args.observe:
            print(json.dumps(observation()))
        elif args.preview:
            check_preview(sys.stdin.buffer.read().decode("utf-8"))
            print("Preview verified")
        else:
            current = source_version(read_file(Path("Cargo.toml")))
            check_notes(current)
            print(f"Vilix {current}")
    except (OSError, ValueError) as error:
        raise SystemExit(str(error))
