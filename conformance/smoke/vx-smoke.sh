#!/usr/bin/env bash
# The smoke script: the real `vx` binary against what Neovim 0.11.5 does.
#
#   conformance/smoke/vx-smoke.sh            build `vx`, run every smoke case
#   conformance/smoke/vx-smoke.sh <words>    only the cases whose name has <words> in it
#
# For each case of `expected.txt` it writes the buffer to a temporary file,
# starts `vx` on it in a private tmux server, types the keys, `:w` and `:qa`,
# and compares the written file and the cursor with the recorded expectation.
# A case with several `keys:` lines starts `vx` once for each, on the same
# file and the same state directory. It prints every case with `pass` or `FAIL`
# and exits non-zero when one differs.
#
# `expected.txt` is written by `record.py` from Neovim and never edited by
# hand: where a case fails, `vx` is wrong. This script needs tmux and cargo,
# and no Neovim. It is tooling outside the repo check (conformance/README.md).
#
# Environment:
#   VX                 use this binary, and do not build
#   CARGO_TARGET_DIR   where to build; default: this worktree's directory, as scripts/check.sh
#   KEEP=1             keep the temporary files of every case, not only of a failing one
set -euo pipefail

COLUMNS_ROWS=(80 24)   # the screen of every Conformance case
STATUS_ROW=23          # the status line of the one window: the row above the command line
START_TIMEOUT=300      # in tenths of a second: `vx` has drawn its first screen
WRITE_TIMEOUT=300      # the keys are done and `:w` has written the file
QUIT_TIMEOUT=100       # `:qa` has ended `vx`

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
root=$(cd "$here/../.." && pwd -P)
expected="$here/expected.txt"
filter="${*:-}"

command -v tmux >/dev/null || { echo "vx-smoke: tmux is not installed" >&2; exit 2; }
[ -f "$expected" ] || { echo "vx-smoke: $expected is missing: run conformance/smoke/record.py" >&2; exit 2; }

if [ -z "${VX:-}" ]; then
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
    echo "vx-smoke: building vx in $CARGO_TARGET_DIR"
    (cd "$root" && cargo build --bin vx)
    VX="$CARGO_TARGET_DIR/debug/vx"
fi
[ -x "$VX" ] || { echo "vx-smoke: $VX is not an executable" >&2; exit 2; }
VX=$(cd "$(dirname "$VX")" && pwd -P)/$(basename "$VX")

work=$(mktemp -d "${TMPDIR:-/tmp}/vx-smoke.XXXXXX")
socket="$work/tmux.sock"
failed_cases=0
passed_cases=0

tm() {
    tmux -S "$socket" -f /dev/null "$@"
}

cleanup() {
    tm kill-server 2>/dev/null || true
    if [ "$failed_cases" -eq 0 ] && [ -z "${KEEP:-}" ]; then
        rm -rf "$work"
    else
        echo "vx-smoke: the files of the cases are kept in $work"
    fi
}
trap cleanup EXIT

screen() {
    tm capture-pane -p -t vx 2>/dev/null
}

# The cursor as the status line shows it, `line:column`, both from 1; "" when
# the screen has no status line.
position() {
    screen | sed -n "${STATUS_ROW}p" | awk '{ print $NF }' | grep -E -x '[0-9]+:[0-9]+' || true
}

# Waits until `vx` has drawn all it has to draw: two looks at the screen, a
# moment apart, show the same.
settle() {
    local before after tries=0
    before=$(screen)
    while [ "$tries" -lt 100 ]; do
        sleep 0.05
        after=$(screen)
        [ "$before" = "$after" ] && return 0
        before=$after
        tries=$((tries + 1))
    done
}

# Sends the bytes collected in `pending` to `vx`.
flush() {
    if [ "${#pending[@]}" -gt 0 ]; then
        tm send-keys -t vx -H "${pending[@]}"
        pending=()
    fi
}

# Types keys written in vim key notation. Only what `record.py` lets a smoke
# case hold: printable ASCII, <Esc> <CR> <Tab> <BS> <Space> <lt> and <C-x>.
type_keys() {
    local keys=$1 name byte
    pending=()
    while [ -n "$keys" ]; do
        if [[ "$keys" =~ ^\<([A-Za-z][A-Za-z0-9-]*)\> ]]; then
            name=${BASH_REMATCH[1]}
            keys=${keys:$((${#name} + 2))}
            case "${name,,}" in
                esc)
                    # A terminal sends Alt-x as <Esc> followed by x. So `vx`
                    # must have read everything before the <Esc>, and the
                    # <Esc> alone, before the next key is sent: as a user
                    # types it.
                    flush
                    settle
                    tm send-keys -t vx -H 1b
                    sleep 0.1
                    ;;
                cr) pending+=(0d) ;;
                tab) pending+=(09) ;;
                bs) pending+=(7f) ;;
                space) pending+=(20) ;;
                lt) pending+=(3c) ;;
                c-?)
                    printf -v byte '%d' "'${name:2:1}"
                    printf -v byte '%02x' $((byte & 0x1f))
                    pending+=("$byte")
                    ;;
                *)
                    echo "vx-smoke: cannot type <$name>" >&2
                    exit 2
                    ;;
            esac
        else
            printf -v byte '%02x' "'${keys:0:1}"
            pending+=("$byte")
            keys=${keys:1}
        fi
    done
    flush
}

# One run of `vx` in the directory of a case: types the keys, `:w`, reads the
# cursor into `cursor` as "line column" (line from 1, byte column from 0), and
# `:qa`. Says what went wrong in `problem` and returns 1 when `vx` does not
# get there.
session() {
    local dir=$1 keys=$2 home=$1/home waited before shown
    tm new-session -d -s vx -x "${COLUMNS_ROWS[0]}" -y "${COLUMNS_ROWS[1]}" -c "$dir" \
        -e "HOME=$home" -e "XDG_CONFIG_HOME=$home/config" -e "XDG_DATA_HOME=$home/data" \
        -e "XDG_CACHE_HOME=$home/cache" -e "XDG_STATE_HOME=$home/state" \
        -e "VILIX_RUNTIME=$root/runtime" -e "LC_ALL=C.UTF-8" -e "TZ=UTC" \
        "$VX" file.txt

    waited=0
    until [ -n "$(position)" ]; do
        if ! tm has-session -t vx 2>/dev/null; then
            problem="vx ended before it drew a screen"
            return 1
        fi
        if [ "$waited" -ge "$START_TIMEOUT" ]; then
            problem="vx drew no status line"
            return 1
        fi
        sleep 0.1
        waited=$((waited + 1))
    done

    before=$(stat -c '%i %y' "$dir/file.txt")
    type_keys "$keys"
    type_keys ':w<CR>'
    waited=0
    while [ "$(stat -c '%i %y' "$dir/file.txt" 2>/dev/null)" = "$before" ]; do
        if ! tm has-session -t vx 2>/dev/null; then
            problem="vx ended while the keys were typed"
            return 1
        fi
        if [ "$waited" -ge "$WRITE_TIMEOUT" ]; then
            problem="vx did not write the file after the keys and \`:w\`"
            return 1
        fi
        sleep 0.1
        waited=$((waited + 1))
    done
    settle
    shown=$(position)
    if [ -z "$shown" ]; then
        problem="the status line shows no cursor"
        return 1
    fi
    cursor="${shown%%:*} $((${shown##*:} - 1))"

    type_keys ':qa<CR>'
    waited=0
    while tm has-session -t vx 2>/dev/null; do
        if [ "$waited" -ge "$QUIT_TIMEOUT" ]; then
            problem="\`:qa\` did not end vx"
            return 1
        fi
        sleep 0.1
        waited=$((waited + 1))
    done
}

# Runs the case that was read into `name`, `buffer`, `sessions`, `text` and
# `expected_cursor`, and prints its line.
run_case() {
    [ -n "$name" ] || return 0
    if [ -n "$filter" ] && [[ "$name" != *"$filter"* ]]; then
        return 0
    fi
    number=$((number + 1))
    local dir="$work/$number" keys cursor="" problem="" differs=0
    mkdir -p "$dir/home"
    printf '%s\n' "${buffer[@]}" >"$dir/file.txt"
    printf '%s\n' "${text[@]}" >"$dir/expected.txt"

    for keys in "${sessions[@]}"; do
        if ! session "$dir" "$keys"; then
            screen >"$dir/screen.txt" || true
            tm kill-server 2>/dev/null || true
            break
        fi
    done

    if [ -z "$problem" ]; then
        cmp -s "$dir/expected.txt" "$dir/file.txt" || differs=1
        [ "$cursor" = "$expected_cursor" ] || differs=1
    fi
    if [ -z "$problem" ] && [ "$differs" -eq 0 ]; then
        echo "pass  $name"
        passed_cases=$((passed_cases + 1))
        return 0
    fi

    echo "FAIL  $name"
    for keys in "${sessions[@]}"; do
        echo "    keys: $keys"
    done
    if [ -n "$problem" ]; then
        echo "    $problem (the screen: $dir/screen.txt)"
    else
        if ! cmp -s "$dir/expected.txt" "$dir/file.txt"; then
            echo "    the written file (< Neovim, > vx):"
            diff "$dir/expected.txt" "$dir/file.txt" | sed 's/^/      /' || true
        fi
        if [ "$cursor" != "$expected_cursor" ]; then
            echo "    cursor: Neovim [$expected_cursor], vx [$cursor]"
        fi
    fi
    failed_cases=$((failed_cases + 1))
}

name=""
number=0
while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
        case:*)
            run_case
            name=${line#case:}
            buffer=()
            sessions=()
            text=()
            expected_cursor=""
            ;;
        buffer:*) buffer+=("${line#buffer:}") ;;
        keys:*) sessions+=("${line#keys:}") ;;
        text:*) text+=("${line#text:}") ;;
        cursor:*) expected_cursor=${line#cursor:} ;;
        '' | '#'*) ;;
        *)
            echo "vx-smoke: $expected: cannot read the line: $line" >&2
            exit 2
            ;;
    esac
done <"$expected"
run_case

total=$((passed_cases + failed_cases))
if [ "$total" -eq 0 ]; then
    echo "vx-smoke: no smoke case is named like \`$filter\`" >&2
    exit 2
fi
echo "vx-smoke: $total smoke cases: $passed_cases passed, $failed_cases failed"
[ "$failed_cases" -eq 0 ]
