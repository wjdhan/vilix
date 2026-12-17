#!/usr/bin/env python3
"""Derive the Conformance matrix entry list from the Neovim runtime docs.

See ../README.md. Usage:

    extract.py <nvim-runtime>/doc            # print the derived list
    extract.py <nvim-runtime>/doc --verify   # compare it with the *.toml files
                                             # (--force to overwrite: this
                                             # throws away every classification)

Needs Python 3.9 and nothing else. It is tooling: the repo check
never runs it.
"""
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent

# index.txt sections 1 to 4: header line prefix -> mode of its rows.
SECTIONS = [
    ("1. Insert mode", "insert"),
    ("2. Normal mode", "normal"),
    ("2.1 Text objects", "operator-pending"),
    ("2.2 Window commands", "normal"),
    ("2.3 Square bracket commands", "normal"),
    ("2.4 Commands starting with 'g'", "normal"),
    ("2.5 Commands starting with 'z'", "normal"),
    ("2.6 Operator-pending mode", "operator-pending"),
    ("3. Visual mode", "visual"),
    ("4. Command-line editing", "cmdline"),
    ("5. Terminal mode", None),
]

# Sub-tables inside a section: heading prefix -> mode of the rows below it.
SUBTABLES = [
    ("commands in CTRL-X submode", "insert"),
    ("commands in completion mode", "insert-completion"),
    ("commands in wildmenu mode", "cmdline-wildmenu"),
]

ROW = re.compile(r"^(\|[^|\s]+\||\*[^*\s]+\*|'[a-z]+')?[ \t]+(\S.*)$")


def parse_index(text):
    """Yield (mode, tag, keys, description) for every row of sections 1-4."""
    lines = text.split("\n")
    mode = None
    in_table = False
    rows = []
    for i, line in enumerate(lines):
        if line.startswith("====="):
            head = lines[i + 1]
            mode = next((m for prefix, m in SECTIONS if head.startswith(prefix)), None)
            if not any(head.startswith(p) for p, _ in SECTIONS):
                mode = None
            in_table = False
            continue
        if mode is None:
            continue
        if line.startswith("-----"):
            in_table = True
            continue
        if not in_table or not line.strip():
            continue
        sub = next((m for prefix, m in SUBTABLES if line.startswith(prefix)), None)
        if sub:
            mode = sub
            continue
        m = ROW.match(line) if (line[0] in "|'*" or line.startswith("\t\t")) else None
        cont = line.startswith("\t\t\t") or line.startswith("                ")
        if m and not (cont and not m.group(1)):
            tag = (m.group(1) or "").strip("|*")
            rest = m.group(2)
            # keys end at the first tab, or at a run of 2+ spaces
            parts = re.split(r"\t+| {2,}", rest, maxsplit=1)
            keys = parts[0].strip()
            desc = parts[1].strip() if len(parts) > 1 else ""
            desc = re.sub(r"^[12](,[12])?\s+", "", desc)
            rows.append([mode, tag, keys, desc])
            # two rows that share one description: it is printed under the second
            if len(rows) > 1 and not rows[-2][3]:
                rows[-2] = rows[-2][:3] + [None]
        elif rows and (line.startswith("\t") or line.startswith("  ")):
            rows[-1][3] = (rows[-1][3] + " " + line.strip()).strip()
        else:
            raise SystemExit(f"index.txt:{i + 1}: unparsed line: {line!r}")
    for j in range(len(rows) - 1, -1, -1):
        if rows[j][3] is None:
            rows[j][3] = rows[j + 1][3]
    for j in range(1, len(rows)):
        if rows[j][3] == '"':  # ditto mark
            rows[j][3] = rows[j - 1][3]
    return [fixup(*r) for r in rows]


# Rows whose keys and description are separated by a single space in index.txt.
SPLIT_BY_HAND = {
    "i_CTRL-V_digit": "CTRL-V {number}",
    "c_CTRL-\\_e": "CTRL-\\ e {expr}",
}


def fixup(mode, tag, keys, desc):
    if tag in SPLIT_BY_HAND:
        whole = keys + " " + desc
        keys = SPLIT_BY_HAND[tag]
        assert whole.startswith(keys), whole
        desc = whole[len(keys):].strip()
    # the register prefix is its own entry, `"{register}`
    keys = keys.removeprefix('["x]')
    if keys == '"``"':
        keys = "``"
    desc = re.sub(r"\s+", " ", desc).strip()
    return (mode, tag, keys, desc)


def is_binding(row):
    """False for rows that say the key is unbound in the Oracle."""
    desc = row[3]
    return not (desc.startswith("not used") or desc.startswith("reserved for"))


# `:help default-mappings` (vim_diff.txt) names tags; a tag does not say which
# mode and keys it stands for, so that is written down here, with the
# description taken from the help text at the tag.
DEFAULT_MAPPINGS = {
    "Y-default": [("normal", "Y", 'yank to the end of the line; mapped to "y$"')],
    "i_CTRL-U-default": [("insert", "CTRL-U", "delete all entered characters in the current line; sets a new undo point before deleting")],
    "i_CTRL-W-default": [("insert", "CTRL-W", "delete word before the cursor; sets a new undo point before deleting")],
    "CTRL-L-default": [("normal", "CTRL-L", "redraw screen; also clears search highlighting (:nohlsearch) and updates diffs (:diffupdate)")],
    "&-default": [("normal", "&", 'repeat last :s with the same flags; mapped to ":&&<CR>"')],
    "v_Q-default": [("visual", "Q", "in linewise Visual mode, repeat the last recorded register for each selected line")],
    "v_@-default": [("visual", '@{0-9a-z".=*+}', "in linewise Visual mode, execute the contents of the register for each selected line")],
    "v_#-default": [("visual", "#", "search backward for the current selection")],
    "v_star-default": [("visual", "*", "search forward for the current selection")],
    "gc-default": [("normal", "gc{motion}", "comment or uncomment lines covered by {motion}")],
    "v_gc-default": [("visual", "gc", "comment or uncomment the selected line(s)")],
    "o_gc-default": [("operator-pending", "gc", "text object for the largest contiguous block of non-blank commented lines around the cursor")],
    "gcc-default": [("normal", "gcc", "comment or uncomment N lines starting at cursor")],
    "gr-default": [],  # the `gr` prefix itself: its mappings are the tags below
    "grn": [("normal", "grn", "rename all references to the symbol under the cursor (vim.lsp.buf.rename())")],
    "grr": [("normal", "grr", "list all references to the symbol under the cursor in the quickfix window (vim.lsp.buf.references())")],
    "gra": [
        ("normal", "gra", "select a code action available at the cursor (vim.lsp.buf.code_action())"),
        ("visual", "gra", "select a code action available for the highlighted area (vim.lsp.buf.code_action())"),
    ],
    "gri": [("normal", "gri", "list all implementations of the symbol under the cursor in the quickfix window (vim.lsp.buf.implementation())")],
    "grt": [("normal", "grt", "jump to the definition of the type of the symbol under the cursor (vim.lsp.buf.type_definition())")],
    "gO": [("normal", "gO", "list all symbols of the current buffer in the location list (vim.lsp.buf.document_symbol())")],
    "i_CTRL-S": [("insert", "CTRL-S", "display signature information about the symbol under the cursor (vim.lsp.buf.signature_help())")],
    "]d-default": [("normal", "]d", "jump to the next diagnostic in the current buffer")],
    "[d-default": [("normal", "[d", "jump to the previous diagnostic in the current buffer")],
    "[D-default": [("normal", "[D", "jump to the first diagnostic in the current buffer")],
    "]D-default": [("normal", "]D", "jump to the last diagnostic in the current buffer")],
    "CTRL-W_d-default": [("normal", "CTRL-W d", "show diagnostics under the cursor in a floating window (vim.diagnostic.open_float())")],
    "[q": [("normal", "[q", "mapped to :cprevious")],
    "]q": [("normal", "]q", "mapped to :cnext")],
    "[Q": [("normal", "[Q", "mapped to :crewind")],
    "]Q": [("normal", "]Q", "mapped to :clast")],
    "[CTRL-Q": [("normal", "[ CTRL-Q", "mapped to :cpfile")],
    "]CTRL-Q": [("normal", "] CTRL-Q", "mapped to :cnfile")],
    "[l": [("normal", "[l", "mapped to :lprevious")],
    "]l": [("normal", "]l", "mapped to :lnext")],
    "[L": [("normal", "[L", "mapped to :lrewind")],
    "]L": [("normal", "]L", "mapped to :llast")],
    "[CTRL-L": [("normal", "[ CTRL-L", "mapped to :lpfile")],
    "]CTRL-L": [("normal", "] CTRL-L", "mapped to :lnfile")],
    "[t": [("normal", "[t", "mapped to :tprevious")],
    "]t": [("normal", "]t", "mapped to :tnext")],
    "[T": [("normal", "[T", "mapped to :trewind")],
    "]T": [("normal", "]T", "mapped to :tlast")],
    "[CTRL-T": [("normal", "[ CTRL-T", "mapped to :ptprevious")],
    "]CTRL-T": [("normal", "] CTRL-T", "mapped to :ptnext")],
    "[a": [("normal", "[a", "mapped to :previous")],
    "]a": [("normal", "]a", "mapped to :next")],
    "[A": [("normal", "[A", "mapped to :rewind")],
    "]A": [("normal", "]A", "mapped to :last")],
    "[b": [("normal", "[b", "mapped to :bprevious")],
    "]b": [("normal", "]b", "mapped to :bnext")],
    "[B": [("normal", "[B", "mapped to :brewind")],
    "]B": [("normal", "]B", "mapped to :blast")],
    "[<Space>": [("normal", "[<Space>", "insert an empty line above the cursor without leaving Normal mode, repeat N times")],
    "]<Space>": [("normal", "]<Space>", "insert an empty line below the cursor without leaving Normal mode, repeat N times")],
    "lsp-defaults": [],  # a heading: its one mapping is the tag below
    "K-lsp-default": [("normal", "K", 'show LSP "hover" information about the symbol under the cursor')],
}


def parse_default_mappings(text):
    """Yield (mode, tag, keys, description) for every tag of the section."""
    start = text.index("*default-mappings*")
    end = text.index("DEFAULT AUTOCOMMANDS", start)
    tags = re.findall(r"\|([^|\s]+)\|", text[start:end])
    tags = [t for t in tags if t not in ("startup", ":mapclear")]
    unknown = [t for t in tags if t not in DEFAULT_MAPPINGS]
    unused = [t for t in DEFAULT_MAPPINGS if t not in tags]
    if unknown or unused:
        raise SystemExit(
            f"vim_diff.txt default-mappings changed: unknown tags {unknown}, "
            f"tags no longer listed {unused}; update DEFAULT_MAPPINGS"
        )
    return [(mode, tag, keys, desc) for tag in tags for mode, keys, desc in DEFAULT_MAPPINGS[tag]]


def derive(doc):
    """The entry list: index rows that are bindings, then default mappings.

    A default mapping replaces the index row with the same mode and keys,
    because that is what the key does in `nvim --clean`.
    """
    index = [r for r in parse_index((doc / "index.txt").read_text()) if is_binding(r)]
    defaults = parse_default_mappings((doc / "vim_diff.txt").read_text())
    overridden = {(m, k) for m, _, k, _ in defaults}
    rows = [r for r in index if (r[0], r[2]) not in overridden] + defaults
    seen = set()
    for mode, _, keys, _ in rows:
        if (mode, keys) in seen:
            raise SystemExit(f"duplicate entry: {mode} {keys}")
        seen.add((mode, keys))
    return rows


# ---------------------------------------------------------------------------
# Ownership: which category classifies an entry.
# The family file an entry lives in is the one its ticket owns.

def keyset(text):
    return set(text.split())


MOUSE = re.compile(r"Mouse>|ScrollWheel")

NORMAL = {
    5: keyset("h j k l w b e 0 $ d{motion} dd x i a u CTRL-R . : 1 2 3 4 5 6 7 8 9"),
    7: keyset(
        "<BS> CTRL-H <NL> CTRL-J <CR> CTRL-M CTRL-N CTRL-P <Space> % {count}% ( ) + , - ; "
        "B E F{char} G H L M T{char} W ^ _ f{char} t{char} { | } <C-End> <C-Home> <C-Left> "
        "<C-Right> <Down> <End> <Home> <Left> <Right> <S-Left> <S-Right> <Up> "
        "[# ]# [( ]) [* ]* [/ ]/ [[ [] ][ ]] [m ]m [{ ]} "
        "g$ g0 g^ g_ gE ge gg gj gk gm gM go g<Down> g<End> g<Home> g<Up>"
    ),
    8: keyset(
        "CTRL-B CTRL-D CTRL-E CTRL-F CTRL-U CTRL-Y <S-NL> <S-CR> <S-+> <S--> <PageDown> "
        "<PageUp> <S-Down> <S-Up> z<CR> z+ z- z. z^ zb zt zz zH zL ze zh zl zs z<Left> z<Right>"
    ),
    9: keyset('"{register} C D P S X Y c{motion} cc p s y{motion} yy <Del> [P ]P [p ]p gP gp'),
    11: keyset(
        "CTRL-A CTRL-X !{motion}{filter} !!{filter} <{motion} << ={motion} == >{motion} >> J "
        "r{char} ~ ~{motion} g? g?? g?g? gJ gU{motion} gu{motion} g~{motion} gq{motion} "
        "gw{motion}"
    ),
    12: keyset("A I O o <Insert> gI gi"),
    13: keyset("R gR gr{char}"),
    14: keyset("v V gv"),
    15: keyset("CTRL-V zp zP zy"),
    16: keyset("U <Undo> g+ g-"),
    18: keyset("<Tab> CTRL-I CTRL-O m{A-Za-z} [' ]' [` ]` g'{mark} g`{mark} g, g;"),
    19: keyset("# * /{pattern}<CR> /<CR> ?{pattern}<CR> ?<CR> N n g# g* gD gd gN gn"),
    20: keyset("{count}:"),
    21: keyset('@{a-z} @: @@ q{0-9a-zA-Z"} q Q'),
    22: keyset("& g&"),
    23: keyset("q: q/ q?"),
    24: keyset("z{height}<CR>"),
    25: keyset("CTRL-<Tab> <C-Tab> gT gt g<Tab>"),
    26: keyset("CTRL-^ ZZ ZQ [f ]f gf gF [a ]a [A ]A [b ]b [B ]B"),
    27: keyset(
        "[z ]z zA zC zD zE zF zM zN zO zR zX za zc zd zf{motion} zi zj zk zm zn zo zr zv zx"
    ),
    28: keyset("[q ]q [Q ]Q [l ]l [L ]L"),
    29: keyset("CTRL-T CTRL-] K g] [d ]d [D ]D [t ]t [T ]T grn gra grt"),
    30: keyset("grr gri gO"),
    31: keyset("[I ]I [i ]i"),
    32: keyset("gc{motion} gcc"),
    38: keyset("<F1> <Help>"),
}
# keys written with a space in them
NORMAL_SPACED = {
    "CTRL-W {char}": 24, "g CTRL-]": 29, "[ CTRL-I": 31, "] CTRL-I": 31,
    "[ CTRL-Q": 28, "] CTRL-Q": 28, "[ CTRL-L": 28, "] CTRL-L": 28,
    "[ CTRL-T": 29, "] CTRL-T": 29,
}
CTRL_W = {
    25: keyset("T gt gT g<Tab>"),
    26: keyset("CTRL-F f F gf gF"),
    29: keyset("CTRL-D d CTRL-] ] gCTRL-] g]"),
    31: keyset("CTRL-I i"),
}
INSERT = {
    13: keyset("{char1}<BS>{char2} CTRL-K{char1}{char2} CTRL-Q CTRL-SHIFT-Q{char} CTRL-V{char} "
               "CTRL-SHIFT-V{char} CTRL-V{number} <Insert>"),
    17: keyset("CTRL-]"),
    29: keyset("CTRL-S"),
    31: keyset("CTRL-N CTRL-P"),
    38: keyset("<F1> <Help>"),
}
VISUAL = {
    15: keyset("CTRL-V A I O"),
    19: keyset("# *"),
    20: keyset(":"),
    21: keyset('Q @{0-9a-z".=*+}'),
    29: keyset("CTRL-] K gra"),
    32: keyset("gc"),
}
CMDLINE = {
    17: keyset("CTRL-]"),
    19: keyset("CTRL-G CTRL-T"),
}


def lookup(table, keys, default):
    squeezed = keys.replace(" ", "")
    for ticket, names in table.items():
        if squeezed in names:
            return ticket
    return default


def owner(mode, keys):
    """The ticket number that owns the entry. Anything no family claims goes
    to the miscellaneous ticket (36)."""
    if MOUSE.search(keys):
        return 36
    if mode == "insert":
        if keys.startswith("CTRL-X "):
            return 31
        return lookup(INSERT, keys, 12)
    if mode == "insert-completion":
        return 31
    if mode == "operator-pending":
        return {"v": 14, "V": 14, "CTRL-V": 15, "gc": 32}.get(keys, 10)
    if mode == "visual":
        return lookup(VISUAL, keys, 14)
    if mode == "cmdline":
        return lookup(CMDLINE, keys, 23)
    if mode == "cmdline-wildmenu":
        return 23
    assert mode == "normal", mode
    if keys in NORMAL_SPACED:
        return NORMAL_SPACED[keys]
    if keys.startswith("CTRL-W "):
        return lookup(CTRL_W, keys[len("CTRL-W "):], 24)
    if keys[0] in "'`":
        return 18
    if " " in keys:
        return 36
    return lookup(NORMAL, keys, 36)


# ---------------------------------------------------------------------------
# Output


def entries(doc):
    return [
        {"mode": m, "keys": k, "tag": t, "description": d, "ticket": owner(m, k)}
        for m, t, k, d in derive(doc)
    ]


def read_entries(path):
    """The mode, keys, tag and description of each entry of a matrix file.

    Reads only the one-line strings this script writes, which is all those
    four fields ever are.
    """
    found = []
    for line in path.read_text().split("\n"):
        if line == "[[entry]]":
            found.append({})
            continue
        m = re.match(r"^(mode|keys|tag|description) = (.*)$", line)
        if not m or not found:
            continue
        raw = m.group(2)
        if raw.startswith("'"):
            value = raw[1:-1]
        else:
            value = re.sub(r"\\(.)", r"\1", raw[1:-1])
        found[-1][m.group(1)] = value
    return found


def verify(doc):
    want = {(e["mode"], e["keys"]): e for e in entries(doc)}
    have = {}
    for path in sorted(HERE.glob("*.toml")):
        for e in read_entries(path):
            have[(e["mode"], e["keys"])] = e
    problems = []
    for key in want.keys() - have.keys():
        problems.append(f"missing from the matrix: {key[0]} {key[1]}")
    for key in have.keys() - want.keys():
        problems.append(f"not in the Neovim docs: {key[0]} {key[1]}")
    for key in want.keys() & have.keys():
        for field in ("tag", "description"):
            if want[key][field] != have[key][field]:
                problems.append(f"{key[0]} {key[1]}: {field} differs from the docs")
    for p in sorted(problems):
        print(p)
    print(f"{len(want)} entries derived, {len(have)} in the matrix, {len(problems)} problem(s)")
    return 1 if problems else 0




if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    flags = {a for a in sys.argv[1:] if a.startswith("--")}
    if len(args) != 1 or flags - {"--verify"}:
        raise SystemExit(__doc__)
    doc = Path(args[0])
    if "--verify" in flags:
        sys.exit(verify(doc))
    else:
        for e in entries(doc):
            print(f"{e['ticket']:02}\t{e['mode']}\t{e['keys']}\t{e['tag']}\t{e['description']}")
