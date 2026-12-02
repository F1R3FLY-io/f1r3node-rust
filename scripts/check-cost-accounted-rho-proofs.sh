#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROOF_ROOT="$ROOT/formal/rocq/cost_accounted_rho"
THEORIES="$PROOF_ROOT/theories"
SLASHING_ROOT="$ROOT/formal/rocq/slashing"
VALIDATOR_ROOT="$ROOT/formal/rocq/validator"
VALIDATOR_THEORIES="$VALIDATOR_ROOT/theories"
COST_ACCOUNTING_ONLY="${COST_ACCOUNTING_ONLY:-0}"
if [[ "$COST_ACCOUNTING_ONLY" != 0 && "$COST_ACCOUNTING_ONLY" != 1 ]]; then
  echo "error: COST_ACCOUNTING_ONLY must be 0 or 1" >&2
  exit 1
fi
VERIFICATION_DOCS=(
  "$ROOT/docs/casper/theory/cost-accounted-rho-verification.md"
  "$ROOT/docs/casper/theory/cost-accounting-migration.md"
  "$ROOT/docs/casper/theory/cost-accounting-use-cases.md"
  "$ROOT/docs/casper/theory/cost-accounting-threat-model.md"
)
WORK_ROOT="$ROOT/target/verification/cost-accounted-rho/proofs"
mkdir -p "$WORK_ROOT"

echo "Checking cost-accounted rho proof hygiene..."

proof_module_count="$(find "$THEORIES" -maxdepth 1 -type f -name '*.v' | wc -l | tr -d ' ')"
listed_module_count="$(rg -N '^[[:space:]]*theories/[A-Za-z0-9_]+\.v[[:space:]]*$' \
  "$PROOF_ROOT/_CoqProject" | wc -l | tr -d ' ')"
proof_line_count="$(find "$THEORIES" -maxdepth 1 -type f -name '*.v' -print0 \
  | xargs -0 wc -l | awk 'END {print $1}')"
proof_term_count="$(rg -o '\b(Qed|Defined)\.' "$THEORIES" --glob '*.v' \
  | wc -l | tr -d ' ')"

if [[ "$proof_module_count" != "$listed_module_count" ]]; then
  echo "error: _CoqProject lists $listed_module_count of $proof_module_count Rocq modules" >&2
  exit 1
fi

verification_doc_plain="$(perl -0pe \
  's/(?<=\d),(?=\d)//g; s/\n[[:space:]]*/ /g' \
  "${VERIFICATION_DOCS[0]}")"
required_scale_claims=(
  "across $proof_module_count modules and $proof_line_count lines of development"
  "All $proof_term_count \`Qed.\`/\`Defined.\` proof terms"
  "development spans $proof_module_count modules and $proof_line_count lines, with $proof_term_count \`Qed.\`"
  "| Rocq source files                                | $proof_module_count modules"
  "| Total lines of Rocq                              | $proof_line_count"
  "| Proven lemmas and theorems (\`Qed.\` / \`Defined.\`) | $proof_term_count"
  "foundational 32-module subgraph of the $proof_module_count-module formalization"
  "current $proof_module_count-module catalog"
)
for claim in "${required_scale_claims[@]}"; do
  if ! rg -q -F "$claim" <<<"$verification_doc_plain"; then
    echo "error: stale or missing Rocq scale claim: $claim" >&2
    exit 1
  fi
done

SANITIZED_THEORIES="$(mktemp -d "$WORK_ROOT/sanitized.XXXXXX")"
for proof in "$THEORIES"/*.v; do
  perl -0pe 's/\(\*.*?\*\)//gs' "$proof" > "$SANITIZED_THEORIES/$(basename "$proof")"
done
# Validator behavioral-contract aggregation (Workstream E, stage E5): a thin
# subtree that NAMES the contract by re-exporting already-proven obligations.
# Subject it to the same Admitted/Axiom/incompletion-marker hygiene gate.
if [[ "$COST_ACCOUNTING_ONLY" == 0 ]]; then
  for proof in "$VALIDATOR_THEORIES"/*.v; do
    perl -0pe 's/\(\*.*?\*\)//gs' "$proof" > "$SANITIZED_THEORIES/validator__$(basename "$proof")"
  done
fi
# Slashing development (Stage-C two-effect slash + redemption; #14): the
# validator-contract dependency compiled below. It was previously compiled but
# NOT axiom-gated; subject its theories to the same Admitted/Axiom/incompletion
# hygiene scan as the cost-accounted + validator trees.
if [[ "$COST_ACCOUNTING_ONLY" == 0 ]]; then
  for proof in "$SLASHING_ROOT/theories"/*.v; do
    perl -0pe 's/\(\*.*?\*\)//gs' "$proof" > "$SANITIZED_THEORIES/slashing__$(basename "$proof")"
  done
fi

assumptions="$(mktemp "$WORK_ROOT/assumptions.XXXXXX.log")"
trap 'rm -rf "$SANITIZED_THEORIES"; rm -f "$assumptions"' EXIT

if rg -n '(^|[[:space:]])(Admitted\.|admit\.)|^[[:space:]]*(Conjecture|Parameter)[[:space:]]' "$SANITIZED_THEORIES"; then
  echo "error: found an admitted proof or unsupported declaration" >&2
  exit 1
fi

if rg -n '^[[:space:]]*Axiom[[:space:]]+[A-Za-z0-9_]+[[:space:]]*:' "$SANITIZED_THEORIES"; then
  echo "error: found an axiom in the cost-accounted rho theories" >&2
  exit 1
fi

if rg -ni 'TODO|FIXME|future work|not formally proven|open work|deferred[[:space:]]+(to|until|work|implementation|proof|testing)|\b(implementation|proof|testing|work)[[:space:]]+(is[[:space:]]+)?deferred\b|\b(implementation|proof|testing|work)[[:space:]]+deferral\b' "$SANITIZED_THEORIES" "${VERIFICATION_DOCS[@]}"; then
  echo "error: found an incompletion marker in proof theories or verification docs" >&2
  exit 1
fi

# "placeholder" as an incompletion marker is rejected except for two modeled
# domain terms: unsigned threshold-cosigner slots and the historical unresolved
# PoS template literal that the fail-closed compiler model must name and refute.
# A genuine "placeholder proof / stub / section" carries neither vocabulary and
# is still rejected.
placeholder_hits="$(rg -n 'placeholder' "$SANITIZED_THEORIES" "${VERIFICATION_DOCS[@]}" \
  | rg -iv 'cosigner|threshold|signer|`sig`|\bsig\b|wallet|funding_sig|template|PoS|controller|literal|unresolved' || true)"
if [ -n "$placeholder_hits" ]; then
  printf '%s\n' "$placeholder_hits" >&2
  echo "error: found a non-domain 'placeholder' incompletion marker in proof theories or verification docs" >&2
  exit 1
fi

echo "Compiling and checking Rocq theories..."
(
  cd "$PROOF_ROOT"
  rocq makefile -f _CoqProject -o Makefile >/dev/null
  make -j"${ROCQ_JOBS:-2}" >/dev/null
  proof_modules=()
  while IFS= read -r proof; do
    module="${proof#theories/}"
    module="${module%.v}"
    proof_modules+=("CostAccountedRho.${module}")
  done < <(rg -N '^[[:space:]]*theories/[A-Za-z0-9_]+\.v[[:space:]]*$' _CoqProject | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')
  rocqchk -Q theories CostAccountedRho "${proof_modules[@]}" >/dev/null 2>&1
)

if [[ "$COST_ACCOUNTING_ONLY" == 0 ]]; then
  echo "Compiling the Slashing development (validator contract dependency)..."
  (
    cd "$SLASHING_ROOT"
    rocq makefile -f _CoqProject -o Makefile >/dev/null
    make -j"${ROCQ_JOBS:-2}" >/dev/null
  )
  echo "Compiling and checking the validator contract aggregation..."
  (
    cd "$VALIDATOR_ROOT"
    rocq makefile -f _CoqProject -o Makefile >/dev/null 2>&1
    make -j"${ROCQ_JOBS:-2}" >/dev/null
    rocqchk -Q ../cost_accounted_rho/theories CostAccountedRho \
            -Q ../slashing/theories Slashing \
            -Q theories Validator Validator.Contract >/dev/null 2>&1
  )
else
  echo "Cost-accounting-only mode: validator and slashing proof trees are outside this check."
fi

if ! rocq repl -Q "$THEORIES" CostAccountedRho > "$assumptions" 2>&1 <<'EOF'
From CostAccountedRho Require Import CostAccountedSyntax TranslationFaithfulness Bisimulation Replication Settlement SlashingComposition MergeableChannelAccounting RuntimeBudgetRefinement AtomicCommAccounting MultiSignerRefinement LinearLogicResources LLIdentities MintingInjection MintingHalt UseCaseAdequacy SystemStructEquiv SyntacticSugar WalletNaming ChannelSeparation TokenConservation FuelEventDecomposition Exchange BoundedLedger GSLTOSLFCapstone Rule45ContinuationAdequacy CAReduction WrappingSubjectReduction SignatureMonoid CATokenConservation CAStrongNormalization CAConfluence CAStepDeterminism CACostDeterminism CAModulus ContinuedGSLTCapstone CAGradedTransition CATranslation CostMonad CATranslationLemmas CATranslationFaithfulness CABisimulation CASettlement CAMintingInjection CAExchange CAEconomicCapstone CALocatedPurses CAGradedAdequacy CAAdjunctions CATypeDiscipline CAOSLFSpatialModal CAGradedImageFinite CAGradedSuccPairs CAGradedCompleteness CAInternalisation CAGradedLimit CAForceSeparation CAJoinConservation CategoryInterface CACategory CACostFunctor CACostFunctorCI CACostMonadCat CAAdjunctionI CACostMonadInstances CASimulationBicat CAAdjunctionII CAProperSubcategory CAAbstractCapstone CAUntypedLambda CAUntypedLambdaCI EndToEndAuthority.
(* Changed by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):
   SettlementMergeVisibility and AtomicVaultSettlementRefinement retired with their code. It was:
   From CostAccountedRho Require Import LocatedAuthoritySettlement RuntimeBoundAuthority PayloadSortPersistence SettlementMergeVisibility StructuralAuthorityBound RuntimeAuthorityScope StackTransferConservation StackIntroductionAtomicity EvaluationTransactionIsolation MergeableEvidenceAuthentication ParallelStackMaterialization StateBoundFrontierExpansion VaultBackedCostLifecycle AtomicVaultSettlementRefinement WalletFundedLollipop FundingSlotBootstrap PoSVaultAuthority PhysicalSettlementWorklist ReplayRootMaterialization CanonicalRevRedemption RedemptionCustodyAtomicity RedemptionMintResumption BondIssuanceLifecycle VaultBackedByteAccounting MultiShardConcurrency DeterministicParallelReduction. *)
From CostAccountedRho Require Import LocatedAuthoritySettlement RuntimeBoundAuthority PayloadSortPersistence StructuralAuthorityBound RuntimeAuthorityScope StackTransferConservation StackIntroductionAtomicity EvaluationTransactionIsolation MergeableEvidenceAuthentication ParallelStackMaterialization StateBoundFrontierExpansion VaultBackedCostLifecycle WalletFundedLollipop FundingSlotBootstrap PoSVaultAuthority PhysicalSettlementWorklist ReplayRootMaterialization CanonicalRevRedemption RedemptionCustodyAtomicity RedemptionMintResumption BondIssuanceLifecycle VaultBackedByteAccounting MultiShardConcurrency DeterministicParallelReduction.
From CostAccountedRho Require Import ThresholdEnvelopeAuthority ReplayAdmissionPublication CanonicalCustodyAliasing EpochMintAtomicity MintedEpochRetention ValidatorEconomicsLifecycle ValidatorEconomicsRefinement ValidatorEconomicsReplay CheckpointAdmissionRecertification.
From CostAccountedRho Require Import StateImportClosure StateImportStorage StateImportPage StateImportCodec StateImportCursor StateImportTraversal StateImportStack StateImportExport StateImportExecution StateImportWire StateImportCold StateImportEncodedCold StateImportOccurrence StateImportOverlay StateImportReceivedCold StateImportObservations StateImportHistoryObservations StateImportReadTape StateImportOwnedPage StateImportScan StateImportCheckpoint.
From CostAccountedRho Require Import StateImportRetry.
(* Changed by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):
   FailedSettlementMergeIndex and SameBlockFundingGroups retired with their code. It was:
   From CostAccountedRho Require OfferedOnlyActivation GenesisVersionAdoption NativePathDeltaCodec MeteredComparison NativeCandidateDigestCache CandidateSourceOrder ObservationReadCoverage IncrementalTreeBacking OrderedLookupBound NativeSharedReads NativePathTrie AggregatedAcquisitionDemand NativeDuplicatePrefilter FreeMapExtraction NativeDigestIndex NativeDirtyExport SystemResidueSeal FreeMapBindings MatcherReadsByReference FreeVariableFastPath ChannelPositions IncomingDatumMove FailedSettlementMergeIndex SignedLimitExhaustion RecordedExternalReplay CanonicalAuthorityWitness IntroductionMeasurementReuse StackSafeDemandWalk StackSafeLexicalResolver StackSafeSignatureSort StackSafeHistoryDecode ReceiveBodyNames CursorLinearity V6MergeLedger V6MergeOrder V6MergeOrderedPass CostCursorBuckets EstimateDemandWalk EstimateBinderKinds ClosedDemandBound BoundKindSoundness PlanComputeDominates HeldCapacityGuard SameBlockFundingGroups FundingFamilyEarlyExit PrepaidOccurrenceSelection. *)
(* Changed by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6): CostCursorBuckets and
   HeldCapacityGuard retired with their code. It was:
   From CostAccountedRho Require OfferedOnlyActivation GenesisVersionAdoption NativePathDeltaCodec MeteredComparison NativeCandidateDigestCache CandidateSourceOrder ObservationReadCoverage IncrementalTreeBacking OrderedLookupBound NativeSharedReads NativePathTrie AggregatedAcquisitionDemand NativeDuplicatePrefilter FreeMapExtraction NativeDigestIndex NativeDirtyExport SystemResidueSeal FreeMapBindings MatcherReadsByReference FreeVariableFastPath ChannelPositions IncomingDatumMove SignedLimitExhaustion RecordedExternalReplay CanonicalAuthorityWitness IntroductionMeasurementReuse StackSafeDemandWalk StackSafeLexicalResolver StackSafeSignatureSort StackSafeHistoryDecode ReceiveBodyNames CursorLinearity V6MergeLedger V6MergeOrder V6MergeOrderedPass CostCursorBuckets EstimateDemandWalk EstimateBinderKinds ClosedDemandBound BoundKindSoundness PlanComputeDominates HeldCapacityGuard FundingFamilyEarlyExit PrepaidOccurrenceSelection. *)
From CostAccountedRho Require OfferedOnlyActivation GenesisVersionAdoption NativePathDeltaCodec MeteredComparison NativeCandidateDigestCache CandidateSourceOrder ObservationReadCoverage IncrementalTreeBacking OrderedLookupBound NativeSharedReads NativePathTrie AggregatedAcquisitionDemand NativeDuplicatePrefilter FreeMapExtraction NativeDigestIndex NativeDirtyExport SystemResidueSeal FreeMapBindings MatcherReadsByReference FreeVariableFastPath ChannelPositions IncomingDatumMove SignedLimitExhaustion RecordedExternalReplay CanonicalAuthorityWitness IntroductionMeasurementReuse StackSafeDemandWalk StackSafeLexicalResolver StackSafeSignatureSort StackSafeHistoryDecode ReceiveBodyNames CursorLinearity V6MergeLedger V6MergeOrder V6MergeOrderedPass EstimateDemandWalk EstimateBinderKinds ClosedDemandBound BoundKindSoundness PlanComputeDominates FundingFamilyEarlyExit PrepaidOccurrenceSelection.
From CostAccountedRho Require Import RotatingMonetaryAllocation.
From CostAccountedRho Require Import FeeCohortEligibility.
From CostAccountedRho Require Import FeeCursorTransition.
From CostAccountedRho Require Import ContributionCursor.
From CostAccountedRho Require Import NativeAttemptReplay.
From CostAccountedRho Require Import NativeIndexBounds.
From CostAccountedRho Require Import NativeOperationJournal.
From CostAccountedRho Require Import NativeReplayDirective.
From CostAccountedRho Require Import NativeTraceOwnership.
From CostAccountedRho Require Import NativeCheckpointBacking.
From CostAccountedRho Require Import NativeSourceEncoding.
From CostAccountedRho Require Import NativeLockPreparation.
From CostAccountedRho Require Import CheckpointLocalHandoff.
From CostAccountedRho Require Import NativeBorrowedHistory.
From CostAccountedRho Require Import NativeReplayAccounting.
From CostAccountedRho Require Import NativeReplayAuthentication.
Print Assumptions NativeReplayAuthentication.authenticated_comm_exact.
Print Assumptions NativeReplayAuthentication.authenticated_comm_preserves_every_field.
Print Assumptions NativeReplayAuthentication.authenticated_footprint_exact.
Print Assumptions NativeReplayAuthentication.authenticated_footprint_preserves_actual_conflicts.
Print Assumptions NativeReplayAuthentication.omitted_actual_channel_rejected.
Print Assumptions NativeReplayAuthentication.extra_declared_channel_rejected.
Print Assumptions NativeReplayAuthentication.source_rejection_preserves_state.
Print Assumptions NativeReplayAuthentication.observation_rejection_preserves_state.
Print Assumptions NativeReplayAuthentication.selected_candidate_authenticates_source.
Print Assumptions NativeReplayAuthentication.selected_candidate_is_actual.
Print Assumptions NativeReplayAuthentication.telemetry_cannot_change_eligibility.
Print Assumptions NativeReplayAuthentication.selection_preserves_order.
Print Assumptions NativeReplayAuthentication.missing_candidate_is_not_authority.
Print Assumptions NativeReplayAccounting.introduction_requires_footprint.
Print Assumptions NativeReplayAccounting.usage_append.
Print Assumptions NativeReplayAccounting.independent_publications_commute.
Print Assumptions NativeReplayAccounting.publication_permutation_preserves_usage.
Print Assumptions NativeReplayAccounting.unique_subset_usage_bound.
Print Assumptions NativeReplayAccounting.publication_machine_bound.
Print Assumptions NativeReplayAccounting.suffix_restore_exact.
Print Assumptions NativeReplayAccounting.suffix_restore_preserves_bound.
Print Assumptions NativeReplayAccounting.zero_charge_publication.
Print Assumptions NativeReplayAccounting.complete_ownership_exact.
Print Assumptions NativeReplayAccounting.observation_requires_authentication.
Print Assumptions NativeReplayAccounting.observation_preserves_stage_prefix.
Print Assumptions NativeReplayAccounting.complete_stage_coverage.
Print Assumptions NativeReplayAccounting.terminal_stage_cannot_repeat.
Print Assumptions NativeReplayAccounting.comm_cannot_precede_introduction.
Print Assumptions NativeReplayAccounting.accepted_introduction_denied_comm_usage.
Print Assumptions NativeReplayAccounting.successful_publication_preserves_closure.
Print Assumptions NativeReplayAccounting.failed_publication_closes_session.
Print Assumptions NativeReplayAccounting.publication_history_cannot_reopen.
Print Assumptions NativeReplayAccounting.publication_history_exact.
Print Assumptions NativeReplayAccounting.publication_history_any_failure_closes.
Print Assumptions NativeReplayAccounting.independent_publication_completion_commutes.
Print Assumptions NativeReplayAccounting.rejection_bridge_round_trip.
Print Assumptions NativeReplayAccounting.rejection_transport_preserves_class.
Print Assumptions NativeReplayAccounting.host_rejection_never_becomes_economic.
Print Assumptions NativeReplayAccounting.opaque_rejection_has_no_resource_authority.
Print Assumptions NativeReplayAuthentication.authenticated_consume_input_exact.
Print Assumptions NativeReplayAuthentication.authenticated_consume_input_preserves_peeks.
Print Assumptions NativeReplayAuthentication.changed_peeks_rejected_before_publication.
Print Assumptions NativeReplayAuthentication.stored_consume_has_exact_recorded_input.
Print Assumptions NativeReplayAuthentication.consume_source_alone_does_not_bind_peeks.
Print Assumptions NativeReplayAuthentication.authenticated_producer_result_exact.
Print Assumptions NativeReplayAccounting.private_initialization_complete.
Print Assumptions NativeReplayAccounting.private_initialization_preserves_request_count.
Print Assumptions NativeReplayAccounting.private_initialization_failure_prevents_publication.
Print Assumptions NativeReplayAccounting.private_initialization_append.
Print Assumptions NativeReplayAccounting.completion_evidence_requires_complete.
Print Assumptions NativeReplayAccounting.completion_evidence_exact.
Print Assumptions NativeReplayAccounting.completion_evidence_membership.
Print Assumptions NativeReplayAccounting.accepted_rows_append.
Print Assumptions NativeReplayAccounting.accepted_rows_capacity.
Print Assumptions NativeReplayAccounting.accepted_rows_preserve_permutation.
Print Assumptions NativeReplayAccounting.authority_projection_append.
Print Assumptions NativeReplayAccounting.authority_publication_moves_reservation.
Print Assumptions NativeReplayAccounting.authority_cancellation_preserves_other_reservations.
Print Assumptions NativeReplayAccounting.authority_independent_publications_commute.
Print Assumptions NativeReplayAccounting.authority_publication_permutation.
Print Assumptions NativeReplayAccounting.authority_unique_prefix_is_bounded.
Print Assumptions NativeReplayAccounting.authority_restore_removes_exact_suffix.
Print Assumptions NativeReplayAccounting.authority_complete_permutation_is_exact.
Print Assumptions NativeReplayAccounting.authority_missing_nonzero_publication_is_detectable.
Print Assumptions NativeReplayAccounting.authority_pending_omission_can_overdraw.
Print Assumptions NativeReplayAuthentication.authenticated_producer_result_preserves_output.
Print Assumptions NativeReplayAuthentication.logical_source_does_not_authenticate_output.
Print Assumptions NativeBorrowedHistory.leaf_tags_are_not_lookup_prefixes.
Print Assumptions NativeBorrowedHistory.checked_span_bounds.
Print Assumptions NativeBorrowedHistory.checked_span_machine_bound.
Print Assumptions NativeBorrowedHistory.child_step_strict.
Print Assumptions NativeBorrowedHistory.node_visits_key_bound.
Print Assumptions NativeBorrowedHistory.hashed_projection_visits.
Print Assumptions NativeBorrowedHistory.row_count_bound.
Print Assumptions NativeBorrowedHistory.row_spans_disjoint.
Print Assumptions NativeBorrowedHistory.row_header_strict_progress.
Print Assumptions NativeBorrowedHistory.consumer_requires_every_check.
Print Assumptions NativeBorrowedHistory.rejected_reservation_has_no_consumer.
Print Assumptions NativeBorrowedHistory.leaf_hash_excludes_outer_trailer.
Print Assumptions NativeBorrowedHistory.inner_trailer_remains_hashed.
Print Assumptions NativeBorrowedHistory.present_raw_never_falls_back.
Print Assumptions NativeBorrowedHistory.maximum_radix_frame.
Print Assumptions NativeBorrowedHistory.visitor_requires_credit_and_depth.
Print Assumptions NativeBorrowedHistory.nested_visitor_strict_progress.
Print Assumptions NativeBorrowedHistory.decoded_rows_complete.
Print Assumptions NativeBorrowedHistory.malformed_row_rejects_complete_result.
Print Assumptions NativeBorrowedHistory.failed_read_preserves_cached_state.
Print Assumptions NativeCheckpointBacking.persistent_route_nodes_fit.
Print Assumptions NativeCheckpointBacking.persistent_promotions_and_path_fit.
Print Assumptions NativeCheckpointBacking.persistent_node_allocations_fit.
Print Assumptions NativeCheckpointBacking.collision_clone_and_growth_fit.
Print Assumptions NativeCheckpointBacking.prepared_cache_reservations_fit.
Print Assumptions NativeCheckpointBacking.cache_copy_allocation_fits.
Print Assumptions NativeCheckpointBacking.checkpoint_node_count.
Print Assumptions NativeCheckpointBacking.checkpoint_layout_padding.
Print Assumptions NativeCheckpointBacking.checkpoint_tree_backing.
Print Assumptions NativeCheckpointBacking.checkpoint_payload_backing.
Print Assumptions NativeCheckpointBacking.checkpoint_clone_drop_work.
Print Assumptions NativeCheckpointBacking.checkpoint_overflow_rejection.
Print Assumptions NativeCheckpointBacking.entry_only_bound_is_insufficient.
Print Assumptions NativeCheckpointBacking.clone_field_bounds_compose.
Print Assumptions NativeCheckpointBacking.clone_requires_complete_reservation.
Print Assumptions NativeCheckpointBacking.preparation_prepays_publication_or_cancellation.
Print Assumptions NativeCheckpointBacking.rejected_clone_preserves_source.
Print Assumptions NativeCheckpointBacking.copied_capacity_never_exceeds_backing.
Print Assumptions NativeCheckpointBacking.restored_growth_requires_reservation.
Print Assumptions NativeCheckpointBacking.copying_unused_capacity_bypasses_growth_payment.
Print Assumptions NativeCheckpointBacking.inspection_preserves_all_noncopy_reservations.
Print Assumptions NativeCheckpointBacking.inspection_fits_every_successful_clone_budget.
Print Assumptions NativeCheckpointBacking.traversal_prefix_total.
Print Assumptions NativeCheckpointBacking.inspection_prefixes_fit.
Print Assumptions NativeCheckpointBacking.inspection_still_requires_worklist_backing.
Print Assumptions NativeSourceEncoding.successful_encoding_preserves_bytes.
Print Assumptions NativeSourceEncoding.successful_encoding_respects_limit.
Print Assumptions NativeSourceEncoding.rejected_chunk_emits_no_result.
Print Assumptions NativeSourceEncoding.equal_encodings_preserve_identity.
Print Assumptions NativeSourceEncoding.growth_reserves_new_allocation_before_copy.
Print Assumptions NativeSourceEncoding.payload_only_budget_omits_framing.
Print Assumptions NativeLockPreparation.lock_indices_exact.
Print Assumptions NativeLockPreparation.lock_indices_no_duplicates.
Print Assumptions NativeLockPreparation.lock_indices_preserve_key_coverage.
Print Assumptions NativeLockPreparation.lock_indices_bounded_by_stripes.
Print Assumptions NativeLockPreparation.lock_indices_ignore_permutation.
Print Assumptions NativeLockPreparation.lock_reservation_exact.
Print Assumptions NativeLockPreparation.lock_reservation_bounded.
Print Assumptions NativeLockPreparation.rejected_lock_preparation_has_no_lock_set.
Print Assumptions NativeLockPreparation.prepared_lock_set_retains_coverage_and_budget.
Print Assumptions NativeLockPreparation.parallel_lock_reservations_share_one_ceiling.
Print Assumptions NativeLockPreparation.read_only_reservation_preserves_execution.
Print Assumptions NativeLockPreparation.read_only_reservation_uses_its_own_ceiling.
Print Assumptions CheckpointLocalHandoff.failed_handoff_preserves_complete_local_state.
Print Assumptions CheckpointLocalHandoff.failed_handoff_preserves_every_local_projection.
Print Assumptions CheckpointLocalHandoff.successful_handoff_returns_original_trace.
Print Assumptions CheckpointLocalHandoff.arbitrary_failed_prefix_preserves_local_state.
Print Assumptions CheckpointLocalHandoff.retry_after_any_failed_prefix_keeps_trace.
Print Assumptions CheckpointLocalHandoff.independent_local_handoffs_commute.
Print Assumptions CheckpointLocalHandoff.early_trace_drain_breaks_retry.
Print Assumptions NativeTraceOwnership.logical_event_eq_dec.
Print Assumptions NativeTraceOwnership.trace_event_parser_exact.
Print Assumptions NativeTraceOwnership.trace_row_parser_exact.
Print Assumptions NativeTraceOwnership.trace_checker_sound_and_complete.
Print Assumptions NativeTraceOwnership.trace_projection_append.
Print Assumptions NativeTraceOwnership.trace_rejection_has_no_committed_introduction.
Print Assumptions NativeTraceOwnership.trace_row_width_bound.
Print Assumptions NativeTraceOwnership.trace_exact_coverage.
Print Assumptions NativeTraceOwnership.trace_rejects_extra_event.
Print Assumptions NativeTraceOwnership.trace_rejects_missing_event.
Print Assumptions NativeTraceOwnership.trace_sources_are_exact.
Print Assumptions NativeTraceOwnership.trace_row_local_offset.
Print Assumptions NativeTraceOwnership.trace_distinct_rows_have_disjoint_offsets.
Print Assumptions NativeTraceOwnership.trace_reservation_is_exclusive.
Print Assumptions NativeTraceOwnership.trace_completed_cannot_reserve.
Print Assumptions NativeTraceOwnership.trace_failure_releases_only_reservation.
Print Assumptions NativeTraceOwnership.trace_independent_occurrences_commute.
From CostAccountedRho Require Import NativeDatumRetirement.
Print Assumptions NativeDatumRetirement.retirement_preserves_earlier_index.
Print Assumptions NativeDatumRetirement.retirement_removes_one_linear_occurrence.
Print Assumptions NativeDatumRetirement.retirement_descending_equals_adjusted_ascending.
Print Assumptions NativeDatumRetirement.retirement_batch_preserves_lower_survivor.
Print Assumptions NativeDatumRetirement.retirement_next_original_index_survives.
Print Assumptions NativeDatumRetirement.retirement_ascending_corrupts_survivor.
Print Assumptions NativeDatumRetirement.retirement_descending_keeps_survivor.
Print Assumptions NativeDatumRetirement.retirement_selection_exact.
Print Assumptions NativeDatumRetirement.retirement_selection_excludes_incoming.
Print Assumptions NativeDatumRetirement.retirement_selection_excludes_persistent.
Print Assumptions NativeDatumRetirement.retirement_selection_capacity.
Print Assumptions NativeDatumRetirement.prepared_result_arrays_fit_reserved_backing.
Print Assumptions NativeDatumRetirement.prepared_result_backing_composes.
Print Assumptions NativeReplayDirective.replay_commit_requires_all_checks.
Print Assumptions NativeReplayDirective.replay_denial_has_exact_stage.
Print Assumptions NativeReplayDirective.replay_denied_intro_needs_no_candidate.
Print Assumptions NativeReplayDirective.replay_missing_candidate_is_not_denial.
Print Assumptions NativeReplayDirective.replay_unexpected_grant_is_not_denial.
Print Assumptions NativeReplayDirective.replay_host_error_is_not_denial.
Print Assumptions NativeReplayDirective.replay_store_requires_no_selected_match.
Print Assumptions NativeReplayDirective.replay_accepted_comm_needs_binding.
Print Assumptions NativeReplayDirective.replay_denial_ignores_accepted_bindings.
Print Assumptions NativeReplayDirective.replay_store_preserves_comm_bindings.
Print Assumptions NativeReplayDirective.replay_denial_preserves_store.
Print Assumptions NativeReplayDirective.replay_mismatch_preserves_store.
Print Assumptions NativeReplayDirective.replay_independent_workers_commute.
Print Assumptions NativeReplayDirective.replay_exact_sources_reflects_all_fields.
Print Assumptions NativeOperationJournal.journal_contains_exact.
Print Assumptions NativeOperationJournal.journal_fresh_interval.
Print Assumptions NativeOperationJournal.journal_retry_interval.
Print Assumptions NativeOperationJournal.journal_fresh_fresh_order.
Print Assumptions NativeOperationJournal.journal_fresh_retry_order.
Print Assumptions NativeOperationJournal.journal_retry_fresh_order.
Print Assumptions NativeOperationJournal.journal_retry_retry_order.
Print Assumptions NativeOperationJournal.journal_empty_retry_interval.
Print Assumptions NativeOperationJournal.journal_equal_retry_cuts.
Print Assumptions NativeOperationJournal.journal_dependency_orders_links.
Print Assumptions NativeOperationJournal.journal_dependency_orders_fresh.
Print Assumptions NativeOperationJournal.journal_retry_reference_exact.
Print Assumptions NativeOperationJournal.journal_retry_reference_exists.
Print Assumptions NativeOperationJournal.journal_unique_exact.
Print Assumptions NativeOperationJournal.journal_exact_ownership_characterization.
Print Assumptions NativeOperationJournal.journal_exact_ownership_covers_every_publication.
Print Assumptions NativeOperationJournal.journal_duplicate_ownership_rejected.
Print Assumptions NativeOperationJournal.journal_omitted_publication_rejected.
Print Assumptions NativeOperationJournal.journal_rejection_has_exact_denied_stage.
Print Assumptions NativeOperationJournal.journal_match_has_both_grants.
Print Assumptions NativeOperationJournal.journal_stored_has_only_introduction.
Print Assumptions NativeOperationJournal.journal_denied_introduction_excludes_comm.
Print Assumptions NativeOperationJournal.journal_declared_predecessor_exact.
Print Assumptions NativeOperationJournal.journal_exact_predecessors_preserve_declared_conflicts.
Print Assumptions NativeOperationJournal.journal_ready_exact.
Print Assumptions NativeOperationJournal.journal_ready_preserves_independent_progress.
Print Assumptions NativeOperationJournal.journal_ready_requires_recheck_after_restore.
Print Assumptions NativeOperationJournal.journal_ready_is_invariant_under_correct_slot_renaming.
Print Assumptions NativeIndexBounds.index_avl_exponential_size.
Print Assumptions NativeIndexBounds.index_avl_height_bound.
Print Assumptions NativeIndexBounds.index_height_budget_monotone.
Print Assumptions NativeIndexBounds.index_height_budget_machine_word.
Print Assumptions NativeIndexBounds.index_avl_configured_height_bound.
Print Assumptions NativeIndexBounds.index_lookup_visits_height.
Print Assumptions NativeIndexBounds.index_prepaid_finish_bound.
Print Assumptions NativeIndexBounds.index_prepaid_finish_survives_growth.
Print Assumptions NativeIndexBounds.index_growth_target_sufficient.
Print Assumptions NativeIndexBounds.index_geometric_storage_bounds.
Print Assumptions NativeIndexBounds.index_geometric_requested_bytes.
Print Assumptions NativeIndexBounds.index_geometric_movement_bytes.
Print Assumptions NativeIndexBounds.index_resize_peak_covered.
Print Assumptions NativeIndexBounds.index_final_clamped_growth_bounds.
Print Assumptions NativeIndexBounds.index_preflight_preserves_effects.
Print Assumptions NativeIndexBounds.index_failed_preflight_marks_failure.
Print Assumptions NativeIndexBounds.index_failed_step_unchanged.
Print Assumptions NativeIndexBounds.index_failed_run_unchanged.
Print Assumptions NativeIndexBounds.index_no_publication_after_failed_preflight.
Print Assumptions NativeIndexBounds.index_successful_preflight_publishes_once.
Print Assumptions NativeAttemptReplay.check_attempt_prefix_exact.
Print Assumptions NativeAttemptReplay.checked_attempt_usage_bounded.
Print Assumptions NativeAttemptReplay.checked_attempt_decision_exact.
Print Assumptions NativeAttemptReplay.checked_denial_is_unaffordable.
Print Assumptions NativeAttemptReplay.checked_zero_cost_cannot_be_denied.
Print Assumptions NativeAttemptReplay.accepted_usage_permutation.
Print Assumptions NativeAttemptReplay.checked_replay_permutation_bounded.
Print Assumptions NativeAttemptReplay.checked_replay_every_prefix_bounded.
Print Assumptions NativeAttemptReplay.checked_measurements_exact.
Print Assumptions NativeAttemptReplay.checked_occurrences_unique.
Print Assumptions NativeAttemptReplay.replay_keeps_occurrence_multiplicity.
Print Assumptions NativeAttemptReplay.forged_affordable_denial_rejected.
Print Assumptions NativeAttemptReplay.oversized_charge_cannot_be_accepted.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   round 3): S5a, evidence limits are recorded outcomes (Plan agent A, F2
   (4)). Play admits the attempts while the record fits the count limit and
   the field-byte limit and names the first refusal; replay accepts the
   record of play and rejects a named attempt that fits; two negative
   controls. *)
Print Assumptions NativeAttemptReplay.event_fits_true.
Print Assumptions NativeAttemptReplay.event_fits_false.
Print Assumptions NativeAttemptReplay.admitted_prefix_within_caps.
Print Assumptions NativeAttemptReplay.named_refusal_is_justified.
Print Assumptions NativeAttemptReplay.limit_check_accepts_every_play.
Print Assumptions NativeAttemptReplay.limit_check_rejects_a_fitting_name.
Print Assumptions NativeAttemptReplay.nc_unchecked_limit_accepts_a_truncation.
Print Assumptions NativeAttemptReplay.nc_check_after_add_exceeds_the_room.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.1 of revision 2
   of the recording-format design, with the decisions G, H1 and L1): journal V4.
   The CommSource bound covers each candidate, play admits the events of its
   picks, replay accepts every record of play and rejects a fitting name, the
   bound changes a run only at the margin, L1 and H1, and eight negative
   controls. *)
Print Assumptions NativeAttemptReplay.vadd_length.
Print Assumptions NativeAttemptReplay.vle_vadd_monotone.
Print Assumptions NativeAttemptReplay.vfits_monotone.
Print Assumptions NativeAttemptReplay.vle_trans.
Print Assumptions NativeAttemptReplay.forall_cons_parts.
Print Assumptions NativeAttemptReplay.vfits_false_exceeds.
Print Assumptions NativeAttemptReplay.vexceeds_from_zero.
Print Assumptions NativeAttemptReplay.varint_len_monotone.
Print Assumptions NativeAttemptReplay.comm_source_bound_ge_candidate.
Print Assumptions NativeAttemptReplay.admit_prefix_picked.
Print Assumptions NativeAttemptReplay.admitted_prefix_within_caps_picked.
Print Assumptions NativeAttemptReplay.limit_check_picked_accepts_every_play.
Print Assumptions NativeAttemptReplay.limit_check_picked_rejects_a_fitting_name.
Print Assumptions NativeAttemptReplay.unpreparable_never_fits.
Print Assumptions NativeAttemptReplay.vadd_vzero.
Print Assumptions NativeAttemptReplay.vadd_assoc.
Print Assumptions NativeAttemptReplay.refusal_takes_over_source.
Print Assumptions NativeAttemptReplay.margin_only_difference.
Print Assumptions NativeAttemptReplay.last_on_none.
Print Assumptions NativeAttemptReplay.last_on_app_unused.
Print Assumptions NativeAttemptReplay.joins_untouched.
Print Assumptions NativeAttemptReplay.deferred_start_cost_equals_play.
Print Assumptions NativeAttemptReplay.nc_canonical_pick_rejects_an_honest_limit.
Print Assumptions NativeAttemptReplay.nc_unrecorded_pick_unverifiable.
(* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; arbitration
   ARB4, Q4; lane K6): the ninth negative control of journal V4, a replay
   that turns a left-out row of a record without a limit into a failure of
   the run. *)
Print Assumptions NativeAttemptReplay.nc_omission_as_failure_accepts_a_left_out_row.
Print Assumptions NativeAttemptReplay.nc_v3_cannot_encode_a_truncated_row.
Print Assumptions NativeAttemptReplay.nc_start_cost_at_meet_differs.
Print Assumptions NativeAttemptReplay.nc_source_counted_twice_rejects_an_honest_limit.
Print Assumptions NativeAttemptReplay.nc_footprint_bound_under_repeats.
Print Assumptions NativeAttemptReplay.consume_progress_has_no_refusals.
Print Assumptions NativeAttemptReplay.consume_truncations_carry_no_refusals.
Print Assumptions NativeAttemptReplay.nc_consume_rejected_refusals_widen_forgery.
Print Assumptions NativeAttemptReplay.unpreparable_after_ticket_publishes.
Print Assumptions NativeAttemptReplay.nc_prepare_error_before_ticket_halts.
Print Assumptions ContributionCursor.funding_cursor_pair_requires_both_checks.
Print Assumptions ContributionCursor.funding_cursor_pair_counts_each_positive_role.
Print Assumptions ContributionCursor.funding_cursor_pair_rejects_reuse_of_any_positive_role.
Print Assumptions ContributionCursor.zero_contribution_has_no_cursor_write.
Print Assumptions ContributionCursor.zero_contribution_accepts_every_valid_revision.
Print Assumptions ContributionCursor.positive_contribution_uses_existing_cursor_check.
Print Assumptions ContributionCursor.positive_contribution_requires_a_transition.
Print Assumptions ContributionCursor.checked_contribution_counts_positive_amounts.
Print Assumptions ContributionCursor.contribution_history_counts_only_positive_settlements.
Print Assumptions ContributionCursor.zero_contribution_cannot_overwrite_a_positive_successor.
Print Assumptions ContributionCursor.zero_contribution_does_not_make_an_old_positive_plan_current.
From CostAccountedRho Require Import FundingPriceConsent FundingConsentHistory.
From CostAccountedRho Require Import PersistentFundingAllowance.
From CostAccountedRho Require Import ConsentedFundingAllowance.
From CostAccountedRho Require Import AuthorityResourceValuation.
From CostAccountedRho Require Import PrepaidResourceDischarge.
From CostAccountedRho Require Import PrepaidReceiptStorage.
Print Assumptions PrepaidReceiptStorage.backing_overlap_symmetric.
Print Assumptions PrepaidReceiptStorage.backing_overlap_bounded.
Print Assumptions PrepaidReceiptStorage.backing_overlap_split.
Print Assumptions PrepaidReceiptStorage.backing_partition_telescopes.
Print Assumptions PrepaidReceiptStorage.backing_partition_preserves_source.
Print Assumptions PrepaidReceiptStorage.backing_partition_preserves_cell.
Print Assumptions PrepaidReceiptStorage.backing_partition_keeps_quantity.
Print Assumptions PrepaidReceiptStorage.backing_zero_value_keeps_quantity.
Print Assumptions PrepaidReceiptStorage.backing_stream_step_matches_overlap.
Print Assumptions PrepaidReceiptStorage.physical_receipt_binding_is_exact.
Print Assumptions PrepaidReceiptStorage.physical_receipt_binding_rejects_mixed_roots.
Print Assumptions PrepaidReceiptStorage.physical_receipt_binding_rejects_incomplete_occurrences.
Print Assumptions PrepaidReceiptStorage.physical_receipt_binding_checks_every_cell.
Print Assumptions PrepaidReceiptStorage.physical_receipt_binding_rejects_truncated_record.
Print Assumptions PrepaidReceiptStorage.physical_receipt_binding_accepts_arbitrary_finite_occurrences.
Print Assumptions PrepaidReceiptStorage.accepted_cell_backing_is_exact.
Print Assumptions PrepaidReceiptStorage.canonical_cell_contributions_are_positive.
Print Assumptions PrepaidReceiptStorage.canonical_cell_contributions_have_distinct_keys.
Print Assumptions PrepaidReceiptStorage.cell_backing_rejects_inconsistent_funding.
Print Assumptions PrepaidReceiptStorage.cell_backing_rejects_native_overflow.
Print Assumptions PrepaidReceiptStorage.accepted_cell_funding_is_not_wallet_count_pricing.
Print Assumptions PrepaidReceiptStorage.receipt_value_survives_consumption_partition.
Print Assumptions PrepaidReceiptStorage.captured_receipt_lookup_binds_the_selected_root.
Print Assumptions PrepaidReceiptStorage.registered_receipt_capture_requires_root_evidence.
Print Assumptions PrepaidReceiptStorage.unregistered_root_cannot_produce_even_an_empty_snapshot.
Print Assumptions PrepaidReceiptStorage.registered_capture_retains_exact_rooted_values.
Print Assumptions PrepaidReceiptStorage.unchecked_total_history_can_fabricate_absence.
Print Assumptions PrepaidReceiptStorage.unrequested_receipt_is_not_a_captured_absence.
Print Assumptions PrepaidReceiptStorage.requested_absence_remains_explicit.
Print Assumptions PrepaidReceiptStorage.captured_receipt_cannot_be_read_as_another_root.
Print Assumptions PrepaidReceiptStorage.independent_snapshot_reads_preserve_original_roots.
Print Assumptions PrepaidReceiptStorage.same_root_history_extension_preserves_captured_values.
Print Assumptions PrepaidReceiptStorage.removed_receipt_has_exact_position.
Print Assumptions PrepaidReceiptStorage.receipt_removal_preserves_all_other_occurrences.
Print Assumptions PrepaidReceiptStorage.receipt_removal_decreases_multiplicity_once.
Print Assumptions PrepaidReceiptStorage.out_of_range_receipt_selection_fails.
Print Assumptions PrepaidReceiptStorage.receipt_removal_preserves_physical_count_binding.
Print Assumptions PrepaidReceiptStorage.arbitrary_receipt_consumption_preserves_provenance.
Print Assumptions PrepaidReceiptStorage.snapshot_positions_cannot_be_persistent_receipt_keys.
Print Assumptions PrepaidReceiptStorage.stack_capture_eq.
Print Assumptions PrepaidReceiptStorage.stack_capture_acceptance_binds_complete_live_record.
Print Assumptions PrepaidReceiptStorage.stack_capture_acceptance_preserves_source_and_persistence.
Print Assumptions PrepaidReceiptStorage.altered_stack_capture_is_rejected.
Print Assumptions PrepaidReceiptStorage.accepted_distinct_captures_cannot_alias_one_position.
Print Assumptions PrepaidReceiptStorage.complete_stack_preflight_checks_every_selected_capture.
Print Assumptions PrepaidReceiptStorage.cell_prefix_consumption_keeps_exact_order.
Print Assumptions PrepaidReceiptStorage.invalid_cell_prefix_cannot_change_provenance.
Print Assumptions PrepaidReceiptStorage.cell_prefix_preserves_every_surviving_record.
Print Assumptions PrepaidReceiptStorage.cell_prefix_matches_physical_tail_length.
Print Assumptions PrepaidReceiptStorage.consecutive_cell_consumption_preserves_original_provenance.
Print Assumptions PrepaidReceiptStorage.receipt_write_reads_exact_replacement.
Print Assumptions PrepaidReceiptStorage.receipt_write_preserves_other_keys.
Print Assumptions PrepaidReceiptStorage.receipt_acceptance_requires_exact_prior_value.
Print Assumptions PrepaidReceiptStorage.stale_receipt_replacement_is_rejected.
Print Assumptions PrepaidReceiptStorage.changed_receipt_cannot_repeat_the_old_transition.
Print Assumptions PrepaidReceiptStorage.disjoint_receipt_writes_commute.
Print Assumptions PrepaidReceiptStorage.disjoint_receipt_write_preserves_comparison.
Print Assumptions PrepaidReceiptStorage.receipt_preflight_ignores_unmentioned_write.
Print Assumptions PrepaidReceiptStorage.distinct_receipt_preflight_matches_sequential_acceptance.
Print Assumptions PrepaidReceiptStorage.receipt_batch_composes.
Print Assumptions PrepaidReceiptStorage.receipt_batch_preserves_unmentioned_keys.
Print Assumptions PrepaidReceiptStorage.failed_receipt_batch_publishes_no_prefix.
Print Assumptions PrepaidReceiptStorage.receipt_publication_preserves_unmentioned_keys.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_is_exact.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_rejects_duplicate_sources.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_checks_each_physical_birth.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_excludes_consumed_and_fee_columns.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_preserves_every_quantity.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_rejects_missing_or_extra_cells.
Print Assumptions PrepaidReceiptStorage.retained_birth_funding_rejects_out_of_range_column.
Print Assumptions PrepaidReceiptStorage.retained_birth_claims_preserve_permutations.
Print Assumptions PrepaidReceiptStorage.retained_birth_order_preserves_every_quantity.
From CostAccountedRho Require Import CountedFundingProjection.
Print Assumptions PrepaidResourceDischarge.counted_quantity_matches_expansion.
Print Assumptions PrepaidResourceDischarge.counted_equality_is_expanded_permutation.
Print Assumptions PrepaidResourceDischarge.counted_discharge_matches_expansion.
Print Assumptions PrepaidResourceDischarge.counted_exhaustion_matches_expansion.
Print Assumptions PrepaidResourceDischarge.counted_value_matches_expansion.
Print Assumptions PrepaidResourceDischarge.counted_split_preserves_quantity.
Print Assumptions PrepaidResourceDischarge.counted_split_preserves_value.
Print Assumptions PrepaidResourceDischarge.derived_discharge_preserves_supply_and_demand.
Print Assumptions PrepaidResourceDischarge.derived_discharge_exhausts_compatible_supply.
Print Assumptions PrepaidResourceDischarge.exhausted_discharge_has_unique_quantities.
Print Assumptions PrepaidResourceDischarge.derived_discharge_stays_within_input_bound.
Print Assumptions PrepaidResourceDischarge.derived_discharge_respects_complete_key_counts.
Print Assumptions PrepaidResourceDischarge.retained_acquisition_is_additional_backing.
Print Assumptions PrepaidResourceDischarge.retained_acquisition_preserves_consumption_partitions.
Print Assumptions PrepaidResourceDischarge.retained_credit_requires_its_own_backing.
Print Assumptions PrepaidResourceDischarge.retained_acquisition_split_is_additive.
Print Assumptions PrepaidResourceDischarge.no_retained_acquisition_preserves_existing_charge.
Print Assumptions PrepaidResourceDischarge.prepaid_consumption_is_not_new_backing.
Print Assumptions PrepaidResourceDischarge.zero_price_retains_only_flat_fee.
Print Assumptions CountedFundingProjection.split_counted_payment_preserves_every_wallet.
Print Assumptions CountedFundingProjection.split_counted_payment_is_exact.
Print Assumptions CountedFundingProjection.join_counted_payments_is_exact.
Print Assumptions CountedFundingProjection.counted_split_keeps_capacity_bounds.
Print Assumptions CountedFundingProjection.counted_split_keeps_wallet_projection.
Print Assumptions CountedFundingProjection.counted_run_step_preserves_expanded_order.
Print Assumptions CountedFundingProjection.counted_run_step_exhausts_an_input.
Print Assumptions CountedFundingProjection.counted_run_different_heads_decide_order.
From CostAccountedRho Require Import AuthorityPresentation.
From CostAccountedRho Require Import OrderedStackMaterialization.
From CostAccountedRho Require Import LocatedStackConsumption.
From CostAccountedRho Require Import PersistentActivation.
From CostAccountedRho Require Import GradedStackWitness.
From CostAccountedRho Require Import SignedPhloControls.
From CostAccountedRho Require Import AdoptedPhloContext.
Print Assumptions AdoptedPhloContext.captured_chain_context_exact.
Print Assumptions AdoptedPhloContext.altered_captured_chain_context_rejected.
Print Assumptions AdoptedPhloContext.adopted_chain_offer_respects_minimum_and_owners.
Print Assumptions AdoptedPhloContext.common_family_context_checks_every_case.
Print Assumptions AdoptedPhloContext.genesis_bound_context_exact.
Print Assumptions AdoptedPhloContext.genesis_bound_offer_respects_authoritative_minimum.
Print Assumptions AdoptedPhloContext.mixed_genesis_minimum_rejected.
From CostAccountedRho Require Import EconomicFailureSummary.
Print Assumptions EconomicFailureSummary.economic_join_associative.
Print Assumptions EconomicFailureSummary.economic_join_commutative.
Print Assumptions EconomicFailureSummary.economic_join_idempotent.
Print Assumptions EconomicFailureSummary.economic_join_refines_bitwise_or.
Print Assumptions EconomicFailureSummary.economic_summary_fits_atomic_u8.
Print Assumptions EconomicFailureSummary.economic_summary_append.
Print Assumptions EconomicFailureSummary.economic_summary_permutation_invariant.
Print Assumptions EconomicFailureSummary.economic_summary_nested_join_invariant.
Print Assumptions EconomicFailureSummary.economic_completed_atomic_update_history_exact.
Print Assumptions EconomicFailureSummary.economic_summary_billability_exact.
Print Assumptions EconomicFailureSummary.economic_summary_refines_retained_charge.
Print Assumptions EconomicFailureSummary.economic_nonuser_veto_survives_all_siblings.
Print Assumptions EconomicFailureSummary.empty_error_aggregate_is_nonbillable.
Print Assumptions EconomicFailureSummary.legacy_user_priority_loses_nonbillable_sibling.
Print Assumptions EconomicFailureSummary.fresh_session_starts_empty_without_resetting_others.
Print Assumptions EconomicFailureSummary.late_old_session_report_cannot_change_new_session.
Print Assumptions EconomicFailureSummary.session_report_keeps_own_prior_failures.
Print Assumptions EconomicFailureSummary.live_session_cannot_be_reset_by_creation.
Print Assumptions EconomicFailureSummary.classifier_incomplete_summary_is_nonbillable.
From CostAccountedRho Require Import ObservedPhloFamilyMatch.
Print Assumptions ObservedPhloFamilyMatch.metered_family_rejects_incomplete_observations.
Print Assumptions ObservedPhloFamilyMatch.metered_family_rejects_different_usage.
Print Assumptions ObservedPhloFamilyMatch.metered_family_exact_composition.
Print Assumptions ObservedPhloFamilyMatch.metered_family_preserves_root_context_resources_and_settlement.
Print Assumptions ObservedPhloFamilyMatch.incomplete_observed_family_scan_is_rejected.
Print Assumptions ObservedPhloFamilyMatch.late_conflicting_observed_alias_is_rejected.
Print Assumptions ObservedPhloFamilyMatch.duplicate_equivalent_alias_keeps_selected_capture.
Print Assumptions ObservedPhloFamilyMatch.observed_report_reordering_preserves_family_match.
Print Assumptions ObservedPhloFamilyMatch.selected_observed_position_has_one_complete_settlement.
Print Assumptions ObservedPhloFamilyMatch.equivalent_observed_aliases_are_accepted.
Print Assumptions ObservedPhloFamilyMatch.conflicting_observed_aliases_are_rejected.
Print Assumptions ObservedPhloFamilyMatch.observed_alias_order_preserves_complete_capture.
Print Assumptions ObservedPhloFamilyMatch.matched_observation_binds_context_case_and_settlement.
Print Assumptions ObservedPhloFamilyMatch.matching_case_with_nonuser_failure_retains_no_charge.
Print Assumptions ObservedPhloFamilyMatch.matched_family_keeps_original_source_permissions.
Print Assumptions ObservedPhloFamilyMatch.execution_case_match_exact.
Print Assumptions ObservedPhloFamilyMatch.outcome_failure_order_does_not_change_observation.
Print Assumptions ObservedPhloFamilyMatch.duplicate_failure_report_does_not_change_observation.
Print Assumptions ObservedPhloFamilyMatch.matching_resources_preserve_exact_multiplicity.
Print Assumptions ObservedPhloFamilyMatch.observed_matching_position_exact.
Print Assumptions ObservedPhloFamilyMatch.observed_context_match_exact.
Print Assumptions ObservedPhloFamilyMatch.scalar_charge_does_not_identify_execution.
Print Assumptions ObservedPhloFamilyMatch.retained_execution_case_match_exact.
Print Assumptions ObservedPhloFamilyMatch.retained_matching_preserves_every_output_quantity.
Print Assumptions ObservedPhloFamilyMatch.empty_retained_output_preserves_existing_match.
Print Assumptions ObservedPhloFamilyMatch.consumption_match_cannot_hide_an_extra_retained_output.
Print Assumptions ObservedPhloFamilyMatch.failed_execution_cannot_retain_new_acquisition.
Print Assumptions ObservedPhloFamilyMatch.retained_obligation_purposes_are_distinct.
Print Assumptions ObservedPhloFamilyMatch.retained_projection_keeps_complete_key_count.
Print Assumptions ObservedPhloFamilyMatch.retained_projection_sums_to_separate_backing.
Print Assumptions ObservedPhloFamilyMatch.retained_selected_position_has_matching_output.
Print Assumptions ObservedPhloFamilyMatch.rooted_retained_match_rejects_cross_root.
Print Assumptions ObservedPhloFamilyMatch.rooted_retained_match_preserves_context_resources_and_settlement.
Print Assumptions ObservedPhloFamilyMatch.rooted_retained_match_preserves_existing_selection.
Print Assumptions ObservedPhloFamilyMatch.quantity_capture_preserves_column_count.
Print Assumptions ObservedPhloFamilyMatch.quantity_capture_binds_every_field.
Print Assumptions ObservedPhloFamilyMatch.quantity_capture_binds_each_source.
Print Assumptions ObservedPhloFamilyMatch.quantity_capture_preserves_source_totals.
Print Assumptions ObservedPhloFamilyMatch.quantity_capture_preserves_wallet_debits.
Print Assumptions ObservedPhloFamilyMatch.quantity_capture_preserves_all_columns.
Print Assumptions ObservedPhloFamilyMatch.zero_price_cannot_identify_retained_quantity.
From CostAccountedRho Require Import PairedByteReceipts.
Print Assumptions PairedByteReceipts.reconstructed_native_observation_retains_actual_fields.
Print Assumptions PairedByteReceipts.native_and_legacy_construction_preserve_same_measurement.
Print Assumptions PairedByteReceipts.native_and_legacy_construction_preserve_all_native_quantities.
Print Assumptions PairedByteReceipts.raw_receipt_preserves_existing_quantitative_debit.
Print Assumptions PairedByteReceipts.accepted_paired_bytes_refine_existing_meter.
Print Assumptions PairedByteReceipts.rejected_paired_bytes_change_neither_log_nor_meter.
Print Assumptions PairedByteReceipts.repeated_paired_bytes_change_neither_log_nor_meter.
Print Assumptions PairedByteReceipts.incompatible_raw_identity_is_rejected.
Print Assumptions PairedByteReceipts.compatible_deduplicated_retry_adds_nothing.
Print Assumptions PairedByteReceipts.nonpersistent_occurrence_is_not_deduplicated.
Print Assumptions PairedByteReceipts.accepted_raw_event_preserves_completeness.
Print Assumptions PairedByteReceipts.legacy_only_row_cannot_claim_complete_receipts.
Print Assumptions PairedByteReceipts.paired_snapshot_preserves_occurrence_alignment.
Print Assumptions PairedByteReceipts.accepted_pair_logs_advance_together.
Print Assumptions PairedByteReceipts.two_accepted_orders_preserve_meter_and_receipt_multiset.
Print Assumptions PairedByteReceipts.reset_clears_raw_weighted_and_identity_history.
Print Assumptions PairedByteReceipts.zero_tariff_does_not_erase_raw_occurrence.
Print Assumptions PairedByteReceipts.positive_v1_receipt_cannot_have_zero_weight.
Print Assumptions PairedByteReceipts.raw_only_acceptance_retains_receipt_without_legacy_charge.
Print Assumptions PairedByteReceipts.raw_only_retry_is_atomic.
Print Assumptions PairedByteReceipts.v1_zero_weight_iff_all_raw_dimensions_zero.
Print Assumptions PairedByteReceipts.compatible_identity_has_exact_raw_receipt.
Print Assumptions PairedByteReceipts.raw_only_and_charged_concurrent_orders_agree.
Print Assumptions PairedByteReceipts.receipt_snapshot_completeness_requires_all_three_conditions.
Print Assumptions PairedByteReceipts.partial_clear_preserves_identity_metadata_but_invalidates_snapshot.
Print Assumptions PairedByteReceipts.empty_partial_clear_preserves_initial_completeness.
Print Assumptions PairedByteReceipts.missing_measurement_context_cannot_certify_snapshot.
Print Assumptions PairedByteReceipts.unmeasured_direct_comm_invalidates_snapshot_without_a_row.
Print Assumptions PairedByteReceipts.appended_receipt_cannot_restore_lost_history.
Print Assumptions PairedByteReceipts.unmeasured_row_prevents_complete_snapshot.
Print Assumptions PairedByteReceipts.full_reset_restores_history_not_measurement_context.
Print Assumptions PairedByteReceipts.append_preserves_captured_rows_as_immutable_suffix.
Print Assumptions PairedByteReceipts.prior_owned_receipt_survives_live_partial_clear.
Print Assumptions PairedByteReceipts.counted_receipts_preserve_all_rows.
Print Assumptions PairedByteReceipts.counted_receipts_require_complete_snapshot.
Print Assumptions PairedByteReceipts.counted_receipts_require_every_raw_occurrence.
Print Assumptions PairedByteReceipts.counted_receipts_bound_every_dimension.
Print Assumptions PairedByteReceipts.raw_receipt_totals_append.
Print Assumptions PairedByteReceipts.raw_receipt_totals_permutation.
Print Assumptions PairedByteReceipts.raw_receipt_totals_keep_repeated_occurrences.
Print Assumptions PairedByteReceipts.counted_receipts_accept_complete_bounded_snapshot.
Print Assumptions PairedByteReceipts.bounded_raw_total_bounds_every_prefix.
Print Assumptions PairedByteReceipts.native_projection_keeps_source_and_exact_positive_quantity.
Print Assumptions PairedByteReceipts.native_projection_contains_every_positive_dimension.
Print Assumptions PairedByteReceipts.native_projection_preserves_append.
Print Assumptions PairedByteReceipts.native_projection_preserves_repeated_occurrences.
Print Assumptions PairedByteReceipts.positive_native_occurrence_has_positive_total.
Print Assumptions PairedByteReceipts.native_dimension_totals_ignore_order.
Print Assumptions PairedByteReceipts.native_quantities_ignore_legacy_projection.
Print Assumptions PairedByteReceipts.native_regions_preserve_exact_evidence.
Print Assumptions PairedByteReceipts.native_regions_keep_source_dimension_and_quantity.
Print Assumptions PairedByteReceipts.native_regions_include_every_positive_dimension.
Print Assumptions PairedByteReceipts.native_regions_preserve_multiplicity.
Print Assumptions PairedByteReceipts.native_region_projection_preserves_append.
Print Assumptions PairedByteReceipts.native_region_projection_preserves_repeated_occurrences.
Print Assumptions PairedByteReceipts.native_region_projection_preserves_permutation.
Print Assumptions PairedByteReceipts.native_live_reservation_exact.
Print Assumptions PairedByteReceipts.native_live_reservation_complete.
Print Assumptions PairedByteReceipts.native_live_reservation_rejects_excess.
Print Assumptions PairedByteReceipts.native_live_reservation_zero_is_valid_at_ceiling.
Print Assumptions PairedByteReceipts.native_live_reservations_compose.
Print Assumptions PairedByteReceipts.native_live_reservations_commute_when_jointly_funded.
Print Assumptions PairedByteReceipts.native_live_reservation_bounded_machine_refinement.
Print Assumptions PairedByteReceipts.native_dimension_region_usage_exact.
Print Assumptions PairedByteReceipts.native_dimension_region_usage_preserves_duplicates.
Print Assumptions PairedByteReceipts.native_append_preserves_exact_receipt_and_usage.
Print Assumptions PairedByteReceipts.native_accept_preserves_exact_ledger.
Print Assumptions PairedByteReceipts.native_accept_preserves_ceiling.
Print Assumptions PairedByteReceipts.native_compatible_retry_preserves_the_entire_state.
Print Assumptions PairedByteReceipts.native_incompatible_retry_rejects.
Print Assumptions PairedByteReceipts.native_repeated_nonpersistent_occurrences_remain_distinct.
From CostAccountedRho Require Import SignedPhloFunding.
From CostAccountedRho Require Import SignedPhloWire.
From CostAccountedRho Require Import SignedPhloSchedule.
Print Assumptions SignedPhloSchedule.native_rule_match_preserves_interpretation.
Print Assumptions SignedPhloSchedule.accepted_native_schedule_keeps_every_field.
Print Assumptions SignedPhloSchedule.accepted_native_schedule_has_supported_rules.
Print Assumptions SignedPhloSchedule.accepted_native_schedule_keeps_compatibility.
Print Assumptions SignedPhloSchedule.unsupported_native_rule_cannot_be_activated.
Print Assumptions SignedPhloSchedule.phlo_class_record_eq_dec.
Print Assumptions SignedPhloSchedule.phlo_schedule_record_eq_dec.
Print Assumptions SignedPhloSchedule.compatible_acquisition_keeps_original.
Print Assumptions SignedPhloSchedule.compatible_acquisition_iff_complete_policy.
Print Assumptions SignedPhloSchedule.compatible_acquisition_does_not_reprice.
Print Assumptions SignedPhloSchedule.acquisition_compatibility_is_independent_of_purchase_price.
Print Assumptions SignedPhloSchedule.incompatible_acquisition_cannot_supply_a_checked_record.
From CostAccountedRho Require Import SignedPhloControlsWire.
Print Assumptions SignedPhloControlsWire.phlo_valid_map_injective.
Print Assumptions SignedPhloControlsWire.phlo_record_list_encoding_preserves_all_entries.
Print Assumptions SignedPhloControlsWire.phlo_controls_wire_binds_every_term.
Print Assumptions SignedPhloControlsWire.phlo_controls_format_domain_is_bound.
From CostAccountedRho Require Import SignedPhloResource.
From CostAccountedRho Require Import SignedPhloSource.
From CostAccountedRho Require Import SignedPhloIntentWire.
Print Assumptions SignedPhloIntentWire.envelope_format_dispatch_exact.
Print Assumptions SignedPhloIntentWire.stored_envelope_requires_schema_format_identity_and_decode.
Print Assumptions SignedPhloIntentWire.stored_envelope_roundtrip_retains_complete_authorization.
Print Assumptions SignedPhloIntentWire.stored_envelope_rejects_other_schema.
Print Assumptions SignedPhloIntentWire.stored_envelope_rejects_failed_decode.
Print Assumptions SignedPhloIntentWire.stored_lookup_key_limit_exact.
Print Assumptions SignedPhloIntentWire.legacy_lookup_payload_bound.
Print Assumptions SignedPhloIntentWire.pending_retains_complete_envelope.
Print Assumptions SignedPhloIntentWire.pending_restore_preserves_authorization.
Print Assumptions SignedPhloIntentWire.pending_body_adapter_preserves_envelope.
Print Assumptions SignedPhloIntentWire.pending_body_adapter_rejects_funded.
Print Assumptions SignedPhloIntentWire.pending_body_adapter_preserves_legacy_primary.
Print Assumptions SignedPhloIntentWire.pending_body_adapter_preserves_legacy_order.
Print Assumptions SignedPhloIntentWire.legacy_metadata_projection_is_exact.
Print Assumptions SignedPhloIntentWire.historical_single_signer_ignores_threshold.
Print Assumptions SignedPhloIntentWire.historical_positive_compound_threshold.
Print Assumptions SignedPhloIntentWire.processed_receipt_updates_preserve_complete_authorization.
Print Assumptions SignedPhloIntentWire.independent_processed_updates_commute.
Print Assumptions SignedPhloIntentWire.processed_restore_preserves_envelope_and_receipt.
Print Assumptions SignedPhloIntentWire.processed_decode_failure_cannot_retain_a_receipt.
Print Assumptions SignedPhloIntentWire.processed_sequence_preserves_each_checked_record.
Print Assumptions SignedPhloIntentWire.processed_sequence_preserves_cardinality.
Print Assumptions SignedPhloIntentWire.processed_sequence_rejects_any_failed_record.
Print Assumptions SignedPhloIntentWire.processed_sequence_roundtrip.
Print Assumptions SignedPhloIntentWire.funded_route_is_separate.
Print Assumptions SignedPhloIntentWire.routed_write_preserves_other_namespaces.
Print Assumptions SignedPhloIntentWire.routed_write_preserves_other_keys.
Print Assumptions SignedPhloIntentWire.duplicate_envelope_locations_reject.
Print Assumptions SignedPhloIntentWire.unique_envelope_location_preserved.
Print Assumptions SignedPhloIntentWire.routed_delete_removes_target.
Print Assumptions SignedPhloIntentWire.routed_delete_preserves_other_namespaces.
Print Assumptions SignedPhloIntentWire.routed_delete_preserves_other_keys.
Print Assumptions SignedPhloIntentWire.routed_delete_is_idempotent.
Print Assumptions SignedPhloIntentWire.routed_deletions_commute.
Print Assumptions SignedPhloIntentWire.rejected_batch_preparation_preserves_store.
Print Assumptions SignedPhloIntentWire.failed_batch_transaction_preserves_store.
Print Assumptions SignedPhloIntentWire.committed_batch_publishes_all_rows.
Print Assumptions SignedPhloIntentWire.staged_batch_preserves_untouched_rows.
Print Assumptions SignedPhloIntentWire.staged_batch_append.
Print Assumptions SignedPhloIntentWire.staged_duplicate_rows_use_last_value.
Print Assumptions SignedPhloIntentWire.atomic_batch_has_no_partial_publication.
Print Assumptions SignedPhloIntentWire.historical_storage_rejects_funded_envelopes.
Print Assumptions SignedPhloIntentWire.bounded_storage_uses_configured_check.
Print Assumptions SignedPhloIntentWire.prepared_block_retains_all_envelopes.
Print Assumptions SignedPhloIntentWire.prepared_block_checks_every_envelope.
Print Assumptions SignedPhloIntentWire.failed_envelope_prevents_block_preparation.
Print Assumptions SignedPhloIntentWire.runtime_identity_preserves_envelope_commitment.
Print Assumptions SignedPhloIntentWire.runtime_identity_preserves_envelope_authorization.
Print Assumptions SignedPhloIntentWire.different_commitments_have_different_runtime_identities.
Print Assumptions SignedPhloIntentWire.unchanged_authorization_keeps_runtime_authority.
Print Assumptions SignedPhloIntentWire.bound_runtime_seed_binds_identity.
Print Assumptions SignedPhloIntentWire.bound_runtime_seed_length.
Print Assumptions SignedPhloIntentWire.legacy_order_projection_cannot_invent_signers.
Print Assumptions SignedPhloIntentWire.legacy_order_projection_preserves_length.
Print Assumptions SignedPhloIntentWire.processed_updates_preserve_legacy_wire_order.
Print Assumptions SignedPhloIntentWire.decoded_format_does_not_imply_admission.
Print Assumptions SignedPhloIntentWire.phlo_funding_intent_encoding_binds_all_terms.
Print Assumptions SignedPhloIntentWire.phlo_funding_intent_domain_is_bound.
Print Assumptions SignedPhloIntentWire.funded_deploy_payload_binds_all_fields.
Print Assumptions SignedPhloIntentWire.funded_deploy_payload_binds_decoded_record.
Print Assumptions SignedPhloIntentWire.funded_deploy_payload_cannot_alias_v61.
Print Assumptions SignedPhloIntentWire.funded_deploy_changed_funding_changes_payload.
Print Assumptions SignedPhloIntentWire.offered_funded_payload_binds_all_fields.
Print Assumptions SignedPhloIntentWire.offered_funded_payload_cannot_alias_v61.
Print Assumptions SignedPhloIntentWire.offered_funded_payload_cannot_alias_funded_v1.
Print Assumptions SignedPhloIntentWire.offered_funded_changed_offer_changes_payload.
Print Assumptions SignedPhloIntentWire.offered_funded_payload_binds_decoded_record.
Print Assumptions SignedPhloSource.phlo_resource_map_is_injective.
Print Assumptions SignedPhloSource.phlo_permission_encoding_preserves_every_key.
Print Assumptions SignedPhloSource.phlo_source_encoding_binds_every_consent_field.
Print Assumptions SignedPhloSource.phlo_permission_normalization_preserves_authorization.
Print Assumptions SignedPhloSource.phlo_permission_repetition_does_not_expand_authorization.
Print Assumptions SignedPhloSource.phlo_empty_resource_permissions_authorize_no_resources.
Print Assumptions SignedPhloSource.phlo_authority_node_eq_dec.
Print Assumptions SignedPhloSource.phlo_resource_record_eq_dec.
Print Assumptions SignedPhloResource.phlo_node_encoding_is_injective.
Print Assumptions SignedPhloResource.phlo_node_map_is_injective.
Print Assumptions SignedPhloResource.phlo_authority_encoding_preserves_every_node.
Print Assumptions SignedPhloResource.phlo_tree_scan_consumes_exactly_one_slot.
Print Assumptions SignedPhloResource.phlo_tree_encoding_has_complete_shape.
Print Assumptions SignedPhloResource.phlo_tree_encoding_rejects_additional_roots.
Print Assumptions SignedPhloResource.phlo_resource_encoding_binds_every_component.
Print Assumptions SignedPhloResource.phlo_authority_scan_append.
Print Assumptions SignedPhloResource.phlo_complete_authority_has_no_accepted_extension.
From CostAccountedRho Require Import SignedPhloObligationKey.
Print Assumptions phlo_obligation_encoding_binds_kind_and_resource.
Print Assumptions phlo_fee_and_resource_keys_cannot_alias.
Print Assumptions consumed_and_retained_obligations_cannot_alias.
Print Assumptions phlo_obligation_encoding_preserves_occurrence_count.
Print Assumptions equal_encoded_phlo_obligations_have_equal_properties.
Print Assumptions phlo_field_encoded_length.
Print Assumptions phlo_fields_encoded_length.
Print Assumptions phlo_node_size_is_exact.
Print Assumptions phlo_authority_size_is_exact.
Print Assumptions phlo_resource_size_is_exact.
Print Assumptions phlo_obligation_size_is_exact.
Print Assumptions phlo_streamed_nodes_preserve_bytes.
Print Assumptions phlo_streamed_resource_preserves_bytes.
Print Assumptions phlo_streamed_obligation_preserves_bytes.
Print Assumptions phlo_push_capacity_reserves_before_insertion.
Print Assumptions phlo_pop_retains_reserved_capacity.
Print Assumptions phlo_push_with_space_needs_no_growth.
Print Assumptions phlo_reserved_output_prefix_stays_bounded.
Print Assumptions SignedPhloSchedule.phlo_class_fields_preserve_all_components.
Print Assumptions SignedPhloSchedule.phlo_class_wire_encoding_is_injective.
Print Assumptions SignedPhloSchedule.phlo_class_map_preserves_records.
Print Assumptions SignedPhloSchedule.phlo_class_list_wire_preserves_order_and_count.
Print Assumptions SignedPhloSchedule.phlo_schedule_wire_binds_every_component.
Print Assumptions SignedPhloSchedule.phlo_schedule_format_domains_do_not_alias.
Print Assumptions SignedPhloSchedule.offered_schedule_keeps_complete_policy.
Print Assumptions SignedPhloSchedule.offered_schedule_has_exact_price.
Print Assumptions SignedPhloSchedule.policy_and_offer_determine_complete_schedule.
Print Assumptions SignedPhloSchedule.changed_policy_cannot_be_authorized_by_price.
Print Assumptions SignedPhloSchedule.genesis_policy_read_has_no_local_fallback.
Print Assumptions SignedPhloSchedule.genesis_policy_read_rejects_another_root.
Print Assumptions SignedPhloSchedule.genesis_policy_read_agrees_across_validators.
Print Assumptions SignedPhloSchedule.genesis_policy_read_preserves_history.
Print Assumptions SignedPhloSchedule.genesis_policy_canonical_price_is_not_an_offer.
Print Assumptions SignedPhloWire.phlo_field_sequences_cannot_alias.
Print Assumptions SignedPhloWire.phlo_word_encoding_is_injective.
Print Assumptions SignedPhloWire.phlo_word_exact_width.
Print Assumptions SignedPhloWire.phlo_little_word_value_bound.
Print Assumptions SignedPhloWire.phlo_little_word_roundtrip.
Print Assumptions SignedPhloWire.phlo_word_roundtrip.
Print Assumptions SignedPhloWire.phlo_word_reencode_exact.
Print Assumptions SignedPhloWire.phlo_take_prefix.
Print Assumptions SignedPhloWire.phlo_parse_word_roundtrip.
Print Assumptions SignedPhloWire.phlo_parse_word_preserves_exact_prefix.
Print Assumptions SignedPhloWire.phlo_field_roundtrip.
Print Assumptions SignedPhloWire.phlo_parsed_field_reencodes_exact_prefix.
Print Assumptions SignedPhloWire.phlo_field_consumes_exact_size.
Print Assumptions SignedPhloWire.phlo_field_encoding_is_injective.
Print Assumptions SignedPhloWire.phlo_append_field_acceptance_exact.
Print Assumptions SignedPhloWire.phlo_append_field_preserves_prefix_and_limit.
Print Assumptions SignedPhloWire.phlo_field_sequence_roundtrip.
Print Assumptions SignedPhloWire.phlo_field_sequence_preserves_exact_prefix.
Print Assumptions SignedPhloWire.phlo_complete_fields_reencode_exactly.
From CostAccountedRho Require Import SignedPhloCapture.
Print Assumptions SignedPhloCapture.decoded_intent_factorizes_into_family_and_right_checks.
Print Assumptions SignedPhloCapture.decoded_intent_binds_actual_schedule.
Print Assumptions SignedPhloCapture.arbitrary_capture_history_binds_actual_schedule.
Print Assumptions SignedPhloCapture.different_execution_schedule_cannot_capture_consent.
Print Assumptions SignedPhloCapture.mismatched_execution_schedule_rejects_decoded_intent.
Print Assumptions SignedPhloCapture.equivalent_source_encodings_preserve_source_check.
Print Assumptions SignedPhloCapture.phlo_forallb_pointwise.
Print Assumptions SignedPhloCapture.equivalent_source_encodings_preserve_family_check.
Print Assumptions SignedPhloCapture.phlo_controls_eq_dec.
Print Assumptions SignedPhloCapture.phlo_environment_eq_dec.
Print Assumptions SignedPhloCapture.funding_terms_eq_dec.
Print Assumptions SignedPhloCapture.captured_reservation_eq_dec.
Print Assumptions SignedPhloCapture.phlo_receipt_eq_dec.
Print Assumptions SignedPhloCapture.phlo_family_intent_check_exact.
Print Assumptions SignedPhloCapture.decoded_intent_checks_funding_family.
Print Assumptions SignedPhloCapture.family_intent_bounds_every_source.
Print Assumptions SignedPhloCapture.decoded_intent_binds_controls.
Print Assumptions SignedPhloCapture.decoded_intent_bounds_source_consent.
Print Assumptions SignedPhloCapture.decoded_permission_cannot_be_expanded.
Print Assumptions SignedPhloCapture.transfers_preserve_phlo_snapshots.
Print Assumptions SignedPhloCapture.transfers_preserve_prepared_receipt.
Print Assumptions SignedPhloCapture.settlement_returns_only_the_captured_receipt.
Print Assumptions SignedPhloCapture.successful_settlement_closes_the_operation.
Print Assumptions SignedPhloCapture.phlo_settlement_cannot_repeat.
Print Assumptions SignedPhloCapture.ownership_changes_cannot_reopen_settlement.
Print Assumptions SignedPhloCapture.mismatched_receipt_cannot_close.
Print Assumptions SignedPhloCapture.reserve_requires_valid_proof.
Print Assumptions SignedPhloCapture.reserve_preserves_other_records_and_flags.
Print Assumptions SignedPhloCapture.capture_preserves_checked_pairing.
Print Assumptions SignedPhloCapture.transfer_history_preserves_checked_pairing.
Print Assumptions SignedPhloCapture.settlement_preserves_checked_pairing.
Print Assumptions SignedPhloCapture.empty_capture_state_is_valid.
Print Assumptions SignedPhloCapture.arbitrary_capture_history_preserves_checked_pairing.
Print Assumptions SignedPhloCapture.capture_preserves_closure_flags.
Print Assumptions SignedPhloCapture.capture_preserves_existing_snapshots.
Print Assumptions SignedPhloCapture.arbitrary_capture_history_preserves_existing_snapshots.
Print Assumptions SignedPhloCapture.candidate_reconstruction_uses_the_checked_snapshot.
Print Assumptions SignedPhloCapture.arbitrary_history_preserves_candidate_reconstruction.
Print Assumptions SignedPhloCapture.settlement_preserves_previous_closures.
Print Assumptions SignedPhloCapture.arbitrary_capture_history_preserves_closure.
Print Assumptions SignedPhloCapture.closed_operation_cannot_settle_in_any_later_history.
Print Assumptions SignedPhloCapture.prepared_receipt_has_checked_captured_inputs.
Print Assumptions SignedPhloCapture.capture_cannot_replace_an_existing_operation.
Print Assumptions SignedPhloCapture.changing_captured_schedule_rejects_settlement.
Print Assumptions SignedPhloCapture.successful_settlement_records_selected_branch.
Print Assumptions SignedPhloCapture.capture_preserves_settled_selections.
Print Assumptions SignedPhloCapture.settlement_preserves_closed_selections.
Print Assumptions SignedPhloCapture.arbitrary_history_preserves_closed_selection.
Print Assumptions SignedPhloCapture.prepared_receipt_matches_candidate_reconstruction.
Print Assumptions SignedPhloCapture.successful_settlement_sets_closed_flag.
Print Assumptions SignedPhloCapture.successful_settlement_replays_selected_receipt.
Print Assumptions SignedPhloCapture.historical_replay_rejects_other_outcomes.
Print Assumptions SignedPhloCapture.arbitrary_history_preserves_settled_replay.
Print Assumptions SignedPhloCapture.captured_funding_respects_decoded_source_caps.
Print Assumptions SignedPhloCapture.checked_capture_binds_reservation_price.
Print Assumptions SignedPhloCapture.capture_transfer_settlement_and_duplicate_rejection.
Print Assumptions SignedPhloCapture.transferred_owners_cannot_redirect_earlier_refunds.
Print Assumptions SignedPhloCapture.decoded_new_terms_do_not_authorize_an_old_plan.
Print Assumptions SignedPhloCapture.settled_replay_cannot_select_another_outcome.
Print Assumptions SignedPhloFunding.obligation_projection_check_exact.
Print Assumptions SignedPhloFunding.obligation_projection_preserves_every_occurrence.
Print Assumptions SignedPhloFunding.obligation_projection_retains_resource_identity.
Print Assumptions SignedPhloFunding.obligation_value_matches_its_key.
Print Assumptions SignedPhloFunding.sum_zero_mapped.
Print Assumptions SignedPhloFunding.sum_priced_resource_occurrences.
Print Assumptions SignedPhloFunding.projected_obligations_sum_to_retained_charge.
Print Assumptions SignedPhloFunding.custody_unique_check_exact.
Print Assumptions SignedPhloFunding.equal_obligation_keys_have_equal_permission.
Print Assumptions SignedPhloFunding.accepted_family_bounds_each_hold_by_debit_cap.
Print Assumptions SignedPhloFunding.accepted_phlo_family_exact.
Print Assumptions SignedPhloFunding.accepted_branch_assignment_and_charge.
Print Assumptions SignedPhloFunding.accepted_branch_binds_each_obligation.
Print Assumptions SignedPhloFunding.accepted_flow_requires_permission_for_exact_resource.
Print Assumptions SignedPhloFunding.accepted_flow_cannot_use_an_unknown_obligation.
Print Assumptions SignedPhloFunding.accepted_family_bounds_each_hold.
Print Assumptions SignedPhloFunding.accepted_family_bounds_total_exposure.
Print Assumptions SignedPhloFunding.accepted_family_bounds_each_debit.
Print Assumptions SignedPhloFunding.accepted_family_total_debit_respects_phlo.
Print Assumptions SignedPhloFunding.refund_destinations_are_original_custody.
Print Assumptions SignedPhloFunding.checked_family_refunds_do_not_alias.
Print Assumptions SignedPhloFunding.selected_phlo_case_conserves_each_hold.
Print Assumptions SignedPhloFunding.selected_phlo_case_conserves_total_hold.
Print Assumptions SignedPhloFunding.covered_realized_case_is_checked.
Print Assumptions SignedPhloFunding.funding_component_bounded_by_total.
Print Assumptions SignedPhloFunding.lower_phlo_amounts_acceptance_exact.
Print Assumptions SignedPhloFunding.lowered_phlo_amounts_conserve_and_fit.
Print Assumptions SignedPhloFunding.checked_family_has_native_amounts.
Print Assumptions SignedPhloFunding.zero_charge_releases_every_source_hold.
Print Assumptions SignedPhloFunding.three_exclusive_purses_need_separate_exposure_consent.
Print Assumptions SignedPhloFunding.equal_total_cannot_move_resource_charge_to_the_fee.
Print Assumptions SignedPhloFunding.resource_permission_is_required_independently_of_fee_permission.
Print Assumptions SignedPhloFunding.a_zero_value_resource_occurrence_cannot_be_omitted.
Print Assumptions SignedPhloFunding.unused_obligation_slots_must_have_zero_demand.
Print Assumptions SignedPhloFunding.generated_restricted_cohorts_and_exposure.
Print Assumptions SignedPhloFunding.duplicate_custody_does_not_multiply_backing.
Print Assumptions SignedPhloFunding.every_source_bound_is_required.
Print Assumptions SignedPhloFunding.balanced_but_ineligible_sources_cannot_pay.
Print Assumptions SignedPhloFunding.supplied_obligation_cannot_replace_the_metered_charge.
Print Assumptions SignedPhloFunding.resource_charges_compose_with_prepaid_credit_and_failure_release.
Print Assumptions SignedPhloControls.phlo_schedule_eq_dec.
Print Assumptions SignedPhloControls.admitted_phlo_controls_exact.
Print Assumptions SignedPhloControls.chain_phlo_controls_exact.
Print Assumptions SignedPhloControls.offered_phlo_controls_exact.
Print Assumptions SignedPhloControls.offered_price_respects_chain_and_all_owners.
Print Assumptions SignedPhloControls.offered_price_charge_uses_offer_not_ceiling.
Print Assumptions SignedPhloControls.offered_limit_bounds_resources.
Print Assumptions SignedPhloControls.offered_price_mismatch_rejected.
Print Assumptions SignedPhloControls.offered_limit_mismatch_rejected.
Print Assumptions SignedPhloControls.offered_controls_refine_existing_funding.
Print Assumptions SignedPhloControls.offered_controls_need_owner_consent.
(* DR-138 item 22 (ruling of 2026-11-23): an admitted offer's maximum charge,
   limit * price plus the fixed fee, fits the machine maximum. *)
Print Assumptions SignedPhloControls.offered_charge_fits_machine_max.
Print Assumptions SignedPhloCapture.offered_family_preserves_all_checks.
Print Assumptions SignedPhloCapture.offered_family_preserves_chain_and_owners.
Print Assumptions SignedPhloCapture.offered_family_bounds_usage_and_prices_charge.
Print Assumptions SignedPhloCapture.offered_family_cannot_rebind_offer.
Print Assumptions SignedPhloCapture.offered_family_preserves_source_caps.
Print Assumptions SignedPhloCapture.offered_family_preserves_permissions.
Print Assumptions SignedPhloControls.chain_phlo_price_between_minimum_and_every_ceiling.
Print Assumptions SignedPhloControls.below_chain_minimum_rejected_regardless_of_ceiling.
Print Assumptions SignedPhloControls.zero_chain_minimum_preserves_controls.
Print Assumptions SignedPhloControls.raising_chain_minimum_cannot_add_admissions.
Print Assumptions SignedPhloControls.admitted_schedule_bound_fits_signed_ceiling.
Print Assumptions SignedPhloControls.numeric_phlo_bounds_exact.
Print Assumptions SignedPhloControls.admitted_controls_pass_numeric_bounds.
Print Assumptions SignedPhloControls.numeric_phlo_bounds_preserve_checked_charge.
Print Assumptions SignedPhloControls.phlo_schedule_check_exact.
Print Assumptions SignedPhloControls.phlo_controls_factorization.
Print Assumptions SignedPhloControls.unapproved_schedule_rejected_even_at_lower_price.
Print Assumptions SignedPhloControls.signed_schedule_cannot_redefine_native_fee_denomination.
Print Assumptions SignedPhloControls.execution_phlo_permutation.
Print Assumptions SignedPhloControls.compound_resource_price_is_additive.
Print Assumptions SignedPhloControls.prepaid_credit_does_not_remove_execution_usage.
Print Assumptions SignedPhloControls.checked_execution_funding_exact.
Print Assumptions SignedPhloControls.checked_execution_usage_and_charge_bounds.
Print Assumptions SignedPhloControls.checked_execution_never_prices_unknown_class.
Print Assumptions SignedPhloControls.failure_order_cannot_change_charge.
Print Assumptions SignedPhloControls.unsafe_failure_prevents_all_candidate_charge.
Print Assumptions SignedPhloControls.checked_retained_charge_bounded.
Print Assumptions SignedPhloControls.fully_prepaid_execution_has_only_separate_fee.
Print Assumptions SignedPhloControls.mixed_user_and_platform_failure_is_not_billable.
Print Assumptions SignedPhloControls.rejected_candidate_has_no_deployment_fee.
Print Assumptions SignedPhloControls.any_positive_owner_count_can_authorize_the_same_bound.
Print Assumptions SignedPhloControls.changing_owner_count_does_not_multiply_charge.
Print Assumptions SignedPhloControls.lower_price_does_not_authorize_another_schedule.
Print Assumptions SignedPhloControls.signed_arithmetic_overflow_rejects_admission.
Print Assumptions SignedPhloControls.generated_owner_usage_and_prepaid_regression.
Print Assumptions SignedPhloControls.prepaid_usage_still_exhausts_deployment_limit.
Print Assumptions SignedPhloControls.unknown_resource_class_does_not_become_free.
Print Assumptions SignedPhloControls.even_explicit_signed_consent_cannot_redenominate_the_fee.
Print Assumptions SignedPhloControls.admitted_schedule_commitment_has_explicit_consent.
Print Assumptions SignedPhloControls.unconsented_schedule_commitment_is_rejected.
Print Assumptions SignedPhloControls.signed_schedule_cannot_change_native_decimal_scale.
Print Assumptions GradedStackWitness.stack_witness_erases_to_actual_step.
Print Assumptions GradedStackWitness.every_actual_step_has_a_stack_witness.
Print Assumptions GradedStackWitness.stack_instrumentation_preserves_the_transition_relation.
Print Assumptions GradedStackWitness.witnessed_heads_and_tails_have_equal_length.
Print Assumptions GradedStackWitness.every_witness_consumes_a_gate.
Print Assumptions GradedStackWitness.witnessed_heads_have_exact_grade_atoms.
Print Assumptions GradedStackWitness.stack_input_pop_is_exact.
Print Assumptions GradedStackWitness.actual_rule_projects_to_exact_ordered_pop.
Print Assumptions GradedStackWitness.different_residual_cells_cannot_match_the_witness.
Print Assumptions GradedStackWitness.witnessed_step_proves_actual_program_modality.
Print Assumptions GradedStackWitness.compound_and_split_heads_have_the_same_grade.
Print Assumptions GradedStackWitness.repeated_authority_still_requires_two_split_occurrences.
Print Assumptions GradedStackWitness.physical_binding_has_one_identity_per_occurrence.
Print Assumptions GradedStackWitness.duplicate_physical_identity_rejects_binding.
Print Assumptions GradedStackWitness.selected_step_maps_exact_tails.
Print Assumptions GradedStackWitness.logical_and_physical_pop_have_identical_residuals.
Print Assumptions GradedStackWitness.physical_binding_preserves_occurrence_count.
Print Assumptions GradedStackWitness.funded_program_event_preserves_accounting.
Print Assumptions GradedStackWitness.construct_funded_program_event.
Print Assumptions GradedStackWitness.funded_program_event_has_actual_step.
Print Assumptions GradedStackWitness.funded_program_event_preserves_corresponding_tails.
Print Assumptions GradedStackWitness.funded_program_event_proves_target_modality.
Print Assumptions GradedStackWitness.funded_program_event_has_nonempty_payable_grade.
Print Assumptions GradedStackWitness.mixed_history_projects_to_funding_history.
Print Assumptions GradedStackWitness.mixed_history_projects_to_actual_graded_history.
Print Assumptions GradedStackWitness.mixed_history_preserves_recorded_funding.
Print Assumptions GradedStackWitness.mixed_history_preserves_captured_consent.
Print Assumptions GradedStackWitness.mixed_history_preserves_exact_ordered_cells.
Print Assumptions GradedStackWitness.mixed_history_preserves_purse_locations.
Print Assumptions GradedStackWitness.bound_physical_pop_preserves_unselected_entries.
Print Assumptions consented_step_refines_quantity_step.
Print Assumptions consented_history_refines_quantity_history.
Print Assumptions consented_history_never_resets_consumption.
Print Assumptions consented_step_changes_issuance_only_by_expansion.
Print Assumptions consented_history_changes_issuance_only_by_expansion.
Print Assumptions every_finite_history_has_explicit_consumption_bound.
Print Assumptions consented_step_preserves_grant_identity.
Print Assumptions consented_history_preserves_grant_identity.
Print Assumptions set_work_total.
Print Assumptions fresh_firing_identity.
Print Assumptions work_fits_total.
Print Assumptions firing_preserves_slot_bounds.
Print Assumptions closing_preserves_slot_bounds.
Print Assumptions positive_empty_demand_refutes_charge_policy.
Print Assumptions presentation_dependent_charge_refutes_policy.
Print Assumptions firing_step_preserves_permission.
Print Assumptions firing_histories_preserve_permission.
Print Assumptions retained_work_never_decreases.
Print Assumptions firing_step_preserves_accounting.
Print Assumptions arbitrary_firing_histories_preserve_accounting.
Print Assumptions retained_work_is_bounded_by_issued_allowance.
Print Assumptions firing_step_refines_ordered_consumption.
Print Assumptions firing_histories_refine_ordered_consumption.
Print Assumptions reusable_permission_cannot_recreate_cells.
Print Assumptions firing_step_preserves_captures.
Print Assumptions firing_history_preserves_captures.
Print Assumptions firing_step_preserves_locations.
Print Assumptions firing_history_preserves_locations.
Print Assumptions firing_step_issuance_change.
Print Assumptions firing_history_issuance_change.
Print Assumptions retained_work_has_initial_and_expansion_bound.
Print Assumptions retained_firing_consumes_a_head.
Print Assumptions close_refunds_only_unspent_reservation.
Print Assumptions closed_recorded_work_cannot_settle_twice.
Print Assumptions retained_firing_has_exact_delta.
Print Assumptions positive_firing_count_is_bounded.
Print Assumptions funded_repeated_firings_exist.
Print Assumptions exhausted_slot_rejects_even_with_cells.
Print Assumptions exhausted_stack_rejects_even_with_allowance.
Print Assumptions located_step_refines_selected_consumption.
Print Assumptions located_histories_refine_selected_consumption.
Print Assumptions consumption_preserves_location.
Print Assumptions histories_preserve_location.
Print Assumptions located_histories_preserve_exact_suffix.
Print Assumptions admitted_use_requires_near_location.
Print Assumptions wrong_location_cannot_fund.
Print Assumptions admitted_heads_preserve_each_authority.
Print Assumptions unselected_locations_are_unchanged.
Print Assumptions non_near_location_is_unchanged.
Print Assumptions located_histories_compose.
Print Assumptions consumption_commutes_pointwise.
Print Assumptions admitted_selection_has_located_plan.
Print Assumptions disjoint_consumption_preserves_admission.
Print Assumptions independent_admitted_events_have_both_orders.
Print Assumptions one_cell_cannot_fund_two_snapshot_requests.
Print Assumptions one_compound_head_is_admitted.
Print Assumptions two_heads_with_repeated_authority_are_admitted.
Print Assumptions functional_nearness_has_one_result.
Print Assumptions exact_cover_preserves_each_atom.
Print Assumptions exact_covers_compose.
Print Assumptions pop_stacks_tails_are_ordered.
Print Assumptions pop_stacks_success_iff_nonempty.
Print Assumptions skipn_after_tail.
Print Assumptions stack_rounds_preserve_exact_suffix.
Print Assumptions stack_rounds_succeed_iff_capacity.
Print Assumptions stack_rounds_compose.
Print Assumptions repeated_cells_are_consumed_separately.
Print Assumptions unique_selection_count.
Print Assumptions selected_history_preserves_ordered_suffix.
Print Assumptions selected_history_cannot_create_stacks.
Print Assumptions selected_history_reconstructs_each_stack.
Print Assumptions selected_history_preserves_unselected_stacks.
Print Assumptions admitted_interleavings_preserve_stack_suffixes.
Print Assumptions selected_history_cannot_reuse_exhausted_cells.
Print Assumptions payable_atoms_filter_syntactic_units.
Print Assumptions payable_unit_is_neutral.
Print Assumptions payable_join_token_key_atoms.
Print Assumptions complete_join_preserves_each_clause.
Print Assumptions complete_join_preserves_receiver_sender_multisets.
Print Assumptions complete_join_regrouping_preserves_payable_authority.
Print Assumptions complete_join_no_payable_weakening.
Print Assumptions all_unit_join_has_no_payable_authority.
Print Assumptions repeated_join_clauses_retain_multiplicity.
Print Assumptions payable_grouped_keys.
Print Assumptions token_partition_preserves_payable_authority.
Print Assumptions signed_block_partitions_preserve_payable_authority.
Print Assumptions sealed_terms_have_no_internal_graded_step.
Print Assumptions isolated_token_stacks_have_no_graded_step.
Print Assumptions lollipop_outer_step_preserves_continuation_seal.
Print Assumptions split_lollipop_step_preserves_continuation_seal.
Print Assumptions split_tokens_preserve_continuation_seal.
Print Assumptions whole_redex_step_has_exact_grade_and_residual.
Print Assumptions waiting_lollipop_cannot_force_its_continuation.
Print Assumptions independent_graded_steps_have_both_orders.
Print Assumptions graded_step_at_any_parallel_position.
Print Assumptions flatten_authority_exact_node_count.
Print Assumptions flattened_authority_decodes_with_exact_tail.
Print Assumptions flattened_authority_is_injective.
Print Assumptions flat_authority_units_append.
Print Assumptions flattened_authority_preserves_valuation.
Print Assumptions restore_flattened_authority_exact.
Print Assumptions restored_authority_has_exact_original_encoding.
Print Assumptions consumed_measured_unit_preserves_shapes.
Print Assumptions consumed_measured_unit_has_matching_positive_source.
Print Assumptions consumed_measured_unit_preserves_weighted_quantity.
Print Assumptions consumed_measured_unit_cannot_increase_any_quantity.
Print Assumptions measured_binding_preserves_weighted_quantity.
Print Assumptions measured_binding_never_overdraws.
Print Assumptions measured_binding_preserves_demand_shapes.
Print Assumptions measured_binding_preserves_operation_composition.
Print Assumptions consumed_measured_unit_exact_position.
Print Assumptions measured_binding_exact_position_counts.
Print Assumptions prepaid_check_exact.
Print Assumptions prepaid_cannot_overdraw.
Print Assumptions missing_type_requires_new_acquisition.
Print Assumptions repeated_demand_requires_repeated_supply.
Print Assumptions prepaid_exhausted_check_exact.
Print Assumptions accepted_funding_has_exact_typed_residual.
Print Assumptions prepaid_value_conservation.
Print Assumptions fully_prepaid_has_no_new_acquisition.
Print Assumptions arbitrary_discharge_history_conserves_inventory.
Print Assumptions disjoint_discharge_composes.
From CostAccountedRho Require Import EligibleFundingAssignment.
From CostAccountedRho Require Import LexicographicMinimax.
From CostAccountedRho Require Import CompleteFundingCandidates.
From CostAccountedRho Require Import FundingDeficitCertificate.
From CostAccountedRho Require Import FundingResidualCut.
From CostAccountedRho Require Import FundingResidualTransfer.
From CostAccountedRho Require Import FundingResidualReachability.
From CostAccountedRho Require Import FundingResidualGraph.
From CostAccountedRho Require Import FundingParentPath.
From CostAccountedRho Require Import FundingNetworkAugmentation.
From CostAccountedRho Require Import FundingNetworkProjection.
From CostAccountedRho Require Import FundingGraphInitialization.
From CostAccountedRho Require Import FundingPathEncoding.
From CostAccountedRho Require Import FundingDiscovery.
From CostAccountedRho Require Import FundingSearchOutcome.
From CostAccountedRho Require Import FundingDomainCuts.
Print Assumptions contribution_cut_domain_iff_excluded_source_cuts.
Print Assumptions excluded_source_cuts_iff_transposed_cuts.
Print Assumptions contribution_cuts_iff_transposed_cuts.
Print Assumptions transposed_assignments_certify_contribution_cuts.
Print Assumptions zero_demand_has_unrestricted_contribution_cuts.
Print Assumptions contribution_cuts_cover_every_capped_vector.
Print Assumptions certified_transposed_flows_exclude_every_contribution_deficit.
Print Assumptions certified_capped_vector_search_reaches_sink.
From CostAccountedRho Require Import FundingDomainWitness.
Print Assumptions fill_funding_capacity_respects_each_capacity.
Print Assumptions fill_funding_capacity_has_exact_total.
Print Assumptions priority_funding_fill_respects_capacity.
Print Assumptions priority_funding_fill_has_required_total.
Print Assumptions priority_funding_fill_maximizes_selected_contribution.
Print Assumptions violated_source_cut_produces_checked_deficit.
Print Assumptions violated_contribution_cut_has_capped_counterexample.
Print Assumptions contribution_domain_coverage_requires_all_cuts.
Print Assumptions transposed_deficit_produces_violated_contribution_cut.
Print Assumptions transposed_deficit_has_capped_counterexample.
Print Assumptions omitted_obligation_bounds_neighborhood_demand.
Print Assumptions excluded_capacity_shortcut_has_violated_cut.
From CostAccountedRho Require Import FundingPairRealization FundingFlowCompleteness.
Print Assumptions unique_layout_sum_at_kind.
Print Assumptions layout_payer_value.
Print Assumptions layout_obligation_value.
Print Assumptions realized_network_projects_every_permitted_entry.
Print Assumptions realized_partial_network_projects_original_flow.
Print Assumptions partial_kind_flow_respects_original_capacity.
Print Assumptions realized_network_conserves_every_pair.
Print Assumptions realized_network_fits_machine_limit.
Print Assumptions realized_partial_network_is_valid.
Print Assumptions decoded_funding_vertex_has_exact_index.
Print Assumptions realized_kind_has_indexed_operation.
Print Assumptions positive_matrix_edge_has_positive_indexed_operation.
Print Assumptions backward_funding_path_has_indexed_operations.
Print Assumptions incomplete_funding_flow_has_progress_or_deficit.
Print Assumptions bounded_funding_completion.
Print Assumptions fixed_funding_assignment_or_checked_deficit.
Print Assumptions fixed_flow_feasible_iff_no_deficit.
Print Assumptions complete_contribution_domain_iff_cut_domain.
Print Assumptions complete_contribution_domain_iff_transposed_assignments.
From CostAccountedRho Require Import FundingBox.
Print Assumptions transpose_complete_funding_assignment.
Print Assumptions bounded_assignment_covers_lower_cuts.
Print Assumptions lower_funding_cut_rejects_every_bounded_assignment.
Print Assumptions closed_lower_set_accounts_for_neighbor_demand.
Print Assumptions exhausted_lower_rebalance_has_deficit.
Print Assumptions funding_sum_replace.
Print Assumptions funding_sum_pulse.
Print Assumptions handoff_preserves_columns.
Print Assumptions handoff_preserves_eligibility.
Print Assumptions handoff_source_balance.
Print Assumptions handoff_path_source_balance.
Print Assumptions handoff_path_preserves_columns.
Print Assumptions handoff_path_preserves_eligibility.
Print Assumptions handoff_path_reduces_lower_deficit.
Print Assumptions handoff_path_preserves_upper_and_lower_progress.
Print Assumptions lower_rebalance_preserves_assignment_and_progress.
Print Assumptions positive_lower_rebalance_strictly_progresses.
From CostAccountedRho Require Import FundingMinimaxCertificate.
Print Assumptions contribution_excess_permutation.
Print Assumptions contribution_excess_zero.
Print Assumptions smaller_sorted_rank_has_excess_witness.
Print Assumptions breakpoint_excess_bounds_prove_minimax_rank.
Print Assumptions clipped_cut_bounds_every_assignment_excess.
Print Assumptions contribution_excess_append.
Print Assumptions contribution_excess_source_list.
Print Assumptions capacity_total_forces_every_source_exact.
Print Assumptions checked_excess_cuts_prove_global_funding_minimax.
Print Assumptions maximum_only_witness_misses_lower_rank_failure.
From CostAccountedRho Require Import FundingOptimalDomain.
Print Assumptions worse_sorted_rank_has_reference_breakpoint.
Print Assumptions reference_breakpoints_bound_alternative_rank.
Print Assumptions paired_breakpoints_characterize_equal_rank.
Print Assumptions equal_rank_preserves_every_excess.
Print Assumptions tight_cut_selected_rows_exact.
Print Assumptions tight_cut_implies_box_restriction.
Print Assumptions box_restriction_implies_original_and_tight_cut.
Print Assumptions tight_cut_iff_box_restriction.
Print Assumptions complete_assignment_zero_excess_total.
Print Assumptions paired_cut_boxes_capture_exact_equal_rank_domain.
Print Assumptions funding_spec_intersection_exact.
Print Assumptions funding_family_intersection_exact.
From CostAccountedRho Require Import FundingCyclicTie.
Print Assumptions funding_sum_bounds_each_entry.
Print Assumptions funding_coordinate_is_bounded_by_total.
Print Assumptions prefix_maximal_funding_is_lexicographically_greatest.
Print Assumptions successor_exclusion_proves_coordinate_maximum.
Print Assumptions captured_upper_bound_proves_coordinate_maximum.
Print Assumptions cyclic_funding_order_is_a_permutation.
Print Assumptions cyclic_funding_order_has_exact_length.
Print Assumptions cyclic_funding_order_visits_each_source_once.
Print Assumptions greatest_cyclic_funding_vector_is_unique.
Print Assumptions fix_funding_coordinate_preserves_matching_assignment.
Print Assumptions raised_funding_lower_preserves_improving_assignment.
Print Assumptions funding_coordinate_exclusion_proves_maximum.
Print Assumptions checked_box_prefix_is_lexicographically_greatest.
Print Assumptions checked_cyclic_box_certificates_have_unique_contributions.
From CostAccountedRho Require Import FundingCellBound.
Print Assumptions funding_row_take_bounded.
Print Assumptions funding_row_take_total.
Print Assumptions funding_priority_row_preserves_target.
Print Assumptions funding_priority_row_is_bounded.
Print Assumptions funding_priority_row_has_exact_total.
Print Assumptions funding_cell_split_preserves_columns.
Print Assumptions funding_cell_split_is_valid.
Print Assumptions funding_cell_join_preserves_columns.
Print Assumptions funding_cell_join_is_valid.
Print Assumptions funding_cell_bound_reduction_exact.
Print Assumptions funding_cell_query_is_monotone.
Print Assumptions funding_cell_cut_proves_lower_bound.
From CostAccountedRho Require Import FundingWitnessPrefix.
Print Assumptions funding_sum_and_constant.
Print Assumptions erased_entry_row_balance.
Print Assumptions erased_entry_column_balance.
Print Assumptions erasing_funding_entry_preserves_residual_assignment.
Print Assumptions entry_residual_totals_remain_equal.
Print Assumptions restoring_erased_funding_entry_is_identity.
Print Assumptions restoring_funding_entry_preserves_assignment.
Print Assumptions prefix_minimal_funding_witness_is_lexicographically_least.
Print Assumptions least_funding_witness_is_unique_on_complete_order.
Print Assumptions erasing_entry_preserves_unselected_order.
Print Assumptions checked_witness_prefix_is_lexicographically_least.
Print Assumptions funding_entry_row_is_unique.
Print Assumptions funding_entry_rows_are_unique.
Print Assumptions funding_row_major_order_visits_each_entry_once.
Print Assumptions funding_row_major_order_is_complete.
Print Assumptions checked_row_major_witnesses_are_identical.
From CostAccountedRho Require Import FundingPolicyComposition NPayerFundingSolver.
Print Assumptions one_unit_fee_completion_exact.
Print Assumptions resource_only_selection_can_exhaust_the_only_fee_source.
Print Assumptions unit_fee_branch_projection_exact.
Print Assumptions minimum_over_fee_branches_is_global.
Print Assumptions fee_capacity_above_resource_total_preserves_completion.
Print Assumptions fee_restriction_has_capped_domain_counterexample.
Print Assumptions independent_case_ties_can_exceed_family_exposure.
From CostAccountedRho Require Import FundingFamilyFeasibility.
Print Assumptions family_shared_hold_completion_exact.
Print Assumptions family_empty_certificate_sound.
Print Assumptions family_box_candidate_sound.
Print Assumptions family_box_member_has_authorized_actual_exposure.
Print Assumptions family_box_split_exact.
Print Assumptions family_midpoint_split_progress.
From CostAccountedRho Require Import FundingFamilyPriority.
Print Assumptions family_priority_check_exact.
Print Assumptions family_priority_reflexive.
Print Assumptions family_priority_transitive.
Print Assumptions family_priority_total.
Print Assumptions family_priority_antisymmetric.
Print Assumptions later_family_rank_precedes_earlier_outcome_tie.
Print Assumptions canonical_family_priority_resolves_the_exposure_counterexample.
From CostAccountedRho Require Import FundingFamilyOptimization.
Print Assumptions funding_schedule_preserves_local_minima.
Print Assumptions family_optimality_certificate_global.
Print Assumptions family_improved_incumbent_preserves_certificates.
Print Assumptions family_completed_frontier_is_optimal.
Print Assumptions family_frontier_improvement.
Print Assumptions family_source_bill_clipping_exact.
Print Assumptions family_source_bill_clipping_representable.
Print Assumptions family_source_bill_clipping_preserves_large_bills.
Print Assumptions family_clip_before_narrowing_succeeds.
Print Assumptions family_fee_bill_wide_accumulator_sufficient.
Print Assumptions family_maximum_resource_with_separate_fee_counterexample.
(* Changed by DR-138 item 22 (ruling of 2026-11-23): the source amounts are dev's
   token amounts, so the u64 example with a u128 accumulator is replaced by the
   bound without a wider accumulator and the token-maximum example. The replaced
   query was [Print Assumptions family_u64_maximum_plus_fee_fits_u128.] *)
Print Assumptions family_source_bill_bound_without_wide_accumulator.
Print Assumptions family_token_maximum_plus_fee_clips.
From CostAccountedRho Require Import FundingFamilyCanonicalization.
Print Assumptions family_outcome_permutation_preserves_exposure.
Print Assumptions family_canonical_case_preserves_source_debits.
Print Assumptions family_canonical_holds_restore_source_custody.
Print Assumptions family_canonical_exposure_preserved.
Print Assumptions family_canonical_source_bounds_preserved.
Print Assumptions family_normalized_key_binds_assignment_domain.
Print Assumptions family_normalized_key_retains_occurrence_multiplicity.
Print Assumptions family_duplicate_copy_preserves_domains.
Print Assumptions family_duplicate_copy_preserves_exposure.
Print Assumptions family_duplicate_copy_preserves_schedule_preference.
Print Assumptions family_duplicate_minimum_exists.
Print Assumptions family_duplicate_normalization_has_feasible_no_worse_witness.
From CostAccountedRho Require Import FundingFamilyCursor.
Print Assumptions family_staged_optimum_is_slice_optimum.
Print Assumptions family_unrestricted_slice_selects_capped_preference.
Print Assumptions family_single_group_projection_contract.
Print Assumptions family_fee_staged_optimum_selects_first_possible.
Print Assumptions family_fee_mask_exact_completion.
Print Assumptions family_cursor_fee_support_exact.
Print Assumptions family_cursor_fee_support_has_no_duplicates.
Print Assumptions family_fee_transition_in_cohort.
Print Assumptions family_single_group_fee_projection_contract.
Print Assumptions family_resource_transition_in_cohort.
Print Assumptions family_duplicate_outcomes_share_cursor_transition.
Print Assumptions family_unrealized_transitions_do_not_publish.
Print Assumptions family_cursor_receipt_prevents_repeat_transition.
Print Assumptions family_cursor_full_projection_check_exact.
Print Assumptions family_cursor_restriction_has_counterexample.
Print Assumptions family_cursor_coverage_certificate_sound.
Print Assumptions family_cursor_midpoint_partition_exact.
Print Assumptions family_cursor_duplicate_group_constraints_invariant.
Print Assumptions family_cursor_cell_exposure_coverage_bound.
Print Assumptions family_cursor_cell_source_coverage_bound.
From CostAccountedRho Require Import FundingFamilyCapture.
Print Assumptions FundingFamilyCapture.offered_policy_preserves_checked_authorization.
Print Assumptions FundingFamilyCapture.offered_capture_keeps_policy_and_complete_case.
Print Assumptions FundingFamilyCapture.offered_capture_cannot_change_signed_payload_or_offer.
Print Assumptions family_native_hold_preflight_exact.
Print Assumptions family_native_preflight_covers_every_branch_and_source.
Print Assumptions family_native_preflight_covers_captured_case.
Print Assumptions family_native_bounds_do_not_require_aggregate_native_bound.
Print Assumptions family_bound_cursor_keeps_captured_scope_and_revision.
Print Assumptions family_positive_cursor_rejects_exhausted_capture.
Print Assumptions family_positive_cursor_matches_contribution_check.
Print Assumptions family_preflight_covers_every_outcome.
Print Assumptions family_preflight_rejects_any_exhausted_resource_successor.
Print Assumptions family_preflight_rejects_any_exhausted_fee_successor.
Print Assumptions family_all_zero_transitions_pass_preflight_at_any_revision.
Print Assumptions family_capture_uses_one_index_for_amounts_and_cursors.
Print Assumptions family_capture_cannot_mix_distinct_indices.
Print Assumptions family_prepared_capture_retains_checked_inputs.
Print Assumptions family_checked_capture_native_amounts_conserve.
Print Assumptions family_bound_cursor_preserves_amount_correspondence.
Print Assumptions family_positive_resource_amount_needs_family_headroom.
Print Assumptions family_positive_fee_amount_needs_family_headroom.
Print Assumptions family_captured_branch_checks_both_contribution_dimensions.
From CostAccountedRho Require Import NativeFundingSnapshot.
Print Assumptions NativeFundingSnapshot.native_execution_binding_exact.
Print Assumptions NativeFundingSnapshot.native_execution_binding_accepts_authorized_inputs.
Print Assumptions NativeFundingSnapshot.native_execution_binding_rejects_substitution.
Print Assumptions NativeFundingSnapshot.native_execution_binding_same_authorization_agrees.
Print Assumptions NativeFundingSnapshot.funded_replay_completion_exact.
Print Assumptions NativeFundingSnapshot.funded_replay_incomplete_has_no_settlement.
Print Assumptions NativeFundingSnapshot.funded_replay_unauthorized_has_no_settlement.
Print Assumptions NativeFundingSnapshot.funded_replay_failure_keeps_evidence.
Print Assumptions NativeFundingSnapshot.funded_replay_success_keeps_effects.
Print Assumptions NativeFundingSnapshot.funded_replay_failure_ignores_partial_state.
Print Assumptions NativeFundingSnapshot.funded_replay_does_not_fabricate_evidence.
Print Assumptions NativeFundingSnapshot.bound_funded_replay_checks_every_input.
Print Assumptions NativeFundingSnapshot.bound_funded_replay_rejects_any_substitution.
Print Assumptions NativeFundingSnapshot.bound_funded_replay_preserves_failed_charge_evidence.
Print Assumptions NativeFundingSnapshot.settlement_roots_match_exact.
Print Assumptions NativeFundingSnapshot.settlement_roots_preserve_both_bindings.
Print Assumptions NativeFundingSnapshot.settlement_roots_reject_either_substitution.
Print Assumptions NativeFundingSnapshot.funded_settlement_roots_keep_original_capture.
Print Assumptions NativeFundingSnapshot.successful_replay_accepts_its_distinct_working_root.
Print Assumptions NativeFundingSnapshot.failed_replay_keeps_original_root_and_evidence.
Print Assumptions NativeFundingSnapshot.unauthorized_replay_cannot_supply_settlement_roots.
Print Assumptions NativeFundingSnapshot.incomplete_replay_cannot_supply_settlement_roots.
Print Assumptions NativeFundingSnapshot.original_root_only_guard_rejects_a_valid_replay.
Print Assumptions NativeFundingSnapshot.native_payment_projection_exact.
Print Assumptions NativeFundingSnapshot.native_payment_projection_covers_complete_cohort.
Print Assumptions NativeFundingSnapshot.native_payment_projection_preserves_cohort_size.
Print Assumptions NativeFundingSnapshot.native_payment_zero_hold_has_no_amounts.
Print Assumptions NativeFundingSnapshot.native_payment_missing_wallet_rejects_even_zero_hold.
Print Assumptions NativeFundingSnapshot.native_payment_filter_keeps_full_refunds.
Print Assumptions NativeFundingSnapshot.native_payment_filter_omits_only_zero_amounts.
Print Assumptions NativeFundingSnapshot.direct_offered_binding_retains_all_obligations.
Print Assumptions NativeFundingSnapshot.direct_offered_binding_authorizes_every_family_row.
Print Assumptions NativeFundingSnapshot.prepared_direct_offered_binding_keeps_original_inputs.
Print Assumptions native_pinned_reads_share_one_root.
Print Assumptions native_pinned_reads_ignore_external_root_changes.
Print Assumptions native_complete_capture_matches_pinned_read_trace.
Print Assumptions native_capture_wallet_membership_exact.
Print Assumptions native_capture_keeps_both_cursor_observations.
(* DR-138 item 22 (ruling of 2026-11-23): the snapshot capture with a balance
   bound refines the capture and fails exactly when a cohort member holds more
   than the bound. *)
Print Assumptions NativeFundingSnapshot.checked_native_capture_refines_capture.
Print Assumptions NativeFundingSnapshot.checked_native_capture_wallets_within_bound.
Print Assumptions NativeFundingSnapshot.checked_native_capture_refuses_exactly.
Print Assumptions native_absence_distinct_until_selector_default.
Print Assumptions native_role_scope_preimages_are_distinct.
Print Assumptions native_role_scope_hashes_require_injectivity.
Print Assumptions native_checked_binding_keeps_snapshot_and_roles.
Print Assumptions native_checked_binding_rejects_colliding_scope_keys.
Print Assumptions native_checked_binding_cannot_rebind_root_or_cohort.
Print Assumptions native_before_after_labels_do_not_prove_snapshot_consistency.
Print Assumptions n_payer_solver_conserves_and_minimizes.
Print Assumptions n_payer_solver_no_overdraw.
Print Assumptions n_payer_solver_conserves_obligation.
Print Assumptions batch_entry_rebound.
Print Assumptions batch_draw_covers_member.
Print Assumptions n_payer_batch_exact.
Print Assumptions n_payer_batch_conserves_each_source.
Print Assumptions batch_draw_permutation.
Print Assumptions n_payer_solver_batch_serializable.
Print Assumptions individually_valid_plans_can_overdraw_a_shared_source.
Print Assumptions checked_funding_policy_preserves_all_three_objectives.
Print Assumptions zero_funding_policy_has_no_position_update.
Print Assumptions positive_unrestricted_policy_preserves_existing_next.
Print Assumptions positive_restricted_policy_advances_one_position.
Print Assumptions funding_policy_next_position_is_bounded.
From CostAccountedRho Require Import FundingIdentityOrder.
Print Assumptions funding_presentation_matches_exact.
Print Assumptions funding_presentation_rejects_different_entry.
Print Assumptions funding_list_sum_seed.
Print Assumptions funding_sum_is_list_sum.
Print Assumptions funding_list_sum_permutation.
Print Assumptions funding_reindex_preserves_sum.
Print Assumptions funding_index_permutation_stays_in_bounds.
Print Assumptions funding_reindex_preserves_source_draw.
Print Assumptions funding_reindex_preserves_obligation_draw.
Print Assumptions funding_reindex_preserves_assignment.
Print Assumptions inverse_funding_reindex_restores_entries.
Print Assumptions funding_reindex_preserves_branch_holds.
Print Assumptions funding_reindex_preserves_captured_refunds.
Print Assumptions funding_reindex_preserves_variable_branch_holds.
Print Assumptions funding_reindex_preserves_variable_branch_refunds.
Print Assumptions variable_branch_reservation_contains_selected.
Print Assumptions variable_branch_hold_equals_debit_and_refund.
From CostAccountedRho Require Import FundingAdjacency.
From CostAccountedRho Require Import FundingAdjacencyCoverage.
From CostAccountedRho Require Import FundingNativeAdjacency.
From CostAccountedRho Require Import FundingFifoQueue.
From CostAccountedRho Require Import FundingFifoSearch.
From CostAccountedRho Require Import FundingParentEdges.
Print Assumptions parent_edges_initial_valid.
Print Assumptions parent_edge_step_preserves_validity.
Print Assumptions parent_edge_histories_preserve_validity.
Print Assumptions parent_edge_operations_are_permitted.
Print Assumptions recorded_parent_edges_extract_valid_operations.
Print Assumptions initial_parent_edge_histories_extract_valid_operations.
Print Assumptions initial_funding_fifo_returns_path_or_checked_deficit.
Print Assumptions initial_fifo_search_returns_path_or_closed_frontier.
Print Assumptions fifo_processed_step.
Print Assumptions fifo_search_initial.
Print Assumptions fifo_search_scan_preserves_invariant.
Print Assumptions fifo_search_completes_with_vertex_fuel.
Print Assumptions completed_fifo_without_sink_has_exact_reachability.
Print Assumptions unique_bounded_queue_length.
Print Assumptions fifo_step_processes_exactly_current.
Print Assumptions fifo_current_is_valid_and_fresh.
Print Assumptions discovery_scan_gives_fifo_step.
Print Assumptions fifo_history_counts_processed_vertices.
Print Assumptions fifo_history_has_at_most_vertex_count_scans.
Print Assumptions exhausted_fifo_has_processed_every_known_vertex.
Print Assumptions equivalent_adjacency_preserves_coverage.
Print Assumptions native_pair_contract_refines_indexed_constructor.
Print Assumptions native_pair_contract_preserves_exact_coverage.
Print Assumptions native_pair_histories_preserve_exact_coverage.
Print Assumptions native_pair_history_from_empty_has_exact_coverage.
Print Assumptions empty_adjacency_has_exact_coverage.
Print Assumptions append_preserves_exact_adjacency_coverage.
Print Assumptions paired_append_preserves_exact_adjacency_coverage.
Print Assumptions arbitrary_construction_preserves_exact_adjacency_coverage.
Print Assumptions constructed_adjacency_reaches_exactly_owned_edges.
Print Assumptions adjacency_links_establish_ranked_parents.
Print Assumptions ranked_adjacency_scan_terminates.
Print Assumptions ranked_adjacency_scan_is_bounded_and_acyclic.
Print Assumptions discovery_scan_known.
Print Assumptions discovery_scan_preserves_parents.
Print Assumptions complete_discovery_scan_matches_residual_step.
Print Assumptions discovery_scan_order_independent_membership.
Print Assumptions sparse_discovery_scan_matches_residual_step.
Print Assumptions sparse_discovery_scan_preserves_exploration.
Print Assumptions complete_discovery_scan_preserves_exploration.
Print Assumptions discovery_search_returns_simple_path_or_checked_deficit.
Print Assumptions discovery_initial_valid.
Print Assumptions discovery_insert_preserves_validity.
Print Assumptions arbitrary_discovery_histories_preserve_validity.
Print Assumptions discovered_nodes_have_simple_root_paths.
Print Assumptions ranked_parents_extract_linked_simple_operations.
Print Assumptions positive_simple_path_makes_strict_funding_progress.
Print Assumptions bottleneck_histories_preserve_validity_and_bound_steps.
Print Assumptions linked_member_endpoints.
Print Assumptions identical_pair_shares_origin.
Print Assumptions simple_linked_path_has_distinct_pairs.
Print Assumptions simple_funding_path_increases_funding.
Print Assumptions initial_network_is_valid.
Print Assumptions initial_network_has_source_capacity_bounds.
Print Assumptions initial_network_has_obligation_capacity_bounds.
Print Assumptions initial_layout_has_exact_membership.
Print Assumptions initial_layout_has_unique_pairs.
Print Assumptions initial_network_has_zero_projected_flow.
Print Assumptions initial_network_fits_machine_limit.
Print Assumptions source_divergence_equals_total_assignment.
Print Assumptions reverse_path_increases_funding_exactly.
Print Assumptions reverse_path_preserves_funding_validity.
Print Assumptions completed_funding_network_passes_checker.
Print Assumptions network_payer_divergence_is_row_balance.
Print Assumptions network_obligation_divergence_is_column_balance.
Print Assumptions network_projection_preserves_eligibility.
Print Assumptions conserved_network_projects_to_partial_funding.
Print Assumptions complete_reverse_path_augmentation.
Print Assumptions network_history_preserves_capacity.
Print Assumptions network_history_preserves_bounds.
Print Assumptions distinct_pair_augmentation_succeeds.
Print Assumptions network_history_changes_divergence.
Print Assumptions reverse_path_augmentation_conserves_internal_flow.
Print Assumptions strictly_ranked_parents_extract_a_simple_path.
Print Assumptions parent_path_has_no_cycle.
Print Assumptions residual_bottleneck_respects_every_bound.
Print Assumptions residual_bottleneck_is_greatest_feasible_amount.
Print Assumptions positive_residual_path_has_positive_bottleneck.
Print Assumptions residual_bottleneck_completes_or_saturates.
Print Assumptions decode_funding_payer.
Print Assumptions decode_funding_obligation.
Print Assumptions decode_funding_sink.
Print Assumptions unreachable_funding_sink_establishes_cut_premises.
Print Assumptions funding_graph_search_returns_path_or_deficit.
Print Assumptions residual_complete_reference_has_sufficient_fuel.
Print Assumptions residual_complete_reference_preserves_and_exhausts.
Print Assumptions residual_complete_reference_computes_exact_reachability.
Print Assumptions residual_exploration_initial.
Print Assumptions residual_exploration_step_preserves_invariant.
Print Assumptions exhausted_residual_exploration_is_exact.
Print Assumptions residual_exploration_history_preserves_invariant.
Print Assumptions residual_exploration_history_counts_distinct_vertices.
Print Assumptions residual_exploration_has_at_most_vertex_count_steps.
Print Assumptions completed_residual_history_is_exact.
Print Assumptions residual_transfer_exact.
Print Assumptions valid_pair_transfer_fails_exactly_on_overdraw.
Print Assumptions arbitrary_residual_history_conserves_pair.
Print Assumptions arbitrary_residual_history_preserves_machine_bound.
Print Assumptions reverse_transfer_restores_pair.
Print Assumptions arbitrary_path_boundary_telescopes.
Print Assumptions path_internal_vertices_conserve_flow.
Print Assumptions path_source_gains_augmentation.
Print Assumptions path_sink_loses_augmentation.
Print Assumptions complete_partial_assignment_is_valid.
Print Assumptions total_clipped_capacity_preserves_assignments.
Print Assumptions unreachable_source_uses_original_capacity.
Print Assumptions selected_neighbor_is_unreachable.
Print Assumptions unreachable_source_only_funds_selected_obligations.
Print Assumptions selected_partial_row_equals_neighbor_capacity.
Print Assumptions incomplete_residual_cut_has_checked_deficit.
Print Assumptions incomplete_residual_cut_excludes_every_valid_assignment.
Print Assumptions valid_assignment_covers_every_selected_cut.
Print Assumptions funding_deficit_certificate_sound.
Print Assumptions valid_assignment_never_has_deficit.
Print Assumptions funding_vectors_exact.
Print Assumptions funding_tables_exact.
Print Assumptions valid_funding_entry_is_bounded_by_total.
Print Assumptions valid_rectangular_table_fits_search_bound.
Print Assumptions complete_funding_candidates_exact.
Print Assumptions empty_candidate_set_iff_infeasible.
Print Assumptions complete_table_minimax_has_a_valid_assignment.
Print Assumptions burden_rank_descending.
Print Assumptions burden_rank_ignores_source_permutation.
Print Assumptions funding_lex_check_exact.
Print Assumptions funding_lex_transitive.
Print Assumptions finite_minimax_is_a_supplied_candidate.
Print Assumptions finite_minimax_is_optimal.
Print Assumptions equal_optima_have_identical_rank.
Print Assumptions candidate_order_preserves_optimal_rank.
Print Assumptions complete_candidate_cover_establishes_global_optimality.
Print Assumptions assignment_check_exact.
Print Assumptions accepted_assignment_conserves_obligation.
Print Assumptions branch_envelope_preserves_feasibility.
Print Assumptions exclusive_branches_cannot_share_one_restricted_hold.
Print Assumptions branch_settlement_conserves_each_source.
Print Assumptions branch_settlement_conserves_total.
Print Assumptions branch_reservation_is_least_for_fixed_plans.
Print Assumptions authority_value_respects_signature_equivalence.
Print Assumptions join_value_is_presentation_independent.
Print Assumptions arbitrary_regroup_history_preserves_value.
Print Assumptions positive_component_cannot_disappear.
Print Assumptions reservation_checks_price_and_allowance.
Print Assumptions consented_arbitrary_history_preserves_validity.
Print Assumptions consented_arbitrary_history_preserves_captured_consent.
Print Assumptions settlement_matches_captured_amount.
Print Assumptions consented_settlement_cannot_repeat.
Print Assumptions arbitrary_history_retains_price_authorization.
Print Assumptions captured_price_satisfies_every_required_owner.
Print Assumptions arbitrary_mixed_history_conserves.
Print Assumptions arbitrary_mixed_history_never_resets_consumption.
Print Assumptions settlement_cannot_repeat.
Print Assumptions transfer_preserves_allowance_stocks.
Print Assumptions top_up_does_not_expand_allowance.
Print Assumptions required_price_ceiling_checks_every_consent.
Print Assumptions required_price_ceiling_is_permutation_invariant.
Print Assumptions adding_required_consent_cannot_raise_ceiling.
Print Assumptions duplicate_consent_does_not_change_ceiling.
Print Assumptions arbitrary_transfer_history_preserves_reservations.
Print Assumptions arbitrary_transfer_history_preserves_settlement_evidence.
Print Assumptions arbitrary_authorized_term_sequence.
Print Assumptions transfer_preserves_other_rights.
Print Assumptions transfer_rejects_previous_authorization.
Print Assumptions reservation_captures_current_consent.
Print Assumptions settled_reservation_cannot_settle_twice.
Print Assumptions checked_fee_cursor_is_scoped_bounded_successor.
Print Assumptions fee_cursor_rejects_reuse_after_success.
Print Assumptions fee_cursor_rejects_exhausted_revision.
Print Assumptions fee_cursor_rejects_foreign_scope.
Print Assumptions fee_cursor_history_counts_successful_settlements.
Print Assumptions fee_cursor_old_plan_stays_stale_after_any_positive_history.
Print Assumptions fee_eligibility_is_exact_multiset_containment.
Print Assumptions every_emitted_fee_presentation_is_authorized.
Print Assumptions every_authorized_fee_presentation_is_emitted.
Print Assumptions unauthorized_multiplicity_cannot_fund_fee.
Print Assumptions unrelated_presentations_do_not_change_eligible_membership.
Print Assumptions residual_debits_preserve_payer_count.
Print Assumptions physical_reservation_batches_use_remaining_capacity.
Print Assumptions physical_refund_matches_original_custody.
Print Assumptions physical_actual_cannot_exceed_reservation.
Print Assumptions physical_reserve_then_refund_conserves.
Print Assumptions physical_draw_additive.
Print Assumptions physical_draw_zero.
Print Assumptions two_settlements_use_remaining_capacity.
Print Assumptions jointly_backed_settlements_commute.
Print Assumptions absent_lane_has_zero_draw.
Print Assumptions one_lane_is_projected_once.
Print Assumptions occurrence_aggregation_preserves_physical_draw.
Print Assumptions occurrence_aggregation_preserves_capacity.
Print Assumptions repeated_occurrences_are_not_deduplicated.
Print Assumptions repeating_aggregated_lane_keys_double_counts.
Print Assumptions independently_admitted_snapshots_can_overdraw.
Print Assumptions reservation_bounded_settlement_preserves_original_caps.
Print Assumptions reserved_debit_refund_exact.
Print Assumptions allocation_from_reserved_caps_has_exact_refunds.
Print Assumptions residual_debits_conserve.
Print Assumptions residual_debits_never_overdraw.
Print Assumptions residual_debits_have_one_unit_spread.
Print Assumptions funded_residual_plan_pays_exact_obligation.
Print Assumptions water_level_successor_counts_eligible.
Print Assumptions strict_water_boundary_funds_residual.
Print Assumptions import_valid_physical_alias_encodings_are_disjoint_and_injective.
Print Assumptions import_absence_budget_is_bounded_by_physical_locations.
Print Assumptions import_two_alias_formats_give_two_locations_per_key.
Print Assumptions import_byte_preserving_extensions_cannot_increase_absence.
Print Assumptions import_changed_guard_under_extension_consumes_absence.
Print Assumptions import_physical_trace_retains_every_observed_byte.
Print Assumptions import_successful_physical_refresh_observes_initial_bytes.
Print Assumptions import_fresh_reads_after_definite_conflict_strictly_reduce_retry_budget.
Print Assumptions import_physical_retries_have_a_strict_finite_budget.
Print Assumptions import_initial_physical_trace_establishes_the_retry_premise.
Print Assumptions import_two_alias_retry_attempts_are_bounded_by_initial_absence.
Print Assumptions import_final_conflict_is_bounded_even_if_refresh_fails.
Print Assumptions import_normalized_transaction_conflict_requires_an_external_guard_mismatch.
Print Assumptions import_normalized_final_cas_failure_consumes_a_distinct_absence.
Print Assumptions import_normalization_preserves_every_required_physical_guard.
Print Assumptions import_normalization_produces_one_guard_per_physical_location.
Print Assumptions import_normalization_does_not_increase_the_two_alias_budget.
Print Assumptions import_checkpoint_delta_covers_new_reachability.
Print Assumptions import_checkpoint_delta_establishes_consumable_new_root.
Print Assumptions import_checkpoint_construction_derives_delta_cut.
Print Assumptions import_checkpoint_construction_is_ready_for_publication.
Print Assumptions import_checkpoint_publication_survives_independent_batches.
Print Assumptions import_checkpoint_first_root_requires_no_persisted_base.
Print Assumptions import_checkpoint_reuse_requires_the_original_context.
Print Assumptions import_checkpoint_physical_commits_preserve_new_and_captured_roots.
Print Assumptions import_checkpoint_compaction_preserves_absolute_reference.
Print Assumptions import_checkpoint_split_preserves_absolute_reference.
Print Assumptions import_encoded_run_fills_absence_only_with_resolved_content.
Print Assumptions import_observed_alias_bytes_or_repair_survive_guarded_writes.
Print Assumptions import_actual_alias_observations_retain_bytes_or_guarded_repairs.
Print Assumptions import_strict_resolution_identifies_any_present_decoded_alias.
Print Assumptions import_observed_strict_leaf_establishes_a_current_binding.
Print Assumptions import_successful_read_only_cold_check_has_a_current_binding.
Print Assumptions import_failed_or_unread_alias_cannot_pass_read_only_validation.
Print Assumptions import_read_only_history_check_uses_retained_physical_bytes.
Print Assumptions import_history_observation_trace_preserves_initial_bytes.
Print Assumptions import_validated_leaf_refines_consuming_read.
Print Assumptions import_actual_physical_reference_check_refines_consuming_reads.
Print Assumptions import_physical_episode_preserves_all_checked_bindings.
Print Assumptions import_scan_episode_failure_is_sticky.
Print Assumptions import_scan_required_read_failure_retains_unresolved_work.
Print Assumptions import_successful_physical_episode_refines_scan_steps.
Print Assumptions import_consumer_runs_compose.
Print Assumptions import_successful_physical_scan_refines_consuming_execution.
Print Assumptions import_complete_physical_scan_establishes_original_root_closure.
Print Assumptions import_completed_scan_remains_consumable_during_publication.
Print Assumptions import_failed_scan_cannot_recover_with_later_observations.
Print Assumptions import_scan_without_more_episodes_does_not_hide_pending_work.
Print Assumptions import_collector_erasure_preserves_slice_errors_and_reads.
Print Assumptions import_collector_erasure_preserves_anchor_errors_and_reads.
Print Assumptions import_collector_erasure_preserves_cursor_errors_and_reads.
Print Assumptions import_consumed_origin_authenticates_the_wire_root.
Print Assumptions import_owned_cursor_keeps_origin_and_page_phases_separate.
Print Assumptions import_owned_attempt_requires_preparation_before_origin_reads.
Print Assumptions import_owned_attempt_preserves_original_context_after_history_commit.
Print Assumptions import_owned_committed_page_has_exact_root_specific_occurrences.
Print Assumptions import_owned_committed_reply_preserves_metadata_and_singleton_origin.
Print Assumptions import_owned_advance_never_changes_the_original_root.
Print Assumptions import_owned_nonterminal_advance_retains_the_wire_root_and_origin.
Print Assumptions import_owned_leaf_only_exhaustion_retains_all_owner_coordinates.
Print Assumptions import_owned_singleton_advance_retains_the_exact_original_occurrence.
Print Assumptions import_owned_advance_preserves_its_authenticated_origin.
Print Assumptions import_located_collection_preserves_all_cursor_results.
Print Assumptions import_located_zero_skip_slice_is_a_page.
Print Assumptions import_located_collection_has_exact_step_occurrences.
Print Assumptions import_located_anchor_has_exact_occurrences.
Print Assumptions import_located_cursor_collector_returns_the_operational_occurrences.
Print Assumptions import_located_slice_has_complete_witnesses.
Print Assumptions import_located_cursor_has_complete_witnesses.
Print Assumptions import_owned_location_erasure_preserves_origin_errors_and_reads.
Print Assumptions import_owned_collector_authenticates_its_returned_locations.
Print Assumptions import_actual_owned_collector_authenticates_locations_before_writes.
Print Assumptions import_actual_owned_collector_preserves_the_same_locations_after_commit.
Print Assumptions import_history_byte_extension_preserves_checked_reads.
Print Assumptions import_owned_locations_survive_later_history_extensions.
Print Assumptions import_owned_preparation_checks_the_returned_list_before_any_commit.
Print Assumptions import_invalid_owned_page_has_no_attempt_writes.
Print Assumptions import_failed_owned_commit_never_advances_the_cursor.
Print Assumptions import_failed_cold_commit_keeps_history_and_the_previous_owner.
Print Assumptions import_owned_commit_success_requires_validation_and_both_commits.
Print Assumptions import_owned_commit_connects_actual_reads_to_exact_typed_consumption.
Print Assumptions import_owned_receipt_consumption_survives_compatible_writes.
Print Assumptions import_history_read_consumes_exactly_the_next_record.
Print Assumptions import_tape_rejection_cannot_be_replaced_by_a_later_result.
Print Assumptions import_tape_stack_refines_exact_stack_evaluation.
Print Assumptions import_tape_step_refines_exact_step_evaluation.
Print Assumptions import_tape_slice_refines_exact_slice_evaluation.
Print Assumptions import_prepared_observed_reader_equals_overlay_reader.
Print Assumptions import_tape_cursor_refines_operational_export.
Print Assumptions import_checked_tape_attempt_consumes_the_complete_invocation.
Print Assumptions import_history_first_callback_has_an_actual_preparation_prefix.
Print Assumptions import_checked_actual_tape_has_preparation_and_exact_export.
Print Assumptions import_checked_actual_tape_cannot_hide_an_unsuccessful_callback.
Print Assumptions import_checked_actual_tape_derives_its_final_checked_overlay.
Print Assumptions import_tape_stack_never_exhausts_path_derived_fuel.
Print Assumptions import_tape_step_never_returns_an_unclassified_read_failure.
Print Assumptions import_tape_slice_never_exhausts_derived_fuel.
Print Assumptions import_history_trace_retains_every_physical_result.
Print Assumptions import_history_trace_derives_observation_origins.
Print Assumptions import_history_trace_records_exact_read_states.
Print Assumptions import_history_trace_reads_each_key_once.
Print Assumptions import_history_trace_records_each_logical_lookup.
Print Assumptions import_prepared_history_rows_have_successful_compatibility_observations.
Print Assumptions import_history_overlay_never_hides_unread_or_failed_received_keys.
Print Assumptions import_checked_history_access_has_observed_byte_origin.
Print Assumptions import_history_cache_growth_preserves_successful_logical_reads.
Print Assumptions import_history_logical_trace_has_exact_successful_final_view.
Print Assumptions import_history_trace_exposes_only_physically_observed_checked_bytes.
Print Assumptions import_history_trace_preserves_all_successfully_observed_bytes.
Print Assumptions import_history_checked_bytes_are_current_or_await_received_absence_comparison.
Print Assumptions import_successful_history_batch_has_both_checked_stages.
Print Assumptions import_history_batch_commit_can_reuse_preflight_authentication.
Print Assumptions import_failed_history_batch_preserves_the_entire_commit_store.
Print Assumptions import_history_batch_preserves_all_existing_bytes.
Print Assumptions import_history_batch_writes_only_authenticated_received_bytes.
Print Assumptions import_history_batch_preserves_every_unreceived_key.
Print Assumptions import_history_batch_rechecks_stale_absence_without_overwriting.
Print Assumptions import_history_batch_requires_successful_prior_observations.
Print Assumptions import_history_batch_rejects_unread_or_failed_received_keys.
Print Assumptions import_history_batch_rejects_conflicting_duplicates_atomically.
Print Assumptions import_history_batch_storage_failure_discards_every_staged_row.
Print Assumptions import_valid_history_batch_accepts_compatible_current_bytes.
Print Assumptions import_history_batch_has_actual_successful_read_witnesses.
Print Assumptions import_history_commit_preserves_every_successful_callback.
Print Assumptions import_physical_history_extension_preserves_the_decoded_projection.
Print Assumptions import_observed_history_batch_preserves_joint_history_and_cold_bindings.
Print Assumptions import_observed_history_batch_extends_the_joint_storage_run.
Print Assumptions import_observed_history_and_cold_batches_refine_a_consuming_scan_write.
Print Assumptions import_observed_history_and_cold_batches_preserve_every_consumable_root.
Print Assumptions import_actual_history_commit_derives_tape_reader_agreement.
Print Assumptions import_accepted_page_after_history_commit_has_the_same_operational_export.
Print Assumptions import_observation_trace_preserves_exact_read_states.
Print Assumptions import_observation_trace_derives_every_observation.
Print Assumptions import_observation_trace_retains_every_read_including_failures.
Print Assumptions import_observation_trace_reads_each_physical_location_once.
Print Assumptions import_accepted_physical_batch_has_read_evidence_for_each_alias.
Print Assumptions import_physical_batch_never_treats_unread_or_failed_aliases_as_absent.
Print Assumptions import_required_failed_record_prevents_later_commit.
Print Assumptions import_recorded_bytes_match_the_commit_state_without_a_common_read_snapshot.
Print Assumptions import_received_rows_with_actual_read_trace_preserve_bytes_provenance_and_typed_consumption.
Print Assumptions import_observed_batches_ignore_untouched_observation_values.
Print Assumptions import_received_row_has_exact_authorization.
Print Assumptions import_accepted_received_occurrence_has_an_original_row.
Print Assumptions import_accepted_received_page_has_exact_cold_key_coverage.
Print Assumptions import_received_rows_cannot_hide_invalid_duplicates.
Print Assumptions import_received_page_acceptance_is_permutation_invariant.
Print Assumptions import_received_permutations_preserve_decoded_maps_not_trailer_bytes.
Print Assumptions import_received_batch_establishes_every_authorized_occurrence.
Print Assumptions import_canonical_cursor_context_reaches_guarded_cold_consumption.
Print Assumptions import_received_history_check_authenticates_bytes.
Print Assumptions import_staged_history_row_preserves_observed_bytes.
Print Assumptions import_staged_history_row_has_authenticated_binding.
Print Assumptions import_history_overlay_preserves_every_observed_binding.
Print Assumptions import_history_overlay_authenticates_every_received_row.
Print Assumptions import_history_overlay_does_not_change_unreceived_keys.
Print Assumptions import_history_overlay_rejects_conflicting_duplicate_rows.
Print Assumptions import_accepted_history_row_order_does_not_change_the_overlay.
Print Assumptions import_history_overlay_preserves_nonabsent_observations.
Print Assumptions import_prepared_history_rows_are_initially_compatible_and_consistent.
Print Assumptions import_valid_compatible_consistent_history_rows_can_be_prepared.
Print Assumptions import_successful_history_order_implies_every_permutation_succeeds.
Print Assumptions import_prepared_interleaved_reply_has_canonical_coverage.
Print Assumptions import_checked_cursor_reply_preserves_exact_occurrences_and_singleton_origin.
Print Assumptions import_accepted_reply_matches_checked_export.
Print Assumptions import_missing_or_extra_received_key_rejects.
Print Assumptions import_forged_continuation_rejects.
Print Assumptions import_wrong_requested_path_rejects.
Print Assumptions import_overlay_traversal_has_checked_byte_evidence.
Print Assumptions import_checked_overlay_reads_survive_compatible_observations.
Print Assumptions import_history_paths_compose.
Print Assumptions import_frame_spine_authenticates_all_frames.
Print Assumptions import_step_annotations_erase_exactly.
Print Assumptions import_history_step_authenticates_next_singleton_origin.
Print Assumptions import_located_step_has_authenticated_occurrences.
Print Assumptions import_located_page_erases_without_changing_budget_or_stack.
Print Assumptions import_every_page_admits_occurrence_annotations.
Print Assumptions import_located_page_authenticates_every_occurrence.
Print Assumptions import_interleaved_page_retains_authenticated_occurrence_annotations.
Print Assumptions import_interleaved_cursor_export_preserves_starting_reads.
Print Assumptions import_located_step_has_complete_occurrences.
Print Assumptions import_located_page_has_complete_occurrences.
Print Assumptions import_skipped_slice_has_complete_occurrence_annotations.
Print Assumptions import_cursor_export_has_complete_occurrence_annotations.
Print Assumptions import_last_occurrence_has_exact_position.
Print Assumptions import_exhausted_cursor_keeps_exact_last_occurrence_origin.
Print Assumptions import_occurrence_checks_cover_every_occurrence.
Print Assumptions import_cold_occurrence_success_is_exact.
Print Assumptions import_accepted_occurrence_has_consumable_payload.
Print Assumptions import_one_payload_cannot_satisfy_conflicting_occurrence_kinds.
Print Assumptions import_missing_or_failed_occurrence_cannot_be_accepted.
Print Assumptions import_encoded_alias_guard_preserves_malformed_presence.
Print Assumptions import_guarded_encoded_insert_preserves_bytes_and_resolves_the_inserted_leaf.
Print Assumptions import_arbitrary_encoded_attempts_preserve_bytes_and_logical_bindings.
Print Assumptions import_interleaved_encoded_alias_reads_preserve_the_decoded_leaf.
Print Assumptions import_authenticated_encoded_commit_establishes_the_consuming_read.
Print Assumptions import_encoded_attempt_histories_preserve_all_readable_roots.
Print Assumptions import_checked_observations_transfer_the_commit_guard.
Print Assumptions import_failed_observed_attempt_preserves_the_commit_store.
Print Assumptions import_changed_alias_observation_prevents_commit.
Print Assumptions import_observed_attempt_preserves_concurrent_unrelated_keys.
Print Assumptions import_arbitrary_observed_attempts_refine_guarded_runs.
Print Assumptions import_stale_alias_preflight_permits_conflicting_target_only_commits.
Print Assumptions import_failed_encoded_batch_preserves_the_entire_commit_store.
Print Assumptions import_checked_batch_observations_transfer_staging.
Print Assumptions import_matched_valid_batch_cannot_fail_its_commit_state_guards.
Print Assumptions import_observed_batches_preserve_definite_rollback_and_guarded_progress.
Print Assumptions import_observed_batch_extends_the_joint_storage_run.
Print Assumptions import_interleaved_history_and_cold_batches_preserve_both_binding_domains.
Print Assumptions import_history_and_cold_commits_preserve_every_consumable_root.
Print Assumptions import_history_and_cold_commits_refine_a_consuming_scan_write.
Print Assumptions import_conflicting_repeated_batch_rows_never_publish_a_staged_prefix.
Print Assumptions import_compatible_repeated_batch_rows_preserve_the_first_encoding.
Print Assumptions import_parsed_leaf_hash_uses_the_exact_payload_frame.
Print Assumptions import_completed_consuming_scan_establishes_consumable_closure.
Print Assumptions import_completion_cannot_hide_a_failed_nested_decoder.
Print Assumptions import_authenticated_guarded_insertion_establishes_consuming_read.
Print Assumptions import_skip_typed_consumption_allows_unsafe_completion.
Print Assumptions import_arbitrary_batches_preserve_all_consumable_roots.
Print Assumptions import_guarded_batches_preserve_typed_split_readers.
Print Assumptions import_completed_interleaved_scan_establishes_closure.
Print Assumptions import_contextual_children_account_for_every_edge.
Print Assumptions import_history_child_retains_occurrence_context.
Print Assumptions import_cold_child_kind_comes_from_occurrence_path.
Print Assumptions import_failed_batch_does_not_commit_its_staged_prefix.
Print Assumptions import_arbitrary_batches_preserve_exact_bindings_without_global_agreement.
Print Assumptions import_arbitrary_batches_preserve_closed_roots_without_global_agreement.
Print Assumptions import_arbitrary_batches_preserve_split_readers_without_global_agreement.
Print Assumptions import_arbitrary_page_composition_preserves_leaves.
Print Assumptions import_arbitrary_page_composition_preserves_history.
Print Assumptions import_arbitrary_pages_preserve_each_history_budget.
Print Assumptions import_leaf_only_page_remains_nonempty.
Print Assumptions import_history_page_split_preserves_every_occurrence.
Print Assumptions import_history_page_split_respects_budget.
Print Assumptions import_positive_history_budget_makes_progress.
Print Assumptions import_history_page_remainder_requires_full_occurrence_budget.
Print Assumptions import_wire_node_acceptance_characterization.
Print Assumptions import_unique_slots_derive_node_capacity.
Print Assumptions import_node_encoded_length_is_bounded.
Print Assumptions import_decoded_record_order_retains_original_input.
Print Assumptions import_decoded_record_order_preserves_any_hash.
Print Assumptions import_wire_projection_ignores_unique_record_order.
Print Assumptions import_wire_projection_has_exactly_256_slots.
Print Assumptions import_wire_projection_retains_every_record.
Print Assumptions import_32_byte_storage_keys_do_not_alias.
Print Assumptions import_closure_mapping_retains_original_input.
Print Assumptions import_raw_hash_factors_through_closure_mapping.
Print Assumptions import_history_mapping_retains_occurrence_context.
Print Assumptions import_leaf_mapping_retains_occurrence_kind.
Print Assumptions import_cursor_acceptance_characterization.
Print Assumptions import_cursor_decode_encode_round_trip.
Print Assumptions import_cursor_encoding_is_injective.
Print Assumptions import_accepted_cursor_has_exact_shape.
Print Assumptions import_accepted_cursor_has_fixed_width_words.
Print Assumptions import_accepted_cursor_preserves_root_and_carrier.
Print Assumptions import_checked_wire_and_closure_history_reads_correspond.
Print Assumptions import_path_resolution_characterization.
Print Assumptions import_history_path_is_deterministic.
Print Assumptions import_cursor_path_validation_characterization.
Print Assumptions import_valid_empty_resume_binds_carrier_to_root.
Print Assumptions import_valid_cursor_target_has_authenticated_bytes.
Print Assumptions import_compatible_wire_writes_extend_checked_reader.
Print Assumptions import_interleaved_path_has_final_view_witness.
Print Assumptions import_concurrent_path_resolution_preserves_selected_target.
Print Assumptions import_resolved_path_survives_writes_after_final_read.
Print Assumptions import_stack_builder_characterization.
Print Assumptions import_history_stack_frames_have_exact_reads.
Print Assumptions import_stack_reconstruction_preserves_carrier.
Print Assumptions import_interleaved_stack_has_final_view_witness.
Print Assumptions import_reconstructed_stack_survives_writes_after_final_read.
Print Assumptions import_parent_frame_retains_exactly_later_siblings.
Print Assumptions import_next_entry_resumes_at_exact_parent_successor.
Print Assumptions import_export_step_preserves_complete_trace.
Print Assumptions import_export_run_preserves_complete_trace.
Print Assumptions import_page_execution_matches_history_occurrence_split.
Print Assumptions import_page_execution_respects_history_budget.
Print Assumptions import_interleaved_export_has_exact_final_view_run.
Print Assumptions import_interleaved_export_and_trailing_writes_preserve_occurrences.
Print Assumptions import_slice_execution_matches_history_skip_and_take.
Print Assumptions import_export_exhaustion_requires_an_empty_stack.
Print Assumptions import_taking_step_strictly_reduces_export_potential.
Print Assumptions import_skipping_step_strictly_reduces_export_potential.
Print Assumptions import_missing_child_is_not_positive_budget_completion.
Print Assumptions import_page_adapter_preserves_operational_leaf_occurrences.
Print Assumptions import_page_adapter_preserves_operational_history_occurrences.
Print Assumptions import_anchored_export_matches_exact_skip_and_take.
Print Assumptions import_cursor_initial_frames_have_matching_reads.
Print Assumptions import_cursor_export_respects_history_budget.
Print Assumptions import_step_evaluation_characterization.
Print Assumptions import_evaluated_read_failure_has_exact_witness.
Print Assumptions import_successful_step_preserves_frame_coherence.
Print Assumptions import_evaluation_never_exhausts_its_derived_fuel.
Print Assumptions import_bounded_slice_returns_success_or_read_failure.
Print Assumptions import_bounded_slice_success_characterization.
Print Assumptions import_successful_slices_are_deterministic.
Print Assumptions import_bounded_evaluation_respects_history_budget.
Print Assumptions import_bounded_evaluation_has_exact_occurrence_split.
Print Assumptions import_slice_error_has_a_reachable_failed_read.
Print Assumptions import_reported_read_failure_is_not_fabricated.
Print Assumptions import_interleaved_slice_has_exact_final_view_page.
Print Assumptions import_interleaved_slice_matches_final_evaluator.
Print Assumptions import_interleaved_slice_and_trailing_writes_preserve_page_result.
Print Assumptions import_interleaved_cursor_export_has_exact_final_view.
Print Assumptions import_interleaved_cursor_export_preserves_its_history_budget.
Print Assumptions import_interleaved_invocation_preserves_existing_reader_bindings.
Print Assumptions import_wire_success_preserves_exact_occurrences.
Print Assumptions import_wire_success_has_canonical_next_cursor.
Print Assumptions import_wire_adapter_never_changes_errors_to_success.
Print Assumptions import_wire_bounded_execution_cannot_report_fuel_exhaustion.
Print Assumptions import_wire_bounded_execution_preserves_history_limit.
Print Assumptions import_wire_budget_metadata_is_independent_of_entries.
Print Assumptions import_wire_rejects_unrepresentable_budget_prefix.
Print Assumptions import_leaf_only_terminal_page_retains_every_leaf.
Print Assumptions import_exhausted_singleton_retains_exact_raw_history_key.
Print Assumptions import_wire_adapter_preserves_interleaved_results.
Print Assumptions import_unavailable_classification_requires_initial_observation.
Print Assumptions import_root_storage_failure_cannot_be_unavailability.
Print Assumptions import_invalid_root_payload_cannot_be_unavailability.
Print Assumptions import_empty_wire_response_does_not_identify_availability.
Print Assumptions import_operational_step_preserves_frame_spine.
Print Assumptions import_frame_spine_with_fresh_top_reconstructs_exactly.
Print Assumptions import_cursor_export_final_position_reconstructs_exactly.
Print Assumptions import_interleaved_cursor_export_next_cursor_has_exact_residual_stack.
Print Assumptions import_every_step_strictly_advances_position.
Print Assumptions import_nonterminal_cursor_export_changes_its_cursor.
Print Assumptions import_nonterminal_interleaved_cursor_export_changes_its_cursor.
Print Assumptions import_available_root_has_captured_authenticated_bytes.
Print Assumptions import_deduplicated_payloads_cover_exact_occurrence_keys.
Print Assumptions import_missing_payload_cannot_be_silently_omitted.
Print Assumptions import_independent_payload_orders_preserve_same_key_set.
Print Assumptions import_interleaved_payload_loading_preserves_observed_bindings.
Print Assumptions import_interleaved_payload_loading_matches_final_view.
Print Assumptions import_interleaved_payload_loading_preserves_exact_coverage.
Print Assumptions import_empty_resume_and_start_have_distinct_export_behavior.
Print Assumptions unmatched_introduction_costs_zero.
Print Assumptions committed_comm_costs_exactly_one.
Print Assumptions trigger_side_does_not_change_cost.
Print Assumptions join_arity_does_not_multiply_cost.
Print Assumptions comm_trace_cost_is_comm_count.
Print Assumptions comm_trace_cost_permutation_invariant.
Print Assumptions replaying_same_comm_trace_has_same_cost.
Print Assumptions rejected_comm_is_atomic.
Print Assumptions funded_comm_debits_before_commit.
Print Assumptions rejected_event_is_state_atomic.
Print Assumptions admitted_event_debits_exactly.
Print Assumptions debit_preserves_unselected_purse.
Print Assumptions explicit_regions_do_not_debit_ambient_purse.
Print Assumptions debit_conserves_each_purse.
Print Assumptions admitted_settlement_conserves.
Print Assumptions plan_permutation_preserves_authority.
Print Assumptions replay_preserves_authority.
Print Assumptions replay_preserves_purse_debit.
Print Assumptions captured_snapshot_is_valid.
Print Assumptions root_mismatch_rejects.
Print Assumptions proposer_mismatch_rejects.
Print Assumptions stale_balance_rejects.
Print Assumptions replay_runtime_snapshot_rejects.
Print Assumptions late_snapshot_rejects.
Print Assumptions replay_capture_refines_play.
Print Assumptions successful_replay_settles_actual_fuel.
Print Assumptions selected_play_prefix_replays.
Print Assumptions replay_consumes_exact_certificate_prefix.
Print Assumptions independent_replay_sessions_do_not_share_cursor.
Print Assumptions exact_depletion_replay_example.
Print Assumptions continuation_requires_outer_event.
Print Assumptions cross_deploy_slot_identity_is_replay_stable.
Print Assumptions full_guilty_confiscation_is_rejected.
Print Assumptions burned_redemption_conserves_canonical_rev.
Print Assumptions burned_redemption_removes_circulating_claims.
Print Assumptions failed_evaluation_publishes_nothing.
Print Assumptions unauthorized_generation_is_effect_free.
Print Assumptions full_guilty_penalty_is_effect_free.
Print Assumptions exact_retry_is_idempotent.
Print Assumptions conflicting_retry_is_effect_free.
Print Assumptions vindication_restores_exact_phase.
Print Assumptions guilty_restores_exact_phase.
Print Assumptions resolution_conserves_canonical_rev.
Print Assumptions resolution_preserves_physical_custody.
Print Assumptions distinct_validator_resolutions_commute.
Print Assumptions redemption_preserves_mint_ledger.
Print Assumptions redemption_preserves_vault_balance.
Print Assumptions redemption_removes_only_the_target_halt.
Print Assumptions redemption_cannot_remint_recorded_epoch.
Print Assumptions redemption_enables_exactly_one_fresh_epoch_credit.
Print Assumptions redemption_fresh_epoch_replay_is_idempotent.
Print Assumptions atomic_join_debits_all_or_none.
Print Assumptions bound_authority_is_excluded_from_static_capacity.
Print Assumptions resolved_authority_is_static.
Print Assumptions runtime_resolution_eliminates_bound_levels.
Print Assumptions physically_admissible_prevents_double_capacity.
Print Assumptions physical_settlement_conserves.
Print Assumptions direct_wallet_authorization_exact.
Print Assumptions direct_wallet_authorization_rejects_unsigned_custody.
Print Assumptions direct_wallet_authorization_permutation.
Print Assumptions snapshot_rows_match_exact.
Print Assumptions snapshot_rows_reject_substitution.
Print Assumptions snapshot_rows_permutation.
Print Assumptions physical_draw_is_permutation_invariant.
Print Assumptions stack_settlement_preserves_authority.
Print Assumptions physical_alias_does_not_merge_stack_authority.
Print Assumptions per_lane_capacity_can_double_count_one_physical_purse.
Print Assumptions new_bound_slot_becomes_the_persisted_continuation_authority.
Print Assumptions replay_preserves_the_resolved_slot_identity.
Print Assumptions deterministic_parallel_reduction_end_to_end.
Print Assumptions persistent_path_append_projection.
Print Assumptions persistent_child_path_projection.
Print Assumptions persistent_path_append_allocates_one_node.
Print Assumptions persistent_path_order_refines_sequence_order.
Print Assumptions equal_path_projections_preserve_all_comparisons.
Print Assumptions reserve_success_is_conserving.
Print Assumptions settlement_requires_complete_reservation.
Print Assumptions settlement_is_conserving_and_refunds_exactly.
Print Assumptions mint_is_the_only_supply_growth.
Print Assumptions independent_credit_is_unbacked.
Print Assumptions lollipop_reservation_is_all_or_nothing.
Print Assumptions lollipop_insufficient_continuation_payer_rejects_atomically.
(* Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):
   AtomicVaultSettlementRefinement retired with its code. The retired queries were:
   [Print Assumptions native_apply_refines_reserve_then_settle.]
   [Print Assumptions native_apply_success_is_visible_and_conserving.]
   [Print Assumptions native_apply_insufficient_bound_has_no_result.]
   [Print Assumptions native_apply_rejects_realized_over_bound.]
   [Print Assumptions aggregate_native_apply_is_order_independent.]
   [Print Assumptions aggregate_native_apply_rejects_overdraw.]
   [Print Assumptions complete_funding_implies_protocol_only_funding.]
   [Print Assumptions migrated_recovery_fixture_complete_boundary.] *)
Print Assumptions pre_state_materialized_before_snapshot.
Print Assumptions next_snapshot_pre_state_is_materialized.
Print Assumptions all_snapshots_use_ordinary_runtime.
Print Assumptions accepted_post_state_is_exact.
Print Assumptions independent_validator_replay_agrees.
Print Assumptions eager_second_snapshot_is_not_materialized_by_genesis.
Print Assumptions replay_runtime_is_not_an_ordinary_snapshot_source.
Print Assumptions outer_address_is_canonical.
Print Assumptions slot_address_is_canonical.
Print Assumptions located_addresses_are_injective.
Print Assumptions public_addresses_are_not_draw_capabilities.
Print Assumptions public_address_alone_never_authorizes_draw.
Print Assumptions retained_slot_capability_authorizes_draw.
Print Assumptions funding_success_is_exact.
Print Assumptions funding_success_is_conserving.
Print Assumptions funding_success_is_not_minting.
Print Assumptions insufficient_sponsor_rejects_both_purses_atomically.
Print Assumptions continuation_activation_requires_prior_funding.
Print Assumptions continuation_activation_requires_gateway_authentication.
Print Assumptions continuation_activation_requires_outer_authority.
Print Assumptions fully_authorized_continuation_activates.
Print Assumptions settlement_requires_prior_funding.
Print Assumptions settlement_requires_gateway_authentication.
Print Assumptions settlement_requires_outer_authority.
Print Assumptions settlement_requires_retained_slot_capability.
Print Assumptions insufficient_outer_purse_rejects_atomically.
Print Assumptions insufficient_slot_purse_rejects_atomically.
Print Assumptions outer_realized_over_bound_rejects_atomically.
Print Assumptions slot_realized_over_bound_rejects_atomically.
Print Assumptions insufficient_gateway_fee_rejects_atomically.
Print Assumptions settlement_success_is_component_exact.
Print Assumptions settlement_success_refunds_both_unused_bounds.
Print Assumptions settlement_success_is_conserving.
Print Assumptions wallet_funding_then_lollipop_is_conserving.
Print Assumptions wallet_funding_then_lollipop_is_component_exact.
Print Assumptions replay_uses_identical_staged_settlement.
Print Assumptions unresolved_templates_fail_closed.
Print Assumptions complete_templates_compile.
Print Assumptions authenticated_install_binds_pos_generator.
Print Assumptions unauthorized_transfer_is_effect_free.
Print Assumptions authenticated_transfer_moves_exactly_one.
Print Assumptions transfer_conserves_custody.
Print Assumptions literal_placeholder_denies_the_authenticated_generator.
Print Assumptions candidate_stack_does_not_inflate_creator_preflight_capacity.
Print Assumptions certification_execution_replay_share_authenticated_environment.
Print Assumptions empty_certification_environment_diverges_on_deployer_identity.
Print Assumptions worklist_solutions_refine_recursive.
Print Assumptions worklist_first_preserves_canonical_candidate_order.
Print Assumptions worklist_success_is_recursive_success.
Print Assumptions worklist_failure_is_recursive_failure.
Print Assumptions storage_preserves_complete_payload.
Print Assumptions free_capture_preserves_complete_payload.
Print Assumptions execution_preserves_complete_payload.
Print Assumptions replay_preserves_complete_payload.
Print Assumptions free_capture_preserves_authority.
Print Assumptions free_capture_preserves_stack_order.
Print Assumptions free_capture_preserves_conditionals.
(* Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):
   SettlementMergeVisibility retired with its code. The retired queries were:
   [Print Assumptions settlement_pop_is_event_visible.]
   [Print Assumptions replay_reproduces_settlement_removal.]
   [Print Assumptions same_linear_instance_conflicts.]
   [Print Assumptions distinct_linear_instances_do_not_conflict.]
   [Print Assumptions soft_checkpoint_returns_current_segment.]
   [Print Assumptions soft_checkpoint_clears_active_segment.]
   [Print Assumptions consecutive_soft_checkpoints_are_disjoint.]
   [Print Assumptions checkpoint_segments_reconstruct_execution_trace.]
   [Print Assumptions settlement_extends_trace_prefix.] *)
Print Assumptions realized_authority_never_exceeds_structural_demand.
Print Assumptions runtime_unit_has_zero_demand.
Print Assumptions runtime_unit_is_left_neutral.
Print Assumptions runtime_unit_is_right_neutral.
Print Assumptions concurrent_scope_entry_is_order_independent.
Print Assumptions first_scope_exit_preserves_other_owner_a.
Print Assumptions first_scope_exit_preserves_other_owner_b.
Print Assumptions final_scope_exit_deactivates_accounting.
Print Assumptions duplicate_stack_transfer_is_rejected_atomically.
Print Assumptions underfunded_stack_transfer_is_rejected_atomically.
Print Assumptions funded_fresh_stack_transfer_is_exact.
Print Assumptions funded_stack_transfer_conserves.
Print Assumptions funded_stack_transfer_produces_every_debited_cell.
Print Assumptions funded_stack_transfer_records_one_fresh_event.
Print Assumptions stack_transfer_is_all_or_none.
Print Assumptions replay_stack_transfer_is_identical.
Print Assumptions authorized_mint_is_the_only_supply_increase.
Print Assumptions book_charge_app.
Print Assumptions commit_reorders_the_same_births.
Print Assumptions materialization_preserves_unique_identities.
Print Assumptions materialization_histories_preserve_unique_identities.
Print Assumptions each_materialized_cell_requires_enclosing_funding.
Print Assumptions materialization_step_conserves_each_payer.
Print Assumptions arbitrary_materialization_histories_conserve_each_payer.
Print Assumptions duplicate_materialization_cannot_prepare.
Print Assumptions underfunded_materialization_cannot_prepare.
Print Assumptions empty_payload_cannot_prepare.
Print Assumptions preparation_keeps_exact_payload_and_no_committed_birth.
Print Assumptions commit_publishes_exact_reserved_payload.
Print Assumptions immediate_abort_restores_each_payer.
Print Assumptions fresh_funded_payload_can_commit.
Print Assumptions installed_birth_preserves_exact_order.
Print Assumptions installation_preserves_other_stacks.
Print Assumptions consumption_after_birth_preserves_ordered_suffix.
Print Assumptions committed_birth_installation_cannot_overwrite.
Print Assumptions committed_birth_cannot_be_installed_twice.
Print Assumptions not_yet_born_stack_cannot_fund_an_event.
Print Assumptions resolved_positions_match_each_required_event.
Print Assumptions fold_max_precedes_iff.
Print Assumptions readiness_iff_all_required_positions_precede.
Print Assumptions every_birth_event_precedes_ready_use.
Print Assumptions preceding_events_resolve.
Print Assumptions readiness_iff_all_required_events_precede.
Print Assumptions birth_readiness_ignores_required_event_order.
Print Assumptions missing_birth_event_prevents_use.
Print Assumptions empty_birth_event_list_prevents_use.
Print Assumptions creation_event_cannot_use_its_new_stack.
Print Assumptions first_event_after_completion_is_ready.
Print Assumptions readiness_is_monotone_after_completion.
Print Assumptions causal_histories_refine_ordered_consumption.
Print Assumptions causal_histories_preserve_exact_suffix.
Print Assumptions causal_step_rejects_premature_birth_use.
Print Assumptions global_precheck_rejects_unknown_unused_stack.
Print Assumptions global_precheck_rejects_missing_unused_birth_event.
Print Assumptions global_precheck_rejects_empty_unused_stack.
Print Assumptions validated_histories_preserve_exact_suffix.
Print Assumptions initial_credit_iff_genesis_allocation.
Print Assumptions fresh_bond_no_protocol_credit.
Print Assumptions rebond_no_protocol_credit.
Print Assumptions successful_fresh_bond_starts_generation_zero.
Print Assumptions successful_rebond_increments_generation_once.
Print Assumptions bond_transition_has_no_issuance_arbitrage.
Print Assumptions activation_does_not_credit.
Print Assumptions epoch_credit_requires_boundary.
Print Assumptions epoch_credit_requires_active.
Print Assumptions epoch_credit_requires_not_halted.
Print Assumptions epoch_credit_exactly_epoch_phlogiston.
Print Assumptions ordinary_epoch_preserves_generation.
Print Assumptions duplicate_epoch_issuance_is_effect_free.
Print Assumptions withdrawal_does_not_credit.
Print Assumptions withdrawal_settlement_conserves_custody.
Print Assumptions slash_does_not_credit.
Print Assumptions genesis_plus_epoch_issuance_is_exact.
Print Assumptions play_replay_issuance_deterministic.
Print Assumptions failed_epoch_close_is_identity.
Print Assumptions failed_close_preserves_balances.
Print Assumptions failed_close_preserves_receipts.
Print Assumptions failed_close_preserves_rewards.
Print Assumptions failed_close_preserves_withdrawals.
Print Assumptions failed_close_preserves_active_set.
Print Assumptions stage_one_success.
Print Assumptions stage_batch_all_success.
Print Assumptions credit_success_balance.
Print Assumptions all_success_total_balance.
Print Assumptions credit_success_completes.
Print Assumptions all_success_completes.
Print Assumptions successful_close_credits_each_eligible_exactly_once.
Print Assumptions commit_requires_all_eligible_mints.
Print Assumptions authorized_supply_delta_is_exact.
Print Assumptions zero_epoch_issuance_is_completed_noop.
Print Assumptions ineligible_validator_is_unchanged.
Print Assumptions at_most_one_credit_per_validator_epoch.
Print Assumptions disjoint_validator_mints_commute.
Print Assumptions failed_retry_from_same_prestate_is_deterministic.
Print Assumptions play_replay_epoch_close_agree.
Print Assumptions epoch_zero_bootstrap_advances.
Print Assumptions epoch_one_bootstrap_advances.
Print Assumptions later_unminted_epoch_is_a_gap.
Print Assumptions completed_epoch_is_a_noop_decision.
Print Assumptions immediate_successor_advances.
Print Assumptions skipped_successor_is_a_gap.
Print Assumptions accepted_advance_is_monotonic.
Print Assumptions accepted_advance_has_no_gap.
Print Assumptions frontier_gap_rejects_without_state_change.
Print Assumptions failed_batch_preserves_frontier_and_state.
Print Assumptions successful_batch_advances_exactly_once.
Print Assumptions zero_issuance_advances_after_complete_batch.
Print Assumptions completed_epoch_preserves_frontier.
Print Assumptions restart_preserves_frontier.
Print Assumptions lifecycle_update_preserves_frontier.
Print Assumptions sibling_selection_keeps_one_complete_state.
Print Assumptions sibling_selection_never_composes_frontiers.
Print Assumptions frontier_storage_is_constant.
Print Assumptions play_replay_frontier_agreement.
Print Assumptions certified_partition_is_complete.
Print Assumptions certified_partition_is_pairwise_disjoint.
Print Assumptions certified_classes_preserve_canonical_order.
Print Assumptions certified_root_chain_matches_admitted_order.
Print Assumptions canonical_window_uses_raw_user_prefix.
Print Assumptions publication_uses_one_certified_generation.
Print Assumptions failed_checkpoint_publishes_nothing.
Print Assumptions failed_checkpoint_settles_nothing.
Print Assumptions failed_checkpoint_drains_nothing.
Print Assumptions deferred_candidates_are_not_terminal.
Print Assumptions retry_step_strictly_decreases.
Print Assumptions retry_relation_is_well_founded.
Print Assumptions preparation_is_capacity_conserving_and_invisible.
Print Assumptions byte_rejection_after_preparation_restores_exact_state.
Print Assumptions commit_after_visible_produce_is_complete_and_conserving.
Print Assumptions preparation_cannot_oversubscribe_capacity.
Print Assumptions abort_preserves_unrelated_commit.
Print Assumptions enclosing_deploy_failure_restores_linear_capacity.
Print Assumptions enclosing_deploy_failure_preserves_attempted_byte_cost.
Print Assumptions every_matched_produce_is_causally_extracted.
Print Assumptions matched_produces_precede_their_comm.
Print Assumptions parser_failure_cannot_reuse_prior_witness.
Print Assumptions reducer_failure_retains_exact_attempted_work.
Print Assumptions rejected_play_restores_its_base_state.
Print Assumptions rejected_replay_restores_its_base_state.
Print Assumptions rejected_replay_discards_its_prevalidation_checkpoint.
Print Assumptions rollback_preserves_attempted_work.
Print Assumptions rejected_replay_publishes_no_mergeable_evidence.
Print Assumptions accepted_replay_publishes_mergeable_evidence.
Print Assumptions published_mergeable_evidence_requires_final_state_match.
Print Assumptions complete_key_is_injective.
Print Assumptions distinct_pre_states_have_distinct_keys.
Print Assumptions distinct_post_states_have_distinct_keys.
Print Assumptions distinct_creators_have_distinct_keys.
Print Assumptions distinct_sequences_have_distinct_keys.
Print Assumptions distinct_payloads_have_distinct_keys.
Print Assumptions legacy_key_alias_witness.
Print Assumptions local_replay_publishes_exact_evidence.
Print Assumptions peer_response_cannot_publish_evidence.
Print Assumptions peer_response_cannot_overwrite_local_replay.
Print Assumptions distinct_replays_preserve_both_entries.
Print Assumptions distinct_insertions_commute_pointwise.
Print Assumptions opposite_arrival_orders_agree_on_every_lookup.
Print Assumptions complete_key_deletion_removes_exact_execution.
Print Assumptions complete_key_deletion_preserves_distinct_execution.
Print Assumptions deletion_after_distinct_replays_preserves_survivor.
Print Assumptions deletion_is_idempotent.
Print Assumptions deletion_commutes_with_distinct_insertion_pointwise.
Print Assumptions retirement_requires_concrete_latest_witness.
Print Assumptions retirement_requires_every_safety_guard.
Print Assumptions vacuous_latest_guard_is_unsafe.
Print Assumptions full_dag_retirement_accepts_every_parent_path.
Print Assumptions main_spine_only_retirement_is_incomplete.
Print Assumptions initial_materialization_conserves.
Print Assumptions parent_reduction_requires_materialized_initial_purse.
Print Assumptions parent_reduction_conserves.
Print Assumptions nested_materialization_requires_parent_commit.
Print Assumptions nested_materialization_conserves.
Print Assumptions premature_parent_reduction_is_rejected.
Print Assumptions premature_nested_materialization_is_rejected.
Print Assumptions phased_evaluation_reaches_exact_state.
Print Assumptions reducer_scheduling_preference_is_irrelevant.
Print Assumptions phased_evaluation_conserves.
Print Assumptions replay_reproduces_materialization_and_reduction.
Print Assumptions authenticated_capacity_append_monotone.
Print Assumptions positive_backing_strictly_expands_capacity.
Print Assumptions authenticated_prefix_is_bounded_by_total.
Print Assumptions frontier_retry_count_is_finite.
Print Assumptions speculative_exhaustion_does_not_publish_state.
Print Assumptions discovered_backing_conserves_total_supply.
Print Assumptions candidate_created_supply_cannot_expand_prestate_capacity.
Print Assumptions replay_uses_the_same_authenticated_capacity.
Print Assumptions admitted_trace_fits_budget.
Print Assumptions introduction_consumes_no_comm_execution_unit.
Print Assumptions communication_consumes_one_execution_unit.
Print Assumptions communication_execution_unit_is_independent_of_join_arity.
Print Assumptions trigger_side_does_not_change_byte_debit.
Print Assumptions trigger_arrival_order_does_not_change_total_debit.
Print Assumptions join_transfer_includes_every_participant.
Print Assumptions adding_join_participant_adds_exact_transfer_cost.
Print Assumptions stable_persistent_identity_is_charged_once_across_retries.
Print Assumptions nonpersistent_identity_preserves_attempt_multiplicity.
Print Assumptions v1_debit_is_canonical_encoded_footprint.
Print Assumptions trace_debit_is_product_sum.
Print Assumptions trace_debit_permutation_invariant.
Print Assumptions persistent_introduction_is_charged_once_and_each_delivery_is_charged.
Print Assumptions peek_neither_charges_nor_refunds.
Print Assumptions rejected_byte_event_is_atomic.
Print Assumptions run_byte_trace_acceptance_is_exact.
Print Assumptions run_byte_trace_preserves_hard_ceiling.
Print Assumptions accepted_permutations_have_identical_settlement.
Print Assumptions replay_byte_trace_accepts_iff_exact.
Print Assumptions replay_acceptance_binds_event_kind_and_amount.
Print Assumptions replay_rejects_changed_event_kind.
Print Assumptions top_up_is_a_conserving_transfer.
Print Assumptions top_up_commutes_with_running_settlement.
Print Assumptions top_up_does_not_expand_inflight_reservation.
Print Assumptions empty_registry_resolves_to_deploy_payer.
Print Assumptions fallback_resolution_is_atomically_pinned.
Print Assumptions registered_resolution_returns_the_committed_payer.
Print Assumptions fallback_pin_rejects_a_late_conflicting_registration.
Print Assumptions inserted_introduction_authority_is_stable.
Print Assumptions same_payer_registration_is_idempotent.
Print Assumptions conflicting_registration_is_rejected_without_overwrite.
Print Assumptions deploy_reset_discards_every_registered_introduction_authority.
Print Assumptions authority_neutral_stack_keeps_storage_neutral_and_charges_sponsor.
Print Assumptions lollipop_receiver_introduction_charges_outer_not_continuation.
Print Assumptions continuation_created_introduction_charges_continuation.
Print Assumptions stored_interaction_authority_cannot_redirect_introduction_charge.
Print Assumptions unmetered_introduction_has_no_authority_debit.
Print Assumptions candidate_created_stack_cannot_supply_prestate_byte_capacity.
Print Assumptions single_cell_authority_settlement_matches_processed_trace.
Print Assumptions byte_trace_settlement_conserves_rev.
Print Assumptions byte_trace_refines_single_comm_execution.
Print Assumptions admitted_witness_is_funded.
Print Assumptions left_branch_fits_reservation.
Print Assumptions pointwise_funded_realized_is_funded.
Print Assumptions left_branch_fits_pointwise_max.
Print Assumptions pointwise_settlement_conserves.
Print Assumptions pointwise_refund_is_unused_reservation.
Print Assumptions exact_settlement_conserves.
Print Assumptions local_fault_never_slashes.
Print Assumptions validation_origin_independent.
Print Assumptions every_origin_replays_checkpoint_and_checks_bonds.
Print Assumptions finality_parent_permutation_invariant.
Print Assumptions genesis_allocation_total_permutation.
Print Assumptions permutation_genesis_replay_agrees.
Print Assumptions genesis_replay_agreement_preserves_admission.
Print Assumptions duplicate_genesis_allocations_combine.
Print Assumptions genesis_system_vault_funding_is_exact.
Print Assumptions committed_genesis_system_vault_funding_is_idempotent.
Print Assumptions genesis_system_vault_replay_agrees.
Print Assumptions admission_requires_verified_genesis.
Print Assumptions genesis_unit_execution_replay_agrees.
Print Assumptions genesis_unit_execution_rejects_funder_replay.
Print Assumptions capacity_exactly_characterizes_funding.
Print Assumptions exhausted_execution_cannot_be_certified.
Print Assumptions state_bound_certificate_funds_committed_cost.
Print Assumptions state_bound_chain_preserves_adjacent_roots.
Print Assumptions admitted_costs_are_funded.
Print Assumptions state_bound_exact_settlement_conserves.
Print Assumptions cost_accounted_calculus_is_gslt_with_oslf_logic.
Print Assumptions oslf_spatial_modal_logic_sound.
Print Assumptions sig_monoid_comm.
Print Assumptions sig_monoid_assoc.
Print Assumptions sig_monoid_unit_l.
Print Assumptions sig_monoid_unit_r.
Print Assumptions tok_concat_assoc.
Print Assumptions tok_concat_unit_r.
Print Assumptions token_size_concat.
Print Assumptions tok_concat_not_commutative.
Print Assumptions continuation_seal_is_cost_irrelevant.
Print Assumptions rule45_result_cost_independent_of_seal.
Print Assumptions subject_reduction_wrapping.
Print Assumptions no_leak_requires_token.
Print Assumptions admission_sig_algebra_valid_sound.
Print Assumptions admission_sig_algebra_scalar_policy_sound.
Print Assumptions admission_sig_algebra_quorum_sound.
(* DR-25: untyped-lambda R1-only cost instance (CAUntypedLambda + CAUntypedLambdaCI) *)
Print Assumptions lca_only_beta_r1.
Print Assumptions lca_contact_requires_token.
Print Assumptions lca_stack_inert.
Print Assumptions lca_funded_nonredex_stuck.
Print Assumptions lca_step_needs_fuel.
Print Assumptions lca_step_decreases.
Print Assumptions lca_funded_run_bounded.
Print Assumptions lca_well_founded.
Print Assumptions lca_SN_funded.
Print Assumptions omega_pure_diverges.
Print Assumptions lca_omega_funded_one_step.
Print Assumptions lca_omega_funded_halts.
Print Assumptions lca_beta_r1_erasure.
Print Assumptions lca_graded_step_sound.
Print Assumptions lca_step_gradable.
Print Assumptions Lambda_ciGSLT_nonvacuous.
Print Assumptions no_leak_stack_inert.
Print Assumptions gap2_split_combined_keeps_own_seal.
Print Assumptions gap2_split_split_keeps_own_seal.
Print Assumptions st_token_count_subst_invariant.
Print Assumptions ca_step_needs_fuel.
Print Assumptions funded_step_decreases.
Print Assumptions closed_deref_zero_ca.
Print Assumptions deref_subst_closed_ca.
Print Assumptions linear_subst_many_fuel_le.
Print Assumptions extract_sends_join_sends.
Print Assumptions signed_sends_injective.
Print Assumptions signed_sends_fuel.
Print Assumptions ca_step_join2_det.
Print Assumptions ca_SN_funded.
Print Assumptions st_total_fuel_can_increase_off_funded.
Print Assumptions ca_local_confluence.
Print Assumptions ca_step_rule1_det.
Print Assumptions ca_step_deterministic.
Print Assumptions single_token_path_unique.
Print Assumptions newman_funded.
Print Assumptions ca_cost_deterministic_funded.
Print Assumptions funded_run_bounded.
Print Assumptions continued_gslt_cost_capstone.
Print Assumptions graded_step_sound.
Print Assumptions graded_step_complete.
Print Assumptions graded_iff_step.
Print Assumptions gdia_complete.
Print Assumptions N_tr_closed.
Print Assumptions T_tr_closed.
Print Assumptions cost_map_id.
Print Assumptions cost_map_compose.
Print Assumptions cost_left_unit.
Print Assumptions cost_right_unit.
Print Assumptions cost_assoc.
Print Assumptions cost_eta_natural.
Print Assumptions cost_mu_natural.
Print Assumptions cost_monad_not_idempotent.
Print Assumptions lift_st_to_proc.
Print Assumptions subst_st_to_proc.
Print Assumptions lift_lift_comm.
Print Assumptions lift_subst_ca.
Print Assumptions lift_lift_compose_proc.
Print Assumptions lift_proc_S_compose.
Print Assumptions lift_lift_comm_proc.
Print Assumptions Nt_lift_inv.
Print Assumptions Nt_subst_inv.
Print Assumptions Tt_lift_inv.
Print Assumptions Tt_subst_inv.
Print Assumptions trd_bridge.
Print Assumptions st_trd_zero.
Print Assumptions rule1_reachable.
Print Assumptions rule2_reachable.
Print Assumptions rule5_reachable.
Print Assumptions Split_closed.
Print Assumptions Split_fires.
Print Assumptions rho_reachable_par_l.
Print Assumptions rule3_reachable.
Print Assumptions rule4_reachable.
Print Assumptions ca_translation_progresses.
Print Assumptions ca_single_gate_bisimilar.
Print Assumptions ca_funded_reachable_monotone.
Print Assumptions ca_post_evaluation_settlement_no_mint.
Print Assumptions mint_inject_st_not_ca_step.
Print Assumptions ca_admin_fuel_classified.
Print Assumptions exchange_preserves_stack_identity_and_order.
Print Assumptions exchange_preserves_resource_multiset.
Print Assumptions exchange_preserves_resource_cell_count.
Print Assumptions exchange_resource_join_requires_both.
Print Assumptions exchange_resource_join_one_sided_is_inert.
Print Assumptions ca_exchange_total_conserved.
Print Assumptions ca_exchange_preserves_stack_identity_and_order.
Print Assumptions ca_exchange_preserves_resource_cell_count.
Print Assumptions ca_exchange_is_step_not_mint.
Print Assumptions ca_economic_conservation.
Print Assumptions local_sufficiency_composes.
Print Assumptions draw_disjoint.
Print Assumptions graded_adequacy_sound.
Print Assumptions cost_forget_install.
Print Assumptions cost_install_forget_alters.
Print Assumptions ca_linear_no_contraction.
Print Assumptions ca_lolly_consumes_input.
Print Assumptions graded_image_finite.
Print Assumptions graded_image_finite_pairs.
Print Assumptions graded_dichotomy.
Print Assumptions graded_finitary_adequacy.
Print Assumptions ca_internalisation_retraction.
Print Assumptions ca_eta_is_weak_bisim_section.
Print Assumptions graded_limit_adequacy.
Print Assumptions graded_bisim_refines_approximants.
Print Assumptions graded_bisim_implies_hml.
Print Assumptions graded_bisim_n_monotone.
Print Assumptions graded_coinductive_completeness_modulo.
Print Assumptions graded_coinductive_hml_completeness_modulo.
Print Assumptions gated_translation_stuck.
Print Assumptions ca_force_overgating_separation.
Print Assumptions ca_force_overgating_nonvacuous.
Print Assumptions join_authority_conserved.
Print Assumptions join_key_atoms_perm.
Print Assumptions join_authority_conserved_operational.
Print Assumptions reverse_curry_iso.
Print Assumptions join_demand_partition_invariant.
Print Assumptions join_no_weakening.
Print Assumptions rho_object_nonvacuous.
Print Assumptions graded_bisim_trans.
Print Assumptions cost_is_endofunctor.
Print Assumptions cost_obj_closure.
Print Assumptions CostCI.
Print Assumptions cost_ci_preserves_bisim.
Print Assumptions cost_ci_preserves_step.
Print Assumptions cost_ci_preserves_quote_faithful.
Print Assumptions cost_is_monad.
Print Assumptions cost_monad_instance.
Print Assumptions free_forget_adjunction.
Print Assumptions cost_kleisli_adjunction.
Print Assumptions proper_subcategory.
Print Assumptions U_not_eso.
Print Assumptions sim_2cells_form_setoid.
Print Assumptions internalisation_adjoint_retraction.
Print Assumptions internalisation_retraction_param.
Print Assumptions rho_internalisable.
Print Assumptions rho_internalises_by_interpreter.
Print Assumptions continued_gslt_cost_abstract_capstone.
Print Assumptions consumed_fuel_count_eq_token_drop.
Print Assumptions consumed_comm_count_determined_by_endpoints.
Print Assumptions mint_inject_not_ca_step.
Print Assumptions user_ca_step_does_not_mint.
Print Assumptions admin_trans_mint_adds_exactly.
Print Assumptions system_vault_credit_injective_in_pk.
Print Assumptions system_vault_credit_names_distinct.
Print Assumptions epoch_mint_idempotent_on_balance.
Print Assumptions user_ca_step_does_not_increase_balance.
Print Assumptions halted_validator_supply_not_increased.
Print Assumptions halted_validator_not_minted.
Print Assumptions credit_implies_not_halted.
Print Assumptions translation_faithful.
Print Assumptions translation_strong_bisimilar_generic.
Print Assumptions compound_gate_per_step_reverse.
Print Assumptions backward_reflection_phased_gate.
Print Assumptions well_reflected_backward_reflection.
Print Assumptions recursively_metered_backward_reflection.
Print Assumptions preplicate_bang_encoding_body_barbs_sound.
Print Assumptions replication_encoding_forward_barb_sound.
Print Assumptions debit_plus_refund_eq_reservation.
Print Assumptions post_evaluation_settlement_no_mint.
Print Assumptions slash_preserves_fee_settlement_inputs.
Print Assumptions slash_preserves_settled_amount.
Print Assumptions slash_after_evaluation_cannot_add_fuel.
Print Assumptions cost_invalid_block_evidence_does_not_change_user_cost.
Print Assumptions slash_system_effect_is_unmetered_for_user_budget.
Print Assumptions current_cost_evidence_epoch_sound.
Print Assumptions parent_pre_state_authorizes_current_cost_evidence.
Print Assumptions parent_pre_state_authorization_requires_parent_bond.
Print Assumptions ambient_bond_does_not_authorize_without_parent_pre_state.
Print Assumptions canonical_slash_candidate_requires_current_cost_evidence.
Print Assumptions stale_canonical_slash_candidate_not_authorized.
Print Assumptions missing_evidence_cannot_select_canonical_slash_candidate.
Print Assumptions parent_pre_state_authorized_slash_preserves_cost_boundary.
Print Assumptions zero_bond_slash_noop_preserves_cost_boundary.
Print Assumptions slash_two_effect_is_unmetered_for_user_budget.
Print Assumptions redeem_system_effect_is_unmetered_for_user_budget.
Print Assumptions redeem_preserves_fee_settlement_inputs.
Print Assumptions redeem_conserving_effect_preserves_tracked_funds.
Print Assumptions slash_two_effect_preserves_user_cost_observables.
Print Assumptions bitmask_diff_merge_round_trip.
Print Assumptions mergeable_channel_bitmask_fold_permutation.
Print Assumptions integer_add_diff_merge_round_trip.
Print Assumptions mergeable_channel_delta_preserves_type.
Print Assumptions non_numeric_channel_not_mergeable_payload_match.
Print Assumptions mergeable_channel_accounting_preserves_user_budget.
Print Assumptions mergeable_channel_accounting_preserves_fee_settlement_inputs.
Print Assumptions integer_diff_total_permutation.
Print Assumptions integer_total_result_permutation.
Print Assumptions integer_selection_application_agree.
Print Assumptions widened_total_ignores_invalid_prefix_when_final_result_fits.
Print Assumptions rb_total_remaining_conservation.
Print Assumptions rb_reserve_oop_commits_limit.
Print Assumptions rb_reserve_first_oop_commits_boundary.
Print Assumptions rb_reserve_many_conservation.
Print Assumptions rb_reserve_many_oop_count_le_one.
Print Assumptions rb_reserve_many_unmetered_no_cost.
Print Assumptions rb_replay_payload_user_trace_change_detected.
Print Assumptions rb_replay_payload_system_trace_change_detected.
Print Assumptions rb_replay_payload_canonical_user_trace_permutation.
Print Assumptions rb_full_replay_payload_signature_change_detected.
Print Assumptions rb_full_replay_payload_system_kind_change_detected.
Print Assumptions rb_full_replay_payload_genesis_change_detected.
Print Assumptions rb_diagnostic_cap_preserves_budget_observables.
Print Assumptions rb_finalize_trace_window_preserves_budget_observables.
Print Assumptions rb_cost_trace_change_detected.
Print Assumptions rb_cost_trace_event_count_success_and_oop.
Print Assumptions rb_post_activation_cost_trace_present_matches_count.
Print Assumptions rb_post_activation_cost_trace_commitment_valid.
Print Assumptions rb_empty_cost_trace_commitment_can_be_valid.
Print Assumptions rb_diagnostic_refinement_requires_commitment.
Print Assumptions rb_legacy_replay_accepts_absent_commitment.
Print Assumptions rb_oop_trace_survives_boundary.
Print Assumptions rb_oversized_weight_rejection_preserves_trace.
Print Assumptions rb_zero_weight_admission_rejection_preserves_trace.
Print Assumptions rb_oversized_weight_admission_rejection_preserves_trace.
Print Assumptions rb_oversized_source_path_admission_rejection_preserves_trace.
Print Assumptions rb_oversized_primitive_descriptor_admission_rejection_preserves_trace.
Print Assumptions rb_admitted_success_has_admissible_event.
Print Assumptions rb_admitted_success_has_positive_bounded_weight.
Print Assumptions rb_trace_cap_rejection_preserves_trace.
Print Assumptions rb_repeated_oop_boundary_frontier.
Print Assumptions rb_repeated_oop_preserves_first_boundary.
Print Assumptions rb_trace_cap_frontier_preserves_budget_and_trace.
Print Assumptions rb_multi_deploy_settlement_frontier.
Print Assumptions rb_nonbillable_frame_preserves_trace.
Print Assumptions rb_block_auth_payload_replay_payload_change_detected.
Print Assumptions rb_replay_cache_key_payload_change_detected.
Print Assumptions rb_replay_cache_key_binds_runtime_context.
Print Assumptions rb_replay_cache_context_substitution_rejected.
Print Assumptions rb_digest_cache_key_refines_complete_key.
Print Assumptions validation_step_preserves_invariant.
Print Assumptions retained_execution_has_no_second_user_evaluation.
Print Assumptions discovery_attempts_can_exceed_retained_results.
Print Assumptions parallel_validation_preserves_each_worker_invariant.
Print Assumptions parallel_validation_retains_one_successful_result.
Print Assumptions cancellation_preserves_other_validation_workers.
Print Assumptions rb_full_replay_payload_user_cost_change_detected.
Print Assumptions rb_full_replay_payload_user_cost_trace_change_detected.
Print Assumptions rb_full_replay_payload_user_cost_trace_event_count_change_detected.
Print Assumptions rb_full_replay_payload_user_cost_trace_present_change_detected.
Print Assumptions rb_full_replay_payload_missing_cost_trace_change_detected.
Print Assumptions rb_full_replay_payload_user_failed_change_detected.
Print Assumptions rb_full_replay_payload_user_error_change_detected.
Print Assumptions rb_full_replay_payload_system_error_change_detected.
Print Assumptions rb_full_replay_payload_slash_fields_change_detected.
Print Assumptions rb_full_replay_payload_slash_target_epoch_change_detected.
Print Assumptions rb_sum_settlement_app.
Print Assumptions low_deploy_price_violation_sound.
Print Assumptions low_deploy_price_violation_complete.
Print Assumptions unauthorized_fee_settlement_sound.
Print Assumptions unauthorized_budget_mutation_sound.
Print Assumptions stale_cost_evidence_sound.
Print Assumptions stale_cost_evidence_complete.
Print Assumptions rb_trace_entry_kind_domain_separated.
Print Assumptions rb_trace_entry_deploy_change_detected.
Print Assumptions rb_trace_entry_source_path_change_detected.
Print Assumptions rb_trace_entry_redex_change_detected.
Print Assumptions rb_trace_entry_local_index_change_detected.
Print Assumptions rb_trace_entry_billable_kind_change_detected.
Print Assumptions rb_trace_entry_primitive_descriptor_change_detected.
Print Assumptions rb_trace_entry_weight_change_detected.
Print Assumptions rb_trace_duplicate_multiplicity_detected.
Print Assumptions rb_diagnostic_refinement_rejects_absent_commitment.
Print Assumptions rb_reset_from_token_retention_bound_zero.
Print Assumptions rb_unmetered_reserve_preserves_trace.
Print Assumptions rb_meter_identity_unmetered_reserve_many_preserves_state.
Print Assumptions rb_meter_identity_unmetered_child_many_preserves_state.
Print Assumptions rb_meter_identity_metered_reserve_uses_next_identity.
Print Assumptions rb_meter_identity_scoped_unmetered_work_preserves_next_metered_identity.
Print Assumptions rb_meter_identity_scoped_unmetered_children_preserve_next_metered_identity.
Print Assumptions uc_ca_001_budget_conservation.
Print Assumptions uc_ca_002_weighted_event_refines_unit_token_expansion.
Print Assumptions uc_ca_004_parallel_terminal_cost_determinism.
Print Assumptions uc_ca_005_well_reflected_replay_step_sound.
Print Assumptions uc_ca_009_debit_plus_refund_equals_reservation.
Print Assumptions uc_ca_010_replay_cost_mismatch_sound.
Print Assumptions uc_ca_012_slashing_preserves_settlement_accounting.
Print Assumptions uc_ca_013_runtime_budget_conserves_consumed_remaining.
Print Assumptions uc_ca_014_weighted_runtime_event_refines_unit_count.
Print Assumptions uc_ca_018_replay_payload_user_trace_change_detected.
Print Assumptions uc_ca_019_replay_payload_system_trace_change_detected.
Print Assumptions uc_ca_020_replay_payload_user_trace_permutation_equiv.
Print Assumptions uc_ca_021_replay_payload_system_trace_permutation_equiv.
Print Assumptions uc_ca_022_replay_payload_signature_change_detected.
Print Assumptions uc_ca_023_replay_payload_system_kind_change_detected.
Print Assumptions uc_ca_024_reservation_batch_preserves_budget_conservation.
Print Assumptions uc_ca_025_reservation_batch_has_at_most_one_oop.
Print Assumptions uc_ca_026_unmetered_batch_no_cost.
Print Assumptions uc_ca_027_settlement_exhaustion_and_fee_only.
Print Assumptions uc_ca_028_slashing_after_evaluation_cannot_add_fuel.
Print Assumptions uc_ca_029_diagnostic_log_cap_preserves_budget_observables.
Print Assumptions uc_ca_030_replay_payload_genesis_change_detected.
Print Assumptions uc_ca_031_finalization_reads_completed_cost_trace.
Print Assumptions uc_ca_032_cost_trace_canonicalization_and_sensitivity.
Print Assumptions uc_ca_033_replay_payload_full_field_sensitivity.
Print Assumptions uc_ca_034_multi_deploy_budget_isolation_and_settlement_sum.
Print Assumptions uc_ca_035_unmetered_system_mode_restoration.
Print Assumptions uc_ca_036_diagnostic_retention_is_non_consensus.
Print Assumptions uc_ca_037_trace_mismatch_preserves_settlement_accounting.
Print Assumptions uc_ca_038_legacy_metering_quarantine.
Print Assumptions uc_ca_039_post_activation_cost_trace_required.
Print Assumptions uc_ca_040_full_replay_payload_authenticates_cost_trace_fields.
Print Assumptions uc_ca_041_concurrent_finalization_trace_completeness.
Print Assumptions uc_ca_042_oop_trace_survives_failed_deploy_boundary.
Print Assumptions uc_ca_043_matched_unmatched_deploy_trace_and_settlement_isolation.
Print Assumptions uc_ca_044_oversized_weight_rejection_preserves_trace.
Print Assumptions uc_ca_045_nonbillable_frames_do_not_enter_cost_trace.
Print Assumptions uc_ca_046_zero_event_post_activation_trace_commitment.
Print Assumptions uc_ca_047_block_authenticates_cost_trace_payload.
Print Assumptions uc_ca_048_replay_cache_key_authenticates_cost_trace_payload.
Print Assumptions uc_ca_049_legacy_replay_quarantines_absent_cost_trace.
Print Assumptions uc_ca_050_billable_reservation_enters_cost_trace.
Print Assumptions uc_ca_051_parallel_trace_and_cost_determinism.
Print Assumptions uc_ca_052_cost_trace_mismatch_slashing_boundary.
Print Assumptions uc_ca_053_cost_trace_domain_separation_and_multiplicity.
Print Assumptions uc_ca_054_activation_replay_rejects_absent_commitment.
Print Assumptions uc_ca_055_unauthorized_settlement_and_budget_mutation_are_cost_invalid.
Print Assumptions uc_ca_056_low_deploy_price_is_cost_invalid_evidence.
Print Assumptions uc_ca_057_stale_cost_invalid_evidence_is_rejected.
Print Assumptions uc_ca_058_refund_cannot_replenish_runtime_fuel.
Print Assumptions uc_ca_059_deterministic_billable_descriptor_sensitivity.
Print Assumptions uc_ca_060_reset_clears_retained_trace_after_finalization.
Print Assumptions uc_ca_061_system_mode_cannot_leak_into_user_metering.
Print Assumptions uc_ca_062_block_validation_authenticates_cost_fields.
Print Assumptions uc_ca_063_threaded_oop_boundary_ownership.
Print Assumptions uc_ca_064_external_nondeterminism_requires_replay_evidence.
Print Assumptions uc_ca_065_zero_weight_billable_event_rejected.
Print Assumptions uc_ca_066_oversized_billable_event_rejected.
Print Assumptions uc_ca_067_trace_cap_rejection_preserves_budget.
Print Assumptions uc_ca_068_admitted_success_has_positive_bounded_weight.
Print Assumptions uc_ca_069_producer_routing_search_frontier.
Print Assumptions uc_ca_070_trace_slot_linearizability_frontier.
Print Assumptions uc_ca_071_replay_mutation_frontier.
Print Assumptions uc_ca_072_multi_deploy_settlement_frontier.
Print Assumptions uc_ca_073_slashing_composition_frontier.
Print Assumptions uc_ca_074_resource_exhaustion_frontier.
Print Assumptions uc_ca_141_typed_mergeable_channel_type_preservation.
Print Assumptions uc_ca_142_bitmask_or_diff_merge_round_trip.
Print Assumptions uc_ca_143_bitmask_or_fold_order_independent.
Print Assumptions uc_ca_144_integer_add_diff_merge_round_trip.
Print Assumptions uc_ca_145_mergeable_channel_accounting_preserves_cost_boundary.
Print Assumptions uc_ca_146_canonical_slash_candidate_requires_current_evidence.
Print Assumptions uc_ca_147_parent_pre_state_slash_authorization_preserves_cost_boundary.
Print Assumptions uc_ca_148_slash_target_epoch_is_replay_authenticated.
Print Assumptions uc_ca_149_zero_bond_slash_noop_preserves_cost_boundary.
Print Assumptions pos_map_currentdeploys_invariant.
Print Assumptions pos_refund_no_cross_attribution.
Print Assumptions pos_precharge_failure_atomic.
Print Assumptions fifo_drain_conservation.
Print Assumptions ll_tensor_min_required_matches_runtime.
Print Assumptions ll_threshold_min_required_matches_runtime.
Print Assumptions ll_plus_left_min_required_matches_runtime.
Print Assumptions ll_plus_right_min_required_matches_runtime.
Print Assumptions ll_with_min_required_matches_runtime.
Print Assumptions ll_bang_min_required_matches_runtime.
Print Assumptions ll_whynot_min_required_matches_runtime.
Print Assumptions ll_lolly_min_required_matches_runtime.
Print Assumptions ll_all_required_uses_all_atoms.
Print Assumptions ll_threshold_validity_bounds_runtime_quorum.
Print Assumptions ll_sig_algebra_required_complete.
Print Assumptions ll_sig_algebra_consumed_matches_presented.
Print Assumptions ll_sig_algebra_threshold_valid_bounds_bridge.
Print Assumptions dill_linear_identity.
Print Assumptions dill_tensor_combines_linear_contexts.
Print Assumptions dill_unrestricted_claim_uses_no_linear_witness.
Print Assumptions dill_lolly_modus_ponens_consumes_input_context.
Print Assumptions dill_whynot_intro_uses_no_linear_witness.
Print Assumptions additive_evidence_is_not_payable_duplication.
Print Assumptions unrestricted_evidence_is_not_new_linear_funding.
Print Assumptions implication_evidence_is_not_an_execution_debit.
Print Assumptions payable_projection_has_logical_evidence.
Print Assumptions payable_projection_preserves_exact_atoms.
Print Assumptions payable_projection_preserves_each_multiplicity.
Print Assumptions payable_projection_preserves_required_units.
Print Assumptions payable_projection_context_contains_only_atoms.
Print Assumptions every_finite_atom_inventory_has_a_payable_projection.
Print Assumptions committed_left_branch_ignores_unchosen_projection.
Print Assumptions committed_right_branch_ignores_unchosen_projection.
Print Assumptions branch_evidence_requires_a_distinct_projection_judgment.
Print Assumptions ll_plus_left_consumes_chosen_branch.
Print Assumptions ll_plus_right_consumes_chosen_branch.
Print Assumptions ll_with_requires_both_branches_available.
Print Assumptions ll_bang_reuse_no_extra_linear_cost.
Print Assumptions ll_whynot_consumes_no_linear_witness.
Print Assumptions ll_lolly_resource_flow_conservative.
Print Assumptions ll_threshold_quorum_sound.
Print Assumptions ll_linear_no_contraction.
Print Assumptions ll_linear_no_weakening.
Print Assumptions ll_linear_atom_contraction_changes_count.
Print Assumptions ll_consume_linear_once_atom_exhausts.
Print Assumptions ll_no_double_spend_single_witness.
Print Assumptions ll_double_spend_requires_duplicate_witness.
Print Assumptions ll_unrestricted_reuse_preserves_context.
Print Assumptions ll_unrestricted_can_be_reused.
Print Assumptions ll_linear_cut_consumes_cut_witness.
Print Assumptions ll_unrestricted_cut_preserves_linear_zone.
Print Assumptions exact_spend_check_sound_complete.
Print Assumptions exact_linear_check_sound.
Print Assumptions exact_linear_check_complete.
Print Assumptions linear_forbids_contraction.
Print Assumptions linear_forbids_weakening.
Print Assumptions modal_poststate_is_exact.
Print Assumptions modal_spend_preserves_other_surface.
Print Assumptions located_observation_isolates_other_surface.
Print Assumptions spatial_is_commutative.
Print Assumptions spatial_local_sufficiency_composes.
Print Assumptions conservative_sufficiency_is_sound.
Print Assumptions upper_bound_cannot_assert_modal_spend.
Print Assumptions upper_bound_insufficient_supply_rejects.
Print Assumptions authenticated_supply_excludes_candidate_credit.
Print Assumptions core_demand_invariant_under_extension.
Print Assumptions extension_demand_ge_core.
Print Assumptions delta_s_tensor_additive.
Print Assumptions compound_demand_splits_to_components.
Print Assumptions funding_decidable.
Print Assumptions sigma_s_balance_eq_stack_count.
Print Assumptions funding_check_balance_sound.
Print Assumptions funding_check_balance_sound_against_stack.
Print Assumptions strict_reject_when_underfunded.
Print Assumptions strict_absent_pool_rejects_positive_demand.
Print Assumptions competing_funding_at_most_one_succeeds.
Print Assumptions admit_prefix_maximal.
Print Assumptions reject_both_sound.
Print Assumptions reject_both_from_first_overshoot.
Print Assumptions settlement_conserves.
Print Assumptions accept_commit_conserves.
Print Assumptions compound_split_debit_conserves.
Print Assumptions compound_split_debit_no_underflow.
Print Assumptions multi_settlement_conserves.
Print Assumptions compound_debit_is_block_settlement_instance.
Print Assumptions fee_transfer_conserves.
Print Assumptions fee_recipient_credit_eq_client_debit.
Print Assumptions fee_transfer_zero_is_noop.
Print Assumptions native_fee_credit_is_backed.
Print Assumptions native_fee_transfer_conserves_holding.
Print Assumptions native_fee_transfer_zero_is_noop.
Print Assumptions exchange_conserves_per_channel.
Print Assumptions exchange_total_conserved.
Print Assumptions exchange_requires_both_inputs.
Print Assumptions exchange_is_ca_step_not_amint.
Print Assumptions exchange_mints_nothing.
Print Assumptions sig_free_names_quote.
Print Assumptions sse_par_unit.
Print Assumptions token_decomp.
Print Assumptions uniform_sugar_translation_equiv.
Print Assumptions lollipop_sugar_translation_equiv.
Print Assumptions system_vault_name_injective.
Print Assumptions domain_name_injective.
Print Assumptions system_vault_quarantine_domain_disjoint.
Print Assumptions system_vault_funding_slot_domain_disjoint.
Print Assumptions quarantine_funding_slot_domain_disjoint.
Print Assumptions lane_pool_disjoint.
Print Assumptions lane_key_not_app_channel.
Print Assumptions rb_pool_total_cost_eq_sum.
Print Assumptions rb_lane_reconcile_preserves_valid.
Print Assumptions rb_pool_reconcile_preserves_valid.
Print Assumptions rb_pool_total_cost_permutation_invariant.
Print Assumptions rb_pool_reconciled_total_cost_permutation_invariant.
Print Assumptions rb_pool_singleton_eq_scalar.
Print Assumptions rb_pool_total_cost_metered_eq_consumed_sum.
(* item 2494 / 2505 — the bounded ledger: over/underflow are MODELED
   (conserved OR deterministically rejected), the nat model is the in-range
   restriction, no existing guarantee weakened.
   Changed by DR-138 item 22 (ruling of 2026-11-23): the bound is the section
   variable ledger_max instead of the i64 maximum, and the theorems follow it:
   checked_add_i64_* became checked_add_bounded_*. The replaced queries were
   [Print Assumptions checked_add_i64_conserved_or_rejected.],
   [Print Assumptions checked_add_i64_never_wraps.],
   [Print Assumptions checked_add_i64_none_iff_overflow.],
   [Print Assumptions checked_add_i64_some_in_range.] and
   [Print Assumptions checked_add_i64_matches_nat.] *)
Print Assumptions checked_add_bounded_conserved_or_rejected.
Print Assumptions checked_add_bounded_never_wraps.
Print Assumptions checked_add_bounded_none_iff_overflow.
Print Assumptions checked_add_bounded_some_in_range.
Print Assumptions checked_sub_nonneg_conserved_or_rejected.
Print Assumptions checked_add_bounded_matches_nat.
Print Assumptions vault_credit_conserved_or_rejected.
Print Assumptions bounded_settlement_conserved_or_rejected.
Print Assumptions bounded_fee_transfer_conserved_or_rejected.
(* DR-138 item 22 (ruling of 2026-11-23): dev's uint256 token range for the cost
   settlement. The counterexamples CE-1 to CE-3 against the i64 settlement, and
   the widened settlement: the reads, the offered decode bound and its exact gap
   to dev's amount check, the checked U256 operations without narrowing, the
   settlement and fee credits, the owner share, the unit amounts and the
   subtraction that stops at zero. Required without Import, so that no name of
   the module shadows a later unqualified query. *)
From CostAccountedRho Require U256Settlement.
Print Assumptions U256Settlement.current_read_accepts_i64_max.
Print Assumptions U256Settlement.ce1_current_read_refuses_a_dev_balance.
Print Assumptions U256Settlement.ce1_nat_capture_refuses_at_i64_bound.
Print Assumptions U256Settlement.ce2_admission_refuses_every_dev_offer_above_machine_max.
Print Assumptions U256Settlement.signed_charge_ceiling_at_limit_one.
Print Assumptions U256Settlement.ce2_admission_refuses_a_dev_offer.
Print Assumptions U256Settlement.ce2_at_the_current_machine_max.
Print Assumptions U256Settlement.ce2_at_the_dry_run_of_the_test.
Print Assumptions U256Settlement.ce3_current_genesis_minimum_refuses_a_dev_minimum.
Print Assumptions U256Settlement.widened_read_accepts_every_dev_balance.
Print Assumptions U256Settlement.widened_read_refuses_exactly_out_of_range.
Print Assumptions U256Settlement.ce1_widened_read_accepts_the_dev_balance.
Print Assumptions U256Settlement.widened_capture_refuses_exactly_out_of_range.
Print Assumptions U256Settlement.widened_genesis_minimum_accepts_every_token_amount.
Print Assumptions U256Settlement.ce3_widened_read_accepts_the_dev_minimum.
Print Assumptions U256Settlement.offered_decode_max_charge.
Print Assumptions U256Settlement.offered_admission_within_dev.
Print Assumptions U256Settlement.offered_gap_exact.
Print Assumptions U256Settlement.decode_bound_is_execution_bound.
Print Assumptions U256Settlement.ce2_widened_machine_max_admits_the_dry_run_charge.
Print Assumptions U256Settlement.checked_add_token_none_iff_out_of_range.
Print Assumptions U256Settlement.checked_add_token_some_exact.
Print Assumptions U256Settlement.checked_sub_token_none_iff_negative.
Print Assumptions U256Settlement.mul_u64_token_none_iff_out_of_range.
Print Assumptions U256Settlement.mul_u64_token_some_exact.
Print Assumptions U256Settlement.checked_sum_comparison_matches_bigint.
Print Assumptions U256Settlement.zsum_nonneg.
Print Assumptions U256Settlement.sum_at_least_exact.
Print Assumptions U256Settlement.apply_credits_within_token_max.
Print Assumptions U256Settlement.checked_sum_distinct_custodies_never_fails.
Print Assumptions U256Settlement.fee_credit_never_overflows.
Print Assumptions U256Settlement.token_settlement_conserves.
Print Assumptions U256Settlement.owner_share_none_iff_above_token_max.
Print Assumptions U256Settlement.unit_amount_division_exact.
Print Assumptions U256Settlement.monus_spec.
Print Assumptions U256Settlement.ce_hold_total_first_fails_where_exact_arithmetic_rejects_the_node.
Print Assumptions U256Settlement.padded_holds_cons.
Print Assumptions U256Settlement.padded_holds_nonneg.
Print Assumptions U256Settlement.zsum_holds_le_padded.
Print Assumptions U256Settlement.apply_credits_some_within_token_max.
Print Assumptions U256Settlement.apply_credits_none_above_token_max.
Print Assumptions U256Settlement.hold_total_after_check_matches_exact.
Print Assumptions U256Settlement.hold_total_after_check_never_fails.
Print Assumptions U256Settlement.hold_total_first_matches_exact_within_token_max.
(* The ca-canary merge of 2026-11-25 (DR-139, model M5): native REV settlement
   with 256-bit amounts. The gate need, the conservation of one settlement and
   of a block, the settlement inside a supply, the cell read, and three negative
   controls: a signed 64-bit cell, a wrapping product and a settlement that
   burns. Required without Import, so that no name of the module shadows a
   later unqualified query. *)
From CostAccountedRho Require NativeSettlementU256.
Print Assumptions NativeSettlementU256.gate_need_exact.
Print Assumptions NativeSettlementU256.gate_need_refuses_exactly_out_of_range.
Print Assumptions NativeSettlementU256.checked_add_token_some_sum.
Print Assumptions NativeSettlementU256.checked_add_token_within.
Print Assumptions NativeSettlementU256.checked_sub_token_some_difference.
Print Assumptions NativeSettlementU256.checked_sub_token_covered.
Print Assumptions NativeSettlementU256.settle_conserves.
Print Assumptions NativeSettlementU256.settle_refuses_an_uncovered_payment.
Print Assumptions NativeSettlementU256.settle_never_fails_within_supply.
Print Assumptions NativeSettlementU256.settle_block_conserves.
Print Assumptions NativeSettlementU256.cell_read_u256_accepts_every_token_amount.
Print Assumptions NativeSettlementU256.ce_i64_cell_refuses_a_dev_balance.
Print Assumptions NativeSettlementU256.ce_wrapping_need_is_zero_where_the_gate_refuses.
Print Assumptions NativeSettlementU256.ce_burning_settlement_loses_rev.
(* The ca-canary merge of 2026-11-25 (DR-139, model M1): the first-come gate.
   One test per paying wallet, no overdraft after the gate, the charge of a
   compound with and without a funded joint wallet, replay agreement, and
   five negative controls. Required without Import. *)
From CostAccountedRho Require FirstComeGate.
Print Assumptions FirstComeGate.member_true_iff.
Print Assumptions FirstComeGate.covers_iff_each_purse.
Print Assumptions FirstComeGate.add_on_within.
Print Assumptions FirstComeGate.gate_no_overdraft.
Print Assumptions FirstComeGate.compound_unfunded_charges_each_component.
Print Assumptions FirstComeGate.compound_funded_charges_the_joint_wallet_once.
Print Assumptions FirstComeGate.forallb_pointwise.
Print Assumptions FirstComeGate.gate_reads_only_the_pre_state.
Print Assumptions FirstComeGate.nc_forgotten_commitments_overdraw.
Print Assumptions FirstComeGate.nc_pooled_purses_admit_an_unfunded_component.
Print Assumptions FirstComeGate.nc_split_compound_charges_half.
Print Assumptions FirstComeGate.nc_unfunded_joint_wallet_leaves_a_component_uncharged.
Print Assumptions FirstComeGate.nc_live_balance_disagrees_with_replay.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   round 3): one lane_payers rule with multiplicity (Plan agent A, F3 (4)).
   The client charge of a run on a wallet stays within the share that the
   gate committed on it, for a complete and an incomplete estimate, and the
   control of a gate that commits a repeated component once. *)
Print Assumptions FirstComeGate.client_usage_nonneg.
Print Assumptions FirstComeGate.client_usage_within_layer_share.
Print Assumptions FirstComeGate.client_usage_within_kappa.
Print Assumptions FirstComeGate.client_charge_within_share.
Print Assumptions FirstComeGate.client_charge_within_reservation.
Print Assumptions FirstComeGate.nc_dedup_payers_charge_exceeds_the_commitment.
(* Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict):
   the run bound counts each region once. The client charge stays within the
   committed share and the reservation under once <= delta and mult <= 1, and
   two negative controls: the per-leaf count refuses a run within every
   wallet's commitment, and a repeated payer with a commitment counted once
   is charged above it. *)
Print Assumptions FirstComeGate.client_usage_within_once.
Print Assumptions FirstComeGate.nc_per_leaf_count_refuses_a_run_within_every_wallet_commitment.
Print Assumptions FirstComeGate.nc_repeated_payer_charge_exceeds_a_once_commitment.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   7; note 30673, Q6 and Q12): the funding-intent guards. The sources of an
   admitted envelope are its paying wallets, the share of each source is
   within its signed caps, a refusal commits nothing and changes no later
   verdict, per-purse independence, no overdraft and replay agreement hold
   with the guards, and three negative controls. *)
Print Assumptions FirstComeGate.add_on_adds_the_share.
Print Assumptions FirstComeGate.sources_match_iff.
Print Assumptions FirstComeGate.caps_cover_iff.
Print Assumptions FirstComeGate.admits_true.
Print Assumptions FirstComeGate.gate_signed_app.
Print Assumptions FirstComeGate.sources_are_payers.
Print Assumptions FirstComeGate.need_within_signed_caps.
Print Assumptions FirstComeGate.refusal_charges_nothing.
Print Assumptions FirstComeGate.admits_iff_each_purse.
Print Assumptions FirstComeGate.signed_gate_no_overdraft.
Print Assumptions FirstComeGate.signed_gate_reads_only_the_pre_state.
Print Assumptions FirstComeGate.signed_gate_with_holding_intents_is_the_gate.
Print Assumptions FirstComeGate.nc_ignore_sources_admits_a_foreign_source.
Print Assumptions FirstComeGate.nc_ignore_caps_commits_above_a_cap.
Print Assumptions FirstComeGate.nc_charge_on_refusal_refuses_a_later_envelope.
(* The ca-canary merge of 2026-11-25 (DR-139, model M2): the owner share
   free(W)/n of concurrent runs, fixed at the pre-state, and two negative
   controls. Required without Import. *)
From CostAccountedRho Require OwnerShare.
Print Assumptions OwnerShare.request_within.
Print Assumptions OwnerShare.fold_holds_within_budget.
Print Assumptions OwnerShare.sum_runs_bounded.
Print Assumptions OwnerShare.owner_no_overdraft.
Print Assumptions OwnerShare.share_fixed_at_r0.
Print Assumptions OwnerShare.nc_sequential_cap_overdraws.
Print Assumptions OwnerShare.nc_live_free_changes_the_share.
(* The ca-canary merge of 2026-11-25 (DR-139, Decision 49): cumulative
   admission of the outflows of a wallet in block order, two negative
   controls and a concurrency witness. Required without Import. *)
From CostAccountedRho Require WalletOutflowAdmission.
Print Assumptions WalletOutflowAdmission.fit_moves_within_room.
Print Assumptions WalletOutflowAdmission.sum_of_le.
Print Assumptions WalletOutflowAdmission.sum_of_bounded.
Print Assumptions WalletOutflowAdmission.sum_of_nonneg.
Print Assumptions WalletOutflowAdmission.cumulative_no_overdraw.
Print Assumptions WalletOutflowAdmission.nc_one_payer_overdraws.
Print Assumptions WalletOutflowAdmission.nc_draws_only_overdraws.
Print Assumptions WalletOutflowAdmission.cumulative_keeps_two_movers_and_a_drawer.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   risk K10): the close's room on the wallet after the kept moves, the rule
   that ignores the kept moves as a negative control, and a close witness. *)
Print Assumptions WalletOutflowAdmission.draws_within_free.
Print Assumptions WalletOutflowAdmission.close_room_nonneg.
Print Assumptions WalletOutflowAdmission.close_no_overdraw.
Print Assumptions WalletOutflowAdmission.close_ignoring_moves_overdraws_iff.
Print Assumptions WalletOutflowAdmission.nc_close_ignores_moves_overdraws.
Print Assumptions WalletOutflowAdmission.close_draws_after_a_move_and_a_draw.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   risk K10, review round 1 finding 3): the moves during the close under the
   upfront hold, the escrow exemption, and three negative controls. *)
Print Assumptions WalletOutflowAdmission.close_room_within_live.
Print Assumptions WalletOutflowAdmission.upfront_step_keeps_bounds.
Print Assumptions WalletOutflowAdmission.upfront_run_keeps_bounds.
Print Assumptions WalletOutflowAdmission.upfront_close_bounds.
Print Assumptions WalletOutflowAdmission.upfront_close_no_overdraw.
Print Assumptions WalletOutflowAdmission.upfront_close_never_short.
Print Assumptions WalletOutflowAdmission.escrow_step_keeps_bounds.
Print Assumptions WalletOutflowAdmission.escrow_run_keeps_bounds.
Print Assumptions WalletOutflowAdmission.escrow_close_bounds.
Print Assumptions WalletOutflowAdmission.escrow_close_no_overdraw.
Print Assumptions WalletOutflowAdmission.escrow_close_never_short.
Print Assumptions WalletOutflowAdmission.nc_close_holds_as_made_comes_up_short.
Print Assumptions WalletOutflowAdmission.nc_close_moves_read_no_hold_overdraws.
Print Assumptions WalletOutflowAdmission.nc_escrow_with_a_close_draw_overdraws.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   round 3): the premise that each client charge is at most its commitment,
   derived from the lanes of FirstComeGate (Plan agent A, F3 (4)), and a
   negative control. *)
(* Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict):
   the premises of charged_from_lanes are once <= delta and mult <= 1 (they
   were kappa <= delta and mult <= units). The two theorems are proved again
   under them. *)
Print Assumptions WalletOutflowAdmission.lane_charge_within_commit.
Print Assumptions WalletOutflowAdmission.cumulative_no_overdraw_from_lanes.
Print Assumptions WalletOutflowAdmission.nc_charge_above_commit_overdraws.
(* The ca-canary merge of 2026-11-25 (DR-139, model M7): the declared limit of
   a firing of stored code. The innermost seal and its writer give the bound,
   the held bounds stay within the share, a firing that exhausts its bound pays
   it and ends the run, and four negative controls. Required without Import. *)
From CostAccountedRho Require FiringLimit.
Print Assumptions FiringLimit.a_declared_limit_is_the_bound.
Print Assumptions FiringLimit.the_inner_seal_bounds_the_firing.
Print Assumptions FiringLimit.the_bound_ignores_the_outer_seal.
Print Assumptions FiringLimit.the_bound_reads_only_the_writer.
Print Assumptions FiringLimit.run_cons.
Print Assumptions FiringLimit.empty_ledger_within.
Print Assumptions FiringLimit.fund_stays_within.
Print Assumptions FiringLimit.the_run_stays_within_the_share.
Print Assumptions FiringLimit.the_owner_pays_at_most_its_share.
Print Assumptions FiringLimit.every_charge_is_within_its_bound.
Print Assumptions FiringLimit.the_run_stops_after_an_exhaustion.
Print Assumptions FiringLimit.an_exhausted_firing_pays_its_bound.
Print Assumptions FiringLimit.ce_outer_limit_differs_from_the_innermost_bound.
Print Assumptions FiringLimit.ce_received_term_changes_the_bound.
Print Assumptions FiringLimit.ce_no_hold_exceeds_the_share.
Print Assumptions FiringLimit.ce_refund_charges_nothing_and_carries_on.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 6,
   risk K9): the holders of a firing. Every holder covers and holds the bound,
   a wallet that holds nothing pays nothing, each charge stays within the hold,
   an exhausted bound goes to the payer, the single-holder case runs as
   before, and three negative controls. *)
Print Assumptions FiringLimit.member_true_iff.
Print Assumptions FiringLimit.run_holders_cons.
Print Assumptions FiringLimit.covered_true.
Print Assumptions FiringLimit.after_by_held.
Print Assumptions FiringLimit.after_by_held_in.
Print Assumptions FiringLimit.after_by_held_out.
Print Assumptions FiringLimit.after_by_paid.
Print Assumptions FiringLimit.a_completed_firing_charges_a_holder_or_nothing.
Print Assumptions FiringLimit.a_firing_charges_only_its_holders.
Print Assumptions FiringLimit.a_firing_charges_at_most_its_hold.
Print Assumptions FiringLimit.an_exhausted_bound_goes_to_the_payer.
Print Assumptions FiringLimit.a_funded_firing_stays_within.
Print Assumptions FiringLimit.the_holders_stay_within_the_share.
Print Assumptions FiringLimit.a_wallet_that_holds_nothing_pays_nothing.
Print Assumptions FiringLimit.an_exhausted_firing_charges_its_payer.
Print Assumptions FiringLimit.the_holders_run_stops_after_an_exhaustion.
Print Assumptions FiringLimit.payer_of_lift.
Print Assumptions FiringLimit.exhausts_lift.
Print Assumptions FiringLimit.charge_by_lift.
Print Assumptions FiringLimit.lift_paid.
Print Assumptions FiringLimit.fund_held.
Print Assumptions FiringLimit.fund_paid.
Print Assumptions FiringLimit.lift_after_firing.
Print Assumptions FiringLimit.covered_single.
Print Assumptions FiringLimit.one_holder_runs_as_before.
Print Assumptions FiringLimit.ce_charge_unheld_wallet_charges_a_wallet_that_holds_nothing.
Print Assumptions FiringLimit.ce_outer_owner_pays_the_bound_of_an_own_seal.
Print Assumptions FiringLimit.ce_no_rev_check_exceeds_the_hold.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6):
   a seal over several regions. The limit of a seal is the fold of
   firing.rs and the lowest limit of its owner regions, the charge of each
   firing stays within the limit of every owner region of its innermost
   seal, the bound reads only the writers of those regions, the run
   invariants of Part C still hold, a seal of one region runs as before,
   and three negative controls. *)
Print Assumptions FiringLimit.seal_limit_cons.
Print Assumptions FiringLimit.lowest_firing_limit_assoc.
Print Assumptions FiringLimit.lowest_firing_limit_none_l.
Print Assumptions FiringLimit.lowest_firing_limit_none_r.
Print Assumptions FiringLimit.fold_left_lowest.
Print Assumptions FiringLimit.seal_limit_is_the_fold_of_the_node.
Print Assumptions FiringLimit.seal_limit_spec.
Print Assumptions FiringLimit.seal_limit_some.
Print Assumptions FiringLimit.seal_limit_none.
Print Assumptions FiringLimit.seal_limit_is_lowest.
Print Assumptions FiringLimit.a_seal_without_an_owner_region_has_no_limit.
Print Assumptions FiringLimit.one_region_keeps_its_limit.
Print Assumptions FiringLimit.seal_limit_reads_only_the_writers.
Print Assumptions FiringLimit.seal_limit_matches_the_node_test.
Print Assumptions FiringLimit.bound_of_collapse.
Print Assumptions FiringLimit.the_own_seal_bounds_a_firing_under_regions.
Print Assumptions FiringLimit.bound_of_collapse_regions.
Print Assumptions FiringLimit.the_bound_is_the_lowest_region_limit.
Print Assumptions FiringLimit.the_bound_is_within_every_innermost_limit.
Print Assumptions FiringLimit.not_reached_charges_nothing.
Print Assumptions FiringLimit.every_outcome_is_within_its_bound.
Print Assumptions FiringLimit.forall2_map_l.
Print Assumptions FiringLimit.forall2_weaken.
Print Assumptions FiringLimit.bound_within_every_region.
Print Assumptions FiringLimit.the_bound_reads_only_the_writers_of_the_regions.
Print Assumptions FiringLimit.the_regions_run_keeps_the_earlier_invariants.
Print Assumptions FiringLimit.bound_of_one_region.
Print Assumptions FiringLimit.after_firing_of_one_region.
Print Assumptions FiringLimit.one_region_runs_as_before.
Print Assumptions FiringLimit.nc_highest_region_limit_overruns.
Print Assumptions FiringLimit.nc_first_region_limit_differs.
Print Assumptions FiringLimit.nc_unit_region_limit_counts.
(* The ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change
   3), Part E: a firing under a compound seal counts its work once against
   its bound, and each atom holds the whole bound and pays the full charge.
   The three controls are the defects of the node before the change. *)
Print Assumptions FiringLimit.atom_part_is_the_full_charge.
Print Assumptions FiringLimit.atom_hold_is_the_whole_hold.
Print Assumptions FiringLimit.atom_rev_is_the_full_charge.
Print Assumptions FiringLimit.each_atom_pays_the_full_charge.
Print Assumptions FiringLimit.a_firing_within_its_bound_completes.
Print Assumptions FiringLimit.an_atom_pays_within_its_hold.
Print Assumptions FiringLimit.one_leaf_runs_as_before.
Print Assumptions FiringLimit.nc_leaf_count_exhausts_a_firing_within_every_atom_hold.
Print Assumptions FiringLimit.nc_split_hold_refuses_an_odd_bound.
Print Assumptions FiringLimit.nc_once_count_with_split_hold_pays_past_the_hold.
(* The ca-canary merge of 2026-11-25 (DR-139 item 13): the delegation of
   validator stake on PoSV6, held on the native escrow of each pair
   (delegator, validator). Conservation, cover, the payment to the
   delegator, the slash of the exposure only, the bond, the receipts, the
   weight and the delegator cap, and twelve negative controls. Required
   without Import. *)
From CostAccountedRho Require DelegationEscrow.
Print Assumptions DelegationEscrow.escrow_injective.
Print Assumptions DelegationEscrow.move_at_source.
Print Assumptions DelegationEscrow.move_at_destination.
Print Assumptions DelegationEscrow.move_elsewhere.
Print Assumptions DelegationEscrow.move_zero.
Print Assumptions DelegationEscrow.move_lowers_only_its_source.
Print Assumptions DelegationEscrow.move_raises_only_its_destination.
Print Assumptions DelegationEscrow.move_never_lowers_another.
Print Assumptions DelegationEscrow.total_ext.
Print Assumptions DelegationEscrow.total_move_count.
Print Assumptions DelegationEscrow.move_preserves_total.
Print Assumptions DelegationEscrow.fold_right_is_sum_over.
Print Assumptions DelegationEscrow.sum_over_ext.
Print Assumptions DelegationEscrow.sum_over_zero.
Print Assumptions DelegationEscrow.sum_over_point.
Print Assumptions DelegationEscrow.move_escrows_elsewhere.
Print Assumptions DelegationEscrow.move_escrows_at.
Print Assumptions DelegationEscrow.move_escrows_compute.
Print Assumptions DelegationEscrow.move_escrows_total.
Print Assumptions DelegationEscrow.upd_same.
Print Assumptions DelegationEscrow.upd_other.
Print Assumptions DelegationEscrow.upd2_same.
Print Assumptions DelegationEscrow.upd2_other_delegator.
Print Assumptions DelegationEscrow.upd2_other_validator.
Print Assumptions DelegationEscrow.sum_upd2_column.
Print Assumptions DelegationEscrow.filter_point_length.
Print Assumptions DelegationEscrow.existsb_eqb_in.
Print Assumptions DelegationEscrow.existsb_eqb_false.
Print Assumptions DelegationEscrow.map_nodup.
Print Assumptions DelegationEscrow.kind_in_escrows.
Print Assumptions DelegationEscrow.escrows_nodup.
Print Assumptions DelegationEscrow.kind_after_wallets.
Print Assumptions DelegationEscrow.kind_after_validator_wallets.
Print Assumptions DelegationEscrow.kind_after_bonds.
Print Assumptions DelegationEscrow.delegated_is_sum.
Print Assumptions DelegationEscrow.delegated_exposure_is_sum.
Print Assumptions DelegationEscrow.all_accounts_nodup.
Print Assumptions DelegationEscrow.all_accounts_members.
Print Assumptions DelegationEscrow.deposit_conserves.
Print Assumptions DelegationEscrow.pay_conserves.
Print Assumptions DelegationEscrow.sweep_conserves.
Print Assumptions DelegationEscrow.release_validator_conserves.
Print Assumptions DelegationEscrow.slash_conserves.
Print Assumptions DelegationEscrow.admit_moves_no_rev.
Print Assumptions DelegationEscrow.undelegate_moves_no_rev.
Print Assumptions DelegationEscrow.complete_moves_no_rev.
Print Assumptions DelegationEscrow.withdraw_moves_no_rev.
Print Assumptions DelegationEscrow.epoch_move_moves_no_rev.
Print Assumptions DelegationEscrow.deposit_never_lowers_an_escrow.
Print Assumptions DelegationEscrow.deposit_keeps_cover.
Print Assumptions DelegationEscrow.admit_keeps_cover.
Print Assumptions DelegationEscrow.undelegate_keeps_cover.
Print Assumptions DelegationEscrow.complete_keeps_cover.
Print Assumptions DelegationEscrow.pay_keeps_cover.
Print Assumptions DelegationEscrow.sweep_keeps_cover.
Print Assumptions DelegationEscrow.withdraw_keeps_cover.
Print Assumptions DelegationEscrow.epoch_move_keeps_cover.
Print Assumptions DelegationEscrow.release_validator_keeps_cover.
Print Assumptions DelegationEscrow.slash_keeps_cover.
Print Assumptions DelegationEscrow.complete_waits_for_unlock.
Print Assumptions DelegationEscrow.complete_pays_the_delegator.
Print Assumptions DelegationEscrow.pay_raises_only_the_payee.
Print Assumptions DelegationEscrow.pay_empties_the_queue.
Print Assumptions DelegationEscrow.pay_twice_moves_nothing_more.
Print Assumptions DelegationEscrow.sweep_leaves_the_committed_stake.
Print Assumptions DelegationEscrow.slash_clears_exposure.
Print Assumptions DelegationEscrow.slash_moves_exposure_to_compute.
Print Assumptions DelegationEscrow.slash_takes_only_exposure.
Print Assumptions DelegationEscrow.slash_leaves_other_escrows.
Print Assumptions DelegationEscrow.epoch_move_keeps_bond_stake.
Print Assumptions DelegationEscrow.release_validator_keeps_bond_stake.
Print Assumptions DelegationEscrow.slash_keeps_bond_stake.
Print Assumptions DelegationEscrow.deposit_keeps_bond_stake.
Print Assumptions DelegationEscrow.admit_keeps_bond_stake.
Print Assumptions DelegationEscrow.undelegate_keeps_bond_stake.
Print Assumptions DelegationEscrow.complete_keeps_bond_stake.
Print Assumptions DelegationEscrow.pay_keeps_bond_stake.
Print Assumptions DelegationEscrow.sweep_keeps_bond_stake.
Print Assumptions DelegationEscrow.withdraw_keeps_bond_stake.
Print Assumptions DelegationEscrow.admit_records_the_receipt.
Print Assumptions DelegationEscrow.a_spent_receipt_credits_nothing.
Print Assumptions DelegationEscrow.receipt_credits_once.
Print Assumptions DelegationEscrow.admit_skips_a_withdrawing_validator.
Print Assumptions DelegationEscrow.admit_keeps_totals.
Print Assumptions DelegationEscrow.undelegate_keeps_totals.
Print Assumptions DelegationEscrow.withdraw_keeps_totals.
Print Assumptions DelegationEscrow.slash_keeps_totals.
Print Assumptions DelegationEscrow.deposit_keeps_totals.
Print Assumptions DelegationEscrow.complete_keeps_totals.
Print Assumptions DelegationEscrow.pay_keeps_totals.
Print Assumptions DelegationEscrow.sweep_keeps_totals.
Print Assumptions DelegationEscrow.epoch_move_keeps_totals.
Print Assumptions DelegationEscrow.release_validator_keeps_totals.
Print Assumptions DelegationEscrow.weight_is_bond_plus_delegated.
Print Assumptions DelegationEscrow.cap_kept.
Print Assumptions DelegationEscrow.ce_slash_to_nowhere_breaks_conservation.
Print Assumptions DelegationEscrow.ce_skip_cover_overcommits.
Print Assumptions DelegationEscrow.ce_release_to_caller_pays_another.
Print Assumptions DelegationEscrow.ce_early_release_before_unlock.
Print Assumptions DelegationEscrow.ce_slash_misses_pending_leaves_stake.
Print Assumptions DelegationEscrow.ce_skip_withdrawn_leaves_quarantine.
Print Assumptions DelegationEscrow.ce_slash_whole_escrow_takes_unbacked_rev.
Print Assumptions DelegationEscrow.ce_open_admin_drains_escrow.
Print Assumptions DelegationEscrow.ce_no_spent_set_credits_twice.
Print Assumptions DelegationEscrow.ce_pay_twice_pays_more_than_completed.
Print Assumptions DelegationEscrow.ce_pending_counts_overweights.
Print Assumptions DelegationEscrow.ce_no_cap_exceeds_cap.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   model M3): the record and the replay of one protocol-6 block. An accepted
   record equals the replay, the charges do not depend on the play order,
   replay accepts an honest record, and three negative controls. Required
   without Import. *)
From CostAccountedRho Require RecordReplay.
Print Assumptions RecordReplay.member_true_iff.
Print Assumptions RecordReplay.deploy_id_injective.
Print Assumptions RecordReplay.entry_matches_true.
Print Assumptions RecordReplay.accepted_entries_equal.
Print Assumptions RecordReplay.recorded_equals_recomputed.
Print Assumptions RecordReplay.run_in_order_store_blind.
Print Assumptions RecordReplay.order_independent_charge.
Print Assumptions RecordReplay.lookup_absent.
Print Assumptions RecordReplay.lookup_record_from.
Print Assumptions RecordReplay.lookup_record_of.
Print Assumptions RecordReplay.entry_matches_refl.
Print Assumptions RecordReplay.honest_record_accepted.
Print Assumptions RecordReplay.nc_replay_reads_live_sizes_changes_the_charge.
Print Assumptions RecordReplay.nc_drop_journal_accepts_a_forged_journal.
Print Assumptions RecordReplay.nc_key_by_legacy_sig_rejects_an_honest_record.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   review round 2 findings 1, 4, 6 and 7): which errors make a node retry a
   protocol-6 block, and which become a verdict. No evidence against an honest
   citer, evidence against every differing record, one outcome function for play
   and replay, retries only after node-local faults, and five negative controls.
   Required without Import. *)
From CostAccountedRho Require RetryOrVerdict.
Print Assumptions RetryOrVerdict.same_outcome_true.
Print Assumptions RetryOrVerdict.same_outcome_refl.
Print Assumptions RetryOrVerdict.same_trace_true.
Print Assumptions RetryOrVerdict.same_trace_refl.
Print Assumptions RetryOrVerdict.same_close_true.
Print Assumptions RetryOrVerdict.same_close_refl.
Print Assumptions RetryOrVerdict.same_root_true.
Print Assumptions RetryOrVerdict.same_root_refl.
Print Assumptions RetryOrVerdict.det_mismatch_false.
Print Assumptions RetryOrVerdict.play_and_replay_share_the_outcome.
Print Assumptions RetryOrVerdict.platform_or_unclassified_gives_user_failure.
Print Assumptions RetryOrVerdict.certificate_denial_gives_certificate_overrun.
Print Assumptions RetryOrVerdict.lane_overrun_gives_certificate_overrun.
Print Assumptions RetryOrVerdict.honest_replay_returns_the_root.
Print Assumptions RetryOrVerdict.honest_record_fixed.
Print Assumptions RetryOrVerdict.absence_retries.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, S3-U, request R-3 of lane
   S5-C): the failed read of the pre-state funding is an availability error, so
   replay retries it with no evidence. *)
Print Assumptions RetryOrVerdict.pre_state_funding_read_is_availability.
Print Assumptions RetryOrVerdict.funding_read_error_retries.
Print Assumptions RetryOrVerdict.no_evidence_against_honest.
Print Assumptions RetryOrVerdict.difference_accused.
Print Assumptions RetryOrVerdict.retry_only_after_node_fault.
Print Assumptions RetryOrVerdict.honest_record_deterministic.
Print Assumptions RetryOrVerdict.block_executes.
Print Assumptions RetryOrVerdict.block_executes_eventually.
Print Assumptions RetryOrVerdict.honest_publication_replays_without_evidence.
Print Assumptions RetryOrVerdict.shortfall_void_is_fixed.
Print Assumptions RetryOrVerdict.nc_availability_as_verdict_accuses_honest.
Print Assumptions RetryOrVerdict.nc_refuse_non_user_failure_rejects_honest_records.
Print Assumptions RetryOrVerdict.nc_outcome_only_accepts_a_changed_trace.
Print Assumptions RetryOrVerdict.nc_evaluation_error_as_err_never_executes.
Print Assumptions RetryOrVerdict.nc_store_error_as_close_failed_accuses_honest.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, S3-U, request R-3 of lane
   S5-C): the sixth negative control. *)
Print Assumptions RetryOrVerdict.nc_funding_read_as_verdict_accuses_honest.
(* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; arbitration
   ARB4, Q4; lane K6): the seventh negative control, a left-out row that does
   not close the replay session. *)
Print Assumptions RetryOrVerdict.nc_left_out_keeps_session_fixes_a_forged_failure.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5,
   K14): the stored bytes of the native REV cells (S1a). The charge of a move is
   written(move) as canonical introductions, the store gains exactly written
   content, replay recomputes play, the resolved region pays, a run that is not
   kept keeps its charge, nothing credits removed bytes, and seven negative
   controls. Required without Import. *)
From CostAccountedRho Require NativeCellStorage.
Print Assumptions NativeCellStorage.native_charge_is_canonical_introduction.
Print Assumptions NativeCellStorage.count_app.
Print Assumptions NativeCellStorage.count_remove_one.
Print Assumptions NativeCellStorage.count_bag_diff.
Print Assumptions NativeCellStorage.count_filter_le.
Print Assumptions NativeCellStorage.final_view_counts.
Print Assumptions NativeCellStorage.stored_growth_is_written.
Print Assumptions NativeCellStorage.spend_present.
Print Assumptions NativeCellStorage.deposit_present.
Print Assumptions NativeCellStorage.write_present.
Print Assumptions NativeCellStorage.credit_present.
Print Assumptions NativeCellStorage.draw_present.
Print Assumptions NativeCellStorage.move_steps_remove_present.
Print Assumptions NativeCellStorage.native_charge_is_a_function_of_the_call.
Print Assumptions NativeCellStorage.rewrites_and_combines_credit_nothing.
Print Assumptions NativeCellStorage.residue_call_charges_firing_payer.
Print Assumptions NativeCellStorage.kept_storage_is_paid.
Print Assumptions NativeCellStorage.not_kept_runs_keep_their_charge.
Print Assumptions NativeCellStorage.charge_is_written_content.
Print Assumptions NativeCellStorage.nc_unmetered_cells_leave_kept_storage_unpaid.
Print Assumptions NativeCellStorage.nc_unit_valued_cells_charge_no_lane.
Print Assumptions NativeCellStorage.nc_combine_credit_lowers_the_paid_total.
Print Assumptions NativeCellStorage.nc_replay_drops_misses_the_play_charges.
Print Assumptions NativeCellStorage.nc_settlement_charge_frees_failed_runs.
Print Assumptions NativeCellStorage.nc_re_put_charge_exceeds_written_content.
Print Assumptions NativeCellStorage.nc_deposit_only_leaves_the_remainder_unpaid.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3
   arbitration, F9): the charges of the close are the same for every order of
   its moves, each channel grows by at most what the moves paid on it for every
   monotone, subadditive amount length, and the rule before F9 fails. *)
Print Assumptions NativeCellStorage.ledger_after_move.
Print Assumptions NativeCellStorage.payer_paid_bound.
Print Assumptions NativeCellStorage.deposit_paid_bound.
Print Assumptions NativeCellStorage.ledger_paid_bound.
Print Assumptions NativeCellStorage.amount_bytes_monotone.
Print Assumptions NativeCellStorage.amount_bytes_subadditive.
Print Assumptions NativeCellStorage.close_charge_is_order_free.
Print Assumptions NativeCellStorage.close_bytes_paid_per_channel.
Print Assumptions NativeCellStorage.close_bytes_paid_per_channel_binary.
Print Assumptions NativeCellStorage.nc_read_state_overlay_draws_depend_on_order.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format
   V4, F6): a native store row completes with NativeStored, has width 0 and logs
   no event; the sum of the widths of the rows of a run equals the length of its
   user log; and two negative controls. *)
Print Assumptions NativeCellStorage.native_store_rows_add_no_events.
Print Assumptions NativeCellStorage.trace_coverage_with_native_rows.
Print Assumptions NativeCellStorage.nc_stored_native_row_misbinds_the_trace.
Print Assumptions NativeCellStorage.nc_native_store_event_enters_the_user_log.
(* Added by the ca-canary merge of 2026-11-28 (DR-139, model 6.5; the case 2
   arbitration record, C2-1 and C2-3): Rule A in the close. Under the premises of
   F9 the close under Rule A is the close of F9; with no premise on the moves, each
   channel grows by at most what the accepted moves paid on it for every monotone,
   subadditive amount length; and the rule before Rule A fails. *)
Print Assumptions NativeCellStorage.rule_a_accepts_true.
Print Assumptions NativeCellStorage.close_pre_live_agrees.
Print Assumptions NativeCellStorage.close_charges_pre_live_eq.
Print Assumptions NativeCellStorage.close_charge_is_order_free_pre_live.
Print Assumptions NativeCellStorage.cell_bytes_with.
Print Assumptions NativeCellStorage.remove_one_perm.
Print Assumptions NativeCellStorage.wsum_sub_bag.
Print Assumptions NativeCellStorage.final_le_view_written.
Print Assumptions NativeCellStorage.wallet_weight_after_move.
Print Assumptions NativeCellStorage.on_weight_cell.
Print Assumptions NativeCellStorage.remainder_amount.
Print Assumptions NativeCellStorage.balance_after_move_any.
Print Assumptions NativeCellStorage.ledger_after_self_move.
Print Assumptions NativeCellStorage.deposit_bytes_sum.
Print Assumptions NativeCellStorage.remainder_growth.
Print Assumptions NativeCellStorage.record_term_bound.
Print Assumptions NativeCellStorage.wallet_step_rule_a.
Print Assumptions NativeCellStorage.close_wallet_rule_a.
Print Assumptions NativeCellStorage.ledger_step_rule_a.
Print Assumptions NativeCellStorage.close_ledger_rule_a.
Print Assumptions NativeCellStorage.close_bytes_paid_per_channel_rule_a.
Print Assumptions NativeCellStorage.close_bytes_paid_per_channel_rule_a_binary.
Print Assumptions NativeCellStorage.nc_live_only_acceptance_leaves_unpaid_bytes.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4
   and the cell view): the replay cell view of the REV natives (design section
   9.8) and review finding V1. The view prepends and removes at the index as the
   HotStore does, every sequence of operations matches the HotStore, a restore
   undoes the cell writes, the warm step keeps a present entry, and three negative
   controls. Required without Import. *)
From CostAccountedRho Require NativeCellView.
Print Assumptions NativeCellView.view_put_is_cons.
Print Assumptions NativeCellView.view_remove_is_remove_nth.
Print Assumptions NativeCellView.view_ops_match_hot_store.
Print Assumptions NativeCellView.restore_undoes_cells.
Print Assumptions NativeCellView.idempotent_warm_keeps_the_present_entry.
Print Assumptions NativeCellView.nc_strict_fill_fails_on_a_present_key.
Print Assumptions NativeCellView.nc_append_view_misremoves.
Print Assumptions NativeCellView.nc_separate_store_misses_the_reservation.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.4 of revision 2
   of the recording-format design): the close order of the REV natives. A replay
   that follows the lists of a play repeats that play, the waits of an honest
   record are acyclic, the charges are order free (F9 and T8), every verdict on
   the record of a completed play is Accepted, the cyclic forged order of C1
   stalls, and three negative controls. Required without Import. *)
From CostAccountedRho Require NativeCloseOrder.
Print Assumptions NativeCloseOrder.len_snoc.
Print Assumptions NativeCloseOrder.nth_error_snoc_old.
Print Assumptions NativeCloseOrder.nth_error_snoc_new.
Print Assumptions NativeCloseOrder.nth_error_snoc_inv.
Print Assumptions NativeCloseOrder.nth_error_some_lt.
Print Assumptions NativeCloseOrder.lt_nth_error_some.
Print Assumptions NativeCloseOrder.firstn_snoc_prefix.
Print Assumptions NativeCloseOrder.firstn_snoc_len.
Print Assumptions NativeCloseOrder.firstn_S_nth.
Print Assumptions NativeCloseOrder.upd_same.
Print Assumptions NativeCloseOrder.upd_other.
Print Assumptions NativeCloseOrder.updt_same.
Print Assumptions NativeCloseOrder.updt_other.
Print Assumptions NativeCloseOrder.charge_exact_start.
Print Assumptions NativeCloseOrder.charge_exact_step.
Print Assumptions NativeCloseOrder.play_facts_start.
Print Assumptions NativeCloseOrder.E_step_inv.
Print Assumptions NativeCloseOrder.E_step_old.
Print Assumptions NativeCloseOrder.E_step_new.
Print Assumptions NativeCloseOrder.state_at_step.
Print Assumptions NativeCloseOrder.h_step_old.
Print Assumptions NativeCloseOrder.h_step_len.
Print Assumptions NativeCloseOrder.play_facts_step.
Print Assumptions NativeCloseOrder.play_facts_hold.
Print Assumptions NativeCloseOrder.replay_facts_hold.
Print Assumptions NativeCloseOrder.close_replay_follows_recorded_order.
Print Assumptions NativeCloseOrder.unexecuted_step.
Print Assumptions NativeCloseOrder.enabled_below.
Print Assumptions NativeCloseOrder.close_turn_waits_acyclic.
Print Assumptions NativeCloseOrder.play_charge_exact.
Print Assumptions NativeCloseOrder.replay_charge_exact.
Print Assumptions NativeCloseOrder.draw_over_ext.
Print Assumptions NativeCloseOrder.close_charge_is_order_free.
Print Assumptions NativeCloseOrder.enabled_is_live.
Print Assumptions NativeCloseOrder.behind_enabled.
Print Assumptions NativeCloseOrder.caught_up.
Print Assumptions NativeCloseOrder.consumed_when_caught_up.
Print Assumptions NativeCloseOrder.honest_close_replay_accepts.
Print Assumptions NativeCloseOrder.start_state_play.
Print Assumptions NativeCloseOrder.run_play.
Print Assumptions NativeCloseOrder.nc_close_order_dropped_differs.
Print Assumptions NativeCloseOrder.nc_source_only_order_misorders_deposit.
Print Assumptions NativeCloseOrder.cyclic_replay_stuck.
Print Assumptions NativeCloseOrder.forged_cycle_stalls.
Print Assumptions NativeCloseOrder.nc_cyclic_order_hangs_without_progress.
(* Added by the ca-canary merge of 2026-11-28 (DR-139, model 6.5; the case 2
   arbitration record, C2-1): Rule A. A call whose dry run on closePre refuses takes
   no step and pays nothing in play and in replay, and every call that wrote passed
   its dry run and pays its F9 charge. *)
Print Assumptions NativeCloseOrder.play_no_step_empty.
Print Assumptions NativeCloseOrder.replay_no_step_empty.
Print Assumptions NativeCloseOrder.replay_consumed_named.
Print Assumptions NativeCloseOrder.pre_refusal_takes_no_turn.
Print Assumptions NativeCloseOrder.metered_write_is_paid.
Print Assumptions NativeCloseOrder.rule_a_prog_holds.
(* Added by the ca-canary merge of 2026-11-30 (DR-139; fix F-1, the close-failure
   check of lane DOC): the close step of the record's replay with the close's cost.
   Under the corrected rule, an accepted failed close replays with kappa = 0, so the
   record of a play replays; the rule keeps the check of the measured cost on a
   record that claims no failed close, and a void record with a cost does not
   replay. The negative control is the rule before fix F-1. *)
Print Assumptions NativeCloseOrder.honest_close_record_replays.
Print Assumptions NativeCloseOrder.void_cost_zero_keeps_the_measured_check.
Print Assumptions NativeCloseOrder.void_cost_zero_rejects_a_void_record_with_cost.
Print Assumptions NativeCloseOrder.nc_measured_failed_close_cost_rejects_honest.
(* Added by the ca-canary merge of 2026-11-25 (DR-140, section 6.3 of revision 2
   of the recording-format design, with R3-4 and R3-8 of its third review): step 6
   and its record. The verdict and the settlement of a firing are order free, the
   fold that the scope flags route equals play, the fold's remaining_at with the
   holds equals play's ledger, the holds of the close fit in any order, a precharge
   is charged once, and five negative controls. Required without Import. *)
From CostAccountedRho Require NativeFiringRecord.
Print Assumptions NativeFiringRecord.scope_run_exhausted_stays.
Print Assumptions NativeFiringRecord.scope_run_exhausted_iff.
Print Assumptions NativeFiringRecord.usage_sum_permutation.
Print Assumptions NativeFiringRecord.draw_sum_permutation.
Print Assumptions NativeFiringRecord.has_non_holder_permutation.
Print Assumptions NativeFiringRecord.firing_verdict_order_free.
Print Assumptions NativeFiringRecord.scope_run_within_totals.
Print Assumptions NativeFiringRecord.firing_settlement_order_free.
Print Assumptions NativeFiringRecord.scope_flag_fold_equals_play.
Print Assumptions NativeFiringRecord.fold_remaining_with_holds_equals_play.
Print Assumptions NativeFiringRecord.granted_needs_fit.
Print Assumptions NativeFiringRecord.all_fit_of_sum.
Print Assumptions NativeFiringRecord.need_sum_permutation.
Print Assumptions NativeFiringRecord.holds_fit_any_order.
Print Assumptions NativeFiringRecord.reused_links_cost_nothing.
Print Assumptions NativeFiringRecord.precharge_retry_charges_once.
Print Assumptions NativeFiringRecord.precharged_link_charges_once.
Print Assumptions NativeFiringRecord.nc_accepted_attempt_tie_ambiguous.
Print Assumptions NativeFiringRecord.nc_live_scope_verdict_diverges.
Print Assumptions NativeFiringRecord.nc_unrecorded_holds_misfold.
Print Assumptions NativeFiringRecord.nc_sequential_deferred_runs_stall.
Print Assumptions NativeFiringRecord.nc_none_otherwise_rejects_honest.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2
   of the recording-format design, with R3-2, R3-3, R3-5 and R3-6 of its third
   review and rule RC): the owner refusals of the Stored check. Replay's walk on
   a repeated channel takes play's picks, the collector keeps only purses that
   play consulted, an honest final pass collects nothing, an omission that
   changes the outcome is collected, the read log covers the decisions, Play-0
   gives the tree's outcome on a fixpoint, relisting ends within room + 1
   passes, and four negative controls. Required without Import. *)
From CostAccountedRho Require NativeOwnerRefusal.
Print Assumptions NativeOwnerRefusal.item_ok_agree.
Print Assumptions NativeOwnerRefusal.consult_owner.
Print Assumptions NativeOwnerRefusal.available_marked.
Print Assumptions NativeOwnerRefusal.available_unmarked.
Print Assumptions NativeOwnerRefusal.rwalk_available.
Print Assumptions NativeOwnerRefusal.rassign_available.
Print Assumptions NativeOwnerRefusal.available_unmarked_list.
Print Assumptions NativeOwnerRefusal.replay_walk_matches_play_walk.
Print Assumptions NativeOwnerRefusal.walk_agree.
Print Assumptions NativeOwnerRefusal.assign_agree.
Print Assumptions NativeOwnerRefusal.group_agree.
Print Assumptions NativeOwnerRefusal.join_agree.
Print Assumptions NativeOwnerRefusal.group_fires_single.
Print Assumptions NativeOwnerRefusal.group_seen_single.
Print Assumptions NativeOwnerRefusal.group_kept_single.
Print Assumptions NativeOwnerRefusal.group_kept_repeated.
Print Assumptions NativeOwnerRefusal.group_kept_in_seen.
Print Assumptions NativeOwnerRefusal.play0_le_truth.
Print Assumptions NativeOwnerRefusal.play0_le_lenient.
Print Assumptions NativeOwnerRefusal.pick_monotone.
Print Assumptions NativeOwnerRefusal.pick_found_iff.
Print Assumptions NativeOwnerRefusal.pick_none_seen.
Print Assumptions NativeOwnerRefusal.pick_permutation_none.
Print Assumptions NativeOwnerRefusal.group_kept_subset.
Print Assumptions NativeOwnerRefusal.restricted_s4_subset_of_play_walk.
Print Assumptions NativeOwnerRefusal.filter_none.
Print Assumptions NativeOwnerRefusal.rc_honest_final_pass_collects_nothing.
Print Assumptions NativeOwnerRefusal.forallb_false_exists.
Print Assumptions NativeOwnerRefusal.omission_consulted.
Print Assumptions NativeOwnerRefusal.group_omission_kept.
Print Assumptions NativeOwnerRefusal.end_check_detects_omission.
Print Assumptions NativeOwnerRefusal.rc_outcome_changing_omission_collected.
Print Assumptions NativeOwnerRefusal.read_log_covers_decisions.
Print Assumptions NativeOwnerRefusal.group_lenient_fires.
Print Assumptions NativeOwnerRefusal.play_zero_equals_lenient_on_fixpoint.
Print Assumptions NativeOwnerRefusal.reaches_final_mono.
Print Assumptions NativeOwnerRefusal.relist_reaches_final_within.
Print Assumptions NativeOwnerRefusal.relist_monotone_terminates.
Print Assumptions NativeOwnerRefusal.nc_restricted_collector_misses_coupling.
Print Assumptions NativeOwnerRefusal.nc_unrestricted_s4_rejects_honest_pass.
Print Assumptions NativeOwnerRefusal.nc_named_event_collects.
Print Assumptions NativeOwnerRefusal.nc_unverified_read_accepts_forged_budget.
(* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+ of the
   attribution ruling of 2026-11-28, lane K3, task K3-3): who pays the measures
   of a COMM row. The native total is the client part plus the owner part, one
   region pays the byte measures under the guard, the byte measures never
   vanish, the collapse gives a membrane one region, a region has one origin,
   and five negative controls. Changed by the ca-canary merge of 2026-11-29
   (DR-139; decision 9, lane K3, task K3-4): two negative controls of the held
   reducers. Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5,
   lane K3, task K3-5): the residual (g') of the opaque held place. Changed by
   the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305; the ARB3 verdict
   of 2026-12-01, Q4 and Q5; the RT3 verdict of 2026-12-01, Q5 output (10)): no
   held reducer exists, so the held places go with their two controls and the
   residual (g'), and a negative control keeps today's send that records a
   caller. Required without Import. *)
From CostAccountedRho Require CommRowAttribution.
Print Assumptions CommRowAttribution.metered_identity.
Print Assumptions CommRowAttribution.bytes_once_under_guard.
Print Assumptions CommRowAttribution.bytes_never_vanish.
Print Assumptions CommRowAttribution.guard_fails_for_all_unit_continuation.
Print Assumptions CommRowAttribution.nc_all_unit_continuation_loses_bytes.
Print Assumptions CommRowAttribution.nc_all_unit_continuation_instance.
Print Assumptions CommRowAttribution.nc_every_region_pays_bytes_twice.
Print Assumptions CommRowAttribution.nc_paid_usage_routing_breaks_identity.
Print Assumptions CommRowAttribution.one_cell_per_membrane.
Print Assumptions CommRowAttribution.membrane_is_one_origin.
Print Assumptions CommRowAttribution.nc_per_region_cell_keeps_two_regions.
Print Assumptions CommRowAttribution.nc_encoding_split_keeps_two_regions.
Print Assumptions CommRowAttribution.nc_client_lane_wide_joins_origins.
Print Assumptions CommRowAttribution.nc_caller_recorded_keeps_two_regions.
(* Retired by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305; the
   ARB3 verdict of 2026-12-01, Q4 and Q5: "Remove the held places, retire their
   two controls and the (g') lemma"). The retired queries were:
   [Print Assumptions CommRowAttribution.nc_held_never_origin_keeps_two_regions.]
   [Print Assumptions CommRowAttribution.nc_held_always_origin_joins_origins.]
   [Print Assumptions CommRowAttribution.residual_g_prime_opaque_held_of_the_run_keeps_its_own_region.] *)
(* Added by the ca-canary merge of 2026-11-30 (R-21, the arbitration verdict of
   2026-11-30, section 3): a region has a price, the client part is kappa (the
   client's regions and the owner regions at price 0), and the owner part is the
   priced owner regions, each leaf counted (metered_identity, above). The
   identity before R-21 stays as fold_identity, and the control counts an owner
   at price 0 twice. *)
Print Assumptions CommRowAttribution.fold_identity.
Print Assumptions CommRowAttribution.metered_identity_counts_each_leaf_of_a_priced_compound_owner.
Print Assumptions CommRowAttribution.nc_price_zero_twice_breaks_identity.
(* item 2509 — consensus-core vs diagnostic-only split of the full replay payload. *)
Print Assumptions rb_full_replay_payload_equiv_split.
Print Assumptions rb_full_replay_payload_equiv_implies_consensus.
Print Assumptions rb_full_replay_payload_consensus_coarser_than_full.
From CostAccountedRho Require Import BlockHeapLifecycle.
Print Assumptions positive_interval_counter_is_bounded.
Print Assumptions trim_is_requested_exactly_at_the_boundary.
Print Assumptions every_block_default_reclaims_retained_heap.
Print Assumptions block_reclamation_is_semantically_invisible.
Print Assumptions reclamation_choice_does_not_change_semantic_commits.
Print Assumptions safe_finish_preserves_retained_counter_bound.
Print Assumptions default_boundary_bounds_resident_heap.
Print Assumptions missing_boundary_reclamation_exceeds_two_slot_envelope.
From CostAccountedRho Require Import MultiShardConcurrency.
Print Assumptions foreign_action_trace_preserves_protected_shard.
Print Assumptions action_trace_preserves_per_shard_conservation.
Print Assumptions action_trace_preserves_per_shard_root_alignment.
Print Assumptions distinct_shard_actions_commute_pointwise.
Print Assumptions admitted_serial_commits_have_no_lost_updates.
Print Assumptions admitted_serial_commits_preserve_conservation.
Print Assumptions shared_worker_capstone.
From CostAccountedRho Require Import FundingSlotBootstrap.
Print Assumptions scaffold_install_is_conserving.
Print Assumptions eager_located_install_rejects_new_zero_purses.
Print Assumptions staged_scaffold_install_needs_no_candidate_purse_supply.
Print Assumptions dual_purse_funding_is_exact_and_conserving.
Print Assumptions insufficient_dual_purse_funding_is_atomic.
Print Assumptions rejected_dual_purse_funding_preserves_registry.
Print Assumptions accepted_dual_purse_funding_creates_both_vaults.
Print Assumptions eager_target_creation_breaks_rejection_atomicity.
Print Assumptions slot_only_funding_cannot_satisfy_positive_outer_bound.
Print Assumptions dual_funding_establishes_local_sufficiency.
Print Assumptions activation_requires_gateway_authentication.
Print Assumptions activation_requires_both_located_purses.
Print Assumptions activated_lollipop_settlement_is_exact_and_conserving.
Print Assumptions witnesses_are_exactly_selected.
Print Assumptions every_witness_is_a_policy_member.
Print Assumptions funding_is_exact_selected_projection.
Print Assumptions unsigned_policy_member_is_not_funded.
Print Assumptions native_and_ethereum_schemes_share_ground_authority.
Print Assumptions policy_rejects_duplicate_ground_owner.
Print Assumptions different_presence_changes_commitment_preimage.
Print Assumptions equal_commitment_preimage_has_equal_authority_projection.
Print Assumptions accepted_threshold_meets_quorum.
Print Assumptions selected_length_bounded.
Print Assumptions selected_no_duplicates.
Print Assumptions unique_ground_projection.
Print Assumptions accepted_funding_has_no_duplicate_ground.
Print Assumptions accepted_funding_arity_bounds.
Print Assumptions member_cap_checks_absent_members.
Print Assumptions raising_member_cap_preserves_authorization.
Print Assumptions select_paired_present.
Print Assumptions paired_selection_permutation.
Print Assumptions paired_input_permutation_preserves_funding.
Print Assumptions presence_must_move_with_its_principal.
Print Assumptions principal_present_exact.
Print Assumptions canonical_selection_uses_policy_order.
Print Assumptions canonical_selection_permutation_invariant.
Print Assumptions canonical_selection_preserves_every_selected_member.
Print Assumptions canonical_authorization_construction.
Print Assumptions canonical_construction_ignores_selected_input_order.
Print Assumptions native_members_unique.
Print Assumptions native_members_ground_unique.
Print Assumptions every_positive_arity_has_allof_authorization.
Print Assumptions verified_partition_covers_every_candidate.
Print Assumptions verified_partition_has_no_dual_disposition.
Print Assumptions processed_evidence_is_exactly_admitted.
Print Assumptions count_equality_does_not_establish_identity_equality.
Print Assumptions primary_signature_identity_is_not_injective.
Print Assumptions absent_publication_inserts_complete_evidence.
Print Assumptions identical_publication_is_idempotent.
Print Assumptions conflicting_publication_preserves_existing_store.
Print Assumptions peer_bytes_leave_store_unchanged.
Print Assumptions durable_proof_precedes_cache_entry.
Print Assumptions crash_exposes_before_or_after_transaction.
Print Assumptions validators_with_equal_artifacts_publish_equal_evidence.
Print Assumptions OfferedOnlyActivation.accepted_genesis_is_active.
Print Assumptions OfferedOnlyActivation.an_inactive_genesis_is_refused.
Print Assumptions OfferedOnlyActivation.admission_rejects_body_only.
Print Assumptions OfferedOnlyActivation.selection_is_height_independent.
Print Assumptions OfferedOnlyActivation.selection_contains_only_offered.
Print Assumptions OfferedOnlyActivation.validation_rejects_body_only.
Print Assumptions OfferedOnlyActivation.validation_accepts_offered_only.
Print Assumptions OfferedOnlyActivation.reachable_states_are_offered_only.
Print Assumptions OfferedOnlyActivation.an_inactive_flag_reaches_a_body_only_state.
Print Assumptions OfferedOnlyActivation.all_scopes_is_exhaustive.
Print Assumptions OfferedOnlyActivation.genesis_replay_is_symmetric_with_genesis_play.
Print Assumptions OfferedOnlyActivation.genesis_runs_in_the_trusted_install_scope_at_cost_zero.
Print Assumptions OfferedOnlyActivation.only_user_deploys_charge_a_payer.
Print Assumptions OfferedOnlyActivation.the_estimate_uses_the_meter_of_user_deploys.
Print Assumptions OfferedOnlyActivation.historical_body_only_execution_is_refused.
Print Assumptions OfferedOnlyActivation.every_other_kind_executes_its_term.
Print Assumptions GenesisVersionAdoption.legacy_genesis_keeps_local_version.
Print Assumptions GenesisVersionAdoption.policy_genesis_adopts_header_version.
Print Assumptions GenesisVersionAdoption.adopted_policy_passes_adopt_check.
Print Assumptions GenesisVersionAdoption.unadopted_mismatch_fails_adopt_check.
Print Assumptions GenesisVersionAdoption.policy_genesis_version_is_node_independent.
Print Assumptions GenesisVersionAdoption.joined_node_runs_the_genesis_version.
Print Assumptions GenesisVersionAdoption.joined_anchor_at_the_genesis_version_passes_adopt_check.
Print Assumptions GenesisVersionAdoption.joined_anchor_version_mismatch_fails_adopt_check.
Print Assumptions GenesisVersionAdoption.policy_identity_is_the_genesis_root.
Print Assumptions GenesisVersionAdoption.adopted_identity_is_anchor_independent.
Print Assumptions GenesisVersionAdoption.anchor_bound_identity_splits_joined_nodes.
Print Assumptions GenesisVersionAdoption.create_genesis_some.
Print Assumptions GenesisVersionAdoption.created_genesis_has_the_configured_version.
Print Assumptions GenesisVersionAdoption.created_genesis_is_protocol_6_with_a_policy.
Print Assumptions GenesisVersionAdoption.created_genesis_is_context_valid.
Print Assumptions GenesisVersionAdoption.created_genesis_passes_adopt_check.
Print Assumptions GenesisVersionAdoption.genesis_without_a_schedule_is_refused.
Print Assumptions GenesisVersionAdoption.genesis_other_than_protocol_6_is_refused.
Print Assumptions GenesisVersionAdoption.schedule_that_disagrees_with_the_version_is_refused.
Print Assumptions GenesisVersionAdoption.schedule_derived_genesis_ignores_the_configured_version.
Print Assumptions GenesisVersionAdoption.caps_only_genesis_keeps_the_local_version.
Print Assumptions NativePathDeltaCodec.encode_one_decodes.
Print Assumptions NativePathDeltaCodec.decode_one_canonical.
Print Assumptions NativePathDeltaCodec.delta_codec_round_trip.
Print Assumptions NativePathDeltaCodec.delta_codec_canonical.
Print Assumptions NativePathDeltaCodec.delta_encoding_unique.
Print Assumptions MeteredComparison.chunk_scan_result.
Print Assumptions MeteredComparison.chunk_scan_charge_bounded.
Print Assumptions MeteredComparison.chunk_scan_equal_prefix_charges_all.
Print Assumptions MeteredComparison.metered_lex_compare_correct.
Print Assumptions MeteredComparison.metered_operation_compare_correct.
Print Assumptions NativeCandidateDigestCache.cached_comparison_is_original_comparison.
Print Assumptions NativeCandidateDigestCache.caching_preserves_candidate_order.
Print Assumptions CandidateSourceOrder.canonical_sort_permutation.
Print Assumptions CandidateSourceOrder.canonical_sort_sorted.
Print Assumptions CandidateSourceOrder.sorted_permutation_unique.
Print Assumptions CandidateSourceOrder.two_phase_is_canonical.
Print Assumptions CandidateSourceOrder.lazy_two_phase_is_canonical.
Print Assumptions CandidateSourceOrder.phase_one_ignores_digests.
Print Assumptions CandidateSourceOrder.digests_only_for_ties.
Print Assumptions CandidateSourceOrder.distinct_sources_need_no_digest.
Print Assumptions CandidateSourceOrder.two_phase_digests_only_for_ties.
Print Assumptions CandidateSourceOrder.two_phase_distinct_sources_need_no_digest.
Print Assumptions CandidateSourceOrder.candidate_order_insertion_independent.
Print Assumptions CandidateSourceOrder.filter_commutes_with_canonical_sort.
Print Assumptions CandidateSourceOrder.index_only_key_is_insertion_dependent.
Print Assumptions CandidateSourceOrder.source_only_key_is_insertion_dependent.
Print Assumptions ObservationReadCoverage.trace_covered.
Print Assumptions ObservationReadCoverage.legacy_trace_covered.
Print Assumptions ObservationReadCoverage.trace_reads_equal_legacy_reads.
Print Assumptions ObservationReadCoverage.legacy_excess.
Print Assumptions ObservationReadCoverage.charge_independent_of_body_and_guard.
Print Assumptions ObservationReadCoverage.legacy_charge_depends_on_unread_body.
Print Assumptions IncrementalTreeBacking.incremental_charges_telescope.
Print Assumptions IncrementalTreeBacking.incremental_bytes_from_empty.
Print Assumptions IncrementalTreeBacking.incremental_operations_from_empty.
Print Assumptions IncrementalTreeBacking.incremental_prefix_covers_nodes.
Print Assumptions IncrementalTreeBacking.legacy_cumulative_quadratic.
Print Assumptions IncrementalTreeBacking.incremental_nodes_linear.
Print Assumptions IncrementalTreeBacking.charges_cover_retained_with_removals.
Print Assumptions IncrementalTreeBacking.legacy_example.
Print Assumptions OrderedLookupBound.btree_size_lower_bound.
Print Assumptions OrderedLookupBound.btree_search_comparisons.
Print Assumptions OrderedLookupBound.btree_height_bound.
Print Assumptions OrderedLookupBound.search_within_size_bound.
Print Assumptions OrderedLookupBound.linear_charge_example.
Print Assumptions OrderedLookupBound.height_bound_monotone.
Print Assumptions OrderedLookupBound.search_visits_le_height.
Print Assumptions OrderedLookupBound.search_within_bound.
Print Assumptions OrderedLookupBound.pre_operation_size_undercharges.
Print Assumptions OrderedLookupBound.summed_size_undercharges.
Print Assumptions NativeSharedReads.shared_selection_equals_deep_selection.
Print Assumptions NativeSharedReads.prefetch_then_read_equals_read.
Print Assumptions NativeSharedReads.cleanup_prepaid_preserved.
Print Assumptions NativeSharedReads.every_release_was_prepaid.
Print Assumptions NativeSharedReads.fill_without_prepay_releases_unpaid.
Print Assumptions NativeSharedReads.prepaid_fill_releases_paid.
Print Assumptions NativeSharedReads.rejected_cold_read_leaves_cache.
Print Assumptions NativeSharedReads.accepted_cold_read_equals_read.
Print Assumptions NativeSharedReads.insert_first_fills_cache_on_rejection.
Print Assumptions NativeSharedReads.shared_replace_needs_no_payload_cleanup.
Print Assumptions NativeSharedReads.fill_unobservable.
Print Assumptions NativeSharedReads.uncached_cold_read_equals_read.
Print Assumptions NativeSharedReads.uncached_reads_leave_writes_only.
Print Assumptions NativeSharedReads.cache_state_independent_charge.
Print Assumptions NativeSharedReads.filling_reads_change_later_charge.
Print Assumptions NativeSharedReads.history_only_read_is_stale_after_write.
Print Assumptions NativePathTrie.chain_snoc.
Print Assumptions NativePathTrie.digest_chain_correct.
Print Assumptions NativePathTrie.occurrence_key_correct.
Print Assumptions NativePathTrie.unchained_digest_collides.
Print Assumptions NativePathTrie.node_identity_is_path_equality.
Print Assumptions NativePathTrie.child_spec.
Print Assumptions NativePathTrie.intern_spec.
Print Assumptions NativePathTrie.path_of_ancestor.
Print Assumptions NativePathTrie.trie_decode_denotes_paths.
Print Assumptions NativePathTrie.trie_nodes_bounded_by_suffixes.
Print Assumptions NativePathTrie.trie_dfs_is_lex_sort.
Print Assumptions NativePathTrie.preorder_unique.
Print Assumptions NativePathTrie.preorder_complete.
Print Assumptions NativePathTrie.materialized_segments_quadratic.
Print Assumptions NativePathTrie.materialized_segments_exceed_journal_limit.
Print Assumptions AggregatedAcquisitionDemand.aggregate_preserves_counts.
Print Assumptions AggregatedAcquisitionDemand.aggregate_expansion_permutation.
Print Assumptions AggregatedAcquisitionDemand.aggregate_preserves_weighted_usage.
Print Assumptions AggregatedAcquisitionDemand.aggregate_preserves_partition.
Print Assumptions AggregatedAcquisitionDemand.aggregate_preserves_exhaustion.
Print Assumptions AggregatedAcquisitionDemand.aggregate_keys_distinct.
Print Assumptions AggregatedAcquisitionDemand.aggregated_payment_exact.
Print Assumptions AggregatedAcquisitionDemand.occurrence_key_work_exceeds_aggregated.
Print Assumptions NativeDuplicatePrefilter.identity_eq_implies_source_hash_eq.
Print Assumptions NativeDuplicatePrefilter.prefiltered_duplicate_equals_scan.
Print Assumptions NativeDuplicatePrefilter.prefilter_builds_identities_only_on_hash_ties.
Print Assumptions NativeDuplicatePrefilter.permuted_patterns_share_hash.
Print Assumptions FreeMapExtraction.extraction_by_move_equals_lookup.
Print Assumptions FreeMapExtraction.legacy_extraction_charge_quadratic.
Print Assumptions FreeMapExtraction.legacy_extraction_charge_example.
Print Assumptions NativeDigestIndex.ord_size_lower_bound.
Print Assumptions NativeDigestIndex.ord_root_lower_bound.
Print Assumptions NativeDigestIndex.bsearch_le_5.
Print Assumptions NativeDigestIndex.ord_search_comparisons.
Print Assumptions NativeDigestIndex.ord_levels_bound_monotone.
Print Assumptions NativeDigestIndex.ord_levels_within_bound.
Print Assumptions NativeDigestIndex.ord_search_within_bound.
Print Assumptions NativeDigestIndex.key_bound_levels.
Print Assumptions NativeDigestIndex.ord_insert_allocations_le.
Print Assumptions NativeDigestIndex.ord_replace_allocations_le.
Print Assumptions NativeDigestIndex.per_key_schedule_total_invariant.
Print Assumptions NativeDigestIndex.population_charge_schedule_dependent.
Print Assumptions NativeDigestIndex.legacy_insert_nodes_example.
Print Assumptions NativeDigestIndex.collision_check_found.
Print Assumptions NativeDigestIndex.collision_check_absent.
Print Assumptions NativeDigestIndex.collision_check_collision.
Print Assumptions NativeDigestIndex.collision_check_preserves_key_semantics.
Print Assumptions NativeDigestIndex.insert_checked_keyed.
Print Assumptions NativeDigestIndex.unchecked_lookup_returns_another_key.
Print Assumptions NativeDirtyExport.leaf_reencodes.
Print Assumptions NativeDirtyExport.clean_cold_fill_round_trips.
Print Assumptions NativeDirtyExport.written_history_fills_round_trip.
Print Assumptions NativeDirtyExport.unsorted_leaf_reencodes_differently.
Print Assumptions NativeDirtyExport.update_idempotent.
Print Assumptions NativeDirtyExport.dirty_export_equals_full_export.
Print Assumptions NativeDirtyExport.dirty_invariant_preserved.
Print Assumptions NativeDirtyExport.reachable_dirty_export_equals_full_export.
Print Assumptions NativeDirtyExport.write_without_dirty_changes_root.
Print Assumptions SystemResidueSeal.unit_payer_keeps_its_region.
Print Assumptions SystemResidueSeal.in_deploy_resolution_returns_the_payer_region.
Print Assumptions SystemResidueSeal.in_deploy_charge_refines_inheritance.
Print Assumptions SystemResidueSeal.cross_deploy_residue_has_no_demand.
Print Assumptions SystemResidueSeal.another_payer_never_resolves.
Print Assumptions SystemResidueSeal.other_entropy_never_resolves.
Print Assumptions SystemResidueSeal.signed_regions_never_resolve.
Print Assumptions SystemResidueSeal.user_term_still_charged.
Print Assumptions SystemResidueSeal.no_foreign_lane.
Print Assumptions SystemResidueSeal.system_residue_charges_only_the_current_payer.
Print Assumptions SystemResidueSeal.comm_charges_only_payer_or_user_signers.
Print Assumptions SystemResidueSeal.demand_is_writer_independent.
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267, F:305;
   the ARB3 verdict of 2026-12-01, Q1 (d), which withdraws DR-101 item 5): a
   process held in a variable that a system body runs stays in residue mode,
   and a negative control keeps today's held_process_reducer. The replaced
   query was
   [Print Assumptions SystemResidueSeal.held_process_residue_keeps_its_senders_lane.] *)
Print Assumptions SystemResidueSeal.held_process_residue_is_residue.
Print Assumptions SystemResidueSeal.nc_held_process_outside_residue_charges_a_later_deployment.
Print Assumptions SystemResidueSeal.last_writer_seal_charges_a_foreign_payer.
Print Assumptions SystemResidueSeal.never_resolving_loses_in_deploy_charges.
(* Added by the ca-canary merge of 2026-11-28 (DR-139; the guard of design C+):
   a resolved in-deployment residue has units > 0. *)
Print Assumptions SystemResidueSeal.in_deploy_residue_has_units.
(* Added by the ca-canary merge of 2026-11-28 (DR-139; R-1 of lane R1D): the
   full-region form of in_deploy_resolution_returns_the_payer_region with the
   firing limit of DR-140 item 4. The code before R-1 conflicts on a restoration,
   the fix is idempotent, the branch before DR-140 item 4 keeps the round trip,
   the fix keeps the lanes, and a wrong fix conflicts. Required without Import. *)
From CostAccountedRho Require SystemResidueFiringLimit.
Print Assumptions SystemResidueFiringLimit.resolve_in_deploy.
Print Assumptions SystemResidueFiringLimit.code_resolution_drops_every_limit.
Print Assumptions SystemResidueFiringLimit.code_restore_conflicts.
Print Assumptions SystemResidueFiringLimit.fixed_resolution_returns_the_opened_region.
Print Assumptions SystemResidueFiringLimit.fixed_restore_is_idempotent.
Print Assumptions SystemResidueFiringLimit.pre_dr140_round_trip.
Print Assumptions SystemResidueFiringLimit.the_fix_changes_no_lane.
Print Assumptions SystemResidueFiringLimit.fixed_foreign_residue_never_resolves.
Print Assumptions SystemResidueFiringLimit.reducer_limit_restore_conflicts.
(* G3 step S3b (DR-135), Rule H: held provenance.
   Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:256, F:264,
   F:305, F:524; the ARB3 verdict of 2026-12-01, Q5): Rule H is withdrawn. A
   received value runs for the context that runs it, a stored use charges the
   stored context, the control of F:256 is a theorem now, and two negative
   controls keep Rule H. The replaced queries were
   [Print Assumptions SystemResidueSeal.held_wrap_charges_the_holder.],
   [Print Assumptions SystemResidueSeal.held_price_is_independent_of_context.] and
   [Print Assumptions SystemResidueSeal.nc_unwrapped_subst_charges_the_body_owner.] *)
Print Assumptions SystemResidueSeal.received_value_runs_for_the_context.
Print Assumptions SystemResidueSeal.literal_never_takes_a_holder.
Print Assumptions SystemResidueSeal.unwrapped_subst_charges_the_body_owner.
Print Assumptions SystemResidueSeal.nc_rule_h_switch_charges_the_sender.
Print Assumptions SystemResidueSeal.nc_held_term_charges_the_sender_later.
Print Assumptions SystemResidueSeal.nc_literal_laundering_charges_the_caller.
(* Added by the ca-canary merge of 2026-11-30 (R-19, the arbitration verdict of
   2026-11-30, section 2): a value that is solely one signed term naming a
   wallet takes no held switch, so its seal is checked against the running
   membrane (F:306, F:307) and its region takes the price of the running
   context (F:524); a stated residual (D5); four negative controls.
   Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305; the
   ARB3 verdict of 2026-12-01, Q4 and Q5): every value runs for its context, so
   a value without a wallet seal runs for the context, D5 runs inline and is
   claimed, and two negative controls keep Rule H. The replaced queries were
   [Print Assumptions SystemResidueSeal.value_without_wallet_seal_keeps_rule_h.],
   [Print Assumptions SystemResidueSeal.held_switch_charges_like_run_value.] and
   [Print Assumptions SystemResidueSeal.residual_mixed_seal_is_checked_against_the_holder.] *)
Print Assumptions SystemResidueSeal.seal_checked_against_running_membrane.
Print Assumptions SystemResidueSeal.no_lift.
Print Assumptions SystemResidueSeal.seal_pays_at_owner_price.
Print Assumptions SystemResidueSeal.value_without_wallet_seal_runs_for_the_context.
Print Assumptions SystemResidueSeal.nc_rule_h_runs_an_unsealed_value_for_the_sender.
Print Assumptions SystemResidueSeal.nc_held_switch_refuses_d1.
Print Assumptions SystemResidueSeal.nc_held_switch_lifts_d4.
Print Assumptions SystemResidueSeal.nc_held_reducer_price_d6.
Print Assumptions SystemResidueSeal.nc_var_exit_only_refuses_d1_at_the_method_exit.
Print Assumptions SystemResidueSeal.nc_rule_h_refuses_d5.
(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267, F:308;
   D81; the ARB3 verdict of 2026-12-01, changes 1, 2 and 4; the RT3 verdict of
   2026-12-01, Q1 (3) and Q4): a body without a seal record. Its work is
   charged to the firer, a residue item records no caller, and its owner check
   admits only the unforgeable names that the body holds; five negative
   controls. *)
Print Assumptions SystemResidueSeal.system_body_work_is_charged_to_the_firer.
Print Assumptions SystemResidueSeal.nc_held_outside_residue_charges_the_caller.
Print Assumptions SystemResidueSeal.residue_item_has_no_caller.
Print Assumptions SystemResidueSeal.fired_residue_item_charges_its_firer.
Print Assumptions SystemResidueSeal.nc_system_caller_charges_the_caller.
Print Assumptions SystemResidueSeal.seal_in_system_body_is_refused.
Print Assumptions SystemResidueSeal.nc_running_deployment_authority_admits_the_firers_seal.
Print Assumptions SystemResidueSeal.nc_stacks_unchecked_admit_a_bare_stack.
Print Assumptions SystemResidueSeal.nc_unforgeable_name_is_refused.
(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288, F:305;
   the ARB3 verdict of 2026-12-01, Q4): the stored bytes of the deposits of a
   stack that a kind alone signs go under the owner's region in a body with a
   seal record, and are charged to the firer in a body without one; one
   negative control (today's fallback to the region of the running
   deployment). *)
Print Assumptions SystemResidueSeal.stack_bytes_go_under_the_owner_region.
Print Assumptions SystemResidueSeal.stack_bytes_in_a_system_body_charge_the_firer.
Print Assumptions SystemResidueSeal.nc_stack_bytes_fallback_charges_the_firing_deployment.
Print Assumptions FreeMapBindings.free_map_search_covered.
Print Assumptions FreeMapBindings.insert_level_moves_bounded.
Print Assumptions FreeMapBindings.insert_level_work_bounded.
Print Assumptions FreeMapBindings.level_charge_value.
Print Assumptions FreeMapBindings.internal_split_attains_charge.
Print Assumptions FreeMapBindings.last_level_within_charge.
Print Assumptions FreeMapBindings.insert_path_within_charge.
Print Assumptions FreeMapBindings.insert_within_size_charge.
Print Assumptions FreeMapBindings.insert_within_rust_charge.
Print Assumptions FreeMapBindings.clone_growth_covers_nodes.
Print Assumptions FreeMapBindings.remainder_charge_independent_of_bindings.
Print Assumptions FreeMapBindings.legacy_remainder_inspection_quadratic.
Print Assumptions FreeMapBindings.legacy_remainder_example.
Print Assumptions FreeMapBindings.kv_area_undercounts_internal_split.
Print Assumptions FreeMapBindings.eleven_slot_level_undercounts_leaf_split.
Print Assumptions FreeMapBindings.twelve_byte_header_undercounts_internal_split.
Print Assumptions FreeMapBindings.rejected_run_keeps_value.
Print Assumptions FreeMapBindings.in_place_merge_equals_copy_merge.
Print Assumptions FreeMapBindings.rejected_merge_leaves_map.
Print Assumptions FreeMapBindings.assign_first_merge_changes_map_on_rejection.
Print Assumptions MatcherReadsByReference.union_length.
Print Assumptions MatcherReadsByReference.union_empty_iff.
Print Assumptions MatcherReadsByReference.fold_union_empty_iff_all_empty.
Print Assumptions MatcherReadsByReference.lockstep_reads_equal.
Print Assumptions MatcherReadsByReference.lockstep_reads_bounded_by_pattern.
Print Assumptions MatcherReadsByReference.two_pattern_inspections_cover_lockstep_reads.
Print Assumptions MatcherReadsByReference.prefix_reads_decide.
Print Assumptions MatcherReadsByReference.target_inspection_grows_with_unread_target.
Print Assumptions MatcherReadsByReference.legacy_ground_charge_example.
Print Assumptions MatcherReadsByReference.retain_equals_filter.
Print Assumptions MatcherReadsByReference.retain_moves_and_drops.
Print Assumptions MatcherReadsByReference.retain_work_within_charge.
Print Assumptions MatcherReadsByReference.one_pass_charge_undercounts_retain.
Print Assumptions MatcherReadsByReference.membership_item_reads_le_items.
Print Assumptions MatcherReadsByReference.membership_probe_reads_le_items.
Print Assumptions MatcherReadsByReference.two_container_inspections_cover_membership_scan.
Print Assumptions MatcherReadsByReference.probe_and_container_inspections_undercount_scan.
Print Assumptions FundingFamilyEarlyExit.row_le_holds.
Print Assumptions FundingFamilyEarlyExit.case_charge_le_padded_sum.
Print Assumptions FundingFamilyEarlyExit.charge_above_exposure_rejects_every_node.
Print Assumptions FundingFamilyEarlyExit.largest_charge_above_exposure_admits_no_node.
Print Assumptions FundingFamilyEarlyExit.minimum_in_place_of_maximum_breaks_the_bound.
Print Assumptions FreeVariableFastPath.fast_path_equals_general.
Print Assumptions FreeVariableFastPath.fast_path_failure_state.
Print Assumptions FreeVariableFastPath.merge_keeps_other_levels.
Print Assumptions FreeVariableFastPath.fast_path_keeps_other_levels.
Print Assumptions FreeVariableFastPath.fast_fields_in_index_order.
Print Assumptions FreeVariableFastPath.fresh_merge_is_stored.
Print Assumptions FreeVariableFastPath.check_all_first_loses_partial_binding.
Print Assumptions FreeVariableFastPath.field_order_changes_failure_state.
Print Assumptions FreeVariableFastPath.legacy_free_variable_charge_includes_pattern_copy.
Print Assumptions FreeVariableFastPath.legacy_free_variable_charge_example.
Print Assumptions ChannelPositions.recorded_position_equals_first_equal_search.
Print Assumptions ChannelPositions.first_equal_search_equals_recorded_positions.
Print Assumptions ChannelPositions.selection_inputs_equal.
Print Assumptions ChannelPositions.recorded_position_names_equal_entry.
Print Assumptions ChannelPositions.entries_pairwise_unequal.
Print Assumptions ChannelPositions.positions_length.
Print Assumptions ChannelPositions.legacy_search_visits_position_plus_one.
Print Assumptions ChannelPositions.legacy_attempt_charge_uniform.
Print Assumptions ChannelPositions.legacy_trace_reserves_search_charge.
Print Assumptions ChannelPositions.legacy_attempt_trace_covered.
Print Assumptions ChannelPositions.recorded_attempt_trace_covered.
Print Assumptions ChannelPositions.recorded_attempt_charge.
Print Assumptions ChannelPositions.recorded_charge_le_legacy.
Print Assumptions ChannelPositions.read_before_reservation_is_not_covered.
Print Assumptions ChannelPositions.legacy_position_search_charge_example.
Print Assumptions ChannelPositions.small_channel_search_cheaper_than_word_example.
Print Assumptions ChannelPositions.pattern_index_names_another_channel_example.
Print Assumptions ChannelPositions.non_reflexive_equality_breaks_recorded_positions.
Print Assumptions IncomingDatumMove.incoming_fill_equals_copies.
Print Assumptions IncomingDatumMove.fill_gives_every_incoming_slot_the_value.
Print Assumptions IncomingDatumMove.selection_differs_only_at_incoming.
Print Assumptions IncomingDatumMove.fill_moves_once.
Print Assumptions IncomingDatumMove.fill_copies_further.
Print Assumptions IncomingDatumMove.fill_without_incoming_moves_nothing.
Print Assumptions IncomingDatumMove.borrowed_incoming_selection_equals_owned.
Print Assumptions IncomingDatumMove.fill_trace_covered.
Print Assumptions IncomingDatumMove.fill_trace_reserved.
Print Assumptions IncomingDatumMove.moved_charge_le_legacy.
Print Assumptions IncomingDatumMove.unmatched_charge_le_legacy.
Print Assumptions IncomingDatumMove.legacy_incoming_charge_counts_two_copies.
Print Assumptions IncomingDatumMove.legacy_incoming_charge_example.
Print Assumptions IncomingDatumMove.first_only_fill_differs_example.
Print Assumptions IncomingDatumMove.unfilled_selection_differs_example.
Print Assumptions IncomingDatumMove.copy_first_fill_is_not_covered_example.
Print Assumptions IncomingDatumMove.tiny_value_pass_exceeds_copies_example.
(* Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):
   FailedSettlementMergeIndex retired with its code. The retired queries were:
   [Print Assumptions FailedSettlementMergeIndex.failed_offered_index_is_settlement_suffix.]
   [Print Assumptions FailedSettlementMergeIndex.failed_offered_index_is_the_committed_part.]
   [Print Assumptions FailedSettlementMergeIndex.failed_offered_index_has_no_rolled_back_event.]
   [Print Assumptions FailedSettlementMergeIndex.successful_index_is_whole_log.]
   [Print Assumptions FailedSettlementMergeIndex.failed_legacy_index_is_empty.]
   [Print Assumptions FailedSettlementMergeIndex.replay_prefix_and_index_partition_the_log.]
   [Print Assumptions FailedSettlementMergeIndex.branch_merge_equals_base_commitment.]
   [Print Assumptions FailedSettlementMergeIndex.failed_wallet_delta_survives_branch_merge.]
   [Print Assumptions FailedSettlementMergeIndex.offered_branch_never_drops_silently.]
   [Print Assumptions FailedSettlementMergeIndex.applied_set_covers_every_kept_settlement.]
   [Print Assumptions FailedSettlementMergeIndex.failed_offered_witness_is_bound.]
   [Print Assumptions FailedSettlementMergeIndex.failed_offered_witness_index.]
   [Print Assumptions FailedSettlementMergeIndex.skip_rule_drops_failed_settlement.]
   [Print Assumptions FailedSettlementMergeIndex.full_log_rule_indexes_rolled_back_event.]
   [Print Assumptions FailedSettlementMergeIndex.user_prefix_rule_drops_settlement.]
   [Print Assumptions FailedSettlementMergeIndex.low_boundary_indexes_rolled_back_event.]
   [Print Assumptions FailedSettlementMergeIndex.high_boundary_drops_settlement_event.]
   [Print Assumptions FailedSettlementMergeIndex.dropped_wallet_map_loses_charge.]
   [Print Assumptions FailedSettlementMergeIndex.legacy_extension_changes_failed_legacy_index.]
   [Print Assumptions FailedSettlementMergeIndex.excluding_failed_deploys_misses_a_kept_settlement.] *)
Print Assumptions SignedLimitExhaustion.admissible_signed_limit_source_fixes_the_bound.
Print Assumptions SignedLimitExhaustion.admissible_bound_fits_the_limit.
Print Assumptions SignedLimitExhaustion.signed_limit_exhaustion_is_billable.
Print Assumptions SignedLimitExhaustion.signed_limit_exhaustion_retains_fresh_work_and_fee.
Print Assumptions SignedLimitExhaustion.signed_limit_exhaustion_within_signed_ceiling.
Print Assumptions SignedLimitExhaustion.certificate_exhaustion_is_unbilled_for_every_admissible_bound.
Print Assumptions SignedLimitExhaustion.certified_bound_equal_to_the_limit_is_unbilled.
Print Assumptions SignedLimitExhaustion.platform_failure_vetoes_signed_limit_exhaustion.
Print Assumptions SignedLimitExhaustion.play_and_replay_classify_identically.
Print Assumptions SignedLimitExhaustion.replay_of_a_signed_limit_denial_is_billable.
Print Assumptions SignedLimitExhaustion.sum_overflow_implies_bound_exceeded.
Print Assumptions SignedLimitExhaustion.zero_factor_charge_is_exact.
Print Assumptions SignedLimitExhaustion.charge_every_exhaustion_bills_a_certified_bound.
Print Assumptions SignedLimitExhaustion.never_charge_exhaustion_leaves_the_fee_unpaid.
Print Assumptions SignedLimitExhaustion.one_shared_class_cannot_meet_both_rules.
Print Assumptions SignedLimitExhaustion.value_derived_class_bills_a_certified_bound.
Print Assumptions RecordedExternalReplay.every_call_has_one_reply.
Print Assumptions RecordedExternalReplay.replay_agrees_with_play.
Print Assumptions RecordedExternalReplay.replay_order_independent.
Print Assumptions RecordedExternalReplay.recorded_success_within_room.
Print Assumptions RecordedExternalReplay.charge_covers_record.
Print Assumptions RecordedExternalReplay.missing_record_rejected.
Print Assumptions RecordedExternalReplay.unused_record_rejected.
Print Assumptions RecordedExternalReplay.every_attempted_call_is_paid.
Print Assumptions RecordedExternalReplay.live_replay_can_disagree.
Print Assumptions RecordedExternalReplay.fifo_replay_can_disagree.
Print Assumptions RecordedExternalReplay.unbounded_admission_exceeds_room.
Print Assumptions RecordedExternalReplay.aborting_failure_leaves_calls_unpaid.
Print Assumptions RecordedExternalReplay.unchecked_replay_accepts_a_misplaced_record.
Print Assumptions RecordedExternalReplay.duplicate_ids_can_disagree.
Print Assumptions CanonicalAuthorityWitness.canonical_idempotent_on_outputs.
Print Assumptions CanonicalAuthorityWitness.canonical_regions_eq_canonical_of_merged_copy.
Print Assumptions CanonicalAuthorityWitness.rekey_of_canonical_eq_canonical_of_rekey.
Print Assumptions CanonicalAuthorityWitness.witness_pipeline_eq_legacy_pipeline.
Print Assumptions CanonicalAuthorityWitness.witness_charge_le_legacy_charge.
Print Assumptions CanonicalAuthorityWitness.legacy_pipeline_validates_each_region_five_times.
Print Assumptions CanonicalAuthorityWitness.rekey_without_conflict_check_accepts_a_collision.
Print Assumptions CanonicalAuthorityWitness.reversed_merge_reports_another_error.
Print Assumptions IntroductionMeasurementReuse.varint_len_boundaries.
Print Assumptions IntroductionMeasurementReuse.premeasured_datum_eq_walked.
Print Assumptions IntroductionMeasurementReuse.premeasured_continuation_eq_walked.
Print Assumptions IntroductionMeasurementReuse.premeasured_continuation_none_iff_mismatch.
Print Assumptions IntroductionMeasurementReuse.premeasured_observation_eq_walked.
Print Assumptions IntroductionMeasurementReuse.naive_framing_differs_from_prost.
Print Assumptions IntroductionMeasurementReuse.walked_trace_covered.
Print Assumptions IntroductionMeasurementReuse.premeasured_trace_covered.
Print Assumptions IntroductionMeasurementReuse.fallback_trace_covered.
Print Assumptions IntroductionMeasurementReuse.premeasured_charge_independent_of_body.
Print Assumptions IntroductionMeasurementReuse.premeasured_reserves_le_walked.
Print Assumptions IntroductionMeasurementReuse.walked_charge_grows_with_premeasured_body.
Print Assumptions IntroductionMeasurementReuse.registry_conflict_rejects_in_both_orders.
Print Assumptions IntroductionMeasurementReuse.registry_equal_measurements_accepted.
Print Assumptions IntroductionMeasurementReuse.registry_first_measurement_persists.
Print Assumptions IntroductionMeasurementReuse.registry_unmeasured_entry_stays_unmeasured.
Print Assumptions IntroductionMeasurementReuse.registry_updates_on_distinct_identities_commute.
Print Assumptions IntroductionMeasurementReuse.unchecked_registry_accepts_two_lengths.
Print Assumptions StackSafeDemandWalk.iterative_walk_steps_are_linear.
Print Assumptions StackSafeDemandWalk.demand_compile_run_equivalence.
Print Assumptions StackSafeDemandWalk.demand_pda_equals_recursion.
Print Assumptions StackSafeDemandWalk.lazy_run_runs_the_flattened_program.
Print Assumptions StackSafeDemandWalk.iterative_walk_refines_recursion.
Print Assumptions StackSafeDemandWalk.arena_append_preserves_chain.
Print Assumptions StackSafeDemandWalk.arena_push_extends_chain.
Print Assumptions StackSafeDemandWalk.arena_push_preserves_order.
Print Assumptions StackSafeDemandWalk.trace_machine_refines_recursion.
Print Assumptions StackSafeDemandWalk.skipped_scope_pop_breaks_the_refinement.
Print Assumptions StackSafeDemandWalk.reordered_visit_breaks_the_refinement.
Print Assumptions StackSafeDemandWalk.bump_lanes_reverse.
Print Assumptions StackSafeDemandWalk.scope_demand_reads_the_chain_in_either_direction.
Print Assumptions StackSafeDemandWalk.collect_run_folds_the_events.
Print Assumptions StackSafeDemandWalk.collect_recursion_folds_the_events.
Print Assumptions StackSafeDemandWalk.collect_worklist_refines_recursion.
Print Assumptions StackSafeSignatureSort.flatten_machine_refines_recursion.
Print Assumptions StackSafeSignatureSort.flatten_machine_steps_are_linear.
Print Assumptions StackSafeSignatureSort.subst_machine_refines_recursion.
Print Assumptions StackSafeSignatureSort.subst_cost_is_linear.
Print Assumptions StackSafeSignatureSort.reversed_push_breaks_the_refinement.
Print Assumptions StackSafeSignatureSort.unreversed_close_breaks_the_refinement.
Print Assumptions StackSafeSignatureSort.skipped_close_breaks_the_refinement.
Print Assumptions StackSafeHistoryDecode.tree_simulation.
Print Assumptions StackSafeHistoryDecode.decode_rec_total.
Print Assumptions StackSafeHistoryDecode.machine_refines_recursion.
Print Assumptions StackSafeHistoryDecode.machine_steps_are_linear.
Print Assumptions StackSafeHistoryDecode.run_monotone.
Print Assumptions StackSafeHistoryDecode.machine_never_reports_invariant.
Print Assumptions StackSafeHistoryDecode.machine_is_never_wrong.
Print Assumptions StackSafeHistoryDecode.wf_round_trip.
Print Assumptions StackSafeHistoryDecode.decode_rec_round_trip.
Print Assumptions StackSafeHistoryDecode.machine_round_trip.
Print Assumptions StackSafeHistoryDecode.record_machine_refines_record_rec.
Print Assumptions StackSafeHistoryDecode.record_round_trip.
Print Assumptions StackSafeHistoryDecode.lenient_option_tag_breaks_the_refinement.
Print Assumptions StackSafeHistoryDecode.unreversed_children_break_the_refinement.
Print Assumptions StackSafeHistoryDecode.off_by_one_range_check_breaks_the_refinement.
Print Assumptions StackSafeHistoryDecode.field_order_drift_breaks_the_refinement.
Print Assumptions StackSafeLexicalResolver.subst_compose.
Print Assumptions StackSafeLexicalResolver.subst_no_names.
Print Assumptions StackSafeLexicalResolver.resolver_linearization.
Print Assumptions StackSafeLexicalResolver.one_pass_equals_recursive_resolver.
Print Assumptions StackSafeLexicalResolver.machine_runs_its_denotation.
Print Assumptions StackSafeLexicalResolver.machine_refines_one_pass_resolver.
Print Assumptions StackSafeLexicalResolver.machine_refines_recursive_resolver.
Print Assumptions StackSafeLexicalResolver.resolver_steps_are_linear.
Print Assumptions StackSafeLexicalResolver.witness_machine_refines_recursive_resolver.
Print Assumptions StackSafeLexicalResolver.skipped_scope_pop_breaks_the_refinement.
Print Assumptions StackSafeLexicalResolver.reordered_visit_breaks_the_refinement.
Print Assumptions ReceiveBodyNames.receive_body_names_depend_on_datum.
Print Assumptions ReceiveBodyNames.no_datum_independent_rule_is_sound.
Print Assumptions ReceiveBodyNames.parent_split_rule_is_refuted.
Print Assumptions ReceiveBodyNames.witness_parent_split_rule_is_refuted.
Print Assumptions ReceiveBodyNames.two_datum_witness_refutes_parent_split.
Print Assumptions ReceiveBodyNames.receive_bodies_allocate_nothing.
Print Assumptions ReceiveBodyNames.dynamic_machine_refines_one_pass_resolver.
Print Assumptions ReceiveBodyNames.dynamic_machine_leaves_receive_body_names_bound.
Print Assumptions ReceiveBodyNames.parent_split_machine_names_receive_body_binders.
Print Assumptions CursorLinearity.revision_strictly_rises.
Print Assumptions CursorLinearity.distinct_revisions_distinct_datums.
Print Assumptions CursorLinearity.first_divergent_consumer_removes_absent_datum.
Print Assumptions CursorLinearity.extension_contains_base_copy.
Print Assumptions CursorLinearity.scope_copy_of_base_deploy_fails_fast_path.
Print Assumptions CursorLinearity.first_use_copies_collide.
Print Assumptions CursorLinearity.nc_without_repeat_rule_extension_copy_passes.
Print Assumptions CursorLinearity.nc_integer_add_revision_hides_copy.
Print Assumptions CursorLinearity.nc_cursor_free_settlement_hides_copy.
Print Assumptions V6MergeLedger.sign_split_bounds_every_partial_sum.
Print Assumptions V6MergeLedger.split_bounds_cover_user_system_folds.
Print Assumptions V6MergeLedger.final_valid_implies_apply_ok.
Print Assumptions V6MergeLedger.cross_branch_mergetype_agreement.
Print Assumptions V6MergeLedger.removal_preserves_sign_split.
Print Assumptions V6MergeLedger.repair_drop_progresses_or_shrinks_contributors.
Print Assumptions V6MergeLedger.nc_branch_net_totals_allow_chain_fold_overflow.
Print Assumptions V6MergeLedger.nc_combined_bound_misses_split_fold_overflow.
Print Assumptions V6MergeLedger.nc_prefix_check_order_dependent.
Print Assumptions V6MergeLedger.nc_cross_branch_mergetype_mismatch_aborts.
Print Assumptions V6MergeLedger.nc_sign_only_drop_stalls_on_negative_base.
Print Assumptions V6MergeOrder.k_eq_iff_same_branch.
Print Assumptions V6MergeOrder.k_strict_total.
Print Assumptions V6MergeOrder.k_pinned_first.
Print Assumptions V6MergeOrder.ordered_pass_perm_invariant.
Print Assumptions V6MergeOrder.canonical_candidates_distinct.
Print Assumptions V6MergeOrder.nc_position_tiebreak_not_perm_invariant.
Print Assumptions V6MergeOrderedPass.survivors_pairwise_conflict_free.
Print Assumptions V6MergeOrderedPass.lineage_recheck_restores_conflict_freedom.
Print Assumptions V6MergeOrderedPass.survivors_free_of_base_and_pinned_conflicts.
Print Assumptions V6MergeOrderedPass.survivors_no_folded_mixing.
Print Assumptions V6MergeOrderedPass.overfill_check_matches_guard.
(* Changed by DR-138 (OVERFILL): retired with the shape guard; survivors_balanced replaces it. Print Assumptions V6MergeOrderedPass.survivors_no_overfill. *)
Print Assumptions V6MergeOrderedPass.survivors_balanced.
Print Assumptions V6MergeOrderedPass.survivor_ids_exactly_once.
Print Assumptions V6MergeOrderedPass.repair_loop_terminates_valid.
Print Assumptions V6MergeOrderedPass.pinned_kept_unless_forced.
Print Assumptions V6MergeOrderedPass.first_unpinned_in_k_not_lost_to_later.
Print Assumptions V6MergeOrderedPass.rejection_has_witness.
Print Assumptions V6MergeOrderedPass.chain_level_p5_empties_settled_partition.
Print Assumptions V6MergeOrderedPass.stamped_walk_matches_slow_path.
Print Assumptions V6MergeOrderedPass.fast_path_equals_ordered_pass.
Print Assumptions V6MergeOrderedPass.sort_by_k_perm.
Print Assumptions V6MergeOrderedPass.sort_by_k_pinned_first.
Print Assumptions V6MergeOrderedPass.nc_no_claim_check.
Print Assumptions V6MergeOrderedPass.nc_partial_lineage_creates_conflict.
Print Assumptions V6MergeOrderedPass.nc_no_folded_mixing_drops_plain_value.
Print Assumptions V6MergeOrderedPass.nc_unnormalized_overfill_disagrees_with_guard.
Print Assumptions V6MergeOrderedPass.nc_set_collapse_hides_duplicate.
Print Assumptions V6MergeOrderedPass.nc_overflow_aborts_without_precheck.
(* Changed by DR-138 (OVERFILL): retired with S6.3. Print Assumptions V6MergeOrderedPass.nc_no_repair_after_lineage_overfills. *)
Print Assumptions V6MergeOrderedPass.nc_branch_level_p5_misses_settled_conflict.
Print Assumptions V6MergeOrderedPass.nc_unstamped_walk_breaks_fast_equals_slow.
Print Assumptions V6MergeOrderedPass.nc_shape_guard_rejects_produce_only_write.
Print Assumptions V6MergeOrderedPass.nc_pinned_not_first_rejects_settled.
Print Assumptions V6MergeOrderedPass.nc_losses_not_first_starves.
Print Assumptions V6MergeOrderedPass.nc_fast_path_prefix_ledger_differs.
(* Added by DR-138 (M-SIB): dev's retry around the pass, the joint loop, and their negative controls. *)
Print Assumptions V6MergeOrderedPass.retry_terminates.
Print Assumptions V6MergeOrderedPass.retry_valid.
Print Assumptions V6MergeOrderedPass.round_conflict_losers_kept.
Print Assumptions V6MergeOrderedPass.retry_conflict_losers_kept.
Print Assumptions V6MergeOrderedPass.retry_pinned_kept_unless_forced.
Print Assumptions V6MergeOrderedPass.retry_ids_exactly_once.
Print Assumptions V6MergeOrderedPass.retry_rejection_has_witness.
Print Assumptions V6MergeOrderedPass.retry_free_of_base_and_settled.
Print Assumptions V6MergeOrderedPass.fast_path_equals_retry.
Print Assumptions V6MergeOrderedPass.nc_no_sibling_closure_keeps_partial_block_effect.
Print Assumptions V6MergeOrderedPass.nc_removal_only_repair_strands_conflict_loser.
Print Assumptions V6MergeOrderedPass.nc_balance_after_walk_strands_conflict_loser.
(* Added by DR-138 item 19 (ruling of 2026-11-23): the round without the walk and the mixing check, dev's untagged rule, and their negative controls. *)
Print Assumptions V6MergeOrderedPass.walk_cl_keeps_all.
Print Assumptions V6MergeOrderedPass.untagged_closed_incl.
Print Assumptions V6MergeOrderedPass.untagged_closed_no_cross_mix.
Print Assumptions V6MergeOrderedPass.walk_closed_untagged_closed.
Print Assumptions V6MergeOrderedPass.nc_round_mixing_check_strands_bystander.
Print Assumptions V6MergeOrderedPass.nc_branch_level_mixing_check_misses_untagged_writer.
(* Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6): CostCursorBuckets
   retired with its code. The retired queries were:
   [Print Assumptions CostCursorBuckets.same_leaf_same_bucket.]
   [Print Assumptions CostCursorBuckets.kept_creations_distinct_leaves.]
   [Print Assumptions CostCursorBuckets.existing_scopes_disjoint_claims.]
   [Print Assumptions CostCursorBuckets.independent_existing_scopes_survive.]
   [Print Assumptions CostCursorBuckets.same_scope_existing_settlements_conflict.]
   [Print Assumptions CostCursorBuckets.bucket_rule_detects_the_shared_leaf.]
   [Print Assumptions CostCursorBuckets.nc_global_lock_conflicts_distinct_scopes.]
   [Print Assumptions CostCursorBuckets.nc_no_creation_lock_two_leaf_datums.]
   [Print Assumptions CostCursorBuckets.nc_no_creation_lock_witness.]
   [Print Assumptions CostCursorBuckets.nc_scope_byte_bucket_splits_leaf.] *)
Print Assumptions EstimateDemandWalk.vector_chain_reverses.
Print Assumptions EstimateDemandWalk.vector_program_equals_recursion.
Print Assumptions EstimateDemandWalk.vector_walk_refines_recursion.
Print Assumptions EstimateDemandWalk.vector_merge_order_irrelevant.
Print Assumptions EstimateDemandWalk.swapped_vector_run_equals_run.
Print Assumptions EstimateDemandWalk.compile_length_bounded_by_weight.
Print Assumptions EstimateDemandWalk.vector_program_length_is_linear.
Print Assumptions EstimateDemandWalk.swapped_trace_run_breaks_the_refinement.
Print Assumptions EstimateDemandWalk.vector_fold_witness.
Print Assumptions EstimateBinderKinds.consistent_lookup.
Print Assumptions EstimateBinderKinds.kinds_channels_fresh.
Print Assumptions EstimateBinderKinds.kinds_no_escape.
Print Assumptions EstimateBinderKinds.kinds_poison_free_introductions.
Print Assumptions EstimateBinderKinds.representative_agrees.
Print Assumptions EstimateBinderKinds.full_environment_matches_runtime_free_levels.
Print Assumptions EstimateBinderKinds.nc_uri_as_fresh_in_receive_body.
Print Assumptions EstimateBinderKinds.nc_poison_flags_own_levels.
Print Assumptions EstimateBinderKinds.nc_guard_base_zero_flags_own_level.
Print Assumptions EstimateBinderKinds.static_signature_names_one_lane.
Print Assumptions EstimateBinderKinds.nc_quote_with_variable_is_not_static.
Print Assumptions EstimateBinderKinds.keep_until_compose.
Print Assumptions EstimateBinderKinds.nc_shift_zero_resolution_loses_stored_entries.
Print Assumptions EstimateBinderKinds.checked_guard_levels_are_patterns.
Print Assumptions EstimateBinderKinds.nc_guard_with_urn_level_is_sized_too_small.
Print Assumptions ClosedDemandBound.merged_authority_charges_less.
Print Assumptions ClosedDemandBound.branch_max_dominates.
Print Assumptions ClosedDemandBound.closed_intro_bound.
Print Assumptions ClosedDemandBound.closed_comm_bound.
Print Assumptions ClosedDemandBound.closed_transfer_bound.
Print Assumptions ClosedDemandBound.closed_trace_bound.
Print Assumptions ClosedDemandBound.complete_estimate_sound.
Print Assumptions ClosedDemandBound.fresh_unescaped_no_foreign_match.
Print Assumptions ClosedDemandBound.witness_fresh_name_meets_no_foreign_name.
Print Assumptions ClosedDemandBound.units_applied_once.
Print Assumptions ClosedDemandBound.nc_public_channel_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_persistent_receive_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_peek_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_received_value_in_data_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_datum_sized_before_evaluation_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_received_value_in_nested_introduction_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_method_call_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_minimum_over_branches_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_introduction_on_bind_regions_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_units_applied_twice_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_repeated_channel_as_set_breaks_the_bound.
Print Assumptions ClosedDemandBound.nc_lane_membership_breaks_the_bound.
Print Assumptions BoundKindSoundness.classification_conservative.
Print Assumptions BoundKindSoundness.onchain_payer_is_never_certified.
Print Assumptions BoundKindSoundness.estimate_above_limit_rejected.
Print Assumptions BoundKindSoundness.complete_hold_is_exact.
Print Assumptions BoundKindSoundness.incomplete_hold_is_full_limit.
Print Assumptions BoundKindSoundness.bound_is_admissible.
Print Assumptions BoundKindSoundness.fill_parts_within_rooms.
Print Assumptions BoundKindSoundness.fill_conserves.
Print Assumptions BoundKindSoundness.fill_unplaced_iff.
Print Assumptions BoundKindSoundness.custody_fill_complete_or_reject.
Print Assumptions BoundKindSoundness.overrun_rollback_effect_free.
Print Assumptions BoundKindSoundness.nc_incomplete_as_complete_leaves_recursive_work_unpaid.
Print Assumptions BoundKindSoundness.nc_partial_remainder_holds_less_than_the_limit.
Print Assumptions BoundKindSoundness.nc_bound_above_the_limit_fails_the_guard.
Print Assumptions BoundKindSoundness.nc_ignoring_the_onchain_payer_certifies_it.
Print Assumptions BoundKindSoundness.foreign_demand_false_iff.
Print Assumptions BoundKindSoundness.client_phlo_of_client_lanes.
Print Assumptions BoundKindSoundness.certified_estimate_has_only_client_lanes.
Print Assumptions BoundKindSoundness.foreign_lane_forces_incomplete.
Print Assumptions BoundKindSoundness.foreign_lane_is_never_certified.
Print Assumptions BoundKindSoundness.foreign_lane_holds_the_signed_limit.
Print Assumptions BoundKindSoundness.limit_test_uses_client_demand.
Print Assumptions BoundKindSoundness.client_lanes_keep_the_check.
Print Assumptions BoundKindSoundness.nc_foreign_lane_as_complete_breaks_the_bound.
Print Assumptions BoundKindSoundness.client_iff_located_or_permitted.
Print Assumptions BoundKindSoundness.permitted_lane_is_client.
Print Assumptions BoundKindSoundness.narrowing_keeps_a_client_lane.
Print Assumptions BoundKindSoundness.narrowing_keeps_placed_classes.
Print Assumptions BoundKindSoundness.narrowing_keeps_unplaceable_lanes.
Print Assumptions BoundKindSoundness.narrowed_client_phlo.
Print Assumptions BoundKindSoundness.narrowed_foreign_demand.
Print Assumptions BoundKindSoundness.narrowed_unplaceable.
Print Assumptions BoundKindSoundness.narrowed_restriction.
Print Assumptions BoundKindSoundness.narrowing_rejects_or_keeps_the_decision.
Print Assumptions BoundKindSoundness.nc_class_exclusion_breaks_dodge_freedom.
Print Assumptions EndToEndAuthority.left_branch_fits_held_limit.
Print Assumptions EndToEndAuthority.right_branch_fits_held_limit.
Print Assumptions EndToEndAuthority.remainder_hold_completes_limit.
Print Assumptions EndToEndAuthority.implicit_refund_never_leaves_purse.
Print Assumptions EndToEndAuthority.pointwise_implicit_refund_never_leaves_purse.
Print Assumptions PlanComputeDominates.own_count_is_compute.
Print Assumptions PlanComputeDominates.plan_compute_dominates_vector.
Print Assumptions PlanComputeDominates.plan_bounds_realized_compute.
Print Assumptions PlanComputeDominates.plan_counts_data_layers.
Print Assumptions PlanComputeDominates.nc_plan_without_own_counts_breaks_the_bound.
(* Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6): HeldCapacityGuard
   retired with its code. The retired queries were:
   [Print Assumptions HeldCapacityGuard.guard_true_iff.]
   [Print Assumptions HeldCapacityGuard.held_capacity_guard_preserves_later_holds.]
   [Print Assumptions HeldCapacityGuard.guard_implies_vault_reservation.]
   [Print Assumptions HeldCapacityGuard.single_member_guard_is_vault_condition.]
   [Print Assumptions HeldCapacityGuard.rollback_charge_fits_restored_balance.]
   [Print Assumptions HeldCapacityGuard.rollback_keeps_later_holds.]
   [Print Assumptions HeldCapacityGuard.settled_keeps_later_holds.]
   [Print Assumptions HeldCapacityGuard.replay_accepts_exactly_the_honest_class.]
   [Print Assumptions HeldCapacityGuard.nc_vault_only_loses_a_later_hold.]
   [Print Assumptions HeldCapacityGuard.nc_no_guard_lets_a_self_drain_run_free.]
   [Print Assumptions HeldCapacityGuard.nc_replay_trusting_the_failure_class.] *)
(* Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6): SameBlockFundingGroups
   retired with its code. The retired queries were:
   [Print Assumptions SameBlockFundingGroups.batch_held_capacity_guard_preserves_later_holds.]
   [Print Assumptions SameBlockFundingGroups.group_holds_prevent_overdraft.]
   [Print Assumptions SameBlockFundingGroups.rollback_charge_at_most_the_hold_is_within_the_cap.]
   [Print Assumptions SameBlockFundingGroups.group_decision_permutation_invariant.]
   [Print Assumptions SameBlockFundingGroups.subset_of_accepted_group_is_accepted.]
   [Print Assumptions SameBlockFundingGroups.shipped_prefix_is_accepted.]
   [Print Assumptions SameBlockFundingGroups.guard_monotone_in_later_holds.]
   [Print Assumptions SameBlockFundingGroups.accepted_members_fit_every_purse.]
   [Print Assumptions SameBlockFundingGroups.accepted_batch_keeps_every_later_hold.]
   [Print Assumptions SameBlockFundingGroups.shipped_prefix_keeps_every_later_hold.]
   [Print Assumptions SameBlockFundingGroups.nc_prefix_admission_splits_a_group.]
   [Print Assumptions SameBlockFundingGroups.nc_independent_capacity_overdraws.]
   [Print Assumptions SameBlockFundingGroups.nc_rollback_without_cap_loses_a_later_hold.]
   [Print Assumptions SameBlockFundingGroups.nc_kept_guard_rollback_disagrees_with_prefix_replay.] *)
Print Assumptions PrepaidOccurrenceSelection.forward_agrees_on_increasing_prefix.
Print Assumptions PrepaidOccurrenceSelection.forward_never_lengthens.
Print Assumptions PrepaidOccurrenceSelection.forward_preserves_canonical_selection.
Print Assumptions PrepaidOccurrenceSelection.forward_selection_canonical.
Print Assumptions PrepaidOccurrenceSelection.nc_cell_order_positions_noncanonical.
Print Assumptions PrepaidOccurrenceSelection.forward_selection_on_the_bug_example.
(* G3 (DR-135): owners fund their stored processes. The modules are in the
   Require lists above. *)
Print Assumptions LocatedAuthoritySettlement.run_debits_within_initial_balance.
Print Assumptions LocatedAuthoritySettlement.nc_ungated_run_overdraws.
Print Assumptions TokenConservation.owner_compound_share_exact.
Print Assumptions TokenConservation.single_signature_lane_never_draws_compound_vault.
Print Assumptions TokenConservation.rule2_partial_atom_draw_is_no_cover.
Print Assumptions TokenConservation.nc_max_min_share_breaks_rule2.
Print Assumptions TokenConservation.owner_debit_is_usage_times_owner_price.
Print Assumptions TokenConservation.owner_debit_independent_of_client_price.
Print Assumptions TokenConservation.nc_client_price_scales_owner_debit.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, owner
   allocation: K7 and S3-U): owner_compound_share_exact is restated for S3
   (above); the S3 rule, its conservation, S3-U, A5 under S3-U, the funded bit
   from R alone, and four negative controls. *)
Print Assumptions TokenConservation.share_part_is_per_atom.
Print Assumptions TokenConservation.s3_rule_three_exactly_when_funded.
Print Assumptions TokenConservation.owner_compound_s3_conserves.
Print Assumptions TokenConservation.nc_old_rule3_breaks_s3.
Print Assumptions TokenConservation.funded_never_rule_two.
Print Assumptions TokenConservation.s3u_share_meets_s3.
Print Assumptions TokenConservation.nc_unlisted_falls_back_to_rule_two.
Print Assumptions TokenConservation.funded_transferee_needs_vault.
Print Assumptions TokenConservation.unfunded_transferee_keeps_the_or_test.
Print Assumptions TokenConservation.nc_funded_transferee_passes_by_atoms.
Print Assumptions TokenConservation.replay_bit_from_r_matches_play.
Print Assumptions TokenConservation.nc_replay_reads_live_bit.
(* Added by the ca-canary merge of 2026-11-30 (R-18, the arbitration verdict of
   2026-11-30, section 1): the transferee of A5 is the purse of the region that
   the body opens; a kind stack has none, a REV stack and a signed body that is
   not a stack keep theirs; two negative controls. *)
Print Assumptions TokenConservation.transferee_is_the_purse_of_the_opened_region.
Print Assumptions TokenConservation.kind_stack_has_no_transferee.
Print Assumptions TokenConservation.rev_stack_keeps_its_transferee.
Print Assumptions TokenConservation.signed_body_keeps_its_transferee.
Print Assumptions TokenConservation.nc_kind_signature_refuses_every_kind_stack.
Print Assumptions TokenConservation.nc_every_stack_skipped_passes_an_unfunded_rev_stack.
Print Assumptions FundingSlotBootstrap.installer_share_activation_is_exact_and_conserving.
Print Assumptions FundingSlotBootstrap.installer_share_never_overdraws.
Print Assumptions FundingSlotBootstrap.unpaid_installer_share_refuses_activation.
Print Assumptions FundingSlotBootstrap.refused_activation_keeps_state.
Print Assumptions FundingSlotBootstrap.nc_ignored_installer_share_runs_free.
(* G3 step S11 (DR-135 item 13): the caller reserves only its own work. *)
Print Assumptions FundingSlotBootstrap.sponsored_activation_needs_only_caller_work.
Print Assumptions FundingSlotBootstrap.nc_whole_run_limit_refuses_a_fee_only_caller.
Print Assumptions LocatedAuthoritySettlement.caller_run_client_part_within_limit.
Print Assumptions LocatedAuthoritySettlement.caller_run_ignores_priced_owner_usage.
Print Assumptions LocatedAuthoritySettlement.caller_run_total_work_bounded.
Print Assumptions LocatedAuthoritySettlement.nc_counting_priced_owner_usage_refuses_a_fee_only_caller.
Print Assumptions LocatedAuthoritySettlement.nc_uncounted_zero_price_work_exceeds_the_bound.
(* Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict):
   the limit counts each region once, each payer is charged within the
   limit, and a negative control for the count before R-17. *)
Print Assumptions LocatedAuthoritySettlement.caller_run_each_payer_within_limit.
Print Assumptions LocatedAuthoritySettlement.nc_units_multiplied_count_refuses_a_run_within_every_commitment.
Quit.
EOF
then
  echo "error: failed to query headline theorem assumptions" >&2
  sed -n '1,160p' "$assumptions" >&2
  exit 1
fi

if [[ "$COST_ACCOUNTING_ONLY" == 1 ]]; then
  cost_query_count="$(awk '
    index($0, "if ! rocq repl -Q \"$THEORIES\" CostAccountedRho > \"$assumptions\"") == 1 { in_cost = 1; next }
    in_cost && /^EOF$/ { exit }
    in_cost && /^Print Assumptions / { count++ }
    END { print count + 0 }
  ' "$0")"
  closed_count="$( (rg -o 'Closed under the global context' "$assumptions" || true) | wc -l | tr -d ' ')"
  if [[ "$cost_query_count" == 0 || "$closed_count" != "$cost_query_count" ]]; then
    echo "error: cost-accounted theorems have unexpected assumptions ($closed_count of $cost_query_count closed)" >&2
    sed -n '/Print Assumptions/,$p' "$assumptions" >&2
    exit 1
  fi
  echo "Cost-accounting proof hygiene passed ($proof_module_count modules; $closed_count closed assumption queries)."
  exit 0
fi

# Validator behavioral contract (Workstream E, stage E5): assert every
# validator_contract_* clause is axiom-free. Each clause is a re-export of an
# already-axiom-free obligation (S1-S4 from CostAccountedRho, P1/P2 from
# Slashing), so it inherits "Closed under the global context". Append to the
# SAME assumptions file so the closed-count invariant below covers these
# Print Assumptions lines too (the $0 grep counts them).
if ! rocq repl -Q "$THEORIES" CostAccountedRho \
               -Q "$SLASHING_ROOT/theories" Slashing \
               -Q "$VALIDATOR_THEORIES" Validator >> "$assumptions" 2>&1 <<'EOF'
From Validator Require Import Contract.
Print Assumptions validator_contract_S1.
Print Assumptions validator_contract_S2.
Print Assumptions validator_contract_S3.
Print Assumptions validator_contract_S4.
Print Assumptions validator_contract_P1.
Print Assumptions validator_contract_P1_epoch_advance.
Print Assumptions validator_contract_P1_effect.
Print Assumptions validator_contract_P2.
Print Assumptions validator_contract_P3.
Quit.
EOF
then
  echo "error: failed to query validator contract assumptions" >&2
  sed -n '1,160p' "$assumptions" >&2
  exit 1
fi

# Slashing development headline theorems (#14 StageC formal hardening). The
# slashing tree was compiled above (validator-contract dependency) but not
# axiom-gated. Print Assumptions its headline results — the MainTheorem.v
# composition (T-1..T-12 + T-9.x, incl. the top-level
# main_slashing_algorithm_correct), the ValidatorRedemption.v redemption set
# (incl. redeem_burned_stays_halted, the spec's TERMINAL-Burned anchor: a burned
# validator stays halted, faithful to "minting contingent on good behaviour",
# cost-accounted-rho.tex l.2368-2369 / l.3108-3109), and the un-composed
# BugFixAtomicBufferDagTransition.v T-9.20. Appended to the SAME $assumptions
# file so the closed-count invariant below counts them. The in-tree hygiene scan
# above rejects Admitted/Axiom in the slashing sources; these Print Assumptions
# additionally reject any IMPORTED (library) axiom the regex cannot see.
if ! rocq repl -Q "$SLASHING_ROOT/theories" Slashing >> "$assumptions" 2>&1 <<'EOF'
From Slashing Require Import MainTheorem ValidatorRedemption BugFixAtomicBufferDagTransition.
Print Assumptions main_T1_detection_sound.
Print Assumptions main_T2_detection_complete.
Print Assumptions main_T3_slashable_taxonomy.
Print Assumptions main_T4_record_monotone.
Print Assumptions main_T5_record_unique.
Print Assumptions main_T7_slash_zeros_bond.
Print Assumptions main_T9_slash_idempotent.
Print Assumptions main_TIdem_zero_bond_noop.
Print Assumptions main_T10_fork_choice_exclusion.
Print Assumptions main_T9_1_ignorable.
Print Assumptions main_T9_2_atomic.
Print Assumptions main_T9_3_dispatch.
Print Assumptions main_T9_3_block_exception_is_local_fault.
Print Assumptions main_T9_4_transfer.
Print Assumptions main_T9_5_stake_zero.
Print Assumptions main_T9_6_self_regression.
Print Assumptions main_T9_7_seqnum_density.
Print Assumptions main_T9_7_seqnum_density_dense_subsumption.
Print Assumptions main_T9_7_seqnum_density_same_branch_stability.
Print Assumptions main_T9_7_seqnum_density_memoized_equivalent.
Print Assumptions main_T9_8_unbonded.
Print Assumptions main_T9_9_self_correcting.
Print Assumptions main_T9_10_withdraw_transfer_failure.
Print Assumptions main_T9_10_failure_preserves_total_funds.
Print Assumptions main_T9_10_withdraw_independence.
Print Assumptions main_T9_12_stale_generation_evidence_not_authorized.
Print Assumptions main_T9_12_epoch_advance_preserves_lifetime.
Print Assumptions main_T9_13_unknown_slash_evidence_noop.
Print Assumptions main_T9_13_zero_canonical_bond_not_authorized.
Print Assumptions main_T9_13_matching_lifetime_current_window_authorized.
Print Assumptions main_T9_13_canonical_pre_state_authorizes_when_ambient_differs.
Print Assumptions main_T9_13_canonical_zero_rejects_even_if_ambient_positive.
Print Assumptions main_T9_13_proposer_receiver_authorization_parity.
Print Assumptions main_T9_13_same_pre_state_root_same_authorization.
Print Assumptions main_T9_13_merge_rejected_hint_subsumed_by_authorized_scan.
Print Assumptions main_T9_13_zero_bond_candidate_not_selected.
Print Assumptions main_T9_13_selected_target_keys_nodup.
Print Assumptions main_TAuth_invalid_token_noop.
Print Assumptions main_TAuth_valid_token_equiv.
Print Assumptions main_TSlash_seed_input_hash_injective.
Print Assumptions main_TSlash_deploy_seed_uses_invalid_block_hash.
Print Assumptions main_T9_14_checked_pred_positive.
Print Assumptions main_T9_15_duplicate_justifications_rejected.
Print Assumptions main_T12_bft_quorum.
Print Assumptions main_T12_closure_depth_bound.
Print Assumptions main_T12_evidence_monotone.
Print Assumptions main_T12_no_seed_empty_closure.
Print Assumptions main_T12_reports_do_not_suppress_direct.
Print Assumptions main_T12_unreported_visible_edge_remains_active.
Print Assumptions main_T12_report_growth_antitone.
Print Assumptions main_T12_view_merge_overapproximates_left.
Print Assumptions main_T12_view_merge_overapproximates_right.
Print Assumptions main_T12_view_merge_commutative.
Print Assumptions main_T12_validator_renaming_equiv.
Print Assumptions main_T9_11_detector_traversal_fuel_bound.
Print Assumptions main_T9_11_detector_branch_traversal_fixed_bound.
Print Assumptions main_T12_temporal_retention_boundary.
Print Assumptions main_T12_temporal_retention_under_window.
Print Assumptions main_T9_2_n_threads.
Print Assumptions main_T4_record_lifecycle_retains_hash.
Print Assumptions main_T9_6_dag.
Print Assumptions main_T6_detect_neglected_sound.
Print Assumptions main_T6_detect_neglected_complete.
Print Assumptions main_slashing_algorithm_correct.
Print Assumptions redeem_vindicated_restores.
Print Assumptions redeem_guilty_redistributes.
Print Assumptions redeem_full_guilty_rejected.
Print Assumptions redeem_burned_conserves.
Print Assumptions redeem_burned_stays_halted.
Print Assumptions redeem_requires_quarantine.
Print Assumptions redeem_authorized_only.
Print Assumptions slash_then_redeem_conserves_total.
Print Assumptions slash_then_redeem_burned_reduces_total_by_bond.
Print Assumptions redeem_other_unchanged.
Print Assumptions t_9_20_recon.
Print Assumptions t_9_20_reconcile_idempotent.
Print Assumptions t_9_20_step_idempotent_on_projection.
Quit.
EOF
then
  echo "error: failed to query slashing development assumptions" >&2
  sed -n '1,200p' "$assumptions" >&2
  exit 1
fi

closed_count="$( (rg -o 'Closed under the global context' "$assumptions" || true) | wc -l | tr -d ' ')"
expected_closed_count="$(rg -c '^[[:space:]]*Print Assumptions ' "$0")"
if [ "$closed_count" -ne "$expected_closed_count" ]; then
  echo "error: headline theorems have unexpected assumptions" >&2
  sed -n '/Print Assumptions/,$p' "$assumptions" >&2
  exit 1
fi

echo "Proof hygiene check passed."
