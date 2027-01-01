#!/usr/bin/env bash
# scripts/ci/check-crypto-boundary.sh
#
# Reports each place where a crate above the crypto crate names a signature
# algorithm, a cryptographic library, a digest or a fixed digest length.
#
# Usage: check-crypto-boundary.sh [--enforce | --ratchet] [--list] [--root DIR]
#   default    report mode: print the counts and exit 0
#   --enforce  exit 1 when a site remains
#   --ratchet  exit 1 when the count is higher than the baseline
#   --list     print each site as path:line:text
#   --root     repository root to scan (default: the root of this script)
#
# The baseline is one integer in crypto-boundary-baseline.txt, beside the
# allowlist. Ratchet mode passes when the count is equal to the baseline or
# lower. When the count is lower, it prints the command that lowers the
# baseline, and it does not change the file.
#
# The scan reads the production part of each Rust source file under
# <crate>/src: it stops at the first `#[cfg(test)]` line of a file, and it
# skips directories named `tests` and files named `tests.rs`, `*_tests.rs` or
# `*_test.rs`. It skips comment lines. A site in the allowlist is not counted.
#
# The `production_lines` filter matches a line as `path:line:text`, so a
# library name must follow a character that is not part of a Rust path.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
ENFORCE=0
RATCHET=0
LIST=0
while (($# > 0)); do
    case "$1" in
        --enforce) ENFORCE=1 ;;
        --ratchet) RATCHET=1 ;;
        --list) LIST=1 ;;
        --root) ROOT=$(cd "$2" && pwd); shift ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done
if ((ENFORCE == 1 && RATCHET == 1)); then
    echo "--enforce and --ratchet cannot be used together" >&2
    exit 2
fi

CRATES=(block-storage casper comm deploy-queue graphz models node rho-pure-eval rholang "rspace++" shared)
ALLOWLIST="$ROOT/scripts/ci/crypto-boundary-allowlist.txt"
BASELINE_FILE="$ROOT/scripts/ci/crypto-boundary-baseline.txt"
BASELINE_PATH="scripts/ci/crypto-boundary-baseline.txt"

BASELINE=0
if ((RATCHET == 1)); then
    if [[ ! -f "$BASELINE_FILE" ]]; then
        echo "baseline file not found: $BASELINE_PATH" >&2
        exit 2
    fi
    BASELINE=$(< "$BASELINE_FILE")
    if [[ ! "$BASELINE" =~ ^(0|[1-9][0-9]*)$ ]]; then
        echo "baseline file does not hold one integer: $BASELINE_PATH" >&2
        exit 2
    fi
fi

CATEGORIES=(algorithm library digest length)
declare -A PATTERN=(
    [algorithm]='"(secp256k1|ed25519|schnorr-secp256k1|frost-secp256k1|ml-dsa)|\b(Secp256k1Eth|Secp256k1|Ed25519|SchnorrSecp256k1|FrostSecp256k1)\b'
    [library]='(^|[^:A-Za-z0-9_])(k256|p256|secp256k1|ed25519_dalek|aws_lc_rs|ring|blake2|sha2|sha3|openssl|rustls)::'
    [digest]='\b(Blake2b256Hash|Blake2b256|Keccak256|Sha256|Sha384|Sha512)\b'
    [length]='\[u8; ?(32|48|64|65)\]|len\(\) ?[!=]= ?(32|48|64|65)\b'
)

allowed() {
    local category=$1 path=$2 rule_category rule_path
    [[ -f "$ALLOWLIST" ]] || return 1
    while read -r rule_category rule_path _; do
        [[ -z "$rule_category" || "$rule_category" == \#* ]] && continue
        if [[ "$rule_category" == "$category" && "$path" == "$rule_path"* ]]; then
            return 0
        fi
    done < "$ALLOWLIST"
    return 1
}

production_lines() {
    awk -v file="$1" '
        /^[[:space:]]*#\[cfg\(test\)\]/ { exit }
        /^[[:space:]]*\/\// { next }
        { printf "%s:%d: %s\n", file, NR, $0 }
    ' "$2"
}

SITES=$(mktemp)
trap 'rm -f "$SITES"' EXIT

for crate in "${CRATES[@]}"; do
    [[ -d "$ROOT/$crate/src" ]] || continue
    while IFS= read -r -d '' file; do
        relative=${file#"$ROOT"/}
        lines=$(production_lines "$relative" "$file")
        [[ -n "$lines" ]] || continue
        for category in "${CATEGORIES[@]}"; do
            allowed "$category" "$relative" && continue
            matches=$(grep -E "${PATTERN[$category]}" <<< "$lines" || true)
            [[ -n "$matches" ]] || continue
            while IFS= read -r match; do
                printf '%s\t%s\t%s\n' "$category" "$crate" "$match" >> "$SITES"
            done <<< "$matches"
        done
    done < <(find "$ROOT/$crate/src" -type d -name tests -prune -o -type f -name '*.rs' \
        ! -name 'tests.rs' ! -name '*_tests.rs' ! -name '*_test.rs' -print0 | sort -z)
done

TOTAL=$(wc -l < "$SITES" | tr -d ' ')

report() {
    echo "Crypto boundary check"
    echo
    printf '%-14s' "crate"
    for category in "${CATEGORIES[@]}"; do printf '%10s' "$category"; done
    printf '%10s\n' "total"
    for crate in "${CRATES[@]}"; do
        row_total=0
        row=$(printf '%-14s' "$crate")
        for category in "${CATEGORIES[@]}"; do
            count=$(awk -F'\t' -v c="$category" -v k="$crate" '$1 == c && $2 == k' "$SITES" | wc -l | tr -d ' ')
            row+=$(printf '%10s' "$count")
            row_total=$((row_total + count))
        done
        printf '%s%10s\n' "$row" "$row_total"
    done
    printf '%-14s' "all"
    for category in "${CATEGORIES[@]}"; do
        count=$(awk -F'\t' -v c="$category" '$1 == c' "$SITES" | wc -l | tr -d ' ')
        printf '%10s' "$count"
    done
    printf '%10s\n' "$TOTAL"
}

report
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    {
        echo '```'
        report
        echo '```'
    } >> "$GITHUB_STEP_SUMMARY"
fi

if ((LIST == 1)); then
    echo
    cut -f1,3 "$SITES" | sort
fi

echo
if ((RATCHET == 1)); then
    for category in "${CATEGORIES[@]}"; do
        count=$(awk -F'\t' -v c="$category" '$1 == c' "$SITES" | wc -l | tr -d ' ')
        echo "$category: $count"
    done
    echo "total: $TOTAL, baseline: $BASELINE"
    if ((TOTAL > BASELINE)); then
        echo "The count is $((TOTAL - BASELINE)) higher than the baseline. Ratchet mode: this is a failure."
        exit 1
    fi
    if ((TOTAL < BASELINE)); then
        echo "The count is $((BASELINE - TOTAL)) lower than the baseline. Lower the baseline with this command:"
        echo "    echo $TOTAL > $BASELINE_PATH"
        exit 0
    fi
    echo "The count is equal to the baseline."
    exit 0
fi
if ((TOTAL == 0)); then
    echo "No site remains."
    exit 0
fi
if ((ENFORCE == 1)); then
    echo "$TOTAL sites remain. The boundary is enforced, so this is a failure."
    exit 1
fi
echo "$TOTAL sites remain. Report mode: this is not a failure."
