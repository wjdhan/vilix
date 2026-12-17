#!/usr/bin/env bash
# A mapping may outlive a completion selector, or claim a generated count digit.
set -eu
vx=$(realpath "${1:?pass checkout-built vx}")
root=$(cd "$(dirname "$0")/../.." && pwd -P)
work=$(mktemp -d)
tm() { tmux -f /dev/null -S "$work/socket" "$@"; }
trap 'tm kill-server 2>/dev/null || true; rm -rf "$work"' EXIT
cd "$work"
mkdir home
start() {
    printf 'alpha\n' > fixture.txt
    tm new-session -d -s vx -x 80 -y 24 -c "$work" env -i PATH="$PATH" TERM=tmux-256color LC_ALL=C.UTF-8 HOME="$work/home" VILIX_RUNTIME="$root/runtime" "$vx" fixture.txt
    tm set -g status off
    frame 'NORMAL.*1:1'
    ex 'set notimeout'
}
frame() {
    local got deadline=$((SECONDS + 10))
    until got=$(tm capture-pane -p -t vx) && grep -Eq "$1" <<<"$got"; do
        (( SECONDS < deadline )) || { echo "$got" >&2; return 1; }; sleep .05
    done
    echo "$got"
    if [[ -n ${2:-} ]] && grep -Eq "$2" <<<"$got"; then echo "unexpected: $2" >&2; return 1; fi
}
ex() { tm send-keys -t vx -l ":$1"; tm send-keys -t vx Enter; }
save() {
    ex wq
    local deadline=$((SECONDS + 10))
    while tm has-session -t vx 2>/dev/null; do (( SECONDS < deadline )) || return 1; sleep .05; done
    printf '%s\n' "$1" | cmp - fixture.txt
    printf 'saved: '; paste -sd '|' fixture.txt
}
consumed() {
    start; ex 'inoremap <C-k>aQ MAPPED'; tm send-keys -t vx i C-x C-k a
    frame '│ Q +MAPPED' 'Second digraph character'
    tm send-keys -t vx b Escape; frame 'NORMAL.*1:2' 'MAPPED|Second digraph character'; save abalpha
}
returned() {
    start; ex 'inoremap <C-x><C-r>Q OUT'; tm send-keys -t vx '"ayy' i C-x C-r
    local got
    got=$(frame 'Insert register literally'); echo "$got"
    grep -Eq '│ Q +OUT' <<<"$got" && grep -Eq '│ register +Insert register' <<<"$got" || return 1
    tm send-keys -t vx C-r a Escape; frame 'NORMAL.*[0-9]+:[0-9]+' 'Insert register literally'; save $'alpha\nalpha'
}
count() {
    start; ex 'nnoremap z51 $'; tm send-keys -t vx z5
    local got
    got=$(frame '│ 1 +\$' '0–9 +Continue count'); echo "$got"
    grep -Eq '│ 0, 2, 3, 4, 5, 6, 7, 8, 9 +Continue count' <<<"$got"
    tm send-keys -t vx 1; frame 'NORMAL.*1:5' 'Continue count'; save alpha
}
consumed
returned
count
echo 'PASS: consumed and returned selectors, claimed count digit, and saved outcomes'
