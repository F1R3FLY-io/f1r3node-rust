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

model=RSpaceDurableOwnerLock
model_dir="$repo_root/formal/tlaplus/stack_safe_pda"
evidence_dir="$repo_root/target/verification/durable-owner-lock"
mkdir -p "$evidence_dir"
cd "$model_dir"
metadir="$(tlc_metadir durable-owner-lock)"

invariant_mutants=(
  'FairHandoff:fair-handoff:HolderTookTheLockItself:HandOffOnRelease'
  'LateRegistration:late-registration:NoLostWakeup:RegisterAfterFailing'
  'SuspendWhileHolding:suspend-while-holding:HolderRuns:SuspendWhileHolding'
)
deadlock_mutants=(
  'FairHandoff:fair-handoff:HandOffOnRelease'
  'LateRegistration:late-registration:RegisterAfterFailing'
  'EarlyNotification:early-notification:NotifyBeforeRelease'
  'SilentRelease:silent-release:FinishWithoutNotifying'
  'NotifyOne:notify-one:NotifyOne'
  'SuspendWhileHolding:suspend-while-holding:SuspendWhileHolding'
)

configs=("$model.cfg")
for mutant in "${invariant_mutants[@]}"; do
  configs+=("${model}${mutant%%:*}Mutant.cfg")
done
for mutant in "${deadlock_mutants[@]}"; do
  configs+=("${model}${mutant%%:*}DeadlockMutant.cfg")
done
sha256sum "$model.tla" "${configs[@]}" "$repo_root/scripts/check-rspace-durable-owner-lock-model.sh"

require_line() {
  local config="$1" line="$2"
  if ! rg -Fxq "$line" "$config"; then
    echo "durable-owner-lock: $config lacks the line: $line" >&2
    exit 1
  fi
}

baseline_invariants=(TypeOK HolderTookTheLockItself HolderRuns NoLostWakeup)
require_line "$model.cfg" 'SPECIFICATION Spec'
require_line "$model.cfg" 'CONSTANT Fault = "none"'
require_line "$model.cfg" 'CHECK_DEADLOCK TRUE'
require_line "$model.cfg" 'PROPERTY EveryUseCompletes'
for invariant in "${baseline_invariants[@]}"; do
  require_line "$model.cfg" "INVARIANT $invariant"
done
configured="$(rg -c '^INVARIANT ' "$model.cfg" || true)"
if [[ "$configured" != "${#baseline_invariants[@]}" ]]; then
  echo "durable-owner-lock: the baseline configuration checks ${configured:-0} invariants, expected ${#baseline_invariants[@]}" >&2
  exit 1
fi

baseline_log="$evidence_dir/baseline.log"
if ! tlc_run "$metadir" "$model.cfg" "$model.tla" -cleanup >"$baseline_log" 2>&1; then
  cat "$baseline_log"
  echo "durable-owner-lock: baseline failed" >&2
  exit 1
fi
if ! rg -Fq 'Model checking completed. No error has been found.' "$baseline_log" ||
   ! rg -Fq 'temporal properties for the complete state space' "$baseline_log"; then
  cat "$baseline_log"
  echo "durable-owner-lock: baseline did not complete cleanly with its liveness check" >&2
  exit 1
fi
states="$(rg -o '[0-9]+ states generated, [0-9]+ distinct states found, 0 states left on queue' "$baseline_log" | tail -n 1 || true)"
if [[ -z "$states" ]]; then
  cat "$baseline_log"
  echo "durable-owner-lock: baseline reports no exhausted state count" >&2
  exit 1
fi

expect_counterexample() {
  local config="$1" log="$2" expected="$3" action="$4"
  if tlc_run "$metadir" "$config" "$model.tla" -cleanup >"$log" 2>&1; then
    cat "$log"
    echo "durable-owner-lock: $config unexpectedly passed" >&2
    exit 1
  fi
  if ! rg -Fq "$expected" "$log" ||
     ! rg -Fq 'The behavior up to this point is:' "$log"; then
    cat "$log"
    echo "durable-owner-lock: $config failed without a trace reaching: $expected" >&2
    exit 1
  fi
  if ! rg -q "^State [0-9]+: <${action}[ (]" "$log"; then
    cat "$log"
    echo "durable-owner-lock: the trace of $config does not take $action" >&2
    exit 1
  fi
}

for mutant in "${invariant_mutants[@]}"; do
  IFS=: read -r variant fault invariant action <<<"$mutant"
  config="${model}${variant}Mutant.cfg"
  require_line "$config" 'SPECIFICATION Spec'
  require_line "$config" "CONSTANT Fault = \"$fault\""
  require_line "$config" 'CHECK_DEADLOCK FALSE'
  require_line "$config" "INVARIANT $invariant"
  expect_counterexample "$config" "$evidence_dir/$variant-mutant.log" \
    "Invariant $invariant is violated" "$action"
done

for mutant in "${deadlock_mutants[@]}"; do
  IFS=: read -r variant fault action <<<"$mutant"
  config="${model}${variant}DeadlockMutant.cfg"
  require_line "$config" 'SPECIFICATION Spec'
  require_line "$config" "CONSTANT Fault = \"$fault\""
  require_line "$config" 'CHECK_DEADLOCK TRUE'
  if rg -q '^(INVARIANT|PROPERTY) ' "$config"; then
    echo "durable-owner-lock: $config checks more than deadlock freedom" >&2
    exit 1
  fi
  expect_counterexample "$config" "$evidence_dir/$variant-deadlock-mutant.log" \
    'Deadlock reached' "$action"
done

echo "durable-owner-lock: baseline passed with liveness ($states); ${#invariant_mutants[@]} invariant mutants and ${#deadlock_mutants[@]} deadlock mutants failed as expected; logs in $evidence_dir"
