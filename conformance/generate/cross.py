#!/usr/bin/env python3
"""Write the case files of the cross product.

    conformance/generate/cross.py           # write conformance/cases/cross/<operator>.toml
    conformance/generate/cross.py --check   # fail if a case file is not what would be written

The cross product is every Operator with every Supported Motion and Text
object, each case run three ways: alone, followed by `.`, followed by `u`.
There is one case file per Operator, in the compact form (`[[product]]`), and
`generate.py` writes its Goldens as for any other case file:

    conformance/generate/cross.py
    conformance/generate/generate.py cases/cross/*.toml

This is tooling: the repo check never runs it. It reads the Conformance
matrix and refuses to write when a Motion or Text object of the matrix has no
point in the table below, or a point names an entry that is not Supported.
"""

import re
import sys
from pathlib import Path

if sys.version_info < (3, 11):
    sys.exit("cross.py needs Python 3.11 or newer (for tomllib)")

import tomllib

ROOT = Path(__file__).resolve().parent.parent
MATRIX = ROOT / "matrix"
CROSS = ROOT / "cases" / "cross"
# The filter of `!`: one command, of every POSIX system. It moves each small
# letter one on, so a second run (`.`) changes the text again.
FILTER = "tr a-z b-za"

# The Operators: file stem, keys, and what ends the command. `c` types a
# fixed replacement, `!` the fixed filter command. A stem is a word where the
# keys make no good file name (`<`, `!`) or differ from another only in case
# (`gu`, `gU`).
OPERATORS = [
    ("d", "d", ""),
    ("c", "c", "XY<Esc>"),
    ("y", "y", ""),
    ("shift-left", "<", ""),
    ("shift-right", ">", ""),
    ("lower", "gu", ""),
    ("upper", "gU", ""),
    ("swap-case", "g~", ""),
    ("rot13", "g?", ""),
    ("gq", "gq", ""),
    ("gw", "gw", ""),
    ("indent", "=", ""),
    ("filter", "!", FILTER + "<CR>"),
]

# Each case three ways: alone, repeated, undone.
THEN = ["", ".", "u"]

# One buffer for every case: 22 lines, so the window shows all of it. It has
# what the Motions and Text objects look for: words and WORDS, sentences,
# paragraphs, nested brackets of every kind, the three quotes, tags, a
# function with its braces in the first column, a C comment in one line and
# one in two, `#if` … `#else` … `#endif`, and methods in a class.
BUFFER = """\
one two three four. Five six, seven (eight nine) ten.
  alpha beta-gamma (delta (epsilon zeta) eta) theta
call(arg, "double quoted" + 'single' + `tick`) [x[1], y] <a<b>>

Second paragraph here.  Another sentence follows it!  And a
third one that goes on over the line break.

<div><p>some <b>bold</b> text</p> tail</div>

#if A
int f(int a)
{
    if (a) { return a[0]; } /* note */
    return 0;
}
#else
/* a comment
   in two lines */
#endif
class C { void m() { x(); } void n() { y(); } }

last line 99 here
"""

# Cursors, as `[line, byte column]`.
PARENS = (2, 22)  # in `delta`, inside two pairs of parentheses
DOUBLE = (3, 14)  # in `double`, inside double quotes inside parentheses
SINGLE = (3, 31)  # in `single`
TICK = (3, 41)  # in `tick`
SQUARE = (3, 50)  # on `1`, inside two pairs of square brackets
ANGLE = (3, 60)  # on `b`, inside two pairs of angle brackets
PROSE = (5, 34)  # in `sentence`, the second sentence of a paragraph
TAGS = (8, 17)  # in `bold`, inside three tag blocks
BRACES = (13, 15)  # in `return`, inside two pairs of braces and `#if`
COMMENT = (18, 6)  # in the second line of a C comment
METHOD = (20, 21)  # on `x`, inside a method of a class

# Every Motion runs from these two; a Text object from the first and from
# where it has something to select.
EVERYWHERE = [PARENS, BRACES]

# Keys typed before the Operator, for the Motions that need a state.
FIND = "fe"  # a character search to repeat
SEARCH = "/re<CR>"  # a search pattern; also a jump, which sets the mark '
MARKS = "kmamAjjmbk"  # mark a and A in the line above, b in the line below
CHANGED = "yiwj"  # the marks [ and ] in the line above
SELECTED = "viw<Esc>j"  # the marks < and > in the line above
FOLD_HERE = "zfjzo"  # an open fold of this line and the next
FOLD_BELOW = "jzfjzok"  # an open fold that begins in the next line
FOLD_ABOVE = "kzfkzojj"  # an open fold that ends in the line above
EDITS = "xjjxk"  # two entries in the changelist

# The Motions and Text objects: matrix family, mode and keys of the entry,
# then its points. A point is the keys of the Motion, or `(setup, keys)`, or
# `(setup, keys, again)` for the two Motions the Oracle does not repeat whole:
# `.` after `dg'a` waits for the name of a mark, and `again` is that name.
# `at` is where it runs when not from EVERYWHERE.
TABLE = [
    # left and right
    ("engine", "normal", "h", ["h"]),
    ("engine", "normal", "l", ["l"]),
    ("motions", "normal", "<BS>", ["<BS>"]),
    ("motions", "normal", "CTRL-H", ["<C-h>"]),
    ("motions", "normal", "<Space>", ["<Space>"]),
    ("motions", "normal", "<Left>", ["<Left>"]),
    ("motions", "normal", "<Right>", ["<Right>"]),
    ("engine", "normal", "0", ["0"]),
    ("engine", "normal", "$", ["$", "2$"]),
    ("motions", "normal", "<Home>", ["<Home>"]),
    ("motions", "normal", "<End>", ["<End>"]),
    ("motions", "normal", "^", ["^"]),
    ("motions", "normal", "|", ["|", "10|", "30|"]),
    ("motions", "normal", "f{char}", ["fe", "2fe"]),
    ("motions", "normal", "F{char}", ["Fa"]),
    ("motions", "normal", "t{char}", ["te"]),
    ("motions", "normal", "T{char}", ["Ta"]),
    ("motions", "normal", ";", [(FIND, ";")]),
    ("motions", "normal", ",", [(FIND + ";", ",")]),
    ("motions", "normal", "g0", ["g0"]),
    ("motions", "normal", "g^", ["g^"]),
    ("motions", "normal", "g$", ["g$"]),
    ("motions", "normal", "gm", ["gm"]),
    ("motions", "normal", "gM", ["gM"]),
    ("motions", "normal", "g<Home>", ["g<Home>"]),
    ("motions", "normal", "g<End>", ["g<End>"]),
    # up and down
    ("engine", "normal", "j", ["j", "2j"]),
    ("engine", "normal", "k", ["k"]),
    ("motions", "normal", "<Down>", ["<Down>"]),
    ("motions", "normal", "<Up>", ["<Up>"]),
    ("motions", "normal", "<NL>", ["<NL>"]),
    ("motions", "normal", "CTRL-J", ["<C-j>"]),
    ("motions", "normal", "CTRL-N", ["<C-n>"]),
    ("motions", "normal", "CTRL-P", ["<C-p>"]),
    ("motions", "normal", "<CR>", ["<CR>"]),
    ("motions", "normal", "CTRL-M", ["<C-m>"]),
    ("motions", "normal", "+", ["+"]),
    ("motions", "normal", "-", ["-"]),
    ("motions", "normal", "_", ["_", "2_"]),
    ("motions", "normal", "g_", ["g_"]),
    ("motions", "normal", "G", ["G", "5G"]),
    ("motions", "normal", "gg", ["gg", "15gg"]),
    ("motions", "normal", "<C-End>", ["<C-End>"]),
    ("motions", "normal", "<C-Home>", ["<C-Home>"]),
    ("motions", "normal", "{count}%", ["50%"]),
    ("motions", "normal", "go", ["go", "100go"]),
    ("motions", "normal", "gj", ["gj"]),
    ("motions", "normal", "gk", ["gk"]),
    ("motions", "normal", "g<Down>", ["g<Down>"]),
    ("motions", "normal", "g<Up>", ["g<Up>"]),
    ("motions", "normal", "H", ["H"]),
    ("motions", "normal", "M", ["M"]),
    ("motions", "normal", "L", ["L"]),
    # words
    ("engine", "normal", "w", ["w", "3w"]),
    ("engine", "normal", "b", ["b"]),
    ("engine", "normal", "e", ["e", "2e"]),
    ("motions", "normal", "ge", ["ge"]),
    ("motions", "normal", "W", ["W"]),
    ("motions", "normal", "B", ["B"]),
    ("motions", "normal", "E", ["E"]),
    ("motions", "normal", "gE", ["gE"]),
    ("motions", "normal", "<C-Left>", ["<C-Left>"]),
    ("motions", "normal", "<C-Right>", ["<C-Right>"]),
    ("motions", "normal", "<S-Left>", ["<S-Left>"]),
    ("motions", "normal", "<S-Right>", ["<S-Right>"]),
    # sentences, paragraphs, sections
    ("motions", "normal", "(", ["("], [PARENS, BRACES, PROSE]),
    ("motions", "normal", ")", [")"], [PARENS, BRACES, PROSE]),
    ("motions", "normal", "{", ["{"], [PARENS, BRACES, PROSE]),
    ("motions", "normal", "}", ["}"], [PARENS, BRACES, PROSE]),
    ("motions", "normal", "[[", ["[["]),
    ("motions", "normal", "[]", ["[]"]),
    ("motions", "normal", "][", ["]["]),
    ("motions", "normal", "]]", ["]]"]),
    # brackets, comments, conditionals, methods
    ("motions", "normal", "%", ["%"], [PARENS, BRACES, SQUARE]),
    ("motions", "normal", "[(", ["[("]),
    ("motions", "normal", "])", ["])"]),
    ("motions", "normal", "[{", ["[{"]),
    ("motions", "normal", "]}", ["]}"]),
    ("motions", "normal", "[#", ["[#"]),
    ("motions", "normal", "]#", ["]#"]),
    ("motions", "normal", "[/", ["[/"], [PARENS, BRACES, COMMENT]),
    ("motions", "normal", "]/", ["]/"], [PARENS, BRACES, COMMENT]),
    ("motions", "normal", "[*", ["[*"], [PARENS, BRACES, COMMENT]),
    ("motions", "normal", "]*", ["]*"], [PARENS, BRACES, COMMENT]),
    ("motions", "normal", "[m", ["[m"], [PARENS, BRACES, METHOD]),
    ("motions", "normal", "]m", ["]m"], [PARENS, BRACES, METHOD]),
    # searches
    ("search", "normal", "/{pattern}<CR>", ["/re<CR>", "/re/e<CR>"]),
    ("search", "normal", "?{pattern}<CR>", ["?re<CR>"]),
    ("search", "normal", "/<CR>", [(SEARCH, "/<CR>")]),
    ("search", "normal", "?<CR>", [(SEARCH, "?<CR>")]),
    ("search", "normal", "n", [(SEARCH, "n")]),
    ("search", "normal", "N", [(SEARCH, "N")]),
    ("search", "normal", "gn", [(SEARCH, "gn")]),
    ("search", "normal", "gN", [(SEARCH, "gN")]),
    ("search", "normal", "*", ["*"]),
    ("search", "normal", "#", ["#"]),
    ("search", "normal", "g*", ["g*"]),
    ("search", "normal", "g#", ["g#"]),
    ("search", "normal", "gd", ["gd"]),
    ("search", "normal", "gD", ["gD"]),
    # marks
    ("marks", "normal", "'{a-zA-Z0-9}", [(MARKS, "'a"), (MARKS, "'b"), (MARKS, "'A")]),
    ("marks", "normal", "`{a-zA-Z0-9}", [(MARKS, "`a"), (MARKS, "`b"), (MARKS, "`A")]),
    ("marks", "normal", "g'{mark}", [(MARKS, "g'a", "b")]),
    ("marks", "normal", "g`{mark}", [(MARKS, "g`b", "a")]),
    ("marks", "normal", "['", [(MARKS, "['")]),
    ("marks", "normal", "]'", [(MARKS, "]'")]),
    ("marks", "normal", "[`", [(MARKS, "[`")]),
    ("marks", "normal", "]`", [(MARKS, "]`")]),
    ("marks", "normal", "''", [(SEARCH, "''")]),
    ("marks", "normal", "``", [(SEARCH, "``")]),
    ("marks", "normal", "'[", [(CHANGED, "'[")]),
    ("marks", "normal", "']", [(CHANGED, "']")]),
    ("marks", "normal", "`[", [(CHANGED, "`[")]),
    ("marks", "normal", "`]", [(CHANGED, "`]")]),
    ("marks", "normal", "'<", [(SELECTED, "'<")]),
    ("marks", "normal", "'>", [(SELECTED, "'>")]),
    ("marks", "normal", "`<", [(SELECTED, "`<")]),
    ("marks", "normal", "`>", [(SELECTED, "`>")]),
    ("marks", "normal", "'(", ["'("], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "')", ["')"], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "`(", ["`("], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "`)", ["`)"], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "'{", ["'{"], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "'}", ["'}"], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "`{", ["`{"], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "`}", ["`}"], [PARENS, BRACES, PROSE]),
    ("marks", "normal", "g;", [(EDITS, "g;")]),
    ("marks", "normal", "g,", [(EDITS + "g;g;", "g,")]),
    # folds
    ("fold", "normal", "[z", [(FOLD_HERE + "j", "[z")]),
    ("fold", "normal", "]z", [(FOLD_HERE, "]z")]),
    ("fold", "normal", "zj", [(FOLD_BELOW, "zj")]),
    ("fold", "normal", "zk", [(FOLD_ABOVE, "zk")]),
    # Text objects
    ("textobjects", "operator-pending", "aw", ["aw", "2aw"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "iw", ["iw", "3iw"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "aW", ["aW"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "iW", ["iW"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "as", ["as", "2as"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "is", ["is", "2is"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "ap", ["ap", "2ap"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "ip", ["ip", "2ip"], [PARENS, PROSE]),
    ("textobjects", "operator-pending", "ab", ["ab", "2ab"], [PARENS, DOUBLE]),
    ("textobjects", "operator-pending", "ib", ["ib", "2ib"], [PARENS, DOUBLE]),
    ("textobjects", "operator-pending", "a(", ["a("], [PARENS, DOUBLE]),
    ("textobjects", "operator-pending", "i(", ["i("], [PARENS, DOUBLE]),
    ("textobjects", "operator-pending", "a)", ["a)"], [PARENS, DOUBLE]),
    ("textobjects", "operator-pending", "i)", ["i)"], [PARENS, DOUBLE]),
    ("textobjects", "operator-pending", "aB", ["aB", "2aB"], [PARENS, BRACES, METHOD]),
    ("textobjects", "operator-pending", "iB", ["iB", "2iB"], [PARENS, BRACES, METHOD]),
    ("textobjects", "operator-pending", "a{", ["a{"], [PARENS, BRACES, METHOD]),
    ("textobjects", "operator-pending", "i{", ["i{"], [PARENS, BRACES, METHOD]),
    ("textobjects", "operator-pending", "a}", ["a}"], [PARENS, BRACES, METHOD]),
    ("textobjects", "operator-pending", "i}", ["i}"], [PARENS, BRACES, METHOD]),
    ("textobjects", "operator-pending", "a[", ["a[", "2a["], [PARENS, SQUARE, BRACES]),
    ("textobjects", "operator-pending", "i[", ["i[", "2i["], [PARENS, SQUARE, BRACES]),
    ("textobjects", "operator-pending", "a]", ["a]"], [PARENS, SQUARE, BRACES]),
    ("textobjects", "operator-pending", "i]", ["i]"], [PARENS, SQUARE, BRACES]),
    ("textobjects", "operator-pending", "a<", ["a<", "2a<"], [PARENS, ANGLE, TAGS]),
    ("textobjects", "operator-pending", "i<", ["i<", "2i<"], [PARENS, ANGLE, TAGS]),
    ("textobjects", "operator-pending", "a>", ["a>"], [PARENS, ANGLE, TAGS]),
    ("textobjects", "operator-pending", "i>", ["i>"], [PARENS, ANGLE, TAGS]),
    ("textobjects", "operator-pending", "at", ["at", "2at"], [PARENS, TAGS]),
    ("textobjects", "operator-pending", "it", ["it", "2it"], [PARENS, TAGS]),
    ("textobjects", "operator-pending", 'a"', ['a"'], [PARENS, DOUBLE, SINGLE]),
    ("textobjects", "operator-pending", 'i"', ['i"'], [PARENS, DOUBLE, SINGLE]),
    ("textobjects", "operator-pending", "a'", ["a'"], [PARENS, DOUBLE, SINGLE]),
    ("textobjects", "operator-pending", "i'", ["i'"], [PARENS, DOUBLE, SINGLE]),
    ("textobjects", "operator-pending", "a`", ["a`"], [PARENS, DOUBLE, TICK]),
    ("textobjects", "operator-pending", "i`", ["i`"], [PARENS, DOUBLE, TICK]),
    ("language", "operator-pending", "gc", ["gc"], [PARENS, COMMENT]),
]

# The wide-character cases, `cases/cross/wide.toml`: one buffer with a line
# for each kind of text whose characters are not one byte, one cell and one
# code point each. Every key sequence of WIDE_KEYS runs from the start of
# every line; the blocks of WIDE_BLOCKS run over all of them.
WIDE_LINES = [
    ("Hangul", "\ud55c\uae00 \ud14d\uc2a4\ud2b8 abc \uac00\ub098\ub2e4.\ub05d"),
    ("CJK", "\u6f22\u5b57\u304b\u306a\u4ea4\u3058\u308a\u6587 abc \u4e2d\u6587\u3002\u53e5"),
    ("combining marks", "e\u0301a\u0308\u0301 cafe\u0301 x\u0323\u0307y e\u0301"),
    ("ZWJ emoji", "a\U0001f468\u200d\U0001f469\u200d\U0001f467b \U0001f469\u200d\U0001f4bb c"),
    ("flags", "x\U0001f1f0\U0001f1f7y \U0001f1f0\U0001f1f7\U0001f1ef\U0001f1f5 z"),
    ("skin tones", "p\U0001f44d\U0001f3fdq \U0001f44b\U0001f3ff r"),
    ("mixed", "\uac00e\u0301\u6f22\U0001f468\u200d\U0001f469\u200d\U0001f467\U0001f1f0\U0001f1f7\U0001f44d\U0001f3fd end"),
]
WIDE_KEYS = [
    # `l` and `h`
    ("l and h", "l 2l 3l 4l 5l 6l $ $h $2h $3h $4h $5h <Space> 3<Space> $<BS> $3<BS> 3lh 4l2h"),
    # `x`, with a put, a repeat and an undo
    ("x", "x lx 2lx 3lx 4lx $x 2x l3x 2lX 3l2X $X $hx xp lxp 2lxp 3lxP x. lx. 2lxu lxx"),
    # `r`, with a one-byte and a wide character
    ("r", "rZ lrZ 2lrZ 3lrZ 4lrZ $rZ r\uac00 lr\uac00 2lr\uac00 3lr\uac00 2rZ l2rZ 2l3r\uac00 9rZ lrZ. 2lrZu"),
    # `|`: a column inside a wide character is the character
    ("|", "1| 2| 3| 4| 5| 6| 7| 8| 9| 10| 12| 20| d3| d5|"),
    # the middle of the screen line and of the text
    ("gm", "gm gM g$ g0 g^ 50gM dgm"),
    # word motions, alone and under an Operator
    ("words", "w 2w 3w 4w W 2W e 2e 3e E 2E $b $2b $3b $B $2B $ge $2ge $gE"
              " dw de dW cwX<Esc> $db 2wdaw wdiw ye wyiw"),
    # the mark `]` after a yank, a case Operator and a put: at the start of
    # the last character after an exclusive Motion, else at its last byte
    ("the mark ]", "y2l y3| y5| yve yvl wy2l $yl yiw yW g~2l gU3| g?e y2lp ly2lP y2l3p y2lgp yyp yyP"),
]
WIDE_BLOCKS = (
    "<C-v>6j l<C-v>6jl 2l<C-v>6j2l 3l<C-v>6j <C-v>6j3l 6j<C-v>6kl 2l<C-v>6j$"
    " 3j<C-v>jl 3jl<C-v>2j2l 6j2l<C-v>3kll l<C-v>6jo 2l<C-v>6jlO",
    " d y rx r\uac00 ~ IX<Esc> AX<Esc> cX<Esc> > < d. du",
)

# Lines of more than half the screen's width, so `gm` (column 41) and the
# columns round it land in a wide character: one cell, then 30 of a kind (60 of the
# marked letters, which are one cell each).
WIDE_LONG = [(kind, "a" + unit * 30) for kind, unit in [
    ("Hangul", "\ud55c"),
    ("CJK", "\u6f22"),
    ("combining marks", "e\u0301a\u0308\u0301"),
    ("ZWJ emoji", "\U0001f469\u200d\U0001f4bb"),
    ("flags", "\U0001f1f0\U0001f1f7"),
    ("skin tones", "\U0001f44d\U0001f3fd"),
]]
WIDE_LONG_KEYS = "gm gM 40| 41| 42| 43| $gm dgm ygm gmx gmrZ gmr\uac00 gml gmh 25gM 75gM"


def render_wide():
    """The case file of the wide-character cases."""
    count = len(WIDE_LINES) * sum(len(keys.split(" ")) for _, keys in WIDE_KEYS)
    selects, operators = (axis.split(" ") for axis in WIDE_BLOCKS)
    count += len(selects) * len(operators)
    count += len(WIDE_LONG) * len(WIDE_LONG_KEYS.split(" "))
    out = [
        "# Wide characters, combining marks and emoji sequences: Hangul, CJK, a base",
        "# with combining marks, ZWJ emoji, flag pairs and skin tones, under `l` and",
        "# `h`, `x`, `r`, `|`, `gm`, the word motions and blockwise Visual mode.",
        "#",
        f"# Written by conformance/generate/cross.py: do not edit, change the generator. {count} cases.",
        "",
        "[defaults]",
        'buffer = """',
        *(text for _, text in WIDE_LINES),
        '"""',
    ]
    for number, (kind, _) in enumerate(WIDE_LINES, 1):
        out += [
            "",
            "[[product]]",
            f"name = '{kind}: {{keys}}'",
            "keys = '{keys}'",
            f"cursor = [{number}, 0]",
            "axes = [[",
        ]
        for what, keys in WIDE_KEYS:
            out += [f"  # {what}"]
            out += [f"  {{ keys = {quoted(notation(key))} }}," for key in keys.split(" ")]
        out += ["]]"]
    out += [
        "",
        "# blocks over every line",
        "[[product]]",
        "name = 'block: {select}{op}'",
        "keys = '{select}{op}'",
        "axes = [",
        "  [" + ", ".join(f"{{ select = {quoted(notation(select))} }}" for select in selects) + "],",
        "  [" + ", ".join(f"{{ op = {quoted(notation(op))} }}" for op in operators) + "],",
        "]",
    ]
    out += ["", "# long lines: the middle of the screen is inside a wide character"]
    for number, (kind, _) in enumerate(WIDE_LONG, 1):
        out += [
            "",
            "[[product]]",
            f"name = 'long {kind}: {{keys}}'",
            "keys = '{keys}'",
            'buffer = """',
            *(text for _, text in WIDE_LONG),
            '"""',
            f"cursor = [{number}, 0]",
            "axes = [[" + ", ".join(f"{{ keys = {quoted(notation(key))} }}" for key in WIDE_LONG_KEYS.split(" ")) + "]]",
        ]
    return "\n".join(out) + "\n", count


# Entries of Operator-pending mode that are no Text object: they force the
# type of the Motion that follows.
FORCE = {("visual", "v"), ("visual", "V"), ("visual-block", "CTRL-V")}


def matrix():
    """The status of every entry: (family, mode, keys) -> status."""
    entries = {}
    for path in sorted(MATRIX.glob("*.toml")):
        for entry in tomllib.loads(path.read_text(encoding="utf-8")).get("entry", []):
            entries[(path.stem, entry["mode"], entry["keys"])] = entry["status"]
    return entries


def check_table(entries):
    """Every point is of a Supported entry; no Motion or Text object is left out."""
    problems = []
    named = set()
    for family, mode, keys, *_ in TABLE:
        entry = (family, mode, keys)
        if entry in named:
            problems.append(f"{family}: `{keys}` is in the table twice")
        named.add(entry)
        if entries.get(entry) != "supported":
            problems.append(f"{family}: `{keys}` ({mode}) is {entries.get(entry, 'not in the matrix')}, not Supported")
    for (family, mode, keys), status in entries.items():
        if status != "supported" or (family, mode, keys) in named:
            continue
        if family == "motions" and mode == "normal":
            problems.append(f"motions: the Motion `{keys}` has no point")
        if mode == "operator-pending" and (family, keys) not in FORCE:
            problems.append(f"{family}: the Text object `{keys}` has no point")
    return problems


def notation(keys):
    """The keys as a case file writes them: a `<` that is itself a key is `<lt>`."""
    return re.sub(r"<(?![A-Za-z][A-Za-z0-9-]*>)", "<lt>", keys)


def quoted(text):
    """A TOML string."""
    if "'" not in text and "\n" not in text:
        return f"'{text}'"
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def points():
    """The points of each cursor and `again`, in the order of the table."""
    by_cursor = {}
    for family, mode, keys, instances, *rest in TABLE:
        for cursor in rest[0] if rest else EVERYWHERE:
            for instance in instances:
                setup, motion, again = ("", instance, "") if isinstance(instance, str) else (*instance, "")[:3]
                point = (notation(setup), notation(motion))
                if any(point in seen for (at, _), seen in by_cursor.items() if at == cursor):
                    sys.exit(f"the point {point} is twice at {cursor}")
                seen = by_cursor.setdefault((cursor, again), [])
                if point in seen:
                    sys.exit(f"the point {point} is twice at {cursor}")
                seen.append(point)
    return by_cursor


def render(operator, finish):
    """The full case file of one Operator."""
    by_cursor = points()
    count = sum(len(p) for p in by_cursor.values()) * len(THEN)
    out = [
        f"# The cross product of `{operator}`: every Supported Motion and Text object, each",
        "# alone, followed by `.` and followed by `u`.",
        "#",
        f"# Written by conformance/generate/cross.py: do not edit, change the generator. {count} cases.",
        "",
        "[defaults]",
        'buffer = """',
        BUFFER.rstrip("\n"),
        '"""',
    ]
    for cursor, again in sorted(by_cursor):
        line = BUFFER.split("\n")[cursor[0] - 1]
        out += [
            "",
            f"# from line {cursor[0]}, on `{line[cursor[1]]}` of `{line.strip()}`"
            + (f"; `.` is given the mark `{again}`" if again else ""),
            "[[product]]",
            f"name = '{cursor[0]},{cursor[1]} {{setup}}{{op}}{{motion}}{{finish}}{{then}}'",
            "keys = '{setup}{op}{motion}{finish}{then}'",
            f"cursor = [{cursor[0]}, {cursor[1]}]",
            "axes = [",
            f"  [{{ op = {quoted(notation(operator))}, finish = {quoted(finish)} }}],",
            "  [",
        ]
        out += [f"    {{ setup = {quoted(setup)}, motion = {quoted(motion)} }}," for setup, motion in by_cursor[cursor, again]]
        out += ["  ],", "  [" + ", ".join(f"{{ then = {quoted(then + again if then == '.' else then)} }}" for then in THEN) + "],", "]"]
    return "\n".join(out) + "\n", count


def main(arguments):
    check = arguments == ["--check"]
    if arguments and not check:
        sys.exit(__doc__.strip())
    problems = check_table(matrix())
    if problems:
        sys.exit("\n".join(problems))

    stale, total = [], 0
    for stem, operator, finish in OPERATORS:
        path = CROSS / f"{stem}.toml"
        content, count = render(operator, finish)
        total += count
        if check:
            if not path.is_file() or path.read_text(encoding="utf-8") != content:
                stale.append(f"cases/cross/{stem}.toml is not what cross.py writes")
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8", newline="\n")
    wide, wide_count = render_wide()
    wide_path = CROSS / "wide.toml"
    if check:
        if not wide_path.is_file() or wide_path.read_text(encoding="utf-8") != wide:
            stale.append("cases/cross/wide.toml is not what cross.py writes")
    else:
        wide_path.write_text(wide, encoding="utf-8", newline="\n")
    if stale:
        sys.exit("\n".join(stale))
    done = "checked" if check else "written"
    print(f"{total} cases in {len(OPERATORS)} files: {done}")
    print(f"{wide_count} wide-character cases in cases/cross/wide.toml: {done}")


if __name__ == "__main__":
    main(sys.argv[1:])
