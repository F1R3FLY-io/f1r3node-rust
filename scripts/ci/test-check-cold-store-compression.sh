#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/repo/scripts/ci" "$WORK/repo/formal" "$WORK/bin"
cp "$ROOT/scripts/ci/check-cold-store-compression.sh" "$ROOT/scripts/ci/check-formal-invariants.sh" "$WORK/repo/scripts/ci/"
cp -R "$ROOT/formal/rocq" "$ROOT/formal/tlaplus" "$WORK/repo/formal/"
export REAL_SHA256SUM
REAL_SHA256SUM=$(command -v sha256sum)
cat > "$WORK/bin/sha256sum" <<'SH'
#!/usr/bin/env bash
if [[ "${1:-}" == --check && "$#" == 2 ]]; then cat >/dev/null; exit 0; fi
exec "$REAL_SHA256SUM" "$@"
SH
cat > "$WORK/bin/java" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
model="${!#}"
if [[ "$model" == MC_ColdStoreCompression.tla ]]; then
    if [[ "${CHANGE_PRODUCER:-0}" == 1 ]]; then printf 'changed during verification\n' >> "$PRODUCER"; fi
    printf 'Model checking completed. No error has been found.\n'
else
    invariant=$(awk '/^INVARIANTS / {print $2}' "${model%.tla}.cfg")
    printf 'Error: Invariant %s is violated.\nError: The behavior up to this point is:\nState 1:\n' "$invariant"
    if [[ "${EXTRA_TLC_ERROR:-0}" == 1 ]]; then printf 'Error: Unrelated runtime failure.\n'; fi
    exit 12
fi
SH
cat > "$WORK/bin/coqc" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
if [[ "$*" == --version ]]; then printf 'fixture compiler\n'; exit 0; fi
file="${!#}"
if [[ -f "$file" ]]; then
    while IFS= read -r line; do
        if [[ "$line" == 'Print Assumptions '* ]]; then printf 'Closed under the global context\n'; fi
    done < "$file"
fi
SH
printf '#!/usr/bin/env bash\nprintf "Modules were successfully checked\\n"\n' > "$WORK/bin/coqchk"
printf '#!/usr/bin/env bash\nexit 0\n' > "$WORK/bin/coq_makefile"
cp "$WORK/bin/coq_makefile" "$WORK/bin/make"
chmod +x "$WORK/bin/"*
export PATH="$WORK/bin:$PATH" TLA_TOOLS_JAR="$WORK/jar"
touch "$TLA_TOOLS_JAR"
cd "$WORK/repo"
mapfile -t sources < <(awk '/^sha256sum / && $2 != "--check" {for (i=2; i<NF; i++) print $i}' scripts/ci/check-cold-store-compression.sh)
for path in "${sources[@]}"; do
    if [[ "$path" != *'*'* && ! -f "$path" ]]; then mkdir -p "$(dirname "$path")"; printf 'fixture\n' > "$path"; fi
done
runner=scripts/ci/check-cold-store-compression.sh
bash "$runner" > "$WORK/positive.log" 2>&1
report=target/cold-store-validation/formal
test -f "$report/report.json"
cp "$report/sources.sha256" "$WORK/before.sha256"
producer=rspace++/src/rspace/history/history_repository_impl.rs
export PRODUCER="$PWD/$producer"
grep -Fq "  $producer" "$report/sources.sha256"
printf 'changed producer\n' >> "$producer"
bash "$runner" > "$WORK/changed.log" 2>&1
if cmp -s "$WORK/before.sha256" "$report/sources.sha256"; then exit 1; fi
count=0
reject() {
    local status=0
    "$@" > "$WORK/rejected.log" 2>&1 || status=$?
    [[ "$status" == 1 ]] || { cat "$WORK/rejected.log" >&2; printf 'Expected refusal, got %s\n' "$status" >&2; exit 1; }
    count=$((count+1))
}
reject env EXTRA_TLC_ERROR=1 bash "$runner"
test ! -f "$report/report.json"
reject env CHANGE_PRODUCER=1 bash "$runner"
test ! -f "$report/report.json"
proof=formal/rocq/cold_store_compression/theories/MainTheorem.v
cp "$proof" "$WORK/proof.v"
for declaration in 'Axiom unused : True.' 'Axioms unused : True.' 'Admitted.' 'Parameter unused : Prop.' 'Parameters unused : Prop.' 'Conjecture unused : True.' 'Conjectures unused : True.'; do
    printf '%s\n' "$declaration" >> "$proof"
    reject bash "$runner"
    test ! -f "$report/report.json"
    reject bash scripts/ci/check-formal-invariants.sh --rocq
    cp "$WORK/proof.v" "$proof"
done
for script in scripts/ci/check-cold-store-compression.sh scripts/validation/cold-store-compression.sh; do
    awk '/^sha256sum / && $2 != "--check" {for (i=2; i<NF; i++) print $i}' "$ROOT/$script" | grep -Fxq "$producer"
done
printf 'Cold-store formal runners: positive fixture, producer binding, and %s refusal controls passed.\n' "$count"
