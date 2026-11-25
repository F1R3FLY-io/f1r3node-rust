From Stdlib Require Import Bool List Arith Lia NArith.
From StackSafePDA Require Import
  PathMapCanonicalStreamPublicationBase
  PathMapCanonicalStreamPublication
  EPM1
  GenerationCheckpointPublication
  TwoLevelRSpaceAuthority
  TwoLevelRSpaceRepresentation
  TwoLevelRSpaceDelta
  RhoPathV1Datum
  TwoLevelRSpaceMatchPreparation
  TwoLevelRSpaceMatchPreparationMutants
  TwoLevelRSpaceMatchTransaction
  TwoLevelRSpaceCheckpointCodec
  TwoLevelRSpaceCheckpointStreaming
  TwoLevelRSpaceCheckpointCompatibility
  TwoLevelRSpaceCheckpointRecovery
  TwoLevelRSpaceCheckpointRecoveryMutants
  TwoLevelRSpaceCheckpointRole.

Import ListNotations.
Import PathMapCanonicalStreamPublication.
Import TwoLevelRSpaceAuthority.
Import TwoLevelRSpaceRepresentation.
Import TwoLevelRSpaceDelta.
Import RhoPathV1Datum.
Import TwoLevelRSpaceMatchPreparation.
Import TwoLevelRSpaceMatchPreparationMutants.
Import TwoLevelRSpaceMatchTransaction.
Import TwoLevelRSpaceCheckpointCodec.
Import TwoLevelRSpaceCheckpointStreaming.
Import TwoLevelRSpaceCheckpointCompatibility.
Import TwoLevelRSpaceCheckpointRecovery.
Import TwoLevelRSpaceCheckpointRecoveryMutants.
Import TwoLevelRSpaceCheckpointRole.
Set Implicit Arguments.
Open Scope nat_scope.

(** Non-vacuity witnesses for the conditional statements of the six RBA1
    theories and of [TwoLevelRSpaceCheckpointRole].

    A statement [forall x, H1 x -> ... -> Hn x -> C x] is vacuous when no [x]
    satisfies [H1 x /\ ... /\ Hn x]: it then holds for every [C].  For each
    such statement this theory exhibits values that satisfy all of its
    hypotheses at once.  For the one statement whose conclusion is [False]
    ([refused_match_cannot_publish_successor_semantic_state]) the meaningful
    check is the converse: every hypothesis is needed, so each set of all but
    one non-trivial hypothesis is shown satisfiable.  For the two
    biconditionals both a true and a false instance are shown.

    The witnesses reuse the fixtures of [TwoLevelRSpaceCheckpointRecovery]
    and [TwoLevelRSpaceMatchPreparationMutants], so that each satisfied
    hypothesis is a real output of the modeled machinery (a real match
    preparation, a real publication trace) rather than a hand-written
    constant. *)
Module TwoLevelRSpaceCheckpointRoleWitnesses.

(** * Codec *)

Example witness_encoding_injectivity_antecedent :
  encode_rba1 recovery_witness_image = encode_rba1 recovery_witness_image.
Proof. reflexivity. Qed.

Example witness_trailing_bytes_antecedent :
  [0] <> ([] : bytes) /\
  decode_rba1 (encode_rba1 recovery_witness_image ++ [0]) = None.
Proof. split; [discriminate | reflexivity]. Qed.

Example witness_direct_replay_both_sides :
  direct_object_replay (rba1_direct_act_objects recovery_witness_image)
    (concat (rba1_outer_act recovery_witness_image ::
             rba1_inner_bag_acts recovery_witness_image)) /\
  ~ direct_object_replay (rba1_direct_act_objects recovery_witness_image) [9].
Proof.
  split.
  - apply rba1_direct_replay_uses_no_logical_projection. reflexivity.
  - intro Hreplay.
    apply rba1_direct_replay_uses_no_logical_projection in Hreplay.
    vm_compute in Hreplay. discriminate.
Qed.

Definition witness_barrier_authority : InternalAuthority :=
  [([1], SyntheticBarrier)].

Example witness_barrier_antecedent :
  0 < barrier_count witness_barrier_authority.
Proof. vm_compute. lia. Qed.

Definition witness_real_authority : InternalAuthority :=
  [([1], RealChannelBag []); ([2], RealChannelBag [([3], 1%N)])].

Example witness_prepared_checkpoint_antecedents :
  project_public_authority witness_real_authority =
    Some [([1], []); ([2], [([3], 1%N)])] /\
  prepare_rba1_checkpoint recovery_witness_encode_outer_act
      recovery_witness_encode_bag_act witness_real_authority =
    Some (Rba1Image [1] [[2]; [2]]).
Proof. split; reflexivity. Qed.

(** * Compatibility *)

Definition witness_refusing_legacy_decoder (_ : bytes) : option rba1_image :=
  None.
Definition witness_accepting_legacy_decoder (_ : bytes) : option rba1_image :=
  Some recovery_witness_image.

Example witness_migration_antecedents :
  witness_refusing_legacy_decoder [7] = None /\
  witness_accepting_legacy_decoder [7] = Some recovery_witness_image.
Proof. split; reflexivity. Qed.

(** * Streaming *)

Example witness_maximum_length_antecedent :
  In [1; 2] [[1]; [1; 2]] /\
  In (rba1_outer_act recovery_witness_image)
    (rba1_act_objects recovery_witness_image).
Proof. split; [right; left; reflexivity | left; reflexivity]. Qed.

(** * Recovery: exact validation and receipts *)

Example witness_exact_recovery_antecedents :
  recover_exact_validated_checkpoint (encode_rba1 recovery_witness_image)
    canonical_checkpoint_validation = Some recovery_witness_image /\
  exact_validation_evidence (encode_rba1 recovery_witness_image)
    canonical_checkpoint_validation recovery_witness_image.
Proof.
  split; [apply canonical_exact_recovery_recovers_exact_image|].
  apply exact_recovery_is_sound.
  apply canonical_exact_recovery_recovers_exact_image.
Qed.

Definition witness_other_binding : checkpoint_binding_state :=
  CheckpointBindingState 1 2 3 4 5 6 7 8 9 11 12 13 14 15 16 18.

Example witness_receipt_reflection_both_sides :
  receipt_binding_is_exact recovery_witness_binding recovery_witness_binding /\
  ~ receipt_binding_is_exact recovery_witness_binding witness_other_binding.
Proof.
  split.
  - apply checkpoint_binding_eqb_reflects_exact_receipt. reflexivity.
  - intro Hexact.
    apply checkpoint_binding_eqb_reflects_exact_receipt in Hexact.
    vm_compute in Hexact. discriminate.
Qed.

(** * Recovery: generation candidates *)

Definition witness_old_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableOldImage [4] (encode_rba1 recovery_witness_image)
    10 11 recovery_witness_binding recovery_witness_binding.
Definition witness_torn_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableTornImage [4] (encode_rba1 recovery_witness_image)
    10 11 recovery_witness_binding recovery_witness_binding.
Definition witness_wrong_generation_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableCompleteNewImage [4]
    (encode_rba1 recovery_witness_image) 10 12
    recovery_witness_binding recovery_witness_binding.
Definition witness_receipt_mismatch_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableCompleteNewImage [4]
    (encode_rba1 recovery_witness_image) 10 11
    recovery_witness_binding witness_other_binding.
Definition witness_undecodable_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableCompleteNewImage [4] [82; 66; 65; 1]
    10 11 recovery_witness_binding recovery_witness_binding.

Definition witness_loaded_empty_outer : bytes := [1].
Definition witness_loaded_empty_bag : bytes := [2].
Definition witness_loaded_empty_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableCompleteNewImage [4]
    (encode_rba1 (loaded_empty_image witness_loaded_empty_outer
      witness_loaded_empty_bag))
    10 11 recovery_witness_binding recovery_witness_binding.

Definition witness_migrated_candidate : rba1_generation_candidate :=
  Rba1GenerationCandidate DurableCompleteNewImage [4]
    (migration_authoritative_bytes
      (migrate_legacy_checkpoint witness_accepting_legacy_decoder [7]))
    10 11 recovery_witness_binding recovery_witness_binding.

Example witness_predecessor_antecedents :
  candidate_slot_image witness_old_candidate = DurableOldImage /\
  candidate_slot_image witness_torn_candidate = DurableTornImage.
Proof. split; reflexivity. Qed.

Example witness_restart_grade_successor_antecedents :
  candidate_slot_image recovery_generation_candidate = DurableCompleteNewImage /\
  restart_grade_rba1 recovery_generation_candidate
    canonical_checkpoint_validation = true /\
  recover_exact_validated_checkpoint
    (candidate_new_authority_bytes recovery_generation_candidate)
    canonical_checkpoint_validation = Some recovery_witness_image /\
  recover_rba1_generation recovery_generation_candidate
    canonical_checkpoint_validation = RecoveredNewAuthority recovery_witness_image.
Proof. vm_compute. repeat split; reflexivity. Qed.

Example witness_non_restart_grade_antecedents :
  candidate_slot_image witness_wrong_generation_candidate =
    DurableCompleteNewImage /\
  restart_grade_rba1 witness_wrong_generation_candidate
    canonical_checkpoint_validation = false /\
  candidate_checkpoint_index_generation witness_wrong_generation_candidate <>
    S (candidate_wal_base_index_generation witness_wrong_generation_candidate).
Proof.
  split; [reflexivity|]. split; [vm_compute; reflexivity|].
  vm_compute. discriminate.
Qed.

Example witness_receipt_mismatch_antecedents :
  candidate_slot_image witness_receipt_mismatch_candidate =
    DurableCompleteNewImage /\
  ~ receipt_binding_is_exact
      (candidate_expected_receipt witness_receipt_mismatch_candidate)
      (candidate_observed_receipt witness_receipt_mismatch_candidate).
Proof.
  split; [reflexivity|]. exact (proj2 witness_receipt_reflection_both_sides).
Qed.

Example witness_invalid_rba1_antecedents :
  candidate_slot_image witness_undecodable_candidate = DurableCompleteNewImage /\
  recover_exact_validated_checkpoint
    (candidate_new_authority_bytes witness_undecodable_candidate)
    canonical_checkpoint_validation = None.
Proof. split; reflexivity. Qed.

Example witness_loaded_empty_restart_antecedents :
  candidate_slot_image witness_loaded_empty_candidate = DurableCompleteNewImage /\
  candidate_new_authority_bytes witness_loaded_empty_candidate =
    encode_rba1 (loaded_empty_image witness_loaded_empty_outer
      witness_loaded_empty_bag) /\
  candidate_checkpoint_index_generation witness_loaded_empty_candidate =
    S (candidate_wal_base_index_generation witness_loaded_empty_candidate) /\
  binding_index_generation
      (candidate_expected_receipt witness_loaded_empty_candidate) =
    candidate_checkpoint_index_generation witness_loaded_empty_candidate /\
  receipt_binding_is_exact
    (candidate_expected_receipt witness_loaded_empty_candidate)
    (candidate_observed_receipt witness_loaded_empty_candidate).
Proof.
  repeat split; reflexivity.
Qed.

Example witness_migrated_restart_antecedents :
  witness_accepting_legacy_decoder [7] = Some recovery_witness_image /\
  candidate_slot_image witness_migrated_candidate = DurableCompleteNewImage /\
  candidate_new_authority_bytes witness_migrated_candidate =
    migration_authoritative_bytes
      (migrate_legacy_checkpoint witness_accepting_legacy_decoder [7]) /\
  candidate_checkpoint_index_generation witness_migrated_candidate =
    S (candidate_wal_base_index_generation witness_migrated_candidate) /\
  binding_index_generation
      (candidate_expected_receipt witness_migrated_candidate) =
    candidate_checkpoint_index_generation witness_migrated_candidate /\
  receipt_binding_is_exact
    (candidate_expected_receipt witness_migrated_candidate)
    (candidate_observed_receipt witness_migrated_candidate).
Proof.
  repeat split; reflexivity.
Qed.

(** * Recovery: generation artifacts *)

Example witness_inventory_binding_antecedent :
  rba1_object_constructed_and_inserted
    recovery_witness_object_key recovery_witness_object_length
    recovery_witness_object recovery_witness_hash []
    recovery_witness_artifact.
Proof. exact (proj1 rba1_object_construction_and_inventory_binding_are_inhabited). Qed.

Example witness_store_refinement_antecedent :
  rba1_refines_store current_match_data recovery_witness_encode_outer_act
    recovery_witness_encode_bag_act recovery_match_artifact.
Proof. reflexivity. Qed.

Example witness_runtime_readmission_antecedents :
  @reachable (nat * nat) CurrentMatchStoreState recovery_runtime_budget
      recovery_physical_diagnostics recovery_expected_objects
      recovery_match_store recovery_publication_s17 /\
  rba1_readmission_is_coupled recovery_witness_encode_outer_act
      recovery_witness_encode_bag_act recovery_generation_candidate
      canonical_checkpoint_validation recovery_match_artifact
      recovery_publication_s17 /\
  wal_checkpoint_bound current_match_durable_semantic_generation
      recovery_match_artifact /\
  runtime_new_authority_visible recovery_publication_s17 = true.
Proof. exact acknowledged_exact_rba1_readmission_is_reachable_and_inhabited. Qed.

Example witness_legacy_fall_through_antecedents :
  decode_rba1 (encode_rba1 subject_image) = Some subject_image /\
  recover_exact_validated_checkpoint (encode_rba1 subject_image)
    substituted_validation = None.
Proof.
  split; [apply rba1_decode_encode_identity|].
  exact (proj2 exact_subject_validation_kills_same_cardinality_substitution).
Qed.

(** * Recovery: an accepted match whose commit changes the datum authority *)

(** The fixture of [TwoLevelRSpaceMatchPreparationMutants]: one channel
    [marker_a] holding two copies of one datum; two selected candidates
    consume both copies.  Preparation is ready and its partition removes both
    copies from [marker_a]. *)
Definition witness_match_input : MatchPreparationInput :=
  preparation_fixture (fixture_commit false 2%N) (fixture_commit false 2%N)
    [fixture_candidate marker_a false 2%N; fixture_candidate marker_a false 2%N]
    None.

Definition witness_removed_entries : list Entry := [(relative_a, 2%N)].

Definition witness_expected_partition : list PartitionedChannelDelta :=
  [PartitionedChannelDeltaState marker_a
    (FlatBagDeltaState [] witness_removed_entries)].

Lemma witness_match_preparation_is_ready :
  match prepare_match_changes witness_match_input with
  | PreparationReady prepared =>
      prepared_partitioned_delta prepared = witness_expected_partition
  | PreparationRefused _ => False
  end.
Proof. vm_compute. reflexivity. Qed.

Definition witness_match_before : CurrentMatchStoreState :=
  CurrentMatchStoreStateData (fixture_commit false 2%N)
    recovery_witness_continuations (fun _ => None) 5 5 5.

Definition witness_bag_change : BagDelta :=
  {| bag_delta_removal_mode := StrictSubtract;
     bag_delta_subtractions := witness_removed_entries;
     bag_delta_deletions := [];
     bag_delta_additions := [] |}.

Lemma witness_removed_entries_are_canonical :
  canonical_entries witness_removed_entries.
Proof.
  apply CanonicalEntriesCons; [reflexivity | reflexivity | constructor |].
  apply CanonicalEntriesNil.
Qed.

Lemma witness_channel_contents :
  channel_contents_or_empty (current_match_data witness_match_before) marker_a =
    witness_removed_entries.
Proof. vm_compute. reflexivity. Qed.

Definition witness_channel_delta :
    PreparedChannelDelta (current_match_data witness_match_before).
Proof.
  refine (@Build_PreparedChannelDelta (current_match_data witness_match_before)
    marker_a witness_bag_change [] _ _ _ _).
  - vm_compute. reflexivity.
  - left. exists witness_removed_entries. vm_compute. reflexivity.
  - rewrite witness_channel_contents. unfold witness_bag_change.
    apply ValidStrictBagDelta;
      [exact witness_removed_entries_are_canonical
      | exact witness_removed_entries_are_canonical
      | apply CanonicalEntriesNil].
  - rewrite witness_channel_contents. vm_compute. reflexivity.
Defined.

Definition witness_match_delta :
    PreparedRSpaceDelta (current_match_data witness_match_before).
Proof.
  refine (@Build_PreparedRSpaceDelta (current_match_data witness_match_before)
    [witness_channel_delta] _).
  constructor; [simpl; tauto | constructor].
Defined.

Definition witness_match_after : CurrentMatchStoreState :=
  CurrentMatchStoreStateData
    (apply_prepared_rspace_delta witness_match_delta)
    (current_match_continuations witness_match_before)
    (invalidate_checkpoint_catalogs
      (current_match_catalog_cache witness_match_before)
      (prepared_delta_channels (prepared_channel_deltas witness_match_delta)))
    (S (current_match_logical_generation witness_match_before))
    (current_match_datum_root_generation witness_match_before +
      (if checkpoint_delta_changed witness_match_delta then 1 else 0))
    (current_match_durable_semantic_generation witness_match_before +
      (if checkpoint_delta_changed witness_match_delta || false then 1 else 0)).

Definition witness_match_commit (changes : PreparedMatchChanges)
    (Hpartition : prepared_partitioned_delta changes = witness_expected_partition)
    : ExactCurrentMatchCommit witness_match_before changes.
Proof.
  refine (@Build_ExactCurrentMatchCommit witness_match_before changes
    witness_match_delta _
    (current_match_continuations witness_match_before) _
    false _
    witness_match_after _ _ _ _ _ _).
  - rewrite Hpartition. constructor; [|constructor].
    unfold exact_partitioned_delta_member, bag_delta_exactly_refines_flat.
    repeat split; reflexivity.
  - apply ExactImmediateContinuationCommit.
  - split; [discriminate | intro Hdifferent; exfalso; apply Hdifferent; reflexivity].
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
Defined.

Definition witness_after_image : rba1_image :=
  Rba1Image
    (recovery_witness_encode_outer_act (current_match_data witness_match_after))
    (encode_inner_bags_in_outer_order recovery_witness_encode_bag_act
      (current_match_data witness_match_after)).

Definition witness_after_object : nat * nat :=
  recovery_witness_object
    (recovery_witness_hash (rba1_checkpoint_hash_preimage witness_after_image))
    (length (encode_rba1 witness_after_image)).

Definition witness_changed_artifact :
    rba1_generation_artifact (nat * nat) CurrentMatchStoreState :=
  Rba1GenerationArtifact witness_after_image (encode_rba1 witness_after_image)
    witness_match_after 6 11 6 witness_after_object [witness_after_object]
    recovery_witness_binding recovery_witness_binding.

Lemma witness_changed_artifact_is_wal_bound :
  wal_checkpoint_bound current_match_durable_semantic_generation
    witness_changed_artifact.
Proof.
  split; [exact (proj1 witness_receipt_reflection_both_sides)|].
  split; [reflexivity|]. split; [reflexivity|].
  vm_compute. reflexivity.
Qed.

Theorem witness_accepted_changing_match_antecedents :
  exists (changes : PreparedMatchChanges)
    (commit : ExactCurrentMatchCommit witness_match_before changes),
    prepare_match_changes witness_match_input = PreparationReady changes /\
    current_phase_has_authority (CurrentPrepared changes) = true /\
    immediate_match_state_commit commit witness_changed_artifact /\
    wal_checkpoint_bound current_match_durable_semantic_generation
      witness_changed_artifact /\
    compatibility_admitted witness_changed_artifact
      canonical_checkpoint_validation /\
    rba1_refines_store current_match_data recovery_witness_encode_outer_act
      recovery_witness_encode_bag_act witness_changed_artifact /\
    checkpoint_delta_changed (exact_current_delta commit) = true /\
    artifact_state_generation witness_changed_artifact =
      S (current_match_durable_semantic_generation witness_match_before).
Proof.
  pose proof witness_match_preparation_is_ready as Hready.
  revert Hready.
  destruct (prepare_match_changes witness_match_input) as [changes|reason]
    eqn:Hprepare; intro Hready; [|contradiction].
  exists changes, (witness_match_commit changes Hready).
  split; [reflexivity|].
  split; [reflexivity|].
  split; [reflexivity|].
  split; [exact witness_changed_artifact_is_wal_bound|].
  split.
  { apply exact_recovery_is_sound.
    apply canonical_exact_recovery_recovers_exact_image. }
  split; [reflexivity|].
  split; reflexivity.
Qed.

(** * Recovery: an accepted match whose commit changes nothing *)

Definition witness_empty_match_input : MatchPreparationInput :=
  preparation_fixture (fixture_commit false 1%N) (fixture_commit false 1%N)
    [] None.

Lemma witness_empty_match_preparation_is_ready :
  match prepare_match_changes witness_empty_match_input with
  | PreparationReady prepared => prepared_partitioned_delta prepared = []
  | PreparationRefused _ => False
  end.
Proof. vm_compute. reflexivity. Qed.

Definition witness_empty_before : CurrentMatchStoreState :=
  CurrentMatchStoreStateData (fixture_commit false 1%N)
    recovery_witness_continuations (fun _ => None) 5 5 5.

Definition witness_empty_delta :
    PreparedRSpaceDelta (current_match_data witness_empty_before) :=
  @Build_PreparedRSpaceDelta (current_match_data witness_empty_before) []
    (NoDup_nil _).

Definition witness_empty_after : CurrentMatchStoreState :=
  CurrentMatchStoreStateData
    (apply_prepared_rspace_delta witness_empty_delta)
    (current_match_continuations witness_empty_before)
    (invalidate_checkpoint_catalogs
      (current_match_catalog_cache witness_empty_before)
      (prepared_delta_channels (prepared_channel_deltas witness_empty_delta)))
    (S (current_match_logical_generation witness_empty_before))
    (current_match_datum_root_generation witness_empty_before +
      (if checkpoint_delta_changed witness_empty_delta then 1 else 0))
    (current_match_durable_semantic_generation witness_empty_before +
      (if checkpoint_delta_changed witness_empty_delta || false then 1 else 0)).

Definition witness_empty_commit (changes : PreparedMatchChanges)
    (Hpartition : prepared_partitioned_delta changes = [])
    : ExactCurrentMatchCommit witness_empty_before changes.
Proof.
  refine (@Build_ExactCurrentMatchCommit witness_empty_before changes
    witness_empty_delta _
    (current_match_continuations witness_empty_before) _
    false _
    witness_empty_after _ _ _ _ _ _).
  - rewrite Hpartition. constructor.
  - apply ExactImmediateContinuationCommit.
  - split; [discriminate | intro Hdifferent; exfalso; apply Hdifferent; reflexivity].
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
  - reflexivity.
Defined.

Definition witness_empty_artifact :
    rba1_generation_artifact (nat * nat) CurrentMatchStoreState :=
  Rba1GenerationArtifact recovery_witness_image
    (encode_rba1 recovery_witness_image) witness_empty_after 5 11 5
    recovery_witness_content_object [recovery_witness_content_object]
    recovery_witness_binding recovery_witness_binding.

Theorem witness_accepted_unchanged_match_antecedents :
  exists (changes : PreparedMatchChanges)
    (commit : ExactCurrentMatchCommit witness_empty_before changes),
    prepare_match_changes witness_empty_match_input = PreparationReady changes /\
    current_phase_has_authority (CurrentPrepared changes) = true /\
    immediate_match_state_commit commit witness_empty_artifact /\
    wal_checkpoint_bound current_match_durable_semantic_generation
      witness_empty_artifact /\
    compatibility_admitted witness_empty_artifact
      canonical_checkpoint_validation /\
    checkpoint_delta_changed (exact_current_delta commit) = false /\
    artifact_state_generation witness_empty_artifact =
      current_match_durable_semantic_generation witness_empty_before.
Proof.
  pose proof witness_empty_match_preparation_is_ready as Hready.
  revert Hready.
  destruct (prepare_match_changes witness_empty_match_input) as [changes|reason]
    eqn:Hprepare; intro Hready; [|contradiction].
  exists changes, (witness_empty_commit changes Hready).
  split; [reflexivity|].
  split; [reflexivity|].
  split; [reflexivity|].
  split.
  { split; [exact (proj1 witness_receipt_reflection_both_sides)|].
    split; [reflexivity|]. split; [reflexivity|]. vm_compute. reflexivity. }
  split.
  { apply exact_recovery_is_sound.
    apply canonical_exact_recovery_recovers_exact_image. }
  split; reflexivity.
Qed.

(** * Recovery: every hypothesis of the refused-match refutation is needed *)

Definition witness_refused_bound_artifact :
    rba1_generation_artifact (nat * nat) CurrentMatchStoreState :=
  Rba1GenerationArtifact recovery_witness_image
    (encode_rba1 recovery_witness_image) witness_match_before 5 11 5
    recovery_witness_content_object [recovery_witness_content_object]
    recovery_witness_binding recovery_witness_binding.

Definition witness_refused_successor_artifact :
    rba1_generation_artifact (nat * nat) CurrentMatchStoreState :=
  Rba1GenerationArtifact recovery_witness_image
    (encode_rba1 recovery_witness_image) witness_match_before 6 11 6
    recovery_witness_content_object [recovery_witness_content_object]
    recovery_witness_binding recovery_witness_binding.

Example witness_refused_match_hypotheses_are_each_needed :
  current_phase_has_authority CurrentRefused = false /\
  (immediate_refused_state_commit witness_match_before
     witness_refused_bound_artifact /\
   wal_checkpoint_bound current_match_durable_semantic_generation
     witness_refused_bound_artifact) /\
  (immediate_refused_state_commit witness_match_before
     witness_refused_successor_artifact /\
   artifact_state_generation witness_refused_successor_artifact =
     S (current_match_durable_semantic_generation witness_match_before)) /\
  (wal_checkpoint_bound current_match_durable_semantic_generation
     witness_changed_artifact /\
   artifact_state_generation witness_changed_artifact =
     S (current_match_durable_semantic_generation witness_match_before)).
Proof.
  split; [reflexivity|].
  split.
  { split; [reflexivity|].
    split; [exact (proj1 witness_receipt_reflection_both_sides)|].
    repeat split; reflexivity. }
  split; [split; reflexivity|].
  split; [exact witness_changed_artifact_is_wal_bound | reflexivity].
Qed.

(** * Role theory *)

Definition witness_accelerated_valid : accelerated_generation_candidate :=
  AcceleratedGenerationCandidate DurableCompleteNewImage true
    (Some recovery_generation_candidate).
Definition witness_accelerated_absent : accelerated_generation_candidate :=
  AcceleratedGenerationCandidate DurableCompleteNewImage true None.
Definition witness_accelerated_torn : accelerated_generation_candidate :=
  AcceleratedGenerationCandidate DurableTornImage true
    (Some witness_torn_candidate).
Definition witness_accelerated_damaged : accelerated_generation_candidate :=
  AcceleratedGenerationCandidate DurableCompleteNewImage true
    (Some witness_undecodable_candidate).

Example witness_accelerated_selection_antecedents :
  In dag_node_domain dag_domains /\
  accelerated_rba1 witness_accelerated_absent = None /\
  accelerated_rba1 witness_accelerated_valid =
    Some recovery_generation_candidate /\
  restart_grade_rba1 recovery_generation_candidate
    canonical_checkpoint_validation = true /\
  accelerated_slot_image witness_accelerated_torn = DurableTornImage /\
  accelerated_slot_image witness_accelerated_damaged = DurableCompleteNewImage /\
  accelerated_rba1 witness_accelerated_damaged =
    Some witness_undecodable_candidate /\
  restart_grade_rba1 witness_undecodable_candidate
    canonical_checkpoint_validation = false /\
  accelerated_candidate_is_coherent witness_accelerated_valid /\
  accelerated_selection witness_accelerated_valid
    canonical_checkpoint_validation = SelectNew.
Proof.
  split; [left; reflexivity|].
  repeat split; vm_compute; reflexivity.
Qed.

Example witness_consensus_identity_antecedent :
  generation_manifest (DurableGeneration 7 1 [] None) =
    generation_manifest (DurableGeneration 7 2 [3] (Some [82; 66; 65; 1])) /\
  generation_rba1_object (DurableGeneration 7 1 [] None) <>
    generation_rba1_object (DurableGeneration 7 2 [3] (Some [82; 66; 65; 1])).
Proof. split; [reflexivity | discriminate]. Qed.

Definition witness_empty_channel : Path := [7].

Definition witness_loaded_empty_state_data (state : nat) : TwoLevelAuthority :=
  if Nat.eqb state 3 then [(witness_empty_channel, [])] else [].

Definition witness_loaded_empty_accelerator : rba1_accelerator :=
  Rba1Accelerator 3 11 true true [(witness_empty_channel, [])].

Example witness_adoption_antecedents :
  accelerator_is_sound mutant_state_data (Some mutant_accelerator) /\
  view_cache (adopt_view 1 (Some mutant_accelerator)) <> [] /\
  accelerator_is_sound witness_loaded_empty_state_data
    (Some witness_loaded_empty_accelerator) /\
  adoption_is_allowed 3 witness_loaded_empty_accelerator = true /\
  lookup_channel witness_empty_channel
    (accelerator_authority witness_loaded_empty_accelerator) = Some [].
Proof.
  split; [exact (proj1 physical_index_adoption_is_refuted)|].
  split; [vm_compute; discriminate|].
  split.
  - intros candidate Hcandidate _ _ channel contents Hlookup.
    inversion Hcandidate; subst candidate. simpl in Hlookup.
    unfold channel_contents. simpl.
    destruct (path_eq_dec channel witness_empty_channel); [|discriminate].
    inversion Hlookup. reflexivity.
  - split; vm_compute; reflexivity.
Qed.

Definition witness_trace : list durable_publication :=
  [BlockPublication 1; MaintenancePublication 10 (Some 4);
   BlockPublication 2; GenerationReclamation].

Example witness_history_cost_antecedents :
  Forall (image_fits 4) witness_trace /\
  Forall (fun publication => is_block publication = true)
    [BlockPublication 1; BlockPublication 2] /\
  trace_rba1_bytes witness_trace = 4 /\
  maintenance_count witness_trace = 1.
Proof.
  split.
  - unfold witness_trace, image_fits.
    repeat constructor; simpl; lia.
  - split; [repeat constructor | split; reflexivity].
Qed.

(** * Witness catalog *)

Inductive rba1_role_witness_id : Type :=
| WitnessCodecInjective
| WitnessCodecTrailing
| WitnessCodecDirectReplay
| WitnessCodecBarrier
| WitnessCodecInnerOrder
| WitnessCodecChannelCount
| WitnessCompatMigrationRejected
| WitnessCompatMigrationAccepted
| WitnessStreamMaximumLength
| WitnessStreamPeak
| WitnessRecoverySound
| WitnessRecoveryComplete
| WitnessRecoveryReceiptReflection
| WitnessRecoveryPredecessor
| WitnessRecoveryRestartGradeSuccessor
| WitnessRecoveryNonRestartGrade
| WitnessRecoveryWrongGeneration
| WitnessRecoveryReceiptMismatch
| WitnessRecoveryInvalidRba1
| WitnessRecoverySelectedNew
| WitnessRecoveryLoadedEmpty
| WitnessRecoveryMigratedRestart
| WitnessRecoveryInventoryBinding
| WitnessRecoveryStoreRefinement
| WitnessRecoveryAcceptedMatch
| WitnessRecoveryRefusedMatch
| WitnessRecoveryRuntimeReadmission
| WitnessRecoveryLegacyFallThrough
| WitnessRoleDomainSeparation
| WitnessRoleAbsentRba1
| WitnessRoleValidRba1
| WitnessRolePredecessor
| WitnessRoleDamagedRba1
| WitnessRoleSelectedSuccessor
| WitnessRoleConsensusIdentity
| WitnessRoleAdoptedReads
| WitnessRoleAdoptionExact
| WitnessRoleLoadedEmpty
| WitnessRoleTraceBound
| WitnessRoleAppendedBlocks.

Definition rba1_role_witness_catalog : list rba1_role_witness_id :=
  [WitnessCodecInjective; WitnessCodecTrailing; WitnessCodecDirectReplay;
   WitnessCodecBarrier; WitnessCodecInnerOrder; WitnessCodecChannelCount;
   WitnessCompatMigrationRejected; WitnessCompatMigrationAccepted;
   WitnessStreamMaximumLength; WitnessStreamPeak;
   WitnessRecoverySound; WitnessRecoveryComplete;
   WitnessRecoveryReceiptReflection; WitnessRecoveryPredecessor;
   WitnessRecoveryRestartGradeSuccessor; WitnessRecoveryNonRestartGrade;
   WitnessRecoveryWrongGeneration; WitnessRecoveryReceiptMismatch;
   WitnessRecoveryInvalidRba1; WitnessRecoverySelectedNew;
   WitnessRecoveryLoadedEmpty; WitnessRecoveryMigratedRestart;
   WitnessRecoveryInventoryBinding; WitnessRecoveryStoreRefinement;
   WitnessRecoveryAcceptedMatch; WitnessRecoveryRefusedMatch;
   WitnessRecoveryRuntimeReadmission; WitnessRecoveryLegacyFallThrough;
   WitnessRoleDomainSeparation; WitnessRoleAbsentRba1; WitnessRoleValidRba1;
   WitnessRolePredecessor; WitnessRoleDamagedRba1; WitnessRoleSelectedSuccessor;
   WitnessRoleConsensusIdentity; WitnessRoleAdoptedReads;
   WitnessRoleAdoptionExact; WitnessRoleLoadedEmpty; WitnessRoleTraceBound;
   WitnessRoleAppendedBlocks].

(** Twenty-eight conditional statements of the six theories and twelve of
    the role theory. *)
Theorem rba1_role_witness_catalog_is_unique_and_exact :
  NoDup rba1_role_witness_catalog /\
  length rba1_role_witness_catalog = 40.
Proof. split; [repeat constructor; simpl; intuition discriminate | reflexivity]. Qed.

Print Assumptions witness_direct_replay_both_sides.
Print Assumptions witness_prepared_checkpoint_antecedents.
Print Assumptions witness_exact_recovery_antecedents.
Print Assumptions witness_receipt_reflection_both_sides.
Print Assumptions witness_restart_grade_successor_antecedents.
Print Assumptions witness_loaded_empty_restart_antecedents.
Print Assumptions witness_migrated_restart_antecedents.
Print Assumptions witness_runtime_readmission_antecedents.
Print Assumptions witness_legacy_fall_through_antecedents.
Print Assumptions witness_accepted_changing_match_antecedents.
Print Assumptions witness_accepted_unchanged_match_antecedents.
Print Assumptions witness_refused_match_hypotheses_are_each_needed.
Print Assumptions witness_accelerated_selection_antecedents.
Print Assumptions witness_adoption_antecedents.
Print Assumptions witness_history_cost_antecedents.
Print Assumptions rba1_role_witness_catalog_is_unique_and_exact.

End TwoLevelRSpaceCheckpointRoleWitnesses.
