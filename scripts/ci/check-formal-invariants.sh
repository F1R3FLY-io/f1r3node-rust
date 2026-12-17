#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

run_tla=false
run_rocq=false
exhaustive=false

usage() {
    cat <<'EOF'
Usage: scripts/ci/check-formal-invariants.sh [--all|--tla|--rocq] [--exhaustive]

  --all         Run TLA+ and Rocq verification. This is the default.
  --tla         Run only TLA+ verification.
  --rocq        Run only Rocq verification.
  --exhaustive  Add the exhaustive TLA+ configurations.
EOF
}

while (($#)); do
    case "$1" in
        --all)
            run_tla=true
            run_rocq=true
            ;;
        --tla)
            run_tla=true
            ;;
        --rocq)
            run_rocq=true
            ;;
        --exhaustive)
            exhaustive=true
            ;;
        --help|-h)
            usage
            exit 0
            ;;
        *)
            echo "ERROR: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

if [[ "$run_tla" == false && "$run_rocq" == false ]]; then
    run_tla=true
    run_rocq=true
fi

cleanup_paths=()
cleanup() {
    if ((${#cleanup_paths[@]})); then
        rm -f "${cleanup_paths[@]}"
    fi
}
trap cleanup EXIT

run_tla_checks() {
    echo "== TLA+ invariant verification =="
    if [[ "$exhaustive" == true ]]; then
        RUN_EXHAUSTIVE_TLA=1 bash "$SCRIPT_DIR/check-tla-invariants.sh"
    else
        RUN_EXHAUSTIVE_TLA=0 bash "$SCRIPT_DIR/check-tla-invariants.sh"
    fi
}

build_rocq_project() {
    local project="$1"
    local namespace="$2"
    local project_dir="$REPO_ROOT/formal/rocq/$project"
    local makefile="Makefile.verify.$$"

    test -d "$project_dir/theories"
    cleanup_paths+=(
        "$project_dir/$makefile"
        "$project_dir/$makefile.conf"
        "$project_dir/.$makefile.d"
    )

    (
        cd "$project_dir"
        coq_makefile -f _CoqProject -o "$makefile"
        make -f "$makefile" -j1
        coqchk -Q theories "$namespace" "$namespace.MainTheorem" \
            >"/tmp/${namespace}-coqchk.log" 2>&1
    )

    grep -q "Modules were successfully checked" "/tmp/${namespace}-coqchk.log"
}

check_assumptions() {
    local project="$1"
    local namespace="$2"
    local expected="$3"
    shift 3
    local project_dir="$REPO_ROOT/formal/rocq/$project"
    local check_file
    local output
    local closed

    check_file="$(mktemp "/tmp/${namespace}AssumptionsXXXXXX.v")"
    cleanup_paths+=("$check_file")

    {
        echo "From $namespace Require Import MainTheorem."
        for theorem in "$@"; do
            echo "Print Assumptions $theorem."
        done
    } >"$check_file"

    output="$(cd "$project_dir" && coqc -Q theories "$namespace" "$check_file" 2>&1)"
    printf '%s\n' "$output"
    closed="$(grep -c "Closed under the global context" <<<"$output" || true)"
    if [[ "$closed" -ne "$expected" ]]; then
        echo "ERROR: expected $expected closed $project trust bases, found $closed" >&2
        return 1
    fi
}

reject_rocq_declarations() {
    local project="$1" declarations='Axioms?|Admitted|Parameters?|Conjectures?' status
    local theories="$REPO_ROOT/formal/rocq/$project/theories"
    declarations+="${2:-}"
    if [[ ! -d "$theories" ]]; then
        printf 'ERROR: missing Rocq source directory for %s.\n' "$project" >&2
        return 2
    fi
    if grep -rnE --include='*.v' "^[[:space:]]*(${declarations})\b" "$theories"; then
        printf 'ERROR: prohibited Rocq declaration in %s.\n' "$project" >&2
        return 1
    else
        status=$?
        if ((status != 1)); then
            printf 'ERROR: could not scan Rocq declarations in %s.\n' "$project" >&2
            return "$status"
        fi
    fi
}

check_source_digests() {
    local manifest="$1"
    if [[ ! -f "$REPO_ROOT/$manifest" ]]; then
        printf 'ERROR: missing source digest manifest %s.\n' "$manifest" >&2
        return 2
    fi
    if ! (cd "$REPO_ROOT" && shasum -a 256 --check --quiet --strict "$manifest"); then
        printf 'ERROR: sources differ from %s. Refresh the manifest and the CbC evidence.\n' "$manifest" >&2
        return 1
    fi
}

run_rocq_checks() {
    echo "== Rocq kernel verification =="
    command -v coq_makefile >/dev/null
    command -v coqc >/dev/null
    command -v coqchk >/dev/null

    reject_rocq_declarations slashing '|Hypothes[ie]s'
    reject_rocq_declarations fork_choice
    reject_rocq_declarations rspace_guards
    reject_rocq_declarations scope_trapped_gc
    reject_rocq_declarations node_observation
    reject_rocq_declarations node_authority
    reject_rocq_declarations heartbeat_wake
    reject_rocq_declarations report_capture
    reject_rocq_declarations chain_quarantine
    reject_rocq_declarations node_observation/b11
    reject_rocq_declarations cold_store_compression
    reject_rocq_declarations dag_insert

    build_rocq_project dag_insert DagInsert
    check_assumptions dag_insert DagInsert 8 \
        dag_insert_batch_rows_equivalent \
        dag_insert_one_write_per_table \
        dag_insert_one_commit_or_no_change \
        dag_insert_history_equivalent \
        dag_insert_separate_publication_order \
        dag_insert_history_carriers_complete \
        dag_insert_history_carriers_unique \
        dag_insert_history_no_orphans

    build_rocq_project chain_quarantine ChainQuarantine
    check_assumptions chain_quarantine ChainQuarantine 14 \
        in_range_exact decode_valid decode_sound decode_overflow \
        decode_bad_count decode_non_integer decode_execution_failure \
        adoption_ignores_local response_is_chain_value request_modes_agree \
        failed_query_has_no_response approved_state_source read_preserves_state \
        zero_preserved

    check_source_digests docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256
    build_rocq_project report_capture ReportCapture
    check_assumptions report_capture ReportCapture 5 \
        replay_outcome_independent_of_logger \
        verdict_independent_of_capture \
        captured_report_is_replay_trace \
        used_report_post_state_is_block_post_state \
        used_report_comes_from_accepted_attempt

    build_rocq_project heartbeat_wake HeartbeatWake
    check_assumptions heartbeat_wake HeartbeatWake 7 \
        deploy_wake_requires_admission \
        pending_decision_preserved \
        pending_decision_respects_cooldown \
        recheck_requires_pending_cooldown \
        sleep_never_exceeds_interval \
        shortened_sleep_keeps_recheck_floor \
        unsaturated_shortened_sleep_reaches_cooldown

    build_rocq_project node_observation NodeObservation
    check_assumptions node_observation NodeObservation 25 \
        observer_challenges_unique \
        observer_replay_refused \
        observer_counter_exhaustion_refused \
        observer_checked_allocation_valid \
        observer_cross_incarnation_distinct \
        observer_qualified_replay_refused \
        capture_no_interference \
        capture_generation_stable \
        capture_budget_bounded \
        capture_overflow_fails_limit \
        capture_prefix_roundtrip \
        capture_prefix_sound \
        capture_guard_order \
        capture_detached \
        observer_path_admission \
        observer_peer_admission \
        observer_cleanup_preserves_replacement \
        observer_shutdown_before_exit \
        observer_write_before_deadline \
        capture_lock_deadline \
        capture_complete_metadata \
        capture_complete_requested_bodies \
        capture_canonical_record_injective \
        capture_scratch_preserves_production \
        capture_scratch_preserves_sibling

    build_rocq_project node_observation/b11 NodeObservationB11
    check_assumptions node_observation/b11 NodeObservationB11 8 \
        canonical_integer_roundtrip \
        canonical_metadata_roundtrip \
        canonical_snapshot_roundtrip \
        canonical_metadata_injective \
        canonical_snapshot_injective \
        canonical_ordered_parents_preserved \
        canonical_availability_distinct \
        canonical_collection_permutation

    build_rocq_project node_authority NodeAuthority
    check_assumptions node_authority NodeAuthority 22 \
        authority_instance_attaches_at_most_once \
        authority_first_attachment_wins \
        authority_replaced_binding_refused \
        authority_shutdown_refuses_all \
        authority_installation_never_wraps \
        authority_queue_never_exceeds_capacity \
        authority_ledger_accounts_for_every_attempt \
        authority_complete_coverage_delivers_every_attempt \
        authority_sequence_exhaustion_refused \
        authority_shared_budget_bounded \
        authority_budget_failure_sticky \
        authority_budget_failure_keeps_usage \
        authority_paths_share_one_budget \
        authority_checked_overflow_is_limit_failure \
        authority_comparison_requires_equal_digest \
        display_matched_weight_bounded \
        display_record_multiplicity \
        display_duplicate_records_add_duplicate_terms \
        display_weight_sum_checked \
        display_overflow_refuses \
        display_refusal_has_no_value \
        display_requires_equal_digest

    build_rocq_project slashing Slashing
    check_assumptions slashing Slashing 2 \
        main_bisimilarity_theorem \
        main_bisimilarity_strong

    build_rocq_project fork_choice ForkChoice
    check_assumptions fork_choice ForkChoice 4 \
        fork_choice_determinism_correct \
        fork_choice_ghost_correct \
        fork_choice_bound_correct \
        fork_choice_bridge_correct

    build_rocq_project rspace_guards RSpaceGuards
    check_assumptions rspace_guards RSpaceGuards 5 \
        rspace_first_match_guard \
        rspace_play_guard_complete \
        rspace_replay_log_gated \
        rspace_replay_equivalent \
        rspace_replay_guard_complete

    build_rocq_project scope_trapped_gc ScopeTrappedGC
    check_assumptions scope_trapped_gc ScopeTrappedGC 2 \
        rholang_scope_trapped_invariant \
        rholang_scope_trapped_sweep_safe

    build_rocq_project cold_store_compression ColdStoreCompression
    check_assumptions cold_store_compression ColdStoreCompression 16 \
        canonical_roundtrip corrupt_frame_refused unknown_format_refused \
        successful_compressed_read_verified physical_choice_preserves_state \
        write_preserves_other_keys canonical_export_independent canonical_observer_independent \
        changed_row_preserved different_value_preserved deletion_requires_matching_value \
        stable_matching_row_deleted acquire_preserves_bounds release_preserves_bounds \
        acquire_release_exact arbitrary_trace_preserves_bounds
}

if [[ "$run_tla" == true ]]; then
    run_tla_checks
fi

if [[ "$run_rocq" == true ]]; then
    run_rocq_checks
fi

echo "Formal verification completed successfully."
