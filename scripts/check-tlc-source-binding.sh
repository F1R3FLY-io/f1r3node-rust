#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/scripts/lib/tlc-run.sh"

# Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6): the v6 merge models
# V6MergeSerialization and CursorDuplicateDetection retired with their code. To restore the check,
# restore the model files from 14b867d52 and remove the comment marks.
# # DR-120 (gap G9): every configuration of the v6 merge models has its own
# # well-formed TLC identity, so a checkpoint of one configuration is never
# # recovered under another.
# merge_dir="$ROOT/formal/tlaplus/cost_accounted_rho"
# declare -A merge_identity_owner=()
# for config in "$merge_dir"/MCV6MergeSerialization*.cfg "$merge_dir"/MCCursorDuplicateDetection*.cfg; do
#   case "$(basename "$config")" in
#     MCV6MergeSerialization*) merge_module="$merge_dir/MCV6MergeSerialization.tla" ;;
#     *) merge_module="$merge_dir/MCCursorDuplicateDetection.tla" ;;
#   esac
#   merge_hash="$(tlc_source_hash "$config" "$merge_module")"
#   merge_identity="$(tlc_recovery_identity "$merge_hash")"
#   [[ "$merge_hash" =~ ^[0-9a-f]{64}$ ]]
#   [[ "$merge_identity" =~ ^[0-9a-f]{64}$ ]]
#   if [[ -n "${merge_identity_owner[$merge_identity]:-}" ]]; then
#     echo "error: $(basename "$config") shares a TLC identity with ${merge_identity_owner[$merge_identity]}" >&2
#     exit 1
#   fi
#   merge_identity_owner[$merge_identity]="$(basename "$config")"
# done
# # Changed by DR-138 (M-SIB): four controls for dev's sibling rule and retry.
# # if (( ${#merge_identity_owner[@]} != 24 )); then
# #   echo "error: expected 24 v6 merge TLC configurations, found ${#merge_identity_owner[@]}" >&2
# # Changed by DR-138 item 19 (ruling of 2026-11-23): three controls for the round without the walk and
# # the mixing check, and for the branch-fold rule of dev's walk.
# # if (( ${#merge_identity_owner[@]} != 28 )); then
# #   echo "error: expected 28 v6 merge TLC configurations, found ${#merge_identity_owner[@]}" >&2
# if (( ${#merge_identity_owner[@]} != 31 )); then
#   echo "error: expected 31 v6 merge TLC configurations, found ${#merge_identity_owner[@]}" >&2
#   exit 1
# fi

# Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6): the cost-cursor models
# FeeCursorBranchMerge and FeeCursorCells retired with their code. To restore the check, restore the
# model files from 14b867d52 and remove the comment marks.
# # DR-119 (bug 11004): every configuration of the two cost-cursor models has its
# # own well-formed TLC identity.
# declare -A cursor_identity_owner=()
# for config in "$merge_dir"/FeeCursorBranchMerge*.cfg "$merge_dir"/FeeCursorCells*.cfg; do
#   case "$(basename "$config")" in
#     FeeCursorBranchMerge*) cursor_module="$merge_dir/FeeCursorBranchMerge.tla" ;;
#     *) cursor_module="$merge_dir/FeeCursorCells.tla" ;;
#   esac
#   cursor_hash="$(tlc_source_hash "$config" "$cursor_module")"
#   cursor_identity="$(tlc_recovery_identity "$cursor_hash")"
#   [[ "$cursor_hash" =~ ^[0-9a-f]{64}$ ]]
#   [[ "$cursor_identity" =~ ^[0-9a-f]{64}$ ]]
#   if [[ -n "${cursor_identity_owner[$cursor_identity]:-}" ]]; then
#     echo "error: $(basename "$config") shares a TLC identity with ${cursor_identity_owner[$cursor_identity]}" >&2
#     exit 1
#   fi
#   cursor_identity_owner[$cursor_identity]="$(basename "$config")"
# done
# if (( ${#cursor_identity_owner[@]} != 13 )); then
#   echo "error: expected 13 cost-cursor TLC configurations, found ${#cursor_identity_owner[@]}" >&2
#   exit 1
# fi

config="$ROOT/formal/tlaplus/uptime/MC_UptimeEnvelopeDominance.cfg"
module="$ROOT/formal/tlaplus/uptime/UptimeEnvelopeDominance.tla"
source_hash="$(tlc_source_hash "$config" "$module")"
recovery_identity="$(tlc_recovery_identity "$source_hash")"

[[ "$source_hash" =~ ^[0-9a-f]{64}$ ]]
[[ "$recovery_identity" =~ ^[0-9a-f]{64}$ ]]
tlc_require_recovery_binding "$recovery_identity" -deadlock
TLC_RECOVER_IDENTITY="$recovery_identity" tlc_require_recovery_binding "$recovery_identity" -recover checkpoint
if TLC_RECOVER_IDENTITY=incorrect tlc_require_recovery_binding "$recovery_identity" -recover checkpoint 2>/dev/null; then
  echo "error: mismatched TLC recovery identity was accepted" >&2
  exit 1
fi
if env -u TLC_RECOVER_IDENTITY bash -c '
  source "$1/scripts/lib/tlc-run.sh"
  tlc_require_recovery_binding "$2" -recover checkpoint
' _ "$ROOT" "$recovery_identity" 2>/dev/null; then
  echo "error: unbound TLC checkpoint recovery was accepted" >&2
  exit 1
fi

alternate_identity="$(TLC_FP=1 tlc_recovery_identity "$source_hash")"
test "$alternate_identity" != "$recovery_identity"
tlc_require_unchanged_identity "$recovery_identity" "$recovery_identity"
if tlc_require_unchanged_identity "$recovery_identity" "$alternate_identity" 2>/dev/null; then
  echo "error: changed TLC execution identity was accepted" >&2
  exit 1
fi

echo "TLC source-binding regression passed."
