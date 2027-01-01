#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
CHECK="$ROOT/scripts/ci/check-crypto-boundary.sh"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

fail() { echo "FAIL: $1" >&2; exit 1; }

new_repo() {
    rm -rf "$WORK/repo"
    mkdir -p "$WORK/repo/scripts/ci" "$WORK/repo/casper/src/rust" "$WORK/repo/comm/src/rust/transport" \
        "$WORK/repo/crypto/src/rust" "$WORK/repo/models/src/rust/tests"
}

run() { bash "$CHECK" --root "$WORK/repo" "$@"; }

# 1. A clean tree has no site, in both modes.
new_repo
printf 'pub fn add(a: u64, b: u64) -> u64 { a + b }\n' > "$WORK/repo/casper/src/rust/clean.rs"
out=$(run) || fail "report mode failed on a clean tree"
grep -q "No site remains." <<< "$out" || fail "a clean tree reported sites"
run --enforce > /dev/null || fail "enforce mode failed on a clean tree"

# 2. Each category is found in production code.
new_repo
cat > "$WORK/repo/casper/src/rust/sites.rs" <<'RS'
use crypto::rust::signatures::secp256k1::Secp256k1;
use k256::ecdsa::SigningKey;
fn digest(data: Vec<u8>) -> Vec<u8> { Blake2b256::hash(data) }
fn key() -> [u8; 65] { [0u8; 65] }
RS
out=$(run --list) || fail "report mode must exit 0 when sites remain"
for category in algorithm library digest length; do
    grep -q "^$category"$'\t'"casper/src/rust/sites.rs:" <<< "$out" || fail "$category was not reported"
done
grep -q "Report mode: this is not a failure." <<< "$out" || fail "report mode did not say so"
count=$(grep -c $'^library\t' <<< "$out" || true)
[[ "$count" == 1 ]] || fail "a module path was counted as a library ($count library sites)"

# 3. Enforce mode fails when a site remains.
if run --enforce > /dev/null; then fail "enforce mode passed with sites"; fi

# 4. Test code, comments and the crypto crate are not scanned.
new_repo
cat > "$WORK/repo/casper/src/rust/tested.rs" <<'RS'
pub fn add(a: u64, b: u64) -> u64 { a + b }
// Secp256k1 is named in a comment only.
#[cfg(test)]
mod tests {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    const KEY: [u8; 65] = [0u8; 65];
}
RS
printf 'pub struct Secp256k1;\n' > "$WORK/repo/crypto/src/rust/secp256k1.rs"
printf 'const SIG: &str = "secp256k1";\n' > "$WORK/repo/models/src/rust/tests/fixture.rs"
printf 'const SIG: &str = "secp256k1";\n' > "$WORK/repo/casper/src/rust/codec_tests.rs"
run --enforce > /dev/null || fail "test code, a comment or the crypto crate was counted"

# 5. The allowlist removes a site for its category and path only.
new_repo
printf 'use rustls::ClientConfig;\nconst SIG: &str = "secp256k1";\n' > "$WORK/repo/comm/src/rust/transport/tls.rs"
printf 'use rustls::ClientConfig;\n' > "$WORK/repo/casper/src/rust/tls.rs"
printf 'library comm/src/rust/transport/ fixture\n' > "$WORK/repo/scripts/ci/crypto-boundary-allowlist.txt"
out=$(run --list)
if grep -q $'^library\tcomm/' <<< "$out"; then fail "the allowlisted site was counted"; fi
grep -q $'^algorithm\tcomm/src/rust/transport/tls.rs:' <<< "$out" || fail "the allowlist hid another category"
grep -q $'^library\tcasper/src/rust/tls.rs:' <<< "$out" || fail "the allowlist hid another path"

# 6. An unknown argument is an error.
if run --unknown > /dev/null 2>&1; then fail "an unknown argument was accepted"; fi

new_repo
BASELINE_FILE="$WORK/repo/scripts/ci/crypto-boundary-baseline.txt"
printf 'fn digest(data: Vec<u8>) -> Vec<u8> { Blake2b256::hash(data) }\nfn key() -> [u8; 65] { [0u8; 65] }\n' \
    > "$WORK/repo/casper/src/rust/sites.rs"
echo 2 > "$BASELINE_FILE"
out=$(run --ratchet) || fail "ratchet mode failed when the count is equal to the baseline"
grep -q "^total: 2, baseline: 2$" <<< "$out" || fail "ratchet mode did not print the total and the baseline"
grep -q "The count is equal to the baseline." <<< "$out" || fail "ratchet mode did not say that the count is equal"
grep -q "^digest: 1$" <<< "$out" || fail "ratchet mode did not print the digest count"
grep -q "^length: 1$" <<< "$out" || fail "ratchet mode did not print the length count"
grep -q "^algorithm: 0$" <<< "$out" || fail "ratchet mode did not print the algorithm count"
grep -q "^library: 0$" <<< "$out" || fail "ratchet mode did not print the library count"

echo 5 > "$BASELINE_FILE"
out=$(run --ratchet) || fail "ratchet mode failed when the count is lower than the baseline"
grep -q "The count is 3 lower than the baseline." <<< "$out" || fail "ratchet mode did not report the lower count"
grep -qF "echo 2 > scripts/ci/crypto-boundary-baseline.txt" <<< "$out" || fail "ratchet mode did not print the command"
[[ "$(cat "$BASELINE_FILE")" == 5 ]] || fail "ratchet mode changed the baseline file"

echo 1 > "$BASELINE_FILE"
if out=$(run --ratchet); then fail "ratchet mode passed with a count higher than the baseline"; fi
grep -q "The count is 1 higher than the baseline." <<< "$out" || fail "ratchet mode did not report the higher count"
[[ "$(cat "$BASELINE_FILE")" == 1 ]] || fail "ratchet mode changed the baseline file after a failure"

echo 0 > "$BASELINE_FILE"
if run --ratchet > /dev/null; then fail "ratchet mode passed with sites and a baseline of zero"; fi
rm "$WORK/repo/casper/src/rust/sites.rs"
run --ratchet > /dev/null || fail "ratchet mode failed on a clean tree with a baseline of zero"

rm "$BASELINE_FILE"
status=0
run --ratchet > /dev/null 2>&1 || status=$?
[[ "$status" == 2 ]] || fail "a missing baseline file gave exit $status, not 2"
run > /dev/null || fail "report mode needed the baseline file"
run --enforce > /dev/null || fail "enforce mode needed the baseline file"
for bad in "" "abc" "-1" "1 2" "1.5"; do
    printf '%s\n' "$bad" > "$BASELINE_FILE"
    status=0
    run --ratchet > /dev/null 2>&1 || status=$?
    [[ "$status" == 2 ]] || fail "the baseline '$bad' gave exit $status, not 2"
done

echo 0 > "$BASELINE_FILE"
status=0
run --enforce --ratchet > /dev/null 2>&1 || status=$?
[[ "$status" == 2 ]] || fail "--enforce with --ratchet gave exit $status, not 2"

[[ "$(< "$ROOT/scripts/ci/crypto-boundary-baseline.txt")" =~ ^(0|[1-9][0-9]*)$ ]] \
    || fail "the recorded baseline is not one integer"

echo "check-crypto-boundary: all tests passed"
