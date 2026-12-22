From Stdlib Require Import Bool ZArith Lia.
Open Scope Z_scope.

Inductive Outcome :=
| Absent | Unreadable | Discarded
| Completed (position : Z) | Incomplete (position : Z).

Inductive Verdict := Pending | Finalized | Failed | Expired.

Definition past (height : Z) (bound : option Z) : bool :=
  match bound with Some limit => limit <? height | None => false end.

Definition decide (basis : option Z) (outcome : Outcome)
    (height : Z) (bound : option Z) : Verdict :=
  match basis with
  | None => Pending
  | Some fixed =>
      match outcome with
      | Unreadable => Pending
      | Completed position => if position <=? fixed then Finalized else Pending
      | Incomplete position =>
          if (position <=? fixed) && past height bound then Failed else Pending
      | Absent | Discarded => if past height bound then Expired else Pending
      end
  end.

Definition settle (prior candidate : Verdict) : Verdict :=
  match prior with Pending => candidate | _ => prior end.

Theorem verdict_finalized_exact : forall basis outcome height bound,
  decide basis outcome height bound = Finalized <->
  exists fixed position,
    basis = Some fixed /\ outcome = Completed position /\ position <= fixed.
Proof.
  intros basis outcome height bound; split.
  - destruct basis as [fixed|]; destruct outcome; simpl; try discriminate.
    + now destruct (past height bound).
    + now destruct (past height bound).
    + destruct (position <=? fixed) eqn:H; try discriminate.
      intros _. exists fixed, position. repeat split. now apply Z.leb_le in H.
    + now destruct ((position <=? fixed) && past height bound).
  - intros (fixed & position & -> & -> & H).
    simpl. apply Z.leb_le in H. now rewrite H.
Qed.

Theorem unreadable_outcome_pending : forall basis height bound,
  decide basis Unreadable height bound = Pending.
Proof. now destruct basis. Qed.

Theorem missing_basis_pending : forall outcome height bound,
  decide None outcome height bound = Pending.
Proof. reflexivity. Qed.

Theorem failed_exact : forall fixed position height limit,
  decide (Some fixed) (Incomplete position) height (Some limit) = Failed <->
  position <= fixed /\ limit < height.
Proof.
  intros. simpl.
  destruct (position <=? fixed) eqn:Hpos; destruct (limit <? height) eqn:Hlimit;
    simpl; rewrite ?Z.leb_le, ?Z.ltb_lt in *; rewrite ?Z.leb_gt, ?Z.ltb_ge in *;
    split; intros; try discriminate; try reflexivity; lia.
Qed.

Theorem expiry_exact : forall fixed outcome height limit,
  decide (Some fixed) outcome height (Some limit) = Expired <->
  (outcome = Absent \/ outcome = Discarded) /\ limit < height.
Proof.
  intros fixed outcome height limit; destruct outcome; simpl;
    destruct (limit <? height) eqn:Hlimit;
    try destruct (position <=? fixed) eqn:Hpos;
    simpl; rewrite ?Z.ltb_lt, ?Z.ltb_ge in *;
    intuition (try lia; congruence).
Qed.

Theorem unlimited_waits_for_failure_and_expiry : forall basis outcome height,
  decide basis outcome height None <> Failed /\ decide basis outcome height None <> Expired.
Proof.
  intros [fixed|] outcome height; destruct outcome; simpl;
    try destruct (position <=? fixed); split; discriminate.
Qed.

Theorem write_once : forall prior candidate,
  prior <> Pending -> settle prior candidate = prior.
Proof. destruct prior; simpl; congruence. Qed.

Definition state_read (v7 has_log use_pre : bool) (pre post : Z) : option Z :=
  if v7 then Some post
  else if has_log then Some (if use_pre then pre else post) else None.

Theorem v7_reads_attested_root : forall log use_pre pre post attested,
  post = attested ->
  state_read true log use_pre pre post = Some attested.
Proof. intros log use_pre pre post attested ->; reflexivity. Qed.

Theorem v1_log_filter : forall log use_pre pre post,
  state_read false log use_pre pre post =
  if log then Some (if use_pre then pre else post) else None.
Proof. reflexivity. Qed.

Inductive Executor := Legacy | OrderThenExecute.

Definition adopt (version : Z) : option Executor :=
  if version =? 1 then Some Legacy
  else if version =? 7 then Some OrderThenExecute else None.

Theorem adoption_exact : forall version,
  (adopt version = Some Legacy <-> version = 1) /\
  (adopt version = Some OrderThenExecute <-> version = 7) /\
  (adopt version = None <-> version <> 1 /\ version <> 7).
Proof.
  intro version. unfold adopt.
  destruct (version =? 1) eqn:H1; destruct (version =? 7) eqn:H7;
    rewrite ?Z.eqb_eq, ?Z.eqb_neq in *;
    intuition congruence.
Qed.

Definition adopt_limits (chain demand envelopes : Z) : Z * Z :=
  (Z.min chain demand, Z.min envelopes 4294967295).

Theorem adopted_limits_respect_caps : forall chain demand envelopes,
  fst (adopt_limits chain demand envelopes) <= chain /\
  fst (adopt_limits chain demand envelopes) <= demand /\
  snd (adopt_limits chain demand envelopes) <= envelopes /\
  snd (adopt_limits chain demand envelopes) <= 4294967295.
Proof. intros. unfold adopt_limits. simpl. repeat split; auto using Z.le_min_l, Z.le_min_r. Qed.

Definition exploratory_origin (version origin : Z) : option Z :=
  if version =? 7 then Some origin else None.

Theorem exploratory_origin_preserved : forall origin,
  exploratory_origin 7 origin = Some origin.
Proof. reflexivity. Qed.

Theorem legacy_exploration_unchanged : forall origin,
  exploratory_origin 1 origin = None.
Proof. reflexivity. Qed.

Definition executor_anchor (genesis approved : Z) : Z := genesis.

Theorem approved_is_not_an_execution_anchor : forall genesis approved,
  executor_anchor genesis approved = genesis.
Proof. reflexivity. Qed.

Definition checked_root (expected : Z) (replayed : option Z) : option Z :=
  match replayed with
  | Some root => if root =? expected then Some root else None
  | None => None
  end.

Theorem accepted_root_exact : forall expected replayed root,
  checked_root expected replayed = Some root <->
  replayed = Some root /\ root = expected.
Proof.
  intros expected [computed|] root; simpl; split; intros H; try discriminate.
  - destruct (computed =? expected) eqn:E; try discriminate.
    inversion H; subst. split; [reflexivity|now apply Z.eqb_eq in E].
  - destruct H as [H E]. inversion H; subst. now rewrite Z.eqb_refl.
  - destruct H; discriminate.
Qed.

Definition report_failed (voided completed : bool) : bool := voided || negb completed.

Theorem rollback_cannot_report_success : forall completed,
  report_failed true completed = true.
Proof. reflexivity. Qed.

Definition historical_prior (target number bound position : Z) : bool :=
  (position <? target) && (number <? bound).

Theorem historical_prior_exact : forall target number bound position,
  historical_prior target number bound position = true <->
  position < target /\ number < bound.
Proof.
  intros. unfold historical_prior. rewrite Bool.andb_true_iff, !Z.ltb_lt. reflexivity.
Qed.

Definition earliest_run (valid_after height lifespan : Z) : Z :=
  Z.max valid_after (height - lifespan) + 1.

Definition reach_covered (covered valid_after height lifespan : Z) : bool :=
  covered <=? Z.max 1 (earliest_run valid_after height lifespan).

Theorem covered_reach_holds_every_earlier_run :
  forall covered valid_after height lifespan run,
  reach_covered covered valid_after height lifespan = true ->
  1 <= run -> valid_after < run -> height - lifespan < run ->
  covered <= run.
Proof. intros. unfold reach_covered, earliest_run in *. rewrite Z.leb_le in *. lia. Qed.

Theorem uncovered_reach_misses_a_possible_run :
  forall covered valid_after height lifespan,
  reach_covered covered valid_after height lifespan = false ->
  exists run,
    1 <= run /\ valid_after < run /\ height - lifespan < run /\ run < covered.
Proof.
  intros covered valid_after height lifespan H.
  unfold reach_covered, earliest_run in H. apply Z.leb_gt in H.
  exists (Z.max 1 (Z.max valid_after (height - lifespan) + 1)). lia.
Qed.

Definition import_checkpoint (attested : Z) (answered : option Z) (covered : bool) : option Z :=
  if covered then checked_root attested answered else None.

Theorem imported_checkpoint_exact : forall attested answered covered root,
  import_checkpoint attested answered covered = Some root <->
  covered = true /\ answered = Some root /\ root = attested.
Proof.
  intros attested answered [|] root; unfold import_checkpoint.
  - rewrite accepted_root_exact. intuition.
  - split; [discriminate | intros [H _]; discriminate].
Qed.
