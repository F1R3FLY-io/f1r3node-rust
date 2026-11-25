From Stdlib Require Import Bool List Arith Lia NArith.
From StackSafePDA Require Import
  PathMapCanonicalStreamPublicationBase
  EPM1
  GenerationCheckpointPublication
  TwoLevelRSpaceAuthority
  TwoLevelRSpaceCheckpointCodec
  TwoLevelRSpaceCheckpointCompatibility
  TwoLevelRSpaceCheckpointRecovery.

Import ListNotations.
Import TwoLevelRSpaceAuthority.
Import TwoLevelRSpaceCheckpointCodec.
Import TwoLevelRSpaceCheckpointCompatibility.
Import TwoLevelRSpaceCheckpointRecovery.
Set Implicit Arguments.
Open Scope nat_scope.

(** RBA1's role beside the DAG backend (design leaf 14613, 2026-11-25).

    The DAG backend is the only persistence authority.  RBA1 is an optional,
    derived image of the data authority (outer channel map and inner Bags) of
    the one state that a DAG generation checkpoint keeps as its current state.
    The image is one more object of that generation's ordered inventory, bound
    by the generation's descriptor and WAL receipt exactly as
    [TwoLevelRSpaceCheckpointRecovery] models it, and it is reclaimed with the
    generation.  A view adopts the image as its initial data cache only when
    the view's root is the generation's state; every other read goes to the
    DAG.

    This theory proves the parts of the role that the six RBA1 theories do not
    state:

    - every DAG object and record domain begins with the bytes "RS", while RBA1
      bytes and RBA1 hash preimages begin with "RB", so an RBA1 object is never
      parsed as a DAG object and no RBA1 digest preimage is a DAG digest
      preimage (rules R2 and R7 of the design note);
    - an optional RBA1 object never adds a restart selection: without one the
      selection is the DAG's, with a valid one it is the DAG's, and a damaged
      one only rejects a complete successor (rule R3);
    - adoption is exact: a view that adopts an image reads, for every channel,
      what the DAG holds at the view's root, and an adoption keyed by the
      physical index generation instead of the state is refuted (rules R4, R5);
    - the image written from a state, whole or restricted to a working set of
      channels, refines that state (rule R1);
    - block publications write no RBA1 byte, so the RBA1 bytes of a trace are
      bounded by its maintenance publications and do not grow with its blocks,
      and every live image belongs to a live generation (rules R1, R6);
    - the consensus identity of a generation is a function of its manifest
      alone (rule R7). *)
Module TwoLevelRSpaceCheckpointRole.

(** * Domain separation from every DAG object and record domain *)

(** The sixteen-byte domains of [rspace++/src/rspace/persistence], in the
    order of the design note's table.  The last one is the payload domain that
    a continuation-source blob carries after its envelope. *)
Definition dag_node_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 78; 111; 100; 101; 0; 0].
Definition dag_blob_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 66; 108; 111; 98; 0; 0].
Definition generation_checkpoint_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 67; 104; 107; 112; 116; 0].
Definition generation_checkpoint_v2_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 67; 104; 107; 112; 50; 0].
Definition ordered_inventory_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 73; 110; 118; 46; 82; 101; 102; 86; 49; 0].
Definition mutation_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 77; 117; 116; 0; 0; 0].
Definition retention_anchor_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 82; 101; 116; 65; 0; 0].
Definition retention_radix_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 82; 101; 116; 82; 0; 0].
Definition retention_manifest_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 82; 101; 116; 110; 0; 0].
Definition semantic_manifest_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 83; 77; 97; 110; 0; 0].
Definition accelerator_manifest_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 68; 65; 71; 46; 65; 77; 97; 110; 0; 0].
Definition wal_prepare_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 87; 65; 76; 46; 80; 114; 101; 112; 0; 0].
Definition wal_commit_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 87; 65; 76; 46; 67; 111; 109; 109; 0; 0].
Definition index_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 73; 110; 100; 101; 120; 46; 86; 49; 0; 0].
Definition catalog_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 67; 97; 116; 97; 108; 111; 103; 86; 49; 0].
Definition pack_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 80; 97; 99; 107; 46; 86; 49; 0; 0; 0].
Definition preimage_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 80; 114; 101; 105; 109; 103; 46; 86; 49; 0].
Definition continuation_source_blob_domain : bytes :=
  [82; 83; 112; 97; 99; 101; 46; 66; 108; 111; 98; 46; 67; 83; 114; 99].

Definition dag_domains : list bytes :=
  [dag_node_domain; dag_blob_domain; generation_checkpoint_domain;
   generation_checkpoint_v2_domain; ordered_inventory_domain; mutation_domain;
   retention_anchor_domain; retention_radix_domain; retention_manifest_domain;
   semantic_manifest_domain; accelerator_manifest_domain; wal_prepare_domain;
   wal_commit_domain; index_domain; catalog_domain; pack_domain;
   preimage_domain; continuation_source_blob_domain].

Theorem dag_domains_are_eighteen_distinct_sixteen_byte_strings :
  length dag_domains = 18 /\
  NoDup dag_domains /\
  Forall (fun domain => length domain = 16) dag_domains.
Proof.
  split; [reflexivity|]. split.
  - unfold dag_domains.
    repeat constructor; simpl; intuition discriminate.
  - unfold dag_domains. repeat constructor.
Qed.

Lemma every_dag_domain_begins_with_rs : forall domain,
  In domain dag_domains -> exists tail, domain = 82 :: 83 :: tail.
Proof.
  intros domain Hin. unfold dag_domains in Hin. simpl in Hin.
  repeat (destruct Hin as [Hin | Hin];
    [subst domain; eexists; reflexivity |]).
  contradiction.
Qed.

Theorem rba1_bytes_never_begin_with_a_dag_domain : forall image domain,
  In domain dag_domains -> firstn 16 (encode_rba1 image) <> domain.
Proof.
  intros image domain Hin Heq.
  destruct (every_dag_domain_begins_with_rs Hin) as [tail Htail].
  rewrite Htail in Heq. unfold encode_rba1, rba1_magic_and_version in Heq.
  simpl in Heq. inversion Heq.
Qed.

Theorem rba1_hash_preimages_never_begin_with_a_dag_domain : forall image domain,
  In domain dag_domains ->
  firstn 16 (rba1_checkpoint_hash_preimage image) <> domain.
Proof.
  intros image domain Hin Heq.
  destruct (every_dag_domain_begins_with_rs Hin) as [tail Htail].
  rewrite Htail in Heq.
  unfold rba1_checkpoint_hash_preimage, rba1_hash_domain in Heq.
  simpl in Heq. inversion Heq.
Qed.

(** * Restart selection with an optional RBA1 object *)

(** A generation candidate of the DAG backend.  [accelerated_dag_restart_grade]
    is the DAG's own restart grade (exact receipt, checksums, structural and
    semantic admission).  [accelerated_rba1] is the RBA1 part of the same
    generation when the generation carries an RBA1 object. *)
Record accelerated_generation_candidate : Type := AcceleratedGenerationCandidate {
  accelerated_slot_image : durable_slot_image;
  accelerated_dag_restart_grade : bool;
  accelerated_rba1 : option rba1_generation_candidate
}.

(** The RBA1 part describes the same catalog slot as the generation. *)
Definition accelerated_candidate_is_coherent
    (candidate : accelerated_generation_candidate) : Prop :=
  match accelerated_rba1 candidate with
  | Some rba1 => candidate_slot_image rba1 = accelerated_slot_image candidate
  | None => True
  end.

Definition accelerated_restart_grade
    (candidate : accelerated_generation_candidate)
    (validate : rba1_image -> checkpoint_validation) : bool :=
  accelerated_dag_restart_grade candidate &&
  match accelerated_rba1 candidate with
  | Some rba1 => restart_grade_rba1 rba1 validate
  | None => true
  end.

Definition accelerated_selection
    (candidate : accelerated_generation_candidate)
    (validate : rba1_image -> checkpoint_validation) : recovery_selection :=
  select_after_crash (accelerated_slot_image candidate)
    (accelerated_restart_grade candidate validate).

Definition dag_selection
    (candidate : accelerated_generation_candidate) : recovery_selection :=
  select_after_crash (accelerated_slot_image candidate)
    (accelerated_dag_restart_grade candidate).

Theorem absent_rba1_keeps_the_dag_selection : forall candidate validate,
  accelerated_rba1 candidate = None ->
  accelerated_selection candidate validate = dag_selection candidate.
Proof.
  intros candidate validate Habsent.
  unfold accelerated_selection, dag_selection, accelerated_restart_grade.
  rewrite Habsent, andb_true_r. reflexivity.
Qed.

Theorem restart_grade_rba1_keeps_the_dag_selection : forall
    candidate validate rba1,
  accelerated_rba1 candidate = Some rba1 ->
  restart_grade_rba1 rba1 validate = true ->
  accelerated_selection candidate validate = dag_selection candidate.
Proof.
  intros candidate validate rba1 Hpresent Hgrade.
  unfold accelerated_selection, dag_selection, accelerated_restart_grade.
  rewrite Hpresent, Hgrade, andb_true_r. reflexivity.
Qed.

Theorem old_or_torn_slot_selects_the_predecessor_with_or_without_rba1 : forall
    candidate validate,
  accelerated_slot_image candidate = DurableOldImage \/
  accelerated_slot_image candidate = DurableTornImage ->
  accelerated_selection candidate validate = SelectOld /\
  dag_selection candidate = SelectOld.
Proof.
  intros candidate validate [Hold | Htorn];
    unfold accelerated_selection, dag_selection;
    [rewrite Hold | rewrite Htorn]; split; reflexivity.
Qed.

Theorem damaged_present_rba1_rejects_a_complete_successor : forall
    candidate validate rba1,
  accelerated_slot_image candidate = DurableCompleteNewImage ->
  accelerated_rba1 candidate = Some rba1 ->
  restart_grade_rba1 rba1 validate = false ->
  accelerated_selection candidate validate = RejectDamagedNew.
Proof.
  intros candidate validate rba1 Hslot Hpresent Hdamaged.
  unfold accelerated_selection, accelerated_restart_grade.
  rewrite Hslot, Hpresent, Hdamaged, andb_false_r. reflexivity.
Qed.

(** RBA1 can only withdraw a successor that the DAG would select; it never
    makes a successor selectable that the DAG rejects, and it never changes
    the choice of the predecessor. *)
Theorem accelerated_selection_refines_the_dag_selection : forall
    candidate validate,
  (accelerated_selection candidate validate = SelectNew ->
     dag_selection candidate = SelectNew) /\
  (dag_selection candidate = SelectOld <->
     accelerated_selection candidate validate = SelectOld).
Proof.
  intros candidate validate.
  unfold accelerated_selection, dag_selection, accelerated_restart_grade.
  destruct (accelerated_slot_image candidate);
    destruct (accelerated_dag_restart_grade candidate);
    destruct (accelerated_rba1 candidate) as [rba1|];
    try destruct (restart_grade_rba1 rba1 validate);
    simpl; split; try split; intro H; try discriminate; reflexivity.
Qed.

Theorem selected_accelerated_successor_exposes_its_exact_rba1_image : forall
    candidate validate rba1,
  accelerated_candidate_is_coherent candidate ->
  accelerated_rba1 candidate = Some rba1 ->
  accelerated_selection candidate validate = SelectNew ->
  exists image,
    recover_rba1_generation rba1 validate = RecoveredNewAuthority image /\
    exact_validation_evidence (candidate_new_authority_bytes rba1) validate image.
Proof.
  intros candidate validate rba1 Hcoherent Hpresent Hselected.
  unfold accelerated_candidate_is_coherent in Hcoherent.
  rewrite Hpresent in Hcoherent.
  unfold accelerated_selection, accelerated_restart_grade in Hselected.
  rewrite Hpresent in Hselected.
  destruct (accelerated_slot_image candidate) eqn:Hslot; try discriminate.
  destruct (accelerated_dag_restart_grade candidate); try discriminate.
  destruct (restart_grade_rba1 rba1 validate) eqn:Hgrade; try discriminate.
  pose proof Hgrade as Hgrade_copy.
  unfold restart_grade_rba1 in Hgrade_copy.
  destruct (recover_exact_validated_checkpoint
      (candidate_new_authority_bytes rba1) validate) as [image|] eqn:Hexact;
    [|rewrite !andb_false_r in Hgrade_copy; discriminate].
  exists image. split.
  - unfold recover_rba1_generation, rba1_recovery_selection.
    rewrite Hcoherent, Hgrade. simpl. rewrite Hexact. reflexivity.
  - now apply exact_recovery_is_sound.
Qed.

(** * Consensus identity reads the manifest alone *)

(** A durable generation as seen by the consensus identity: the manifest of
    the state it keeps, its physical index generation, its ordered inventory
    and its optional RBA1 object.  The identity is a function of the manifest;
    the theorem below states, for every identity function, that neither the
    inventory nor the RBA1 object is an argument of it.  The statement is a
    restatement of that design rule (rule R7); the TLA+ mutant
    [identity-reads-rba1] and the executable root-equality property give it
    its teeth. *)
Record durable_generation (Manifest : Type) : Type := DurableGeneration {
  generation_manifest : Manifest;
  generation_physical_index : nat;
  generation_inventory : list nat;
  generation_rba1_object : option bytes
}.

Arguments generation_manifest {Manifest} _.
Arguments generation_physical_index {Manifest} _.
Arguments generation_inventory {Manifest} _.
Arguments generation_rba1_object {Manifest} _.

Definition generation_identity {Manifest}
    (identity : Manifest -> nat) (generation : durable_generation Manifest) : nat :=
  identity (generation_manifest generation).

Theorem consensus_identity_ignores_the_rba1_object_and_the_inventory : forall
    (Manifest : Type) (identity : Manifest -> nat)
    (left right : durable_generation Manifest),
  generation_manifest left = generation_manifest right ->
  generation_identity identity left = generation_identity identity right.
Proof.
  intros Manifest identity left right Hmanifest.
  unfold generation_identity. now rewrite Hmanifest.
Qed.

(** * Exact adoption and read refinement *)

Definition channel_contents
    (authority : TwoLevelAuthority) (channel : Path) : ChannelBag :=
  match lookup_channel channel authority with
  | Some contents => contents
  | None => []
  end.

(** A view of the DAG at [view_root]: the loaded channels are in [view_cache];
    every other channel is read from the DAG's data at the root. *)
Record durable_view : Type := DurableView {
  view_root : nat;
  view_cache : TwoLevelAuthority
}.

Definition view_read
    (state_data : nat -> TwoLevelAuthority)
    (view : durable_view) (channel : Path) : ChannelBag :=
  match lookup_channel channel (view_cache view) with
  | Some contents => contents
  | None => channel_contents (state_data (view_root view)) channel
  end.

Definition view_loads
    (view : durable_view) (channel : Path) : bool :=
  match lookup_channel channel (view_cache view) with
  | Some _ => true
  | None => false
  end.

(** An image refines a state when each channel it holds carries exactly the
    DAG's Bag for that channel at that state; an empty Bag is the loaded-empty
    case.  A channel absent from the image is unconstrained. *)
Definition image_refines_state
    (state_data : nat -> TwoLevelAuthority)
    (state : nat) (image : TwoLevelAuthority) : Prop :=
  forall channel contents,
    lookup_channel channel image = Some contents ->
    contents = channel_contents (state_data state) channel.

(** The RBA1 object of one generation, after decoding.  [accelerator_state] is
    the identity ([ObjectRefV1] of the semantic manifest) of the state that
    the generation keeps; [accelerator_physical_index] is the generation's
    physical index generation. *)
Record rba1_accelerator : Type := Rba1Accelerator {
  accelerator_state : nat;
  accelerator_physical_index : nat;
  accelerator_acknowledged : bool;
  accelerator_validated : bool;
  accelerator_authority : TwoLevelAuthority
}.

Definition adoption_is_allowed (root : nat) (accelerator : rba1_accelerator) : bool :=
  Nat.eqb (accelerator_state accelerator) root &&
  accelerator_acknowledged accelerator &&
  accelerator_validated accelerator.

Definition adopt_view
    (root : nat) (accelerator : option rba1_accelerator) : durable_view :=
  match accelerator with
  | Some candidate =>
      if adoption_is_allowed root candidate
      then DurableView root (accelerator_authority candidate)
      else DurableView root []
  | None => DurableView root []
  end.

(** The write-time obligation of rule R1: an acknowledged, validated image
    refines the state that its generation keeps. *)
Definition accelerator_is_sound
    (state_data : nat -> TwoLevelAuthority)
    (accelerator : option rba1_accelerator) : Prop :=
  forall candidate,
    accelerator = Some candidate ->
    accelerator_acknowledged candidate = true ->
    accelerator_validated candidate = true ->
    image_refines_state state_data (accelerator_state candidate)
      (accelerator_authority candidate).

Theorem adopted_view_reads_equal_dag_reads : forall
    state_data root accelerator channel,
  accelerator_is_sound state_data accelerator ->
  view_read state_data (adopt_view root accelerator) channel =
    channel_contents (state_data root) channel.
Proof.
  intros state_data root accelerator channel Hsound.
  unfold adopt_view.
  destruct accelerator as [candidate|]; [|reflexivity].
  destruct (adoption_is_allowed root candidate) eqn:Hallowed; [|reflexivity].
  unfold adoption_is_allowed in Hallowed.
  apply andb_true_iff in Hallowed as [Hstate_ack Hvalidated].
  apply andb_true_iff in Hstate_ack as [Hstate Hacknowledged].
  apply Nat.eqb_eq in Hstate.
  unfold view_read. simpl.
  destruct (lookup_channel channel (accelerator_authority candidate))
    as [contents|] eqn:Hlookup; [|reflexivity].
  rewrite <- Hstate.
  exact (Hsound candidate eq_refl Hacknowledged Hvalidated channel contents Hlookup).
Qed.

Theorem adoption_requires_the_exact_state_acknowledgement_and_validation : forall
    root accelerator,
  view_cache (adopt_view root accelerator) <> [] ->
  exists candidate,
    accelerator = Some candidate /\
    accelerator_state candidate = root /\
    accelerator_acknowledged candidate = true /\
    accelerator_validated candidate = true /\
    view_cache (adopt_view root accelerator) = accelerator_authority candidate.
Proof.
  intros root accelerator Hnonempty.
  unfold adopt_view in *.
  destruct accelerator as [candidate|]; [|contradiction].
  destruct (adoption_is_allowed root candidate) eqn:Hallowed;
    [|contradiction].
  exists candidate.
  unfold adoption_is_allowed in Hallowed.
  apply andb_true_iff in Hallowed as [Hstate_ack Hvalidated].
  apply andb_true_iff in Hstate_ack as [Hstate Hacknowledged].
  apply Nat.eqb_eq in Hstate.
  repeat split; assumption.
Qed.

Theorem adopted_loaded_empty_channel_stays_loaded_and_empty : forall
    state_data root candidate channel,
  accelerator_is_sound state_data (Some candidate) ->
  adoption_is_allowed root candidate = true ->
  lookup_channel channel (accelerator_authority candidate) = Some [] ->
  view_loads (adopt_view root (Some candidate)) channel = true /\
  view_read state_data (adopt_view root (Some candidate)) channel = [] /\
  channel_contents (state_data root) channel = [].
Proof.
  intros state_data root candidate channel Hsound Hallowed Hempty.
  pose proof (adopted_view_reads_equal_dag_reads root channel Hsound)
    as Hread.
  unfold adopt_view in *. rewrite Hallowed in *.
  unfold view_loads, view_read in *. simpl in *.
  rewrite Hempty in *. split; [reflexivity|]. split; [reflexivity|].
  symmetry. exact Hread.
Qed.

(** The mutant adoption rule keys the image by the physical index generation,
    which maintenance may advance while the state changes or stays.  It adopts
    an image of an earlier state and answers a read wrongly. *)
Definition adopt_view_by_physical_index
    (physical_index root : nat) (accelerator : option rba1_accelerator)
    : durable_view :=
  match accelerator with
  | Some candidate =>
      if Nat.eqb (accelerator_physical_index candidate) physical_index &&
         accelerator_acknowledged candidate && accelerator_validated candidate
      then DurableView root (accelerator_authority candidate)
      else DurableView root []
  | None => DurableView root []
  end.

Definition mutant_channel : Path := [7].
Definition mutant_datum : Path := [8].

Definition mutant_state_data (state : nat) : TwoLevelAuthority :=
  if Nat.eqb state 1
  then [(mutant_channel, [(mutant_datum, 1%N)])]
  else [].

Definition mutant_accelerator : rba1_accelerator :=
  Rba1Accelerator 1 11 true true [(mutant_channel, [(mutant_datum, 1%N)])].

Example physical_index_adoption_is_refuted :
  accelerator_is_sound mutant_state_data (Some mutant_accelerator) /\
  view_read mutant_state_data
      (adopt_view_by_physical_index 11 2 (Some mutant_accelerator))
      mutant_channel = [(mutant_datum, 1%N)] /\
  channel_contents (mutant_state_data 2) mutant_channel = [] /\
  view_read mutant_state_data (adopt_view 2 (Some mutant_accelerator))
      mutant_channel = [].
Proof.
  split.
  - intros candidate Hcandidate _ _ channel contents Hlookup.
    inversion Hcandidate; subst candidate. simpl in Hlookup.
    unfold channel_contents. simpl.
    destruct (path_eq_dec channel mutant_channel); [|discriminate].
    inversion Hlookup. reflexivity.
  - vm_compute. repeat split; reflexivity.
Qed.

(** * The writer's refinement obligation *)

Definition working_set_image
    (state_data : nat -> TwoLevelAuthority) (state : nat)
    (channels : list Path) : TwoLevelAuthority :=
  map (fun channel => (channel, channel_contents (state_data state) channel))
    channels.

Theorem working_set_image_refines_its_state : forall state_data state channels,
  image_refines_state state_data state (working_set_image state_data state channels).
Proof.
  intros state_data state channels.
  unfold image_refines_state, working_set_image.
  induction channels as [|head tail IH]; intros channel contents Hlookup.
  - discriminate.
  - simpl in Hlookup.
    destruct (path_eq_dec channel head) as [Hsame|Hdifferent].
    + inversion Hlookup. subst. reflexivity.
    + exact (IH channel contents Hlookup).
Qed.

Theorem whole_state_image_refines_its_state : forall state_data state,
  image_refines_state state_data state (state_data state).
Proof.
  intros state_data state channel contents Hlookup.
  unfold channel_contents. now rewrite Hlookup.
Qed.

(** * History cost: no image per block, live images within live generations *)

Inductive durable_publication : Type :=
| BlockPublication (changed_bytes : nat)
| MaintenancePublication (retained_bytes : nat) (rba1_bytes : option nat)
| GenerationReclamation.

Definition rba1_bytes_written (publication : durable_publication) : nat :=
  match publication with
  | MaintenancePublication _ (Some image_bytes) => image_bytes
  | _ => 0
  end.

Definition trace_rba1_bytes (trace : list durable_publication) : nat :=
  fold_right (fun publication total => rba1_bytes_written publication + total)
    0 trace.

Definition is_maintenance (publication : durable_publication) : bool :=
  match publication with
  | MaintenancePublication _ _ => true
  | _ => false
  end.

Definition is_block (publication : durable_publication) : bool :=
  match publication with
  | BlockPublication _ => true
  | _ => false
  end.

Definition maintenance_count (trace : list durable_publication) : nat :=
  length (filter is_maintenance trace).

Definition block_count (trace : list durable_publication) : nat :=
  length (filter is_block trace).

Definition image_fits (bound : nat) (publication : durable_publication) : Prop :=
  rba1_bytes_written publication <= bound.

Theorem block_publications_write_no_rba1_byte : forall changed_bytes,
  rba1_bytes_written (BlockPublication changed_bytes) = 0.
Proof. reflexivity. Qed.

Theorem trace_rba1_bytes_are_bounded_by_maintenance : forall trace bound,
  Forall (image_fits bound) trace ->
  trace_rba1_bytes trace <= maintenance_count trace * bound.
Proof.
  intros trace bound Hfits.
  induction Hfits as [|publication tail Hhead Htail IH].
  - reflexivity.
  - unfold image_fits in Hhead.
    unfold maintenance_count in *. simpl.
    destruct publication as [changed|retained [image|]|]; simpl in *; lia.
Qed.

Theorem appended_blocks_write_no_rba1_byte : forall trace blocks,
  Forall (fun publication => is_block publication = true) blocks ->
  trace_rba1_bytes (trace ++ blocks) = trace_rba1_bytes trace.
Proof.
  intros trace blocks Hblocks.
  induction trace as [|head tail IH]; simpl.
  - induction Hblocks as [|publication rest Hblock Hrest IHrest]; [reflexivity|].
    destruct publication; try discriminate. simpl. exact IHrest.
  - now rewrite IH.
Qed.

(** An envelope written at every block, by contrast, costs the whole state
    at every block. *)
Definition envelope_per_block_bytes
    (state_bytes : nat) (trace : list durable_publication) : nat :=
  block_count trace * state_bytes.

Theorem envelope_per_block_cost_grows_with_every_block : forall
    state_bytes trace changed_bytes,
  envelope_per_block_bytes state_bytes (trace ++ [BlockPublication changed_bytes]) =
    envelope_per_block_bytes state_bytes trace + state_bytes /\
  trace_rba1_bytes (trace ++ [BlockPublication changed_bytes]) =
    trace_rba1_bytes trace.
Proof.
  intros state_bytes trace changed_bytes. split.
  - unfold envelope_per_block_bytes, block_count.
    rewrite filter_app, length_app. simpl. lia.
  - apply appended_blocks_write_no_rba1_byte. repeat constructor.
Qed.

(** Live generations: the current one and those superseded but not yet
    reclaimed.  Each carries at most one RBA1 object. *)
Record live_generations : Type := LiveGenerations {
  current_image : option nat;
  superseded_images : list (option nat)
}.

Definition apply_publication
    (live : live_generations) (publication : durable_publication)
    : live_generations :=
  match publication with
  | BlockPublication _ => live
  | MaintenancePublication _ image =>
      LiveGenerations image (current_image live :: superseded_images live)
  | GenerationReclamation => LiveGenerations (current_image live) []
  end.

Definition live_generation_count (live : live_generations) : nat :=
  S (length (superseded_images live)).

Definition present (image : option nat) : nat :=
  match image with Some _ => 1 | None => 0 end.

Definition live_image_count (live : live_generations) : nat :=
  present (current_image live) +
  fold_right (fun image total => present image + total) 0 (superseded_images live).

Lemma superseded_image_count_is_bounded : forall images,
  fold_right (fun image total => present image + total) 0 images <= length images.
Proof.
  induction images as [|image tail IH]; simpl; [lia|].
  destruct image; simpl; lia.
Qed.

Theorem live_rba1_images_never_exceed_live_generations : forall trace live,
  live_image_count (fold_left apply_publication trace live) <=
    live_generation_count (fold_left apply_publication trace live).
Proof.
  intros trace live.
  remember (fold_left apply_publication trace live) as final.
  unfold live_image_count, live_generation_count.
  pose proof (superseded_image_count_is_bounded (superseded_images final)).
  destruct (current_image final); simpl; lia.
Qed.

Theorem block_publications_leave_live_generations_unchanged : forall
    live changed_bytes,
  apply_publication live (BlockPublication changed_bytes) = live.
Proof. reflexivity. Qed.

(** * The role's invariant catalog *)

Inductive rba1_role_invariant_id : Type :=
| RoleInvDomainSeparation
| RoleInvAbsentOrValidRba1KeepsDagSelection
| RoleInvDamagedRba1FailsClosed
| RoleInvSelectedSuccessorExposesExactImage
| RoleInvConsensusIdentityReadsManifestOnly
| RoleInvAdoptedReadsEqualDagReads
| RoleInvAdoptionIsExact
| RoleInvLoadedEmptyStaysLoaded
| RoleInvWriterRefinesState
| RoleInvNoImagePerBlock
| RoleInvLiveImagesWithinLiveGenerations.

Definition rba1_role_invariant_catalog : list rba1_role_invariant_id :=
  [RoleInvDomainSeparation; RoleInvAbsentOrValidRba1KeepsDagSelection;
   RoleInvDamagedRba1FailsClosed; RoleInvSelectedSuccessorExposesExactImage;
   RoleInvConsensusIdentityReadsManifestOnly; RoleInvAdoptedReadsEqualDagReads;
   RoleInvAdoptionIsExact; RoleInvLoadedEmptyStaysLoaded;
   RoleInvWriterRefinesState; RoleInvNoImagePerBlock;
   RoleInvLiveImagesWithinLiveGenerations].

Theorem rba1_role_invariant_catalog_is_unique_and_exact :
  NoDup rba1_role_invariant_catalog /\
  length rba1_role_invariant_catalog = 11.
Proof. split; [repeat constructor; simpl; intuition discriminate | reflexivity]. Qed.

Print Assumptions dag_domains_are_eighteen_distinct_sixteen_byte_strings.
Print Assumptions rba1_bytes_never_begin_with_a_dag_domain.
Print Assumptions rba1_hash_preimages_never_begin_with_a_dag_domain.
Print Assumptions absent_rba1_keeps_the_dag_selection.
Print Assumptions restart_grade_rba1_keeps_the_dag_selection.
Print Assumptions old_or_torn_slot_selects_the_predecessor_with_or_without_rba1.
Print Assumptions damaged_present_rba1_rejects_a_complete_successor.
Print Assumptions accelerated_selection_refines_the_dag_selection.
Print Assumptions selected_accelerated_successor_exposes_its_exact_rba1_image.
Print Assumptions consensus_identity_ignores_the_rba1_object_and_the_inventory.
Print Assumptions adopted_view_reads_equal_dag_reads.
Print Assumptions adoption_requires_the_exact_state_acknowledgement_and_validation.
Print Assumptions adopted_loaded_empty_channel_stays_loaded_and_empty.
Print Assumptions physical_index_adoption_is_refuted.
Print Assumptions working_set_image_refines_its_state.
Print Assumptions whole_state_image_refines_its_state.
Print Assumptions trace_rba1_bytes_are_bounded_by_maintenance.
Print Assumptions appended_blocks_write_no_rba1_byte.
Print Assumptions envelope_per_block_cost_grows_with_every_block.
Print Assumptions live_rba1_images_never_exceed_live_generations.
Print Assumptions rba1_role_invariant_catalog_is_unique_and_exact.

End TwoLevelRSpaceCheckpointRole.
