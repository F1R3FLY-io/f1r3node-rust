#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export TLC_REPO_ROOT="$repo_root"
export TLC_HEAP="${TLC_HEAP:-512m}"
export TLC_WORKERS="${TLC_WORKERS:-2}"
export TLC_MEMORY_HIGH="${TLC_MEMORY_HIGH:-1G}"
export TLC_RSS="${TLC_RSS:-2G}"
export TLC_CPU_QUOTA="${TLC_CPU_QUOTA:-200%}"
export TLC_TASKS_MAX="${TLC_TASKS_MAX:-64}"
export TLC_RUNTIME_MAX_SEC="${TLC_RUNTIME_MAX_SEC:-180}"
source "$repo_root/scripts/lib/tlc-run.sh"

model=RSpaceRba1Role
model_dir="$repo_root/formal/tlaplus/stack_safe_pda"
evidence_dir="$repo_root/target/verification/rba1-role"
mkdir -p "$evidence_dir"
cd "$model_dir"
metadir="$(tlc_metadir rba1-role)"

mutants=(
  'AdoptForeign:adopt-foreign:ViewReadsEqualDagReads:MakeViewAdoptingForeign'
  'AdoptUnacknowledged:adopt-unacknowledged:AdoptedFromAcknowledgedGeneration:MakeViewAdoptingUnacknowledged'
  'AdoptUnvalidated:adopt-unvalidated:AdoptedImageIsValid:MakeViewAdoptingUnvalidated'
  'StaleCache:stale-cache:ViewReadsEqualDagReads:BlockKeepingCache'
  'IdentityReadsRba1:identity-reads-rba1:IdentityIsManifestOnly:BlockWithImageIdentity'
  'ImagePerBlock:image-per-block:Rba1WritesWithinGenerationPublications:BlockWritingImage'
  'ReclaimUnderReader:reclaim-under-reader:ReadersReadLiveGenerations:ReclaimUnderReader'
  'DamagedFallsThrough:damaged-falls-through:NeverAdmitsDamagedGeneration:RestartPastDamage'
  'CarryForwardImage:carry-forward-image:ImagesMatchTheirGeneration:BeginGenerationCarryingImage'
)

configs=("$model.cfg")
for mutant in "${mutants[@]}"; do
  configs+=("${model}${mutant%%:*}Mutant.cfg")
done
sha256sum "$model.tla" "${configs[@]}" "$repo_root/scripts/check-rspace-rba1-role-model.sh"

require_line() {
  local config="$1" line="$2"
  if ! rg -Fxq "$line" "$config"; then
    echo "rba1-role: $config lacks the line: $line" >&2
    exit 1
  fi
}

require_bounds() {
  local config="$1"
  require_line "$config" 'SPECIFICATION Spec'
  require_line "$config" 'CONSTANT MaxStates = 3'
  require_line "$config" 'CONSTANT MaxGenerations = 2'
}

baseline_invariants=(
  TypeOK
  ViewReadsEqualDagReads
  AdoptedImageIsValid
  AdoptedFromAcknowledgedGeneration
  IdentityIsManifestOnly
  Rba1WritesWithinGenerationPublications
  ReadersReadLiveGenerations
  NeverAdmitsDamagedGeneration
  ImagesMatchTheirGeneration
  AtMostOneImagePerGeneration
  ImagesBelongToUsedGenerations
  CurrentGenerationExists
  LiveImagesWithinLiveGenerations
)
require_bounds "$model.cfg"
require_line "$model.cfg" 'CONSTANT Fault = "none"'
require_line "$model.cfg" 'CHECK_DEADLOCK TRUE'
for invariant in "${baseline_invariants[@]}"; do
  require_line "$model.cfg" "INVARIANT $invariant"
done
configured="$(rg -c '^INVARIANT ' "$model.cfg" || true)"
if [[ "$configured" != "${#baseline_invariants[@]}" ]]; then
  echo "rba1-role: the baseline configuration checks ${configured:-0} invariants, expected ${#baseline_invariants[@]}" >&2
  exit 1
fi

baseline_log="$evidence_dir/baseline.log"
if ! tlc_run "$metadir" "$model.cfg" "$model.tla" -cleanup >"$baseline_log" 2>&1; then
  cat "$baseline_log"
  echo "rba1-role: baseline failed" >&2
  exit 1
fi
if ! rg -Fq 'Model checking completed. No error has been found.' "$baseline_log"; then
  cat "$baseline_log"
  echo "rba1-role: baseline did not complete cleanly" >&2
  exit 1
fi
states="$(rg -o '[0-9]+ states generated, [0-9]+ distinct states found, 0 states left on queue' "$baseline_log" | tail -n 1 || true)"
if [[ -z "$states" ]]; then
  cat "$baseline_log"
  echo "rba1-role: baseline reports no exhausted state count" >&2
  exit 1
fi

expect_counterexample() {
  local config="$1" log="$2" expected="$3" action="$4"
  if tlc_run "$metadir" "$config" "$model.tla" -cleanup >"$log" 2>&1; then
    cat "$log"
    echo "rba1-role: $config unexpectedly passed" >&2
    exit 1
  fi
  if ! rg -Fq "$expected" "$log" ||
     ! rg -Fq 'The behavior up to this point is:' "$log"; then
    cat "$log"
    echo "rba1-role: $config failed without a trace reaching: $expected" >&2
    exit 1
  fi
  if ! rg -q "^State [0-9]+: <${action}[ (]" "$log"; then
    cat "$log"
    echo "rba1-role: the trace of $config does not take $action" >&2
    exit 1
  fi
}

for mutant in "${mutants[@]}"; do
  IFS=: read -r variant fault invariant action <<<"$mutant"
  config="${model}${variant}Mutant.cfg"
  require_bounds "$config"
  require_line "$config" "CONSTANT Fault = \"$fault\""
  require_line "$config" 'CHECK_DEADLOCK FALSE'
  require_line "$config" "INVARIANT $invariant"
  configured="$(rg -c '^INVARIANT ' "$config" || true)"
  if [[ "$configured" != "1" ]]; then
    echo "rba1-role: $config checks ${configured:-0} invariants, expected exactly 1" >&2
    exit 1
  fi
  expect_counterexample "$config" "$evidence_dir/$variant-mutant.log" \
    "Invariant $invariant is violated" "$action"
done

echo "rba1-role: baseline passed with ${#baseline_invariants[@]} invariants ($states); ${#mutants[@]} mutants failed as expected; logs in $evidence_dir"
