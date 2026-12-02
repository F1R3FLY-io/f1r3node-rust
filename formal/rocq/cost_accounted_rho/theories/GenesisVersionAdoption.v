(* DR-73: approved-genesis version adoption applies only to a genesis that
   carries a resource policy.

   Rust correspondence:
   - [adopted_version]: casper.rs [adopted_casper_version], called by
     [hash_set_casper] before [AdoptedResourcePolicy::load].
   - [adopt_accepts]: genesis_resource_policy.rs [GenesisResourcePolicy::adopt],
     which requires the running casper_version to equal the protocol version of
     the policy schedule.
   - [context_valid]: [GenesisResourcePolicy::load], whose [validate_context]
     binds the policy schedule to the approved header version.

   DR-99 extends the model to a node that joins after genesis (section
   "Joined nodes" below). The ca-canary merge of 2026-11-25 adds genesis
   creation (section "Genesis creation" below). *)

From Stdlib Require Import ZArith.ZArith Bool.Bool.
Open Scope Z_scope.

Record approved_genesis := {
  header_version : Z;
  policy_version : option Z
}.

Definition adopted_version (approved : approved_genesis) (local : Z) : Z :=
  match policy_version approved with
  | Some _ => header_version approved
  | None => local
  end.

Definition adopt_accepts (running schedule_version : Z) : bool :=
  Z.eqb running schedule_version.

Definition context_valid (approved : approved_genesis) : Prop :=
  forall schedule_version,
    policy_version approved = Some schedule_version ->
    schedule_version = header_version approved.

(* A legacy genesis carries no policy, so the general Casper path keeps the
   local version exactly as on dev. *)
Theorem legacy_genesis_keeps_local_version : forall approved local,
  policy_version approved = None ->
  adopted_version approved local = local.
Proof.
  intros approved local no_policy.
  unfold adopted_version.
  rewrite no_policy.
  reflexivity.
Qed.

(* A policy-carrying genesis adopts the approved header version. *)
Theorem policy_genesis_adopts_header_version :
  forall approved local schedule_version,
    policy_version approved = Some schedule_version ->
    adopted_version approved local = header_version approved.
Proof.
  intros approved local schedule_version policy.
  unfold adopted_version.
  rewrite policy.
  reflexivity.
Qed.

(* After adoption, the policy check in [adopt] always succeeds. *)
Theorem adopted_policy_passes_adopt_check :
  forall approved local schedule_version,
    context_valid approved ->
    policy_version approved = Some schedule_version ->
    adopt_accepts (adopted_version approved local) schedule_version = true.
Proof.
  intros approved local schedule_version valid policy.
  rewrite (policy_genesis_adopts_header_version approved local schedule_version policy).
  unfold adopt_accepts.
  apply Z.eqb_eq.
  symmetry.
  exact (valid schedule_version policy).
Qed.

(* Without adoption, a node whose local version differs from the approved
   header fails the policy check. This is why adoption exists. *)
Theorem unadopted_mismatch_fails_adopt_check :
  forall approved local schedule_version,
    context_valid approved ->
    policy_version approved = Some schedule_version ->
    local <> header_version approved ->
    adopt_accepts local schedule_version = false.
Proof.
  intros approved local schedule_version valid policy mismatch.
  unfold adopt_accepts.
  apply Z.eqb_neq.
  rewrite (valid schedule_version policy).
  exact mismatch.
Qed.

(* Nodes with different local configurations derive the same running version
   for a policy-carrying genesis, so they agree on the protocol rules. *)
Theorem policy_genesis_version_is_node_independent :
  forall approved first second schedule_version,
    policy_version approved = Some schedule_version ->
    adopted_version approved first = adopted_version approved second.
Proof.
  intros approved first second schedule_version policy.
  rewrite (policy_genesis_adopts_header_version approved first schedule_version policy).
  rewrite (policy_genesis_adopts_header_version approved second schedule_version policy).
  reflexivity.
Qed.

(* Joined nodes (DR-99).

   A node that joins after genesis restores from an anchor block, and its
   approved block is that anchor. The policy record is a genesis template
   constant, so the record read at the anchor state is the genesis record
   ([sealed_policy]). The policy context is checked against the genesis block
   that [resolve_policy_genesis] returns ([context_valid (genesis node)]).

   Rust correspondence:
   - [anchor]: the approved block of [hash_set_casper]. Its header version is
     the [approved_version] argument of [adopted_casper_version], and its
     [policy_version] is the record that [find_genesis_resource_policy] reads
     at the anchor state.
   - [genesis]: the block that [resolve_policy_genesis] returns.
     [GenesisResourcePolicy::load_at] checks [validate_context] on it. *)
Record joined_node := {
  anchor : approved_genesis;
  genesis : approved_genesis
}.

Definition sealed_policy (node : joined_node) : Prop :=
  policy_version (anchor node) = policy_version (genesis node).

(* A joined node that passes the adopt check runs the genesis version. *)
Theorem joined_node_runs_the_genesis_version :
  forall node local schedule_version,
    context_valid (genesis node) ->
    policy_version (genesis node) = Some schedule_version ->
    adopt_accepts (adopted_version (anchor node) local) schedule_version = true ->
    adopted_version (anchor node) local = header_version (genesis node).
Proof.
  intros node local schedule_version valid policy accepted.
  unfold adopt_accepts in accepted.
  apply Z.eqb_eq in accepted.
  rewrite accepted.
  exact (valid schedule_version policy).
Qed.

(* A joined node whose anchor carries the genesis version passes the adopt
   check, so the node starts. *)
Theorem joined_anchor_at_the_genesis_version_passes_adopt_check :
  forall node local schedule_version,
    sealed_policy node ->
    context_valid (genesis node) ->
    policy_version (genesis node) = Some schedule_version ->
    header_version (anchor node) = header_version (genesis node) ->
    adopt_accepts (adopted_version (anchor node) local) schedule_version = true.
Proof.
  intros node local schedule_version sealed valid policy same_version.
  assert (anchor_policy : policy_version (anchor node) = Some schedule_version).
  { rewrite sealed. exact policy. }
  rewrite (policy_genesis_adopts_header_version (anchor node) local schedule_version
    anchor_policy).
  unfold adopt_accepts.
  apply Z.eqb_eq.
  rewrite same_version.
  symmetry.
  exact (valid schedule_version policy).
Qed.

(* A joined node whose anchor carries another version fails the adopt check,
   so the node does not start with a version other than the genesis version. *)
Theorem joined_anchor_version_mismatch_fails_adopt_check :
  forall node local schedule_version,
    sealed_policy node ->
    context_valid (genesis node) ->
    policy_version (genesis node) = Some schedule_version ->
    header_version (anchor node) <> header_version (genesis node) ->
    adopt_accepts (adopted_version (anchor node) local) schedule_version = false.
Proof.
  intros node local schedule_version sealed valid policy mismatch.
  assert (anchor_policy : policy_version (anchor node) = Some schedule_version).
  { rewrite sealed. exact policy. }
  rewrite (policy_genesis_adopts_header_version (anchor node) local schedule_version
    anchor_policy).
  unfold adopt_accepts.
  apply Z.eqb_neq.
  rewrite (valid schedule_version policy).
  exact mismatch.
Qed.

(* Policy identity (DR-99). [resolve_policy_genesis] returns a parentless
   approved block itself, and otherwise the authenticated genesis copy that
   the node holds. The identity of the adopted policy is the post-state root
   of the returned block. *)
Record node_view := {
  approved_root : Z;
  approved_parentless : bool;
  resolved_genesis_root : Z
}.

Definition policy_identity (view : node_view) : Z :=
  if approved_parentless view then approved_root view else resolved_genesis_root view.

(* Before DR-99, the identity was the post-state root of the approved block. *)
Definition anchor_bound_identity (view : node_view) : Z := approved_root view.

(* A view of the chain whose genesis post-state root is [root]: a parentless
   approved block is that genesis, and an authenticated genesis copy has that
   post-state root. *)
Definition view_of_chain (root : Z) (view : node_view) : Prop :=
  (approved_parentless view = true -> approved_root view = root) /\
  (approved_parentless view = false -> resolved_genesis_root view = root).

Lemma policy_identity_is_the_genesis_root : forall root view,
  view_of_chain root view -> policy_identity view = root.
Proof.
  intros root view [parentless joined].
  unfold policy_identity.
  destruct (approved_parentless view).
  - exact (parentless eq_refl).
  - exact (joined eq_refl).
Qed.

(* A genesis participant and a joined node of one chain adopt one identity,
   whatever their anchors. *)
Theorem adopted_identity_is_anchor_independent : forall root first second,
  view_of_chain root first ->
  view_of_chain root second ->
  policy_identity first = policy_identity second.
Proof.
  intros root first second first_chain second_chain.
  rewrite (policy_identity_is_the_genesis_root root first first_chain).
  rewrite (policy_identity_is_the_genesis_root root second second_chain).
  reflexivity.
Qed.

(* Negative control: the identity before DR-99 separates a genesis participant
   from a joined node of the same chain. *)
Theorem anchor_bound_identity_splits_joined_nodes :
  exists root first second,
    view_of_chain root first /\
    view_of_chain root second /\
    anchor_bound_identity first <> anchor_bound_identity second.
Proof.
  exists 0.
  exists {| approved_root := 0; approved_parentless := true; resolved_genesis_root := 0 |}.
  exists {| approved_root := 1; approved_parentless := false; resolved_genesis_root := 0 |}.
  split; [| split].
  - split; intro shape; reflexivity.
  - split; intro shape.
    + cbn in shape. discriminate shape.
    + reflexivity.
  - cbn. discriminate.
Qed.

(* Genesis creation (the ca-canary merge of 2026-11-25, row F2(a)).

   The configured protocol version decides the genesis header version (user
   ruling of 2026-11-25). The genesis carries one shard policy: Greg's caps
   together with the branch's schedule. A policy requires version 6, and
   version 6 requires a policy (P1-03 D3). The branch creates no genesis
   without the policy (DR-134), and the protocol version of the schedule must
   equal the header version ([validate_context]).

   Rust correspondence:
   - [configured_version]: [GenesisBlockData::protocol_version], which
     [ApproveBlockProtocolFactory::create] writes into [Genesis::version].
   - [configured_schedule]: the protocol version of the schedule of
     [GenesisBlockData::lowered_resource_policy], when the node has one.
   - [create_genesis]: [Genesis::create_genesis_block_with_policy]. *)
Definition protocol_v6 : Z := 6.

Record genesis_config := {
  configured_version : Z;
  configured_schedule : option Z
}.

Definition create_genesis (config : genesis_config) : option approved_genesis :=
  match configured_schedule config with
  | None => None
  | Some schedule_version =>
      if Z.eqb (configured_version config) protocol_v6
         && Z.eqb schedule_version (configured_version config)
      then Some {| header_version := configured_version config;
                   policy_version := Some schedule_version |}
      else None
  end.

Lemma create_genesis_some : forall config created,
  create_genesis config = Some created ->
  exists schedule_version,
    configured_schedule config = Some schedule_version /\
    configured_version config = protocol_v6 /\
    schedule_version = configured_version config /\
    created = {| header_version := configured_version config;
                 policy_version := Some schedule_version |}.
Proof.
  intros config created created_eq.
  unfold create_genesis in created_eq.
  destruct (configured_schedule config) as [schedule_version |] eqn:schedule.
  - destruct (Z.eqb (configured_version config) protocol_v6) eqn:version_six;
      destruct (Z.eqb schedule_version (configured_version config)) eqn:agree;
      cbn in created_eq; try discriminate created_eq.
    apply Z.eqb_eq in version_six.
    apply Z.eqb_eq in agree.
    injection created_eq as shape.
    exists schedule_version.
    split; [reflexivity |].
    split; [exact version_six |].
    split; [exact agree |].
    symmetry.
    exact shape.
  - discriminate created_eq.
Qed.

(* A created genesis carries the configured version. *)
Theorem created_genesis_has_the_configured_version : forall config created,
  create_genesis config = Some created ->
  header_version created = configured_version config.
Proof.
  intros config created created_eq.
  destruct (create_genesis_some config created created_eq)
    as [schedule_version [_ [_ [_ shape]]]].
  rewrite shape.
  reflexivity.
Qed.

(* A created genesis is a protocol-6 genesis that carries a policy. *)
Theorem created_genesis_is_protocol_6_with_a_policy : forall config created,
  create_genesis config = Some created ->
  header_version created = protocol_v6 /\ policy_version created <> None.
Proof.
  intros config created created_eq.
  destruct (create_genesis_some config created created_eq)
    as [schedule_version [_ [version_six [_ shape]]]].
  rewrite shape.
  cbn.
  split.
  - exact version_six.
  - discriminate.
Qed.

(* A created genesis satisfies the policy context. *)
Theorem created_genesis_is_context_valid : forall config created,
  create_genesis config = Some created -> context_valid created.
Proof.
  intros config created created_eq.
  destruct (create_genesis_some config created created_eq)
    as [schedule_version [_ [_ [agree shape]]]].
  rewrite shape.
  unfold context_valid.
  cbn.
  intros version policy.
  injection policy as policy.
  rewrite <- policy.
  exact agree.
Qed.

(* Every node that adopts a created genesis passes the adopt check. *)
Theorem created_genesis_passes_adopt_check :
  forall config created local schedule_version,
    create_genesis config = Some created ->
    policy_version created = Some schedule_version ->
    adopt_accepts (adopted_version created local) schedule_version = true.
Proof.
  intros config created local schedule_version created_eq policy.
  exact (adopted_policy_passes_adopt_check created local schedule_version
    (created_genesis_is_context_valid config created created_eq) policy).
Qed.

(* A configuration without a schedule creates no genesis (DR-134). *)
Theorem genesis_without_a_schedule_is_refused : forall config,
  configured_schedule config = None -> create_genesis config = None.
Proof.
  intros config none.
  unfold create_genesis.
  rewrite none.
  reflexivity.
Qed.

(* A configured version other than 6 creates no genesis, so a schedule needs
   the configured version 6 (P1-03 D3). *)
Theorem genesis_other_than_protocol_6_is_refused : forall config,
  configured_version config <> protocol_v6 -> create_genesis config = None.
Proof.
  intros config other.
  unfold create_genesis.
  destruct (configured_schedule config) as [schedule_version |]; [| reflexivity].
  apply Z.eqb_neq in other.
  rewrite other.
  reflexivity.
Qed.

(* A schedule whose protocol version differs from the configured version
   creates no genesis. *)
Theorem schedule_that_disagrees_with_the_version_is_refused :
  forall config schedule_version,
    configured_schedule config = Some schedule_version ->
    schedule_version <> configured_version config ->
    create_genesis config = None.
Proof.
  intros config schedule_version schedule disagree.
  unfold create_genesis.
  rewrite schedule.
  apply Z.eqb_neq in disagree.
  rewrite disagree.
  rewrite andb_false_r.
  reflexivity.
Qed.

(* Negative control: before the merge, the branch took the genesis version
   from the schedule and read no configured version. That rule creates a
   protocol-6 genesis from a configuration whose version is 1, so the
   configured version does not decide the genesis version. *)
Definition schedule_derived_genesis (config : genesis_config)
  : option approved_genesis :=
  match configured_schedule config with
  | None => None
  | Some schedule_version =>
      Some {| header_version := schedule_version;
              policy_version := Some schedule_version |}
  end.

Theorem schedule_derived_genesis_ignores_the_configured_version :
  exists config created,
    schedule_derived_genesis config = Some created /\
    header_version created <> configured_version config.
Proof.
  exists {| configured_version := 1; configured_schedule := Some protocol_v6 |}.
  exists {| header_version := protocol_v6; policy_version := Some protocol_v6 |}.
  split.
  - reflexivity.
  - cbn.
    unfold protocol_v6.
    discriminate.
Qed.

(* Negative control: before the merge, ca-canary created a protocol-6 genesis
   from the configured version alone, with caps and no schedule. Adoption
   then keeps the local version, so a node with the local version 1 runs
   protocol 1 on a protocol-6 chain. This is why version 6 needs the
   schedule. *)
Definition caps_only_genesis (config : genesis_config) : option approved_genesis :=
  if Z.eqb (configured_version config) protocol_v6
  then Some {| header_version := protocol_v6; policy_version := None |}
  else None.

Theorem caps_only_genesis_keeps_the_local_version :
  exists config created,
    caps_only_genesis config = Some created /\
    header_version created = protocol_v6 /\
    adopted_version created 1 <> header_version created.
Proof.
  exists {| configured_version := protocol_v6; configured_schedule := None |}.
  exists {| header_version := protocol_v6; policy_version := None |}.
  split; [reflexivity |].
  split; [reflexivity |].
  cbn.
  unfold protocol_v6.
  discriminate.
Qed.

Print Assumptions legacy_genesis_keeps_local_version.
Print Assumptions policy_genesis_adopts_header_version.
Print Assumptions adopted_policy_passes_adopt_check.
Print Assumptions unadopted_mismatch_fails_adopt_check.
Print Assumptions policy_genesis_version_is_node_independent.
Print Assumptions joined_node_runs_the_genesis_version.
Print Assumptions joined_anchor_at_the_genesis_version_passes_adopt_check.
Print Assumptions joined_anchor_version_mismatch_fails_adopt_check.
Print Assumptions policy_identity_is_the_genesis_root.
Print Assumptions adopted_identity_is_anchor_independent.
Print Assumptions anchor_bound_identity_splits_joined_nodes.
Print Assumptions create_genesis_some.
Print Assumptions created_genesis_has_the_configured_version.
Print Assumptions created_genesis_is_protocol_6_with_a_policy.
Print Assumptions created_genesis_is_context_valid.
Print Assumptions created_genesis_passes_adopt_check.
Print Assumptions genesis_without_a_schedule_is_refused.
Print Assumptions genesis_other_than_protocol_6_is_refused.
Print Assumptions schedule_that_disagrees_with_the_version_is_refused.
Print Assumptions schedule_derived_genesis_ignores_the_configured_version.
Print Assumptions caps_only_genesis_keeps_the_local_version.
