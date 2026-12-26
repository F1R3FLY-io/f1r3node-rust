#!/usr/bin/env bash
set -euo pipefail
[[ $# == 1 ]] || { printf 'Usage: %s OUTPUT\n' "$0" >&2; exit 2; }
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
OUT="$1"
[[ ! -e "$OUT" && ! -L "$OUT" ]] || { printf 'The output must be new.\n' >&2; exit 2; }
mkdir -p "$(dirname "$OUT")"
mkdir "$OUT"
OUT="$(cd "$OUT" && pwd)"
COMPLETED=0
finish() {
    status=$?
    trap - EXIT HUP INT TERM
    outcome=failed
    if [[ "$COMPLETED" == 1 && "$status" == 0 ]]; then
        outcome=passed
    elif [[ "$status" == 0 ]]; then
        status=1
    fi
    printf '{"scope":"controlled-replay-pressure-profile","checks":"%s","exit":%s,"claim_discharge":"pending","node_execution":false,"required_rust_tests":38}\n' "$outcome" "$status" >"$OUT/summary.json.tmp"
    mv "$OUT/summary.json.tmp" "$OUT/summary.json"
    printf '%s\n' "$status" >"$OUT/exit.txt"
    exit "$status"
}
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
FILES=(
    scripts/casper-soak/check-replay-pressure.sh
    scripts/casper-soak/run-replay-pressure.sh
    scripts/casper-soak/src/bin/replay_capture/mod.rs
    scripts/casper-soak/src/bin/casper-replay-pressure.rs
    scripts/casper-soak/src/profiles/replay_pressure.rs
    scripts/casper-soak/tests/replay_pressure.rs
    scripts/casper-soak/src/lib.rs
    scripts/casper-soak/src/manifest.rs
    scripts/casper-soak/Cargo.toml Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml
    docs/designs/replay-pressure-soak.md docs/designs/seal-interning-throughput-soak.md
)
shasum -a 256 "${FILES[@]}" >"$OUT/source-before.sha256"
{ rustc --version; cargo --version; } >"$OUT/tools.txt" 2>&1
cargo test --locked --release -p casper-soak --bin casper-replay-pressure --test replay_pressure >"$OUT/fixtures.txt" 2>&1
grep -F 'test result: ok. 38 passed; 0 failed; 0 ignored;' "$OUT/fixtures.txt" >/dev/null
BIN="${CARGO_TARGET_DIR:-target}/release/casper-replay-pressure"
"$BIN" identity >"$OUT/identity.json"
jq -e '.profile_id == "replay-pressure" and (.source_digests | length) == 6 and (.executable_sha256 | test("^[0-9a-f]{64}$"))' "$OUT/identity.json" >/dev/null
while IFS= read -r line; do
    path="${line#*  }"
    expected="${line%%  *}"
    jq -e --arg path "$path" --arg digest "$expected" '.source_digests[$path] == $digest' "$OUT/identity.json" >/dev/null
done < <(grep -E 'scripts/casper-soak/(run-replay-pressure\.sh|src/(profiles/replay_pressure|bin/casper-replay-pressure|bin/replay_capture/mod|lib|manifest)\.rs)$' "$OUT/source-before.sha256")
shasum -a 256 "${FILES[@]}" >"$OUT/source-after.sha256"
cmp "$OUT/source-before.sha256" "$OUT/source-after.sha256"
COMPLETED=1
