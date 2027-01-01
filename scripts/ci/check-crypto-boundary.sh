#!/usr/bin/env bash
# scripts/ci/check-crypto-boundary.sh
#
# Reports each place where a crate above the crypto crate names a signature
# algorithm, a cryptographic library, a digest or a fixed digest length.
#
# Usage: check-crypto-boundary.sh [--enforce | --ratchet] [--list] [--root DIR]
#   default    report mode: print the counts and exit 0
#   --enforce  exit 1 when a site remains
#   --ratchet  exit 1 when the count is not equal to the baseline
#   --list     print each site as path:line:text
#   --root     repository root to scan (default: the root of this script)
#
# The baseline is one integer in crypto-boundary-baseline.txt, beside the
# allowlist. Ratchet mode passes only when the count is equal to the
# baseline. When the count is lower, it fails and prints the command that
# lowers the baseline. It does not change the file.
#
# The scan reads the production part of each Rust source file under
# <crate>/src. It skips each test item: the attributes and the one item that
# follow a line that starts with `#[cfg(test)]`. The item is a module, a
# function, a method, an `impl`, a `use`, a statement, a field or a match arm.
# The scan reads the code after the item. It skips directories named `tests`
# and files named `tests.rs`, `*_tests.rs` or `*_test.rs`. It skips comment
# lines. A site in the allowlist is not counted.
#
# The end of a test item is the first of: a `;` outside brackets, the `}` that
# closes the first bracket of the item, a `,` outside brackets when the item
# is not a function, module, `impl`, trait, struct, enum or union, and a
# closing bracket of the code around the item. Strings, raw strings, character
# literals and comments are read as text, not as brackets. When the end of a
# test item is not found, or a file ends in a string or a comment, the script
# stops with exit 2.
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
    LC_ALL=C awk -v file="$1" '
        function ident(c) { return c ~ /[A-Za-z0-9_]/ }
        function block_item(h) {
            sub(/^[ \t]+/, "", h)
            while (1) {
                if (h ~ /^pub[ \t]*\([^)]*\)[ \t]*/) { sub(/^pub[ \t]*\([^)]*\)[ \t]*/, "", h); continue }
                if (h ~ /^const[ \t]+/ && h !~ /^const[ \t]+(fn|unsafe|async|extern)([^A-Za-z0-9_]|$)/) break
                if (h ~ /^(pub|async|unsafe|default|extern|const)[ \t]+/) { sub(/^[a-z]+[ \t]+/, "", h); continue }
                break
            }
            return h ~ /^(fn|mod|impl|trait|struct|enum|union|macro_rules)([^A-Za-z0-9_]|$)/
        }
        function put(s) { if (!in_item) out = out s }
        function code(c) {
            if (!in_item) { out = out c; return }
            if (phase == 1) {
                if (c ~ /[ \t]/) return
                if (c == "#") { phase = 2; adepth = 0; return }
                phase = 3; depth = 0; head = ""
            }
            if (phase == 2) {
                if (c == "[") adepth++
                else if (c == "]") { adepth--; if (adepth == 0) phase = 1 }
                return
            }
            if (length(head) < 300) head = head c
            if (c == "{" || c == "(" || c == "[") { depth++; return }
            if (c == "}" || c == ")" || c == "]") {
                if (depth == 0) { in_item = 0; out = out c; return }
                depth--
                if (depth == 0 && c == "}") in_item = 0
                return
            }
            if (depth == 0 && (c == ";" || (c == "," && !block_item(head)))) in_item = 0
        }
        function scan(i,    c, d, nx, j, prev, rest) {
            while (i <= n) {
                c = substr(line, i, 1)
                d = substr(line, i, 2)
                if (mode == 1) {
                    if (d == "/*") { nest++; put(d); i += 2; continue }
                    if (d == "*/") { nest--; put(d); i += 2; if (nest == 0) mode = 0; continue }
                    put(c); i++; continue
                }
                if (mode == 2) {
                    if (c == "\\") { put(d); i += 2; continue }
                    if (c == "\"") mode = 0
                    put(c); i++; continue
                }
                if (mode == 3) {
                    if (c == "\"" && substr(line, i + 1, hashes) == hashtext) {
                        put(substr(line, i, 1 + hashes)); i += 1 + hashes; mode = 0; continue
                    }
                    put(c); i++; continue
                }
                if (d == "//") { put(substr(line, i)); return }
                if (d == "/*") { mode = 1; nest = 1; put(d); i += 2; continue }
                if (c == "\"") { mode = 2; put(c); i++; continue }
                if (c == "r") {
                    prev = (i > 1) ? substr(line, i - 1, 1) : ""
                    rest = substr(line, i + 1)
                    if ((!ident(prev) || ((prev == "b" || prev == "c") && (i < 3 || !ident(substr(line, i - 2, 1))))) \
                        && match(rest, /^#*"/)) {
                        hashes = RLENGTH - 1
                        hashtext = substr(rest, 1, hashes)
                        put(substr(line, i, 1 + RLENGTH)); i += 1 + RLENGTH; mode = 3; continue
                    }
                }
                if (c == "\047") {
                    nx = substr(line, i + 1, 1)
                    j = 0
                    if (nx == "\\") {
                        j = index(substr(line, i + 3), "\047")
                        if (j > 0) j = j + 3
                    } else if (nx >= "\200") {
                        j = i + 1
                        while (j <= n && substr(line, j, 1) >= "\200") j++
                        j = (substr(line, j, 1) == "\047") ? j - i + 1 : 0
                    } else if (nx != "" && nx != "\047" && substr(line, i + 2, 1) == "\047") {
                        j = 3
                    }
                    if (j > 0) { put(substr(line, i, j)); i += j; continue }
                }
                code(c); i++
            }
        }
        function emit(s) {
            if (s ~ /^[[:space:]]*\/\//) return
            printf "%s:%d: %s\n", file, NR, s
        }
        {
            line = $0
            n = length(line)
            out = ""
            if (!in_item && mode == 0) {
                if (match(line, /^[[:space:]]*#\[cfg\(test\)\]/)) {
                    in_item = 1; phase = 1; item_line = NR
                    scan(RLENGTH + 1)
                    if (out !~ /^[[:space:]]*$/) emit(out)
                    next
                }
                if (line !~ /["\047]/ && index(line, "/*") == 0) { emit(line); next }
            }
            if (in_item && mode == 0 && phase == 3) {
                head = head " "
                if (depth >= 1 && line !~ /["\047\/]/) {
                    opened = line; closed = line
                    opened = gsub(/[\[{(]/, "", opened)
                    closed = gsub(/[\]})]/, "", closed)
                    if (depth - closed >= 1) { depth += opened - closed; next }
                }
            }
            was_item = in_item
            scan(1)
            if (!was_item && !in_item) { emit(out); next }
            if (out !~ /^[[:space:]]*$/) emit(out)
        }
        END {
            if (in_item) {
                printf "%s:%d: the end of the test item was not found\n", file, item_line > "/dev/stderr"
                exit 3
            }
            if (mode != 0) {
                printf "%s: the file ends in a string or a comment\n", file > "/dev/stderr"
                exit 3
            }
        }
    ' "$2"
}

SITES=$(mktemp)
trap 'rm -f "$SITES"' EXIT

for crate in "${CRATES[@]}"; do
    [[ -d "$ROOT/$crate/src" ]] || continue
    while IFS= read -r -d '' file; do
        relative=${file#"$ROOT"/}
        lines=$(production_lines "$relative" "$file") || {
            echo "the scan cannot read $relative" >&2
            exit 2
        }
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
        echo "The count is $((BASELINE - TOTAL)) lower than the baseline. Ratchet mode: this is a failure."
        echo "Lower the baseline with this command:"
        echo "    echo $TOTAL > $BASELINE_PATH"
        exit 1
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
