#!/usr/bin/env bash
# Run against this checkout's built vx: bash conformance/smoke/next-input.sh /path/to/vx
# Prints the fixture and actual terminal captures; redirect stdout to keep the proof.
set -eu
vx=$(realpath "${1:?pass the built vx executable}")
root=$(cd "$(dirname "$0")/../.." && pwd -P)
work=$(mktemp -d)
tm() { tmux -f /dev/null -S "$work/socket" "$@"; }
cleanup() { tm kill-server 2>/dev/null || true; rm -rf "$work"; }
trap cleanup EXIT
cd "$work"
mkdir home
printf '%s\n' unrelated 'name declared' other 'name here' > fixture.txt
"$vx" --version
printf 'fixture:\n'; nl -ba fixture.txt
tm new-session -d -s vx -x 80 -y 24 -c "$work" env -i PATH="$PATH" TERM=tmux-256color \
    LC_ALL=C.UTF-8 HOME="$work/home" VILIX_RUNTIME="$root/runtime" "$vx" fixture.txt
# Detached tmux reserves a status bar by default. Give all 24 rows to vx.
tm set -g status off
[[ $(tm display-message -p -t vx '#{pane_width}x#{pane_height}') == 80x24 ]]

# Poll the screen, not the editor. Match both labels and their keys on the same
# frame as the status cursor; after dispatch not even the box title may remain.
wait_frame() {
    local pos=$1 hint=$2 frame deadline=$((SECONDS + 10))
    while :; do
        frame=$(tm capture-pane -p -t vx)
        if grep -Eq "NORMAL.*[[:space:]]${pos}[[:space:]]*$" <<<"$frame"; then
            if [[ $hint == yes ]]; then
                if grep -Eq ' g +First line or count line' <<<"$frame" &&
                   grep -Eq ' d +Local textual declaration' <<<"$frame"; then break; fi
            elif ! grep -Eq 'Normal g|First line or count line|Local textual declaration' <<<"$frame"; then break; fi
        fi
        if (( SECONDS >= deadline )); then
            printf 'missing frame: position=%s hint=%s\n%s\n' "$pos" "$hint" "$frame" >&2
            return 1
        fi
        sleep 0.05
    done
    printf '%s\n' "$frame"
}
wait_frame 1:1 no >/dev/null
for pace in paused burst; do
    for suffix in g d; do
        tm send-keys -t vx -l G0
        wait_frame 4:1 no >/dev/null
        printf '\n--- %s g%s from 4:1 ---\n' "$pace" "$suffix"
        if [[ $pace == paused ]]; then
            tm send-keys -t vx -l g
            wait_frame 4:1 yes
            tm send-keys -t vx -l "$suffix"
        else
            tm send-keys -t vx -l "g$suffix"
        fi
        if [[ $suffix == g ]]; then pos=1:1; else pos=2:1; fi
        wait_frame "$pos" no
    done
done
echo 'PASS: four destinations; no stale next-input hint'
