#!/usr/bin/env bash
# Capture both exits from d2 in a real 80x24 terminal, starting fresh each time.
set -eu
vx=$(realpath "${1:?pass the checkout-built vx executable}")
root=$(cd "$(dirname "$0")/../.." && pwd -P)
work=$(mktemp -d)
tm() { tmux -f /dev/null -S "$work/socket" "$@"; }
trap 'tm kill-server 2>/dev/null || true; rm -rf "$work"' EXIT
cd "$work"
mkdir home
printf '%s\n' alpha beta gamma > original
"$vx" --version
nl -ba original
wait_for() {
    local kind=$1 pos=$2 frame deadline=$((SECONDS + 10))
    while :; do
        frame=$(tm capture-pane -p -t vx)
        if grep -Eq "NORMAL.*[[:space:]]$pos[[:space:]]*$" <<<"$frame"; then
            case $kind in
                hint) if grep -Eq '│ x +\$ +' <<<"$frame" && grep -Eq '│ d +Delete lines' <<<"$frame"; then break; fi ;;
                clean) if ! grep -Eq '┌d2|Delete lines|│ x +\$' <<<"$frame"; then break; fi ;;
            esac
        fi
        (( SECONDS < deadline )) || { printf 'missing %s at %s:\n%s\n' "$kind" "$pos" "$frame" >&2; return 1; }
        sleep .05
    done
    printf '%s\n' "$frame"
}
for pace in paused burst; do
    for suffix in x d; do
        cp original fixture.txt
        tm new-session -d -s vx -x 80 -y 24 -c "$work" env -i PATH="$PATH" TERM=tmux-256color \
            LC_ALL=C.UTF-8 HOME="$work/home" VILIX_RUNTIME="$root/runtime" "$vx" fixture.txt
        tm set -g status off
        [[ $(tm display-message -p -t vx '#{pane_width}x#{pane_height}') == 80x24 ]]
        wait_for clean 1:1 >/dev/null
        tm send-keys -t vx -l ':set notimeout'; tm send-keys -t vx Enter
        tm send-keys -t vx -l ':nnoremap d2x $'; tm send-keys -t vx Enter
        printf '\n--- %s d2%s from 1:1 ---\n' "$pace" "$suffix"
        if [[ $pace == paused ]]; then
            tm send-keys -t vx -l d2; wait_for hint 1:1
            tm send-keys -t vx -l "$suffix"
        else tm send-keys -t vx -l "d2$suffix"; fi
        if [[ $suffix == x ]]; then pos=1:5; else pos=1:1; fi
        # On the delete branch, the cursor starts AND ends at 1:1. Wait for
        # the edited buffer, not an old clean frame sampled before the burst.
        if [[ $suffix == d ]]; then
            deadline=$((SECONDS + 10))
            while tm capture-pane -p -t vx | grep -q alpha; do (( SECONDS < deadline )) || exit 1; sleep .05; done
        fi
        wait_for clean "$pos"
        tm send-keys -t vx -l ':wq'; tm send-keys -t vx Enter
        deadline=$((SECONDS + 10))
        while tm has-session -t vx 2>/dev/null; do (( SECONDS < deadline )) || exit 1; sleep .05; done
        if [[ $suffix == x ]]; then cmp original fixture.txt; else printf 'gamma\n' | cmp - fixture.txt; fi
        printf 'saved text: '; paste -sd '|' fixture.txt
    done
done
echo 'PASS: mapped EOL and counted delete, paused and burst; no stale hint'
