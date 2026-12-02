(* SettledStateWalk — the deployments that the deploy register settles on
 * protocol 6 (D2).
 *
 * Added by the ca-canary merge of 2026-11-30 (D2, model first). Lane K3
 * drafted the walk part from the design of lane DEL (design-d2.md, section
 * (c), K3-1). The coordinator then changed the model to the arbitration
 * verdict of 2026-11-30 (lanes/ARB/verdicts-20261130-r17-d2-same-signer.md,
 * section 2):
 *   - Change 1: on protocol 6 the register takes "ran" from the persisted
 *     statuses of the engine, not from a walk. Finalized holds when the
 *     first status of the envelope is Included at a position at or below
 *     the position of the LFB.
 *   - The results are stated against the linear order, not against the
 *     closure of a later basis.
 *   - Premise P-late is stated for the bases that the code uses, and the
 *     carrier hypothesis is part of the premise.
 *   - Stability follows from the main-chain monotonicity of the LFB.
 *   - Premise U (the unrun registry holds every block of the closure) is
 *     dropped: no theorem of the status rule uses the registry.
 *
 * Source: casper/src/rust/finality/deploy_lifecycle.rs (settle, the status
 * rule of protocol 6, settle_row, beyond_contest_state),
 * casper/src/rust/v6/store.rs (fix_marked keeps the first status),
 * casper/src/rust/v6/core.rs (statuses, prior: the prior window, emit),
 * casper/src/rust/v6/gate.rs (the refusals AlreadyIncluded and Discarded),
 * casper/src/rust/v6/linearizer.rs (epoch_order, Linearizer::advance) and
 * casper/src/rust/finality/block_facts.rs (lineage_next, applied_sigs).
 * Companion: SettledEffectProbe.v and
 * docs/claims/settled-effect-probe-equivalence.md (CLAIM-FINALITY-001),
 * which pin the walk algebra over one recorded merge_base lineage.
 *
 * The defect. On protocol 6 a block records its main parent as its
 * merge_base and carries no merge results (v6/validity.rs:64-78). The
 * linearizer executes every block of the closure of each main-chain block,
 * through all parents (epoch_order). The register wrote Finalized only for
 * a signature that its walk saw, and the walk followed only the merge_base
 * chain (walk_lineage, lineage_next). So a carrier that only a secondary
 * parent reaches was executed but never visited, and past the
 * contestability bound the register wrote Expired for a deploy that ran.
 *
 * The rule. A deployment is Finalized exactly when a block of the linear
 * order up to the LFB ran it within its window: the first record that
 * gives the envelope a status ran it, at a position at or below the LFB's,
 * or the anchor (the genesis) ran it.
 *
 * The model.
 * - A finite block DAG: the parents of each block, main parent first, and
 *   the height (block number) of each block. Each parent is lower than its
 *   child. ran(X) is the set of envelopes that ran in block X.
 * - The linearizer emits, for each main-chain block m, oldest first, the
 *   epoch cl(m) minus the blocks already emitted ([emitted]).
 * - The records [order]: the blocks with a fixed record, in position order.
 *   The anchor holds position 0 and has no record. Positions follow
 *   emission ([positions_follow_emission]): emit gives each emitted block
 *   the next position, and each main-chain block is the last block of its
 *   epoch (design F2, F3).
 * - [status_at x e]: the status that the record of block x gives envelope
 *   e. Included exactly when the record ran e; Discarded for every envelope
 *   of a void (d) record and the unreadable envelopes of a (c) record; none
 *   otherwise (v6/core.rs, statuses; FX-17 section 4).
 * - [first_status]: the stored status. The records are fixed in position
 *   order, and fix_marked writes a status only when the envelope has none,
 *   so the store holds the status of the first record that gave one
 *   (FX-17 section 8).
 * - [gate_respected]: the gate refuses an envelope whose first earlier
 *   status lies inside the window, that is, less than the lifespan below
 *   the target's block number (AlreadyIncluded, Discarded; the prior window
 *   of v6/core.rs). A refused envelope does not run.
 * - [status_settles]: the settle of one open row. Finalized by the status
 *   rule; Pending while the first status is Included above the LFB (the
 *   run is in the executed order and the LFB reaches it later); otherwise
 *   Expired when the basis is above the bound decide_at, and Pending before
 *   it. On protocol 6 no Included event is failed (design F9), so the
 *   Failed branch does not occur, and the model omits it.
 *
 * The theorems (no axiom):
 *   1. [pruned_walk_exact], [prefix_is_closure]: pruning by height loses no
 *      block, and the blocks emitted up to a main-chain block m are exactly
 *      cl(m) (design F4).
 *   2. [state_walk_exact], [state_walk_exact_mixed],
 *      [state_walk_exact_linearized]: the walk algebra of the closure walk.
 *      The legacy register keeps its lineage walk; these lemmas and the
 *      controls use it.
 *   3. [included_at_or_below_iff_ran_within_window] (the lemma that the
 *      verdict requires): the first status is Included at or below the LFB
 *      exactly when a block of cl(LFB), other than the anchor, ran the
 *      envelope within its window. It follows from the first-status rule
 *      and the gate's refusals.
 *   4. [status_finalized_iff_executed] and
 *      [status_never_expires_an_executed_deploy]: Finalized exactly when the
 *      linear order up to the LFB executed the deployment within its window,
 *      and never Expired then.
 *   5. [status_finalized_is_stable] and
 *      [finalized_stays_finalized_on_a_later_lfb]: Finalized stays true at
 *      every later LFB, from the main-chain monotonicity of the LFB and the
 *      append-only store (design B3, rebased).
 *   6. [expired_safe_under_p_late]: under premise P-late at the actual
 *      basis, an Expired verdict never names a deployment that the linear
 *      order up to a later LFB executes within its window.
 *   7. [restored_anchor_closure_holds_no_carrier] and
 *      [windowed_within_validity]: the boundary of the gap rule of a node
 *      restored from a snapshot, and the window in terms of valid_after.
 *
 * Negative controls (proved):
 *   - [main_parent_walk_misses_secondary_carrier]: the shape of section (a)
 *     of the design. The merge_base lineage (the main-parent chain) misses
 *     the secondary carrier, so the walk rule writes Expired for a deploy
 *     that ran in the closure of its basis. The closure walk writes
 *     Finalized on the same DAG, so the control refutes only the rule.
 *   - [expired_unsafe_without_p_late]: a late side chain. Without P-late,
 *     the status rule writes Expired at one LFB, and a later LFB executes
 *     the deploy. So the premise is needed.
 *   - [status_misses_a_run_outside_the_window]: a void record discards the
 *     envelope, and a carrier a full lifespan later runs it. The first
 *     status stays Discarded, so the status rule does not write Finalized
 *     for a deploy that ran. So the lemma needs the window.
 *
 * Outside the model: the record-only rows (a row with no valid_after), the
 * display fields of a terminal record, the legacy walk's availability rule
 * (an absent block is BlockNotHeld deferral), and the order of the blocks
 * inside one epoch (the theorems hold for every order that keeps each
 * main-chain block last in its epoch). A node restored from a snapshot
 * holds no status for the closure of its anchor; the code keeps such a row
 * Pending while its valid_after lies below the anchor's height, and lemma 7
 * shows that no carrier lies in that closure otherwise.
 *
 * Zero `Admitted`. No custom `Axiom` or `Parameter`.
 *)

From Stdlib Require Import Lists.List.
From Stdlib Require Import Arith.PeanoNat.
From Stdlib Require Import Lia.
Import ListNotations.

Section SettledStateWalk.

(* The parents of each block, main parent first, and the height of each
   block. Each parent is lower than its child. *)
Variable parents : nat -> list nat.
Variable height : nat -> nat.
Hypothesis parents_lower : forall b p, In p (parents b) -> height p < height b.

(* ran(X): the envelopes that ran in block X. *)
Variable ran : nat -> list nat.

(* The closure of a walk that takes the blocks [step b] after block b. *)
Inductive steps_to (step : nat -> list nat) : nat -> nat -> Prop :=
| steps_here : forall b, steps_to step b b
| steps_next : forall b p x, In p (step b) -> steps_to step p x -> steps_to step b x.

(* The walk with the height bound: it reads and expands a block only at or
   above min_height. *)
Inductive reaches (step : nat -> list nat) (min_height : nat) : nat -> nat -> Prop :=
| reaches_here : forall b, min_height <= height b -> reaches step min_height b b
| reaches_next : forall b p x, min_height <= height b -> In p (step b) ->
    reaches step min_height p x -> reaches step min_height b x.

(* cl(b) = { x | ancestor b x }: a block and all its DAG ancestors. *)
Definition ancestor : nat -> nat -> Prop := steps_to parents.

Definition lowering (step : nat -> list nat) : Prop :=
  forall b p, In p (step b) -> height p < height b.

Lemma steps_to_height : forall step, lowering step ->
  forall b x, steps_to step b x -> height x <= height b.
Proof.
  intros step low b x path.
  induction path as [b | b p x inside _ IH]; [lia |].
  pose proof (low b p inside). lia.
Qed.

(* 1 — Pruning loses no block: every block on a path from b down to x is at
   least as high as x. *)
Theorem pruned_walk_exact : forall step min_height b x, lowering step ->
  reaches step min_height b x <-> steps_to step b x /\ min_height <= height x.
Proof.
  intros step min_height b x low. split.
  - intros walk.
    induction walk as [b within | b p x within inside _ [path above]].
    + split; [apply steps_here | exact within].
    + split; [apply (steps_next step b p x inside path) | exact above].
  - intros [path above]. revert above.
    induction path as [b | b p x inside path IH]; intros above.
    + apply reaches_here. exact above.
    + apply (reaches_next step min_height b p x); [| exact inside | exact (IH above)].
      pose proof (steps_to_height step low p x path). pose proof (low b p inside). lia.
Qed.

Lemma ancestor_trans : forall a b c, ancestor a b -> ancestor b c -> ancestor a c.
Proof.
  unfold ancestor. intros a b c ab. revert c.
  induction ab as [a | a p b inside _ IH]; intros c bc; [exact bc |].
  apply (steps_next parents a p c inside). apply IH. exact bc.
Qed.

Lemma ancestor_inv : forall b x, ancestor b x ->
  b = x \/ exists p, In p (parents b) /\ ancestor p x.
Proof.
  unfold ancestor. intros b x path.
  inversion path as [b' same | b' p x' inside rest]; subst.
  - left. reflexivity.
  - right. exists p. split; assumption.
Qed.

Lemma exists_in_dec : forall (P : nat -> Prop) (l : list nat),
  (forall a, In a l -> {P a} + {~ P a}) ->
  {exists a, In a l /\ P a} + {~ exists a, In a l /\ P a}.
Proof.
  intros P l. induction l as [| a rest IH]; intros dec.
  - right. intros [a [[] _]].
  - destruct (dec a (or_introl eq_refl)) as [yes | no].
    + left. exists a. split; [left; reflexivity | exact yes].
    + assert (forall c, In c rest -> {P c} + {~ P c}) as dec_rest.
      { intros c inside. apply dec. right. exact inside. }
      destruct (IH dec_rest) as [found | none].
      * left. destruct found as [c [inside pc]]. exists c. split; [right; exact inside | exact pc].
      * right. intros [c [[same | inside] pc]].
        -- subst c. contradiction.
        -- apply none. exists c. split; assumption.
Qed.

Lemma ancestor_dec_below : forall n b x, height b < n -> {ancestor b x} + {~ ancestor b x}.
Proof.
  induction n as [| n IH]; intros b x below; [lia |].
  destruct (Nat.eq_dec b x) as [same | different].
  - left. subst x. apply steps_here.
  - assert (forall p, In p (parents b) -> {ancestor p x} + {~ ancestor p x}) as dec_parents.
    { intros p inside. apply IH. pose proof (parents_lower b p inside). lia. }
    destruct (exists_in_dec (fun p => ancestor p x) (parents b) dec_parents) as [found | none].
    + left. destruct found as [p [inside path]]. apply (steps_next parents b p x inside path).
    + right. intros path. apply ancestor_inv in path.
      destruct path as [same | found]; [contradiction | exact (none found)].
Qed.

Lemma ancestor_dec : forall b x, {ancestor b x} + {~ ancestor b x}.
Proof. intros b x. apply (ancestor_dec_below (S (height b))). lia. Qed.

(* 2 — The prefix of the linear order is a closure (design F4).
   A main chain, tip first: each block after the first is a parent of the
   block before it (the main parent, v6/linearizer.rs:102-154). *)
Fixpoint chain_linked (chain : list nat) : Prop :=
  match chain with
  | [] => True
  | m :: rest =>
      match rest with
      | [] => True
      | m' :: _ => In m' (parents m) /\ chain_linked rest
      end
  end.

(* The blocks that the linearizer emitted after the epochs of a chain: each
   main-chain block m, oldest first, emits cl(m) minus the blocks already
   emitted (epoch_order, v6/linearizer.rs:22-80). The oldest block is the
   genesis, whose closure is itself (Core::new, v6/core.rs:115-118). *)
Fixpoint emitted (chain : list nat) (x : nat) : Prop :=
  match chain with
  | [] => False
  | m :: rest => emitted rest x \/ (ancestor m x /\ ~ emitted rest x)
  end.

Theorem prefix_is_closure : forall chain m x,
  chain_linked (m :: chain) -> (emitted (m :: chain) x <-> ancestor m x).
Proof.
  induction chain as [| m' rest IH]; intros m x linked.
  - cbn [emitted]. tauto.
  - cbn [chain_linked] in linked. destruct linked as [parent linked_rest].
    specialize (IH m' x linked_rest).
    change (emitted (m :: m' :: rest) x)
      with (emitted (m' :: rest) x \/ (ancestor m x /\ ~ emitted (m' :: rest) x)).
    split.
    + intros [earlier | [now _]]; [| exact now].
      apply IH in earlier. apply (steps_next parents m m' x parent earlier).
    + intros now. destruct (ancestor_dec m' x) as [earlier | fresh].
      * left. apply IH. exact earlier.
      * right. split; [exact now |]. intros was. apply fresh. apply IH. exact was.
Qed.

(* 3 — The state walk. *)
Definition settle_finalized (step : nat -> list nat) (min_height beta sig : nat) : Prop :=
  exists x, reaches step min_height beta x /\ In sig (ran x).

(* The rule: some block of cl(beta) at or above min_height ran the
   signature. *)
Definition executed_in_closure (min_height beta sig : nat) : Prop :=
  exists x, ancestor beta x /\ min_height <= height x /\ In sig (ran x).

Theorem state_walk_exact : forall min_height beta sig,
  settle_finalized parents min_height beta sig <-> executed_in_closure min_height beta sig.
Proof.
  intros min_height beta sig. unfold settle_finalized, executed_in_closure. split.
  - intros [x [walk carried]].
    apply (pruned_walk_exact parents min_height beta x parents_lower) in walk.
    destruct walk as [path above]. exists x. split; [exact path | split; assumption].
  - intros [x [path [above carried]]]. exists x. split; [| exact carried].
    apply (pruned_walk_exact parents min_height beta x parents_lower). split; assumption.
Qed.

(* The state step of design C2: every parent of a linearized block, and the
   lineage_next of any other block (block_facts.rs:135-143). *)
Definition state_step (linearized : nat -> bool) (lineage_next : nat -> list nat)
    (b : nat) : list nat :=
  if linearized b then parents b else lineage_next b.

Lemma reaches_ext : forall step step' min_height b x,
  (forall c, step c = step' c) ->
  reaches step min_height b x -> reaches step' min_height b x.
Proof.
  intros step step' min_height b x same walk.
  induction walk as [b within | b p x within inside _ IH].
  - apply reaches_here. exact within.
  - apply (reaches_next step' min_height b p x within); [rewrite <- same; exact inside | exact IH].
Qed.

(* A DAG with legacy blocks: the state walk answers exactly over the closure
   of the state step. Legacy blocks keep the lineage step of
   CLAIM-FINALITY-001. *)
Theorem state_walk_exact_mixed : forall linearized lineage_next min_height beta sig,
  lowering lineage_next ->
  settle_finalized (state_step linearized lineage_next) min_height beta sig <->
  exists x, steps_to (state_step linearized lineage_next) beta x /\
            min_height <= height x /\ In sig (ran x).
Proof.
  intros linearized lineage_next min_height beta sig low_next.
  assert (lowering (state_step linearized lineage_next)) as low.
  { intros b p inside. unfold state_step in inside.
    destruct (linearized b); [apply parents_lower | apply low_next]; exact inside. }
  unfold settle_finalized. split.
  - intros [x [walk carried]]. apply (pruned_walk_exact _ min_height beta x low) in walk.
    destruct walk as [path above]. exists x. split; [exact path | split; assumption].
  - intros [x [path [above carried]]]. exists x. split; [| exact carried].
    apply (pruned_walk_exact _ min_height beta x low). split; assumption.
Qed.

(* Protocol 6: every block is linearized, so the state walk is the closure
   walk. *)
Theorem state_walk_exact_linearized : forall linearized lineage_next min_height beta sig,
  (forall b, linearized b = true) ->
  settle_finalized (state_step linearized lineage_next) min_height beta sig <->
  executed_in_closure min_height beta sig.
Proof.
  intros linearized lineage_next min_height beta sig all_linearized.
  assert (forall c, state_step linearized lineage_next c = parents c) as same.
  { intros c. unfold state_step. rewrite (all_linearized c). reflexivity. }
  rewrite <- state_walk_exact. unfold settle_finalized. split.
  - intros [x [walk carried]]. exists x. split; [| exact carried].
    exact (reaches_ext _ _ min_height beta x same walk).
  - intros [x [walk carried]]. exists x. split; [| exact carried].
    apply (reaches_ext parents _ min_height beta x); [intros c; symmetry; apply same | exact walk].
Qed.

(* Superseded by the arbitration verdict of 2026-11-30 (D2, "Rebase
   stability"): this lemma assumes that consecutive bases are ordered in
   the DAG. The register's stability (design B3) now follows from the
   main-chain monotonicity of the LFB, in [status_finalized_is_stable] and
   [finalized_stays_finalized_on_a_later_lfb] below. Lane K3's text was:

   (* 4 — Stability (design B3). *)
   Theorem state_walk_monotone : forall min_height beta beta' sig,
     ancestor beta' beta ->
     settle_finalized parents min_height beta sig ->
     settle_finalized parents min_height beta' sig.
   Proof.
     intros min_height beta beta' sig later answered.
     apply state_walk_exact. apply state_walk_exact in answered.
     destruct answered as [x [path [above carried]]].
     exists x. split; [exact (ancestor_trans beta' beta x later path) | split; assumption].
   Qed.
*)

(* 5 — Soundness against the linear order (design B2): the basis is in
   cl(LFB) (design F7). *)
Definition executed_under_linear_order (chain : list nat) (sig : nat) : Prop :=
  exists x, emitted chain x /\ In sig (ran x).

(* Superseded by change 1 of the arbitration verdict of 2026-11-30 (D2): on
   protocol 6 the register reads the persisted statuses, not a walk, so the
   soundness of the closure walk is no longer the register's theorem. The
   status rule's theorem is [status_finalized_iff_executed] below. Lane
   K3's text was:

   Theorem finalized_is_executed : forall lfb chain min_height beta sig,
     chain_linked (lfb :: chain) -> ancestor lfb beta ->
     settle_finalized parents min_height beta sig ->
     executed_under_linear_order (lfb :: chain) sig.
   Proof.
     intros lfb chain min_height beta sig linked floor answered.
     apply state_walk_exact in answered. destruct answered as [x [path [_ carried]]].
     exists x. split; [| exact carried].
     apply (prefix_is_closure chain lfb x linked).
     exact (ancestor_trans lfb beta x floor path).
   Qed.
*)

Inductive verdict : Type := Finalized | Expired | Pending.

(* The settle of one open row by a walk (settle_row and
   beyond_contest_state, deploy_lifecycle.rs): the legacy register walks
   its lineage, and before change 1 the register of protocol 6 walked the
   main-parent chain. The negative controls use it. *)
Definition settles (step : nat -> list nat) (min_height beta sig decide_at : nat)
    (v : verdict) : Prop :=
  (settle_finalized step min_height beta sig /\ v = Finalized) \/
  (~ settle_finalized step min_height beta sig /\ decide_at < height beta /\ v = Expired) \/
  (~ settle_finalized step min_height beta sig /\ height beta <= decide_at /\ v = Pending).

(* Superseded by change 1 of the arbitration verdict of 2026-11-30 (D2): the
   verdict found that these theorems cover only cl(beta), so together with
   the old premise they leave cl(LFB') minus cl(beta') uncovered. The status
   rule's theorems are [status_finalized_iff_executed] and
   [status_never_expires_an_executed_deploy] below. Lane K3's text was:

   Theorem closure_walk_finalized_iff_executed : forall min_height beta sig decide_at v,
     settles parents min_height beta sig decide_at v ->
     (v = Finalized <-> executed_in_closure min_height beta sig).
   Proof.
     intros min_height beta sig decide_at v settled.
     destruct settled as [[answered same] | [[missed [_ same]] | [missed [_ same]]]]; subst v.
     - split; [intros _; apply state_walk_exact; exact answered | reflexivity].
     - split; [discriminate |].
       intros ran_it. exfalso. apply missed. apply state_walk_exact. exact ran_it.
     - split; [discriminate |].
       intros ran_it. exfalso. apply missed. apply state_walk_exact. exact ran_it.
   Qed.
   
   Corollary closure_walk_never_expires_an_executed_deploy : forall min_height beta sig decide_at,
     executed_in_closure min_height beta sig ->
     ~ settles parents min_height beta sig decide_at Expired.
   Proof.
     intros min_height beta sig decide_at ran_it settled.
     apply (closure_walk_finalized_iff_executed min_height beta sig decide_at Expired settled)
       in ran_it.
     discriminate.
   Qed.
*)

(* Superseded by the arbitration verdict of 2026-11-30 (D2): this premise
   quantifies over every pair of blocks, its carrier hypothesis was credited
   to a validation rule that bounds the floor and not the height, and its
   conclusion is stated against the closure of a later basis. The restated
   premise is [p_late_at] and the theorem is [expired_safe_under_p_late]
   below. Lane K3's text was:

   (* 6 — The residual (design-d2.md, P-late). A block that is not in the
      closure of a basis more than h above it never enters the closure of a
      later basis. *)
   Definition p_late (h : nat) : Prop :=
     forall beta beta' x, ancestor beta' beta -> height x + h < height beta ->
       ~ ancestor beta x -> ~ ancestor beta' x.
   
   (* Every carrier is at or above valid_after, and at least h below the bound
      (inclusion is bounded at validation, validate.rs:1277-1300). *)
   Theorem expired_safe_under_p_late : forall h min_height beta beta' sig decide_at,
     p_late h ->
     (forall x, In sig (ran x) -> min_height <= height x /\ height x + h <= decide_at) ->
     settles parents min_height beta sig decide_at Expired ->
     ancestor beta' beta ->
     ~ executed_in_closure min_height beta' sig.
   Proof.
     intros h min_height beta beta' sig decide_at late carriers settled later
       [x [path [above carried]]].
     destruct settled as [[_ wrong] | [[missed [over _]] | [_ [_ wrong]]]];
       [discriminate wrong | | discriminate wrong].
     destruct (carriers x carried) as [_ bounded].
     destruct (ancestor_dec beta x) as [inside | outside].
     - apply missed. apply state_walk_exact. exists x. split; [exact inside | split; assumption].
     - apply (late beta beta' x later); [lia | exact outside | exact path].
   Qed.
*)

(* 5 — The persisted statuses of protocol 6 (change 1 of the arbitration
   verdict of 2026-11-30).

   The engine writes the statuses that a record gives in the same put as
   the record (v6/store.rs, fix_marked). The anchor holds position 0 and
   has no record, so it has no status. *)
Inductive status_kind : Type := Included | Discarded.

Variable anchor : nat.
Variable status_at : nat -> nat -> option status_kind.
Hypothesis anchor_has_no_status : forall e, status_at anchor e = None.
Hypothesis included_iff_ran : forall x e, x <> anchor ->
  (status_at x e = Some Included <-> In e (ran x)).
Variable lifespan : nat.

(* The stored status after the records [order] are fixed, oldest first:
   fix_marked writes a status only when the envelope has none. *)
Fixpoint first_status (order : list nat) (e : nat) : option (nat * status_kind) :=
  match order with
  | [] => None
  | x :: rest =>
      match status_at x e with
      | Some k => Some (x, k)
      | None => first_status rest e
      end
  end.

(* The records before the first occurrence of y. *)
Fixpoint prefix_before (y : nat) (order : list nat) : list nat :=
  match order with
  | [] => []
  | z :: rest => if Nat.eq_dec z y then [] else z :: prefix_before y rest
  end.

Definition at_or_before (x m : nat) (order : list nat) : Prop :=
  In m order /\ (x = m \/ In x (prefix_before m order)).

Lemma prefix_before_in : forall y order x, In x (prefix_before y order) -> In x order.
Proof.
  intros y order. induction order as [| z rest IH]; intros x; cbn; [tauto |].
  destruct (Nat.eq_dec z y) as [_ | _]; [intros [] |].
  intros [same | inside]; [left; exact same | right; exact (IH x inside)].
Qed.

Lemma prefix_before_app : forall y order more, In y order ->
  prefix_before y (order ++ more) = prefix_before y order.
Proof.
  intros y order more. induction order as [| z rest IH]; intros inside; [destruct inside |].
  cbn. destruct (Nat.eq_dec z y) as [_ | different]; [reflexivity |].
  destruct inside as [same | inside]; [contradiction | rewrite (IH inside); reflexivity].
Qed.

Lemma prefix_before_trans : forall a b l x,
  In a (prefix_before b l) -> In x (prefix_before a l) -> In x (prefix_before b l).
Proof.
  intros a b l. induction l as [| z rest IH]; intros x; cbn; [tauto |].
  destruct (Nat.eq_dec z b) as [_ | z_not_b]; [intros [] |].
  destruct (Nat.eq_dec z a) as [_ | z_not_a]; [intros _ [] |].
  intros [same | a_before] [x_same | x_before].
  - left. exact x_same.
  - exfalso. exact (z_not_a same).
  - left. exact x_same.
  - right. exact (IH x a_before x_before).
Qed.

Lemma at_or_before_in : forall x m order, at_or_before x m order -> In x order.
Proof.
  intros x m order [inside [same | before]].
  - subst x. exact inside.
  - exact (prefix_before_in m order x before).
Qed.

Lemma at_or_before_app : forall x m order more,
  at_or_before x m order -> at_or_before x m (order ++ more).
Proof.
  intros x m order more [inside before]. split.
  - apply in_or_app. left. exact inside.
  - rewrite (prefix_before_app m order more inside). exact before.
Qed.

Lemma at_or_before_trans : forall x m L l,
  at_or_before x m l -> at_or_before m L l -> at_or_before x L l.
Proof.
  intros x m L l [_ x_m] [L_in m_L]. split; [exact L_in |].
  destruct m_L as [same | m_before].
  - subst m. exact x_m.
  - right. destruct x_m as [same | x_before].
    + subst x. exact m_before.
    + exact (prefix_before_trans m L l x m_before x_before).
Qed.

Lemma first_status_found : forall order e x k,
  first_status order e = Some (x, k) ->
  In x order /\ status_at x e = Some k /\ first_status (prefix_before x order) e = None.
Proof.
  intros order e. induction order as [| z rest IH]; intros x k; cbn.
  - intros wrong. discriminate wrong.
  - destruct (status_at z e) as [k' |] eqn:status_z.
    + intros found. injection found as same same_k. subst x k'.
      split; [left; reflexivity |]. split; [exact status_z |].
      destruct (Nat.eq_dec z z) as [_ | wrong]; [reflexivity |].
      exfalso. apply wrong. reflexivity.
    + intros found. destruct (IH x k found) as [inside [status_x before]].
      split; [right; exact inside |]. split; [exact status_x |].
      destruct (Nat.eq_dec z x) as [_ | _]; [reflexivity |].
      cbn. rewrite status_z. exact before.
Qed.

Lemma first_status_at : forall order e y k,
  In y order -> first_status (prefix_before y order) e = None -> status_at y e = Some k ->
  first_status order e = Some (y, k).
Proof.
  intros order e y k. induction order as [| z rest IH]; intros inside; [destruct inside |].
  cbn. destruct (Nat.eq_dec z y) as [same | different].
  - subst z. intros _ status_y. rewrite status_y. reflexivity.
  - cbn. destruct (status_at z e) as [k' |] eqn:status_z.
    + intros wrong. discriminate wrong.
    + intros before status_y. destruct inside as [same | inside]; [contradiction |].
      exact (IH inside before status_y).
Qed.

Lemma first_status_app : forall order more e r,
  first_status order e = Some r -> first_status (order ++ more) e = Some r.
Proof.
  intros order more e r. induction order as [| z rest IH]; cbn.
  - intros wrong. discriminate wrong.
  - destruct (status_at z e); [tauto | exact IH].
Qed.

(* 6 — The window and the lemma of change 1.

   The gate refuses an envelope whose first earlier status lies inside the
   window: the prior of a target keeps a status whose position is below the
   target's and whose block number plus the lifespan is above the target's
   block number (v6/core.rs, prior), and the gate refuses an envelope with a
   prior status (AlreadyIncluded, Discarded; v6/gate.rs). The gate sees the
   first status whether its record is fixed (the store) or still
   speculative (the records ahead of the target), so the hypothesis below
   is implied by the code: the code refuses at least these envelopes. *)
Definition gate_respected (order : list nat) : Prop :=
  forall e y x k, In y order -> In e (ran y) ->
    first_status (prefix_before y order) e = Some (x, k) -> height x + lifespan <= height y.

(* A run within its window: the first earlier status of the envelope, if
   any, lies less than the lifespan below it. *)
Definition windowed (order : list nat) (e y : nat) : Prop :=
  forall x k, first_status (prefix_before y order) e = Some (x, k) ->
    height y < height x + lifespan.

(* Positions follow emission (v6/core.rs, emit gives each emitted block the
   next position; v6/linearizer.rs, epoch_order emits the epoch of each
   main-chain block with that block last; design F2, F3): the records at or
   before a main-chain block m are the blocks emitted up to m, without the
   anchor. *)
Definition positions_follow_emission (order : list nat) (m : nat) (rest : list nat) : Prop :=
  forall x, at_or_before x m order <-> (emitted (m :: rest) x /\ x <> anchor).

Lemma records_up_to_are_the_closure : forall order m rest x,
  chain_linked (m :: rest) -> positions_follow_emission order m rest ->
  (at_or_before x m order <-> (ancestor m x /\ x <> anchor)).
Proof.
  intros order m rest x linked follow.
  destruct (follow x) as [to_emitted from_emitted].
  destruct (prefix_is_closure rest m x linked) as [to_closure from_closure].
  split.
  - intros before. destruct (to_emitted before) as [emitted_x not_anchor].
    split; [exact (to_closure emitted_x) | exact not_anchor].
  - intros [path not_anchor]. apply from_emitted.
    split; [exact (from_closure path) | exact not_anchor].
Qed.

(* The lemma that the verdict requires: Included at a position at or below
   the LFB's exactly when the envelope ran in cl(LFB) within its window. *)
Theorem included_at_or_below_iff_ran_within_window : forall order m rest e,
  chain_linked (m :: rest) -> positions_follow_emission order m rest -> gate_respected order ->
  (exists x, first_status order e = Some (x, Included) /\ at_or_before x m order) <->
  (exists y, ancestor m y /\ y <> anchor /\ In e (ran y) /\ windowed order e y).
Proof.
  intros order m rest e linked follow gate. split.
  - intros [x [found before]].
    destruct (first_status_found order e x Included found) as [_ [status_x none_before]].
    assert (x <> anchor) as not_anchor.
    { intros same. subst x. rewrite anchor_has_no_status in status_x. discriminate status_x. }
    destruct (records_up_to_are_the_closure order m rest x linked follow) as [to_closure _].
    exists x. split; [exact (proj1 (to_closure before)) |].
    split; [exact not_anchor |]. split.
    + apply (included_iff_ran x e not_anchor). exact status_x.
    + intros x' k' found'. rewrite none_before in found'. discriminate found'.
  - intros [y [path [not_anchor [carried within]]]].
    destruct (records_up_to_are_the_closure order m rest y linked follow) as [_ from_closure].
    assert (at_or_before y m order) as before by (apply from_closure; split; assumption).
    pose proof (at_or_before_in y m order before) as inside.
    destruct (first_status (prefix_before y order) e) as [[x k] |] eqn:earlier.
    + exfalso. pose proof (gate e y x k inside carried earlier) as refused.
      pose proof (within x k earlier) as inside_window. lia.
    + exists y. split; [| exact before].
      apply (first_status_at order e y Included inside earlier).
      apply (included_iff_ran y e not_anchor). exact carried.
Qed.

(* 7 — The settle of protocol 6. *)
Definition status_finalized (order : list nat) (m e : nat) : Prop :=
  (exists x, first_status order e = Some (x, Included) /\ at_or_before x m order) \/
  In e (ran anchor).

Definition included_anywhere (order : list nat) (e : nat) : Prop :=
  exists x, first_status order e = Some (x, Included).

Definition status_settles (order : list nat) (m basis e decide_at : nat) (v : verdict) : Prop :=
  (status_finalized order m e /\ v = Finalized) \/
  (~ status_finalized order m e /\ included_anywhere order e /\ v = Pending) \/
  (~ status_finalized order m e /\ ~ included_anywhere order e /\
     decide_at < height basis /\ v = Expired) \/
  (~ status_finalized order m e /\ ~ included_anywhere order e /\
     height basis <= decide_at /\ v = Pending).

(* The linear order up to a main-chain block executed the deployment within
   its window. *)
Definition executed_within_window (order chain : list nat) (e : nat) : Prop :=
  exists y, emitted chain y /\ In e (ran y) /\ (y = anchor \/ windowed order e y).

Lemma executed_within_window_is_executed : forall order chain e,
  executed_within_window order chain e -> executed_under_linear_order chain e.
Proof.
  intros order chain e [y [emitted_y [carried _]]]. exists y. split; assumption.
Qed.

Theorem status_finalized_iff_executed : forall order m rest e,
  chain_linked (m :: rest) -> positions_follow_emission order m rest -> gate_respected order ->
  ancestor m anchor ->
  (status_finalized order m e <-> executed_within_window order (m :: rest) e).
Proof.
  intros order m rest e linked follow gate rooted.
  destruct (included_at_or_below_iff_ran_within_window order m rest e linked follow gate)
    as [to_ran from_ran].
  split.
  - intros [included | genesis].
    + destruct (to_ran included) as [y [path [_ [carried within]]]].
      exists y. split; [apply (prefix_is_closure rest m y linked); exact path |].
      split; [exact carried | right; exact within].
    + exists anchor. split; [apply (prefix_is_closure rest m anchor linked); exact rooted |].
      split; [exact genesis | left; reflexivity].
  - intros [y [emitted_y [carried within]]].
    destruct (Nat.eq_dec y anchor) as [same | not_anchor].
    + subst y. right. exact carried.
    + destruct within as [same | within]; [contradiction |].
      left. apply from_ran. exists y.
      split; [apply (prefix_is_closure rest m y linked); exact emitted_y |].
      split; [exact not_anchor | split; [exact carried | exact within]].
Qed.

Corollary status_never_expires_an_executed_deploy : forall order m rest basis e decide_at,
  chain_linked (m :: rest) -> positions_follow_emission order m rest -> gate_respected order ->
  ancestor m anchor ->
  executed_within_window order (m :: rest) e ->
  ~ status_settles order m basis e decide_at Expired.
Proof.
  intros order m rest basis e decide_at linked follow gate rooted executed settled.
  apply (status_finalized_iff_executed order m rest e linked follow gate rooted) in executed.
  destruct settled as [[_ wrong] | [[_ [_ wrong]] | [[missed _] | [missed _]]]].
  - discriminate wrong.
  - discriminate wrong.
  - exact (missed executed).
  - exact (missed executed).
Qed.

(* 8 — Stability (design B3, rebased on the main-chain monotonicity of the
   LFB, finalization_runner.rs:753-758). The store only appends: a later
   settle reads [order ++ more]. *)
Theorem status_finalized_is_stable : forall order more m L e,
  at_or_before m L (order ++ more) ->
  status_finalized order m e -> status_finalized (order ++ more) L e.
Proof.
  intros order more m L e m_L [[x [found before]] | genesis].
  - left. exists x. split; [exact (first_status_app order more e (x, Included) found) |].
    apply (at_or_before_trans x m L (order ++ more)); [| exact m_L].
    apply at_or_before_app. exact before.
  - right. exact genesis.
Qed.

(* A later LFB L holds the earlier LFB m in its closure, because the LFB
   moves along one main chain. *)
Corollary finalized_stays_finalized_on_a_later_lfb : forall order more m L rest' e,
  chain_linked (L :: rest') -> positions_follow_emission (order ++ more) L rest' ->
  ancestor L m -> m <> anchor ->
  status_finalized order m e -> status_finalized (order ++ more) L e.
Proof.
  intros order more m L rest' e linked follow later not_anchor finalized.
  apply (status_finalized_is_stable order more m L e); [| exact finalized].
  apply (records_up_to_are_the_closure (order ++ more) L rest' m linked follow).
  split; assumption.
Qed.

(* 9 — The residual: premise P-late, restated by the verdict (Q3) for the
   bases that the code uses. Once the basis is above decide_at, no carrier
   of the deployment outside the closure of the basis enters the closure of
   a later LFB. [is_later_lfb] holds for the LFBs that the node adopts after
   the settle. *)
Definition p_late_at (basis decide_at e : nat) (is_later_lfb : nat -> Prop) : Prop :=
  decide_at < height basis ->
  forall L x, is_later_lfb L -> In e (ran x) -> ~ ancestor basis x -> ~ ancestor L x.

(* The basis is the floor of the LFB, an ancestor of the LFB (design F7). *)
Theorem expired_safe_under_p_late : forall order m rest basis e decide_at is_later_lfb,
  chain_linked (m :: rest) -> positions_follow_emission order m rest -> gate_respected order ->
  ancestor m anchor -> ancestor m basis ->
  status_settles order m basis e decide_at Expired ->
  p_late_at basis decide_at e is_later_lfb ->
  forall L rest', is_later_lfb L -> chain_linked (L :: rest') ->
  ~ executed_within_window order (L :: rest') e.
Proof.
  intros order m rest basis e decide_at is_later_lfb linked follow gate rooted floor settled late
    L rest' later linked' [y [emitted_y [carried within]]].
  pose proof settled as settled_copy.
  destruct settled_copy as
    [[_ wrong] | [[_ [_ wrong]] | [[missed [_ [over _]]] | [_ [_ [_ wrong]]]]]].
  - discriminate wrong.
  - discriminate wrong.
  - apply (prefix_is_closure rest' L y linked') in emitted_y.
    destruct (ancestor_dec basis y) as [inside | outside].
    + apply (status_never_expires_an_executed_deploy order m rest basis e decide_at
               linked follow gate rooted); [| exact settled].
      exists y. split.
      * apply (prefix_is_closure rest m y linked). exact (ancestor_trans m basis y floor inside).
      * split; [exact carried | exact within].
    + exact (late over L y later carried outside emitted_y).
  - discriminate wrong.
Qed.

(* 10 — The boundary of the gap rule of a restored node, and the window in
   terms of valid_after.

   A node restored from a snapshot anchors its store at the restore block,
   so it holds no status for the blocks of the anchor's closure. A carrier
   lies above valid_after (Validate::future_transaction), and every block
   of the anchor's closure lies at or below the anchor. So when valid_after
   is at or above the anchor's height, no carrier lies in that closure, and
   the statuses decide the row. *)
Lemma restored_anchor_closure_holds_no_carrier : forall valid_after e x,
  (forall c, In e (ran c) -> valid_after < height c) ->
  height anchor <= valid_after ->
  ancestor anchor x -> ~ In e (ran x).
Proof.
  intros valid_after e x above at_or_above path carried.
  pose proof (steps_to_height parents parents_lower anchor x path) as below.
  pose proof (above x carried) as carrier_above. lia.
Qed.

(* A run at or below valid_after plus the lifespan is within its window:
   every block with a status for the envelope carries it, and so lies above
   valid_after. Validation bounds the floor of a carrier, not its height
   (Validate::transaction_expiration), so this is a sufficient condition,
   not the window itself. *)
Lemma windowed_within_validity : forall order e y valid_after,
  (forall x, status_at x e <> None -> valid_after < height x) ->
  height y <= valid_after + lifespan -> windowed order e y.
Proof.
  intros order e y valid_after above within x k found.
  destruct (first_status_found (prefix_before y order) e x k found) as [_ [status_x _]].
  assert (status_at x e <> None) as has_status.
  { rewrite status_x. discriminate. }
  pose proof (above x has_status) as x_above. lia.
Qed.

End SettledStateWalk.

(* Negative control 1 — the merge_base lineage. The shape of section (a) of
   the design: G (0) <- base (1) <- S (2) and B (3) <- M (4) <- T (5). M has
   the parents [S; B], and its main parent S is its merge_base on protocol 6.
   The deploy 0 ran in B. T is the basis, valid_after is 0 and the bound
   decide_at is 3, so T (height 4) is past it. *)
Definition d2_parents (b : nat) : list nat :=
  match b with
  | 1 => [0] | 2 => [1] | 3 => [1] | 4 => [2; 3] | 5 => [4] | _ => []
  end.

Definition d2_height (b : nat) : nat :=
  match b with
  | 0 => 0 | 1 => 1 | 2 => 2 | 3 => 2 | 4 => 3 | 5 => 4 | _ => 0
  end.

Definition d2_ran (b : nat) : list nat := match b with 3 => [0] | _ => [] end.

(* The merge_base lineage on protocol 6: the main parent only (design F1, F8). *)
Definition main_parent_step (b : nat) : list nat := firstn 1 (d2_parents b).

Lemma main_parent_walk_stays_on_the_main_chain : forall b x,
  reaches d2_height main_parent_step 0 b x -> In b [5; 4; 2; 1; 0] -> In x [5; 4; 2; 1; 0].
Proof.
  intros b x walk. induction walk as [b _ | b p x _ inside _ IH]; intros on_chain; [exact on_chain |].
  apply IH. cbn in on_chain.
  destruct on_chain as [same | [same | [same | [same | [same | []]]]]]; subst b; cbn in inside;
    first [contradiction | destruct inside as [same | []]; subst p; cbn; tauto].
Qed.

Theorem main_parent_walk_misses_secondary_carrier :
  executed_in_closure d2_parents d2_height d2_ran 0 5 0 /\
  settle_finalized d2_height d2_ran d2_parents 0 5 0 /\
  ~ settle_finalized d2_height d2_ran main_parent_step 0 5 0 /\
  settles d2_height d2_ran d2_parents 0 5 0 3 Finalized /\
  settles d2_height d2_ran main_parent_step 0 5 0 3 Expired.
Proof.
  assert (settle_finalized d2_height d2_ran d2_parents 0 5 0) as closure_answers.
  { exists 3. split; [| cbn; left; reflexivity].
    apply (reaches_next d2_height d2_parents 0 5 4 3); [cbn; lia | cbn; left; reflexivity |].
    apply (reaches_next d2_height d2_parents 0 4 3 3); [cbn; lia | cbn; right; left; reflexivity |].
    apply reaches_here. cbn. lia. }
  assert (~ settle_finalized d2_height d2_ran main_parent_step 0 5 0) as lineage_misses.
  { intros [x [walk carried]].
    pose proof (main_parent_walk_stays_on_the_main_chain 5 x walk ltac:(cbn; tauto)) as on_chain.
    cbn in on_chain.
    destruct on_chain as [same | [same | [same | [same | [same | []]]]]]; subst x;
      cbn in carried; exact carried. }
  split.
  { exists 3. split; [| split; [cbn; lia | cbn; left; reflexivity]].
    apply (steps_next d2_parents 5 4 3); [cbn; left; reflexivity |].
    apply (steps_next d2_parents 4 3 3); [cbn; right; left; reflexivity |].
    apply steps_here. }
  split; [exact closure_answers |].
  split; [exact lineage_misses |].
  split; [left; split; [exact closure_answers | reflexivity] |].
  right. left. split; [exact lineage_misses | split; [cbn; lia | reflexivity]].
Qed.

(* Negative control 2 — a late side chain. G (0) <- c1 (1) <- c2 (2) <- c3 (3)
   is the main chain. The side carrier Y (4, height 1) has the parent G, and
   the side block Z (5, height 3) has the parent Y. The later basis W (6,
   height 4) has the parents [c3; Z]. The deploy 0 ran in Y. With h = 1 and
   decide_at = 2, the basis c3 (height 3) writes Expired, and W executes the
   deploy. *)
Definition late_parents (b : nat) : list nat :=
  match b with
  | 1 => [0] | 2 => [1] | 3 => [2] | 4 => [0] | 5 => [4] | 6 => [3; 5] | _ => []
  end.

Definition late_height (b : nat) : nat :=
  match b with
  | 0 => 0 | 1 => 1 | 2 => 2 | 3 => 3 | 4 => 1 | 5 => 3 | 6 => 4 | _ => 0
  end.

Definition late_ran (b : nat) : list nat := match b with 4 => [0] | _ => [] end.

Lemma late_closure_of_c3 : forall b x,
  steps_to late_parents b x -> In b [3; 2; 1; 0] -> In x [3; 2; 1; 0].
Proof.
  intros b x path. induction path as [b | b p x inside _ IH]; intros on_chain; [exact on_chain |].
  apply IH. cbn in on_chain.
  destruct on_chain as [same | [same | [same | [same | []]]]]; subst b; cbn in inside;
    first [contradiction | destruct inside as [same | []]; subst p; cbn; tauto].
Qed.

(* Superseded by the arbitration verdict of 2026-11-30 (D2): this control
   refutes the walk rule with the old premise [p_late], which the verdict
   replaced. The control of the status rule, with the restated premise, is
   [expired_unsafe_without_p_late] below. Lane K3's text was:

   Theorem expired_unsafe_without_p_late :
     settles late_height late_ran late_parents 0 3 0 2 Expired /\
     ancestor late_parents 6 3 /\
     executed_in_closure late_parents late_height late_ran 0 6 0 /\
     ~ p_late late_parents late_height 1.
   Proof.
     assert (~ ancestor late_parents 3 4) as side_outside.
     { intros path. pose proof (late_closure_of_c3 3 4 path ltac:(cbn; tauto)) as on_chain.
       cbn in on_chain. lia. }
     assert (ancestor late_parents 6 3) as later.
     { apply (steps_next late_parents 6 3 3); [cbn; left; reflexivity | apply steps_here]. }
     assert (ancestor late_parents 6 4) as side_inside.
     { apply (steps_next late_parents 6 5 4); [cbn; right; left; reflexivity |].
       apply (steps_next late_parents 5 4 4); [cbn; left; reflexivity | apply steps_here]. }
     split.
     { right. left. split; [| split; [cbn; lia | reflexivity]].
       intros [x [walk carried]].
       apply (pruned_walk_exact late_height late_parents 0 3 x) in walk.
       - destruct walk as [path _].
         pose proof (late_closure_of_c3 3 x path ltac:(cbn; tauto)) as on_chain.
         cbn in on_chain.
         destruct on_chain as [same | [same | [same | [same | []]]]]; subst x;
           cbn in carried; exact carried.
       - intros b p inside.
         destruct b as [| [| [| [| [| [| [| b]]]]]]]; cbn in inside;
           repeat (destruct inside as [same | inside]; [subst p; cbn; lia |]); contradiction. }
     split; [exact later |].
     split.
     { exists 4. split; [exact side_inside | split; [cbn; lia | cbn; left; reflexivity]]. }
     intros late. apply (late 3 6 4 later); [cbn; lia | exact side_outside | exact side_inside].
   Qed.
*)

Lemma late_parents_lower : forall b p, In p (late_parents b) -> late_height p < late_height b.
Proof.
  intros b p inside.
  destruct b as [| [| [| [| [| [| [| b]]]]]]]; cbn in inside;
    repeat (destruct inside as [same | inside]; [subst p; cbn; lia |]); contradiction.
Qed.

(* Negative control 2 — a late side chain under the status rule, on the
   shape above. The anchor is G (0). At the LFB c3 (3), whose floor is c3,
   the records are those of c1, c2 and c3. None of them gives the envelope 0
   a status, and the basis c3 (height 3) is past decide_at = 2, so the
   status rule writes Expired. The later LFB W (6) holds the side carrier Y
   (4) in its closure, and Y ran the deploy. So P-late fails at the basis
   c3, and without it the status rule names an executed deploy Expired. *)
Definition late_status (x e : nat) : option status_kind :=
  match x, e with 4, 0 => Some Included | _, _ => None end.

Theorem expired_unsafe_without_p_late :
  status_settles late_height late_ran 0 late_status [1; 2; 3] 3 3 0 2 Expired /\
  chain_linked late_parents [6; 3; 2; 1; 0] /\
  executed_within_window late_parents late_height late_ran 0 late_status 1 [1; 2; 3]
    [6; 3; 2; 1; 0] 0 /\
  ~ p_late_at late_parents late_height late_ran 3 2 0 (fun L => L = 6).
Proof.
  assert (~ ancestor late_parents 3 4) as side_outside.
  { intros path. pose proof (late_closure_of_c3 3 4 path ltac:(cbn; tauto)) as on_chain.
    cbn in on_chain. lia. }
  assert (ancestor late_parents 6 4) as side_inside.
  { apply (steps_next late_parents 6 5 4); [cbn; right; left; reflexivity |].
    apply (steps_next late_parents 5 4 4); [cbn; left; reflexivity | apply steps_here]. }
  assert (chain_linked late_parents [6; 3; 2; 1; 0]) as linked by (cbn; tauto).
  split.
  { right. right. left. split; [| split; [| split; [cbn; lia | reflexivity]]].
    - intros [[x [found _]] | genesis]; [cbn in found; discriminate found | cbn in genesis; exact genesis].
    - intros [x found]. cbn in found. discriminate found. }
  split; [exact linked |].
  split.
  { exists 4. split.
    - apply (prefix_is_closure late_parents late_height late_parents_lower late_ran [3; 2; 1; 0] 6 4 linked).
      exact side_inside.
    - split; [cbn; left; reflexivity |].
      right. intros x k found. cbn in found. discriminate found. }
  intros late. apply (late ltac:(cbn; lia) 6 4 eq_refl ltac:(cbn; left; reflexivity) side_outside).
  exact side_inside.
Qed.

(* Negative control 3 — a run outside the window. The anchor is G (0), the
   main chain is G (0) <- d (1) <- c (2), and the LFB is c. The record of d
   is a void (d) record, which discards the envelope 0. The carrier c lies
   one lifespan above d (lifespan 1) and runs the envelope: the gate admits
   the run, because the first status lies a full lifespan below c. The
   first status stays Discarded, so the status rule does not write
   Finalized, although c ran the deploy in cl(LFB). So the lemma needs the
   window. *)
Definition window_parents (b : nat) : list nat :=
  match b with 1 => [0] | 2 => [1] | _ => [] end.

Definition window_height (b : nat) : nat :=
  match b with 1 => 1 | 2 => 2 | _ => 0 end.

Definition window_ran (b : nat) : list nat := match b with 2 => [0] | _ => [] end.

Definition window_status (x e : nat) : option status_kind :=
  match x, e with 1, 0 => Some Discarded | 2, 0 => Some Included | _, _ => None end.

Lemma window_parents_lower : forall b p, In p (window_parents b) -> window_height p < window_height b.
Proof.
  intros b p inside.
  destruct b as [| [| [| b]]]; cbn in inside;
    repeat (destruct inside as [same | inside]; [subst p; cbn; lia |]); contradiction.
Qed.

Lemma window_closure : forall b x,
  steps_to window_parents b x -> In b [2; 1; 0] -> In x [2; 1; 0].
Proof.
  intros b x path. induction path as [b | b p x inside _ IH]; intros on_chain; [exact on_chain |].
  apply IH. cbn in on_chain.
  destruct on_chain as [same | [same | [same | []]]]; subst b; cbn in inside;
    first [contradiction | destruct inside as [same | []]; subst p; cbn; tauto].
Qed.

Theorem status_misses_a_run_outside_the_window :
  chain_linked window_parents [2; 1; 0] /\
  positions_follow_emission window_parents 0 [1; 2] 2 [1; 0] /\
  gate_respected window_height window_ran window_status 1 [1; 2] /\
  ancestor window_parents 2 2 /\ 2 <> 0 /\ In 0 (window_ran 2) /\
  ~ status_finalized window_ran 0 window_status [1; 2] 2 0 /\
  ~ windowed window_height window_status 1 [1; 2] 0 2.
Proof.
  assert (chain_linked window_parents [2; 1; 0]) as linked by (cbn; tauto).
  split; [exact linked |].
  split.
  { intros x. split.
    - intros [_ [same | before]].
      + subst x. split; [| discriminate].
        apply (prefix_is_closure window_parents window_height window_parents_lower window_ran [1; 0] 2 2 linked).
        apply steps_here.
      + cbn in before. destruct before as [same | []]. subst x. split; [| discriminate].
        apply (prefix_is_closure window_parents window_height window_parents_lower window_ran [1; 0] 2 1 linked).
        apply (steps_next window_parents 2 1 1); [cbn; left; reflexivity | apply steps_here].
    - intros [emitted_x not_anchor].
      apply (prefix_is_closure window_parents window_height window_parents_lower window_ran [1; 0] 2 x linked)
        in emitted_x.
      pose proof (window_closure 2 x emitted_x ltac:(cbn; tauto)) as on_chain.
      split; [cbn; right; left; reflexivity |].
      destruct on_chain as [same | [same | [same | []]]]; subst x.
      + left. reflexivity.
      + right. cbn. left. reflexivity.
      + contradiction. }
  split.
  { intros e y x k inside carried found.
    destruct inside as [same | [same | []]]; subst y; cbn in carried; [contradiction |].
    destruct carried as [same | []]. subst e.
    cbn in found. injection found as same _. subst x. cbn. lia. }
  split; [apply steps_here |].
  split; [discriminate |].
  split; [cbn; left; reflexivity |].
  split.
  { intros [[x [found _]] | genesis]; [| cbn in genesis; exact genesis].
    cbn in found. injection found as _ wrong. discriminate wrong. }
  intros within. pose proof (within 1 Discarded eq_refl) as inside_window. cbn in inside_window. lia.
Qed.
