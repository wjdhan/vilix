#!/usr/bin/env bash
# The repo check.
#
#   scripts/check.sh           every stage in order, stopping at the first failure
#   scripts/check.sh <stage>   one stage: patch-notes | fmt | clippy | test | integration
#
# Every cargo command builds in this worktree's own target directory, so two
# worktrees never mix crates. Grammar sources come from a local cache, so a
# fresh worktree needs no network; a grammar the cache lacks is fetched by the
# build and copied back to the cache after a green run.
#
# Nothing is ever skipped: `helix-term/build.rs` fetches and builds every
# grammar strictly, so a missing grammar source or a failed fetch fails the
# stage that builds it.
set -euo pipefail

STAGES=(patch-notes fmt clippy test integration)

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$root"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
sources="$root/runtime/grammars/sources"

usage() {
    echo "usage: scripts/check.sh [patch-notes|fmt|clippy|test|integration]" >&2
}

check_patch_notes() {
    local python
    for python in python3 python3.11; do
        if "$python" -c 'import sys, tomllib; sys.exit(sys.version_info < (3, 11))' 2>/dev/null; then
            "$python" scripts/check-patch-notes.py || return $?
            "$python" scripts/test-patch-notes.py || return $?
            if ! node -e 'const [major, minor] = process.versions.node.split(".").map(Number);
                process.exit(major > 22 || (major === 22 && minor >= 18) ? 0 : 1)'; then
                echo "check: patch-notes needs Node.js 22.18+" >&2
                return 1
            fi
            node --test tests/patch-notes/*.test.mjs
            return $?
        fi
    done
    echo "check: patch-notes needs Python 3.11+ (python3 or python3.11)" >&2
    return 1
}

# The revision a fetched grammar source is checked out at; "" for a directory
# that is no finished fetch (a fetch checks out a commit, not a branch).
revision() {
    grep -E -x '[0-9a-f]{40}|[0-9a-f]{64}' "$1/.git/HEAD" 2>/dev/null || true
}

# Copies the grammar source `$1` to `$2`, replacing it. The copy appears under
# its name in one step, so a check in another worktree never reads half of it;
# if that other check put its own copy there meanwhile, that one stays.
copy_source() {
    local tmp
    tmp=$(mktemp -d "$(dirname "$2")/.tmp.XXXXXX")
    cp -a "$1/." "$tmp/"
    rm -rf "$2"
    mv -T "$tmp" "$2" 2>/dev/null || rm -rf "$tmp"
}

# Cache -> worktree: every cached grammar source the worktree does not have.
seed_grammars() {
    mkdir -p "$GRAMMAR_CACHE" "$sources"
    local cached name seeded=0
    for cached in "$GRAMMAR_CACHE"/*/; do
        [ -d "$cached" ] || continue
        name=$(basename "$cached")
        if [ ! -e "$sources/$name" ]; then
            copy_source "$cached" "$sources/$name"
            seeded=$((seeded + 1))
        fi
    done
    echo "check: grammars: seeded $seeded from $GRAMMAR_CACHE"
}

# Worktree -> cache: every grammar source the cache lacks or has at another
# revision. Only called after a green stage that builds the grammars, so the
# cache holds sources that built.
save_grammars() {
    local fetched name saved=0
    for fetched in "$sources"/*/; do
        [ -d "$fetched" ] || continue
        name=$(basename "$fetched")
        [ -n "$(revision "$fetched")" ] || continue
        if [ "$(revision "$fetched")" != "$(revision "$GRAMMAR_CACHE/$name")" ]; then
            copy_source "$fetched" "$GRAMMAR_CACHE/$name"
            saved=$((saved + 1))
        fi
    done
    echo "check: grammars: saved $saved to $GRAMMAR_CACHE"
}

run_stage() {
    local started=$SECONDS status=0
    echo "check: stage $1 start"
    case "$1" in
        patch-notes) check_patch_notes || status=$? ;;
        fmt) cargo fmt --all --check || status=$? ;;
        clippy) cargo clippy --workspace --all-targets -- -D warnings || status=$? ;;
        test)
            cargo test --workspace || status=$?
            ;;
        integration) cargo integration-test || status=$? ;;
    esac
    if [ "$status" -ne 0 ]; then
        echo "check: stage $1 failed ($((SECONDS - started))s); re-run it alone: bash scripts/check.sh $1" >&2
        exit "$status"
    fi
    echo "check: stage $1 ok ($((SECONDS - started))s)"
}

if [ $# -gt 1 ]; then
    usage
    exit 2
fi
if [ $# -eq 1 ]; then
    known=0
    for stage in "${STAGES[@]}"; do
        [ "$stage" = "$1" ] && known=1
    done
    if [ "$known" -eq 0 ]; then
        echo "check: unknown stage '$1'" >&2
        usage
        exit 2
    fi
    STAGES=("$1")
fi

if [ "${STAGES[*]}" != patch-notes ]; then
    GRAMMAR_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/vilix/grammars"
    mkdir -p "$CARGO_TARGET_DIR"
    echo "check: CARGO_TARGET_DIR=$CARGO_TARGET_DIR"
    seed_grammars
fi
for stage in "${STAGES[@]}"; do
    run_stage "$stage"
done
# Only save sources after a stage that builds the grammars.
if [ "${STAGES[*]}" != fmt ] && [ "${STAGES[*]}" != patch-notes ]; then
    save_grammars
fi
echo "check: ok (${SECONDS}s)"
