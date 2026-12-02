(** * NativeCloseOrder: the close order of the REV natives

    Models 6.4 and 6.5 of the recording-format design of the ca-canary merge
    of 2026-11-25 (DR-139; model 6.5 added on 2026-11-28). It is the Rocq
    part of the close-order model; the TLA+ part is
    formal/tlaplus/cost_accounted_rho/NativeCloseOrder.tla.

    Design O2 (recording-format design, revision 2, section 7, with C1-C3 and
    the refinements of the coordinator check; third review, R3-1 and R3-7).
    In the close, both roles drive each REV native through one sequential
    driver, as a list of single-channel steps. A step is one critical section
    on one channel: a wallet step under [RevStacks::lock] (rev_stack/ops.rs
    [lock] and its callers [deposit], [balance], [combine] and
    [spend_keeping]), a funders step under the stripe of the ledger channel
    (rev_stack/funders.rs [write], [credit], [share], [refuse]), or a hook
    step under the stripe of the rev hook channel (rev_stack/hooks.rs). The
    call context [CloseCall] holds the call's random state and its step
    counter, and a handle to [CloseOrder] (play) or to [CloseTurns]
    (replay).

    - Play: a wait takes no time. Inside its stripe, the step takes the next
      index from the call context and appends its id (task, index) to the
      list of its channel in [CloseOrder].
    - Replay: before the step, the driver waits for its turn. The step runs
      only when the cursor of its channel names its id, and it advances the
      cursor.
    - The channel of a step is known before the wait. Its amount may come
      from an earlier step of the same call (R3-1): refuse and returnGrant
      read [funders::share], then transfer that share; slash reads the
      balance, then transfers what is held.

    The model is generic in the channels [Chan], the channel states [V] and
    the step results [R]. The program [prog t hist] gives the next step of
    call [t] after the results [hist] of its earlier steps: the channel of
    the step and its effect on the state of that channel, or [None] when the
    call has ended. So a step may depend on the results of earlier steps
    (data-dependent amounts), and a call stops at its first refusal when its
    program says so.

    Charges (T8, F9). The charge of a call is F9's dry run of the whole call
    on closePre, [f9 pre t]. The dry run runs under its marker: it reads
    closePre only and takes no turn, so it appends no id. The charge is
    applied inside the step that makes the call's first accepted write, and
    only then: a call that writes nothing pays nothing. Cost accounting
    meters COMMs and stored bytes only; [f9] stands for the stored bytes of
    the dry run, and the model adds no other charge.

    Rule A (model 6.5; the case 2 arbitration record of 2026-11-28, C2-1).
    In the close, a metered call whose meter is on first runs its dry run
    alone on closePre, and the dry run takes no turn. [dry_ok pre t] is its
    verdict. A call whose dry run refuses is refused at once with the reply
    of the dry run: it takes no step, writes nothing and pays nothing. A
    program obeys Rule A when such a call has no step ([rule_a_holds]);
    [rule_a_prog] turns any program into one that obeys Rule A
    ([rule_a_prog_holds]). A call whose meter is off has [dry_ok] true and
    keeps live acceptance (A3 is not adopted). A charge that the owner
    refuses (R8) is a step that takes its turn, leaves its channel
    unchanged, has a result that is not an accepted write, and ends the
    call; under option alpha (C2-2) this verdict depends only on the call
    and closePre, so [prog] can compute it.

    The module proves, with no axiom:
    - [close_replay_follows_recorded_order]: a replay that follows the lists
      of a play repeats that play. The results of each call are a prefix of
      its results in play; each channel holds the state after the steps that
      its cursor passed; when every list is consumed, the channel states,
      the results and the charges equal those of play.
    - [close_turn_waits_acyclic]: with the lists of a play, a replay in which
      a list is not consumed has a call whose next step has its turn. The
      unexecuted step that came first in play has its turn, so the waits of
      an honest record form no cycle.
    - [close_charge_is_order_free]: the F9 result of lane K's
      NativeCellStorage, restated for the step model. In every reachable
      state of play, and of replay with any lists, the charge of each call is
      F9's dry run on closePre if the call has written, and nothing
      otherwise. So two executions in which the same calls wrote give each
      call the same charge and each owner the same draw, in any order of
      their steps.
    - [honest_close_replay_accepts]: on the record of a completed play, every
      verdict of the close's replay is Accepted: no stall, no list left
      unconsumed, no mismatch of states, results or charges.
    - [forged_cycle_stalls]: the cyclic forged order of C1 (A steps on X then
      Y, B on Y then X; X: [b2, a1], Y: [a2, b1]) leaves both calls parked
      from the start. The progress word declares the stall, and the only
      verdict is Differs.
    - [pre_refusal_takes_no_turn] (PreAcceptance, model 6.5): under Rule A,
      a call whose dry run on closePre refuses takes no step and pays
      nothing in play and in replay; no list of play holds an id of it, and
      no cursor of replay passes an id of it.
    - [metered_write_is_paid] (MeteredWriteIsPaid, model 6.5): under Rule
      A, every call that wrote, in play or in replay, passed its dry run on
      closePre and pays its F9 charge.

    Negative controls:
    - [nc_close_order_dropped_differs] (Q7: wallet b holds cells 1 and 1; the
      close moves 1 and 2 from b to a): two complete executions of the same
      close end with different cells on b and a different refusal. A record
      without the order cannot tell replay which of them play took.
    - [nc_source_only_order_misorders_deposit] (BothWays: a holds 1 and b
      holds 2; the close moves 1 from a to b and 1 from b to a; design O1,
      which orders only the spends on their source wallets): two complete
      executions with the same lists of source-wallet spends end with b
      holding [2] and b holding [1; 1].
    - [nc_cyclic_order_hangs_without_progress] (C1): without the progress
      word, the cyclic forged order reaches no verdict: no step ever has its
      turn and both calls stay live.

    Code facts (live tree, 2026-11-26): rev_stack/ops.rs [lock] (:174-179)
    and its callers (:84, :91, :97, :123); rev_stack/funders.rs [write]
    (:67-107) and [credit] (:123-139); rev_stack/native.rs [handle_metered]
    (:379-421: the dry run in [charge_move] :394-407, the live run
    :412-420); rev_stack/store_meter.rs [charge_move] (:303-326);
    system_processes.rs [rev_wallet] (:1862), [rev_bond] (:1937) and
    [rev_bond_admin] (:2013); reduce.rs [eval_cost_stack] (:3011-3025) and
    [pay_stacks_from] (:3027); PoSV6.rhox [collectDue] (:310-316) and the
    parallel releases (:322-335); casper v6 executor.rs [close_failed]
    (:1952-1961) and the close step (:2063-2090).
    For model 6.5 (live tree, 2026-11-28): rev_stack/store_meter.rs
    [move_charge] (:348-370: Free when the meter is off or the dry run
    refuses) and [refused_reply] (:378); native.rs [metered_move]
    (:449-454) and [handle_close] (:462); close_steps.rs [charged_spend]
    (:200-232; a refused charge ends the call with [refused_reply], :78).

    Fix F-1 (the ca-canary merge of 2026-11-30, DR-139; the close-failure
    check of lane DOC) adds the close step of the record's replay with the
    close's cost (the last section). The runtime writes the measure of the
    close before the errors of the close are checked, so a failed close
    leaves its partial measure in the gate's cell, while a record that
    claims a failed close carries kappa = 0. The module proves, with no
    axiom:
    - [honest_close_record_replays]: under the corrected rule (FX-20 D1:
      an accepted failed close replays with kappa = 0), the record of a
      play replays: a failed close as the void block, whatever measure
      the cell holds, and a close that ran with play's measure.
    - [void_cost_zero_keeps_the_measured_check]: on a record that claims
      no failed close, the corrected rule gives the verdict of the rule
      before it.
    - [void_cost_zero_rejects_a_void_record_with_cost]: a record that
      claims a failed close and carries a kappa above 0 does not replay.
    Negative control: [nc_measured_failed_close_cost_rejects_honest] (the
    merged tree before fix F-1): with the measure of the failed close in
    the cell, the record of a play whose close failed does not replay
    when the measure is above 0.
    Code facts for fix F-1 (live tree, 2026-11-30, after the deletion
    window of lane DEL): casper rholang/runtime.rs [eval_system_deploy]
    (:1003; the errors are checked at :1024-1029) and
    [evaluate_system_source] (:1320; the cell is written at :1396-1398,
    after the evaluation returns at :1389); casper v6 block_record.rs
    [with_failed_close] (:286-291) and [from_proto] (:440; the void rule
    :470-484); casper v6 executor.rs play (:1908 [with_failed_close],
    :1935 [with_close_phlo]), [close_failed] (:2097-2106), the close step
    of [replay_record] (:2252-2274; the check of the close's cost
    :2272-2274) and the close step of [report_record_close] (:2409-2438;
    the check :2436-2438).
*)

From Stdlib Require Import Arith.PeanoNat Bool.Bool Lists.List Lia.
Import ListNotations.

(** ** List facts *)

Lemma len_snoc : forall (A : Type) (l : list A) (x : A), length (l ++ [x]) = S (length l).
Proof.
  intros A l x. induction l as [| y l IH]; cbn; [reflexivity | rewrite IH; reflexivity].
Qed.

Lemma nth_error_snoc_old : forall (A : Type) (l : list A) (x : A) k,
  k < length l -> nth_error (l ++ [x]) k = nth_error l k.
Proof. intros A l x k Hk. apply nth_error_app1. exact Hk. Qed.

Lemma nth_error_snoc_new : forall (A : Type) (l : list A) (x : A),
  nth_error (l ++ [x]) (length l) = Some x.
Proof. intros A l x. rewrite nth_error_app2 by lia. rewrite Nat.sub_diag. reflexivity. Qed.

Lemma nth_error_snoc_inv : forall (A : Type) (l : list A) (x y : A) k,
  nth_error (l ++ [x]) k = Some y ->
  (k < length l /\ nth_error l k = Some y) \/ (k = length l /\ y = x).
Proof.
  intros A l x y k H. destruct (Nat.lt_ge_cases k (length l)) as [Hlt | Hge].
  - left. split; [exact Hlt |]. rewrite nth_error_app1 in H by exact Hlt. exact H.
  - right. rewrite nth_error_app2 in H by exact Hge.
    destruct (k - length l) as [| m] eqn:Hm.
    + cbn in H. split; [lia | congruence].
    + destruct m as [| m]; cbn in H; discriminate H.
Qed.

Lemma nth_error_some_lt : forall (A : Type) (l : list A) k (y : A),
  nth_error l k = Some y -> k < length l.
Proof. intros A l k y H. apply nth_error_Some. rewrite H. discriminate. Qed.

Lemma lt_nth_error_some : forall (A : Type) (l : list A) k,
  k < length l -> exists y, nth_error l k = Some y.
Proof.
  intros A l k Hk. destruct (nth_error l k) as [y |] eqn:H.
  - exists y. reflexivity.
  - apply nth_error_None in H. lia.
Qed.

Lemma firstn_snoc_prefix : forall (A : Type) (l : list A) (x : A) i,
  i <= length l -> firstn i (l ++ [x]) = firstn i l.
Proof.
  intros A l x i Hi. rewrite firstn_app.
  replace (i - length l) with 0 by lia. cbn. apply app_nil_r.
Qed.

Lemma firstn_snoc_len : forall (A : Type) (l : list A) (x : A),
  firstn (length l) (l ++ [x]) = l.
Proof. intros A l x. rewrite firstn_snoc_prefix by lia. apply firstn_all. Qed.

Lemma firstn_S_nth : forall (A : Type) (l : list A) i (x : A),
  nth_error l i = Some x -> firstn (S i) l = firstn i l ++ [x].
Proof.
  intros A l. induction l as [| y l IH]; intros i x H.
  - destruct i; cbn in H; discriminate H.
  - destruct i as [| i].
    + cbn in H |- *. congruence.
    + cbn in H. change (firstn (S (S i)) (y :: l)) with (y :: firstn (S i) l).
      rewrite (IH i x H). reflexivity.
Qed.

Section CloseOrder.

(** ** The generic step model *)

Variables Chan V R : Type.
Variable chan_eq_dec : forall x y : Chan, {x = y} + {x <> y}.
Variable prog : nat -> list R -> option (Chan * (V -> V * R)).
Variable pre : Chan -> V.
Variable accepted_write : R -> bool.
Variable f9 : (Chan -> V) -> nat -> nat.
Variable owner : nat -> nat.
Variable tasks : list nat.

Definition upd {A : Type} (s : Chan -> A) (c : Chan) (a : A) : Chan -> A :=
  fun x => if chan_eq_dec x c then a else s x.

Definition updt {A : Type} (s : nat -> A) (t : nat) (a : A) : nat -> A :=
  fun x => if Nat.eqb x t then a else s x.

Lemma upd_same : forall (A : Type) (s : Chan -> A) c a, upd s c a c = a.
Proof.
  intros A s c a. unfold upd. destruct (chan_eq_dec c c) as [_ | Hne].
  - reflexivity.
  - exfalso. apply Hne. reflexivity.
Qed.

Lemma upd_other : forall (A : Type) (s : Chan -> A) c a x, x <> c -> upd s c a x = s x.
Proof.
  intros A s c a x Hne. unfold upd. destruct (chan_eq_dec x c) as [Heq | _].
  - exfalso. apply Hne. exact Heq.
  - reflexivity.
Qed.

Lemma updt_same : forall (A : Type) (s : nat -> A) t a, updt s t a t = a.
Proof. intros A s t a. unfold updt. rewrite Nat.eqb_refl. reflexivity. Qed.

Lemma updt_other : forall (A : Type) (s : nat -> A) t a x, x <> t -> updt s t a x = s x.
Proof.
  intros A s t a x Hne. unfold updt. destruct (Nat.eqb_spec x t) as [Heq | _].
  - exfalso. apply Hne. exact Heq.
  - reflexivity.
Qed.

(** An event of play: the step [ev_index] of call [ev_task], the state of
    its channel before and after it, its result, and its time (the number of
    steps of play before it). *)
Record event : Type := mk_event {
  ev_task : nat;
  ev_index : nat;
  ev_before : V;
  ev_after : V;
  ev_result : R;
  ev_time : nat
}.

(** The step id (task, index); the record stores ids only. *)
Definition step_id (e : event) : nat * nat := (ev_task e, ev_index e).

(** [CloseOrder]: the list of ids of each channel. *)
Definition lists (E : Chan -> list event) (c : Chan) : list (nat * nat) := map step_id (E c).

Definition wrote (hist : list R) : bool := existsb accepted_write hist.

(** T8 and F9: the step that makes the call's first accepted write applies
    the call's dry-run charge on closePre. *)
Definition charge_after (ch : nat -> option nat) (t : nat) (r : R) : nat -> option nat :=
  updt ch t (match ch t with
             | Some x => Some x
             | None => if accepted_write r then Some (f9 pre t) else None
             end).

Definition charge_exact (h : nat -> list R) (ch : nat -> option nat) : Prop :=
  forall t, ch t = if wrote (h t) then Some (f9 pre t) else None.

Lemma charge_exact_start : charge_exact (fun _ => []) (fun _ => None).
Proof. intros t. reflexivity. Qed.

Lemma charge_exact_step : forall h ch t r,
  charge_exact h ch ->
  charge_exact (updt h t (h t ++ [r])) (charge_after ch t r).
Proof.
  intros h ch t r Hc u. unfold charge_after.
  destruct (Nat.eq_dec u t) as [-> | Hne].
  - rewrite (updt_same (option nat)), (updt_same (list R)).
    assert (Hw : wrote (h t ++ [r]) = wrote (h t) || accepted_write r).
    { unfold wrote. rewrite existsb_app. cbn [existsb]. rewrite orb_false_r. reflexivity. }
    rewrite Hw. pose proof (Hc t) as Ht. revert Ht.
    destruct (ch t) as [x |]; destruct (wrote (h t)); destruct (accepted_write r);
      cbn [orb]; intros Ht; try discriminate Ht; try exact Ht; reflexivity.
  - rewrite (updt_other (option nat)) by exact Hne.
    rewrite (updt_other (list R)) by exact Hne.
    apply Hc.
Qed.

(** Play: any interleaving of the calls' steps. A step appends its event to
    the list of its channel; a wait takes no time. *)
Inductive play : (Chan -> V) -> (nat -> list R) -> (nat -> option nat) ->
                 (Chan -> list event) -> nat -> Prop :=
| play_start : play pre (fun _ => []) (fun _ => None) (fun _ => []) 0
| play_step : forall s h ch E n t c f v r,
    play s h ch E n ->
    prog t (h t) = Some (c, f) ->
    f (s c) = (v, r) ->
    play (upd s c v) (updt h t (h t ++ [r])) (charge_after ch t r)
         (upd E c (E c ++ [mk_event t (length (h t)) (s c) v r n])) (S n).

(** Replay with the lists [L] ([CloseTurns]): a step runs only when the
    cursor of its channel names its id, and it advances the cursor. *)
Inductive replay (L : Chan -> list (nat * nat)) :
  (Chan -> V) -> (nat -> list R) -> (nat -> option nat) -> (Chan -> nat) -> Prop :=
| replay_start : replay L pre (fun _ => []) (fun _ => None) (fun _ => 0)
| replay_step : forall s h ch cur t c f v r,
    replay L s h ch cur ->
    prog t (h t) = Some (c, f) ->
    nth_error (L c) (cur c) = Some (t, length (h t)) ->
    f (s c) = (v, r) ->
    replay L (upd s c v) (updt h t (h t ++ [r])) (charge_after ch t r)
           (upd cur c (S (cur c))).

(** The state of channel [c] after the first [k] events of its list. *)
Definition state_at (c : Chan) (es : list event) (k : nat) : V :=
  match k with
  | 0 => pre c
  | S k' => match nth_error es k' with
            | Some e => ev_after e
            | None => pre c
            end
  end.

(** The event [e] on channel [c] is the step of its call that the call's
    program gives after the results before it. *)
Definition generated (h : nat -> list R) (c : Chan) (e : event) : Prop :=
  nth_error (h (ev_task e)) (ev_index e) = Some (ev_result e) /\
  exists f, prog (ev_task e) (firstn (ev_index e) (h (ev_task e))) = Some (c, f) /\
            f (ev_before e) = (ev_after e, ev_result e).

(** ** Facts of play *)

Record play_facts (s : Chan -> V) (h : nat -> list R) (ch : nat -> option nat)
       (E : Chan -> list event) (n : nat) : Prop := {
  pf_before : forall c k e, nth_error (E c) k = Some e -> ev_before e = state_at c (E c) k;
  pf_state : forall c, s c = state_at c (E c) (length (E c));
  pf_gen : forall c k e, nth_error (E c) k = Some e -> generated h c e;
  pf_cover : forall t i, i < length (h t) ->
    exists c k e, nth_error (E c) k = Some e /\ ev_task e = t /\ ev_index e = i;
  pf_chan_time : forall c k1 k2 e1 e2, k1 < k2 ->
    nth_error (E c) k1 = Some e1 -> nth_error (E c) k2 = Some e2 ->
    ev_time e1 < ev_time e2;
  pf_time_bound : forall c k e, nth_error (E c) k = Some e -> ev_time e < n;
  pf_task_time : forall c1 k1 e1 c2 k2 e2,
    nth_error (E c1) k1 = Some e1 -> nth_error (E c2) k2 = Some e2 ->
    ev_task e1 = ev_task e2 -> ev_index e1 < ev_index e2 -> ev_time e1 < ev_time e2;
  pf_unique : forall c1 k1 e1 c2 k2 e2,
    nth_error (E c1) k1 = Some e1 -> nth_error (E c2) k2 = Some e2 ->
    ev_task e1 = ev_task e2 -> ev_index e1 = ev_index e2 -> c1 = c2 /\ k1 = k2;
  pf_charge : charge_exact h ch
}.

Lemma play_facts_start : play_facts pre (fun _ => []) (fun _ => None) (fun _ => []) 0.
Proof.
  constructor.
  - intros c k e H. destruct k; cbn in H; discriminate H.
  - intros c. reflexivity.
  - intros c k e H. destruct k; cbn in H; discriminate H.
  - intros t i Hi. cbn in Hi. lia.
  - intros c k1 k2 e1 e2 _ H. destruct k1; cbn in H; discriminate H.
  - intros c k e H. destruct k; cbn in H; discriminate H.
  - intros c1 k1 e1 c2 k2 e2 H. destruct k1; cbn in H; discriminate H.
  - intros c1 k1 e1 c2 k2 e2 H. destruct k1; cbn in H; discriminate H.
  - exact charge_exact_start.
Qed.

Lemma E_step_inv : forall (E : Chan -> list event) c en x k e,
  nth_error (upd E c (E c ++ [en]) x) k = Some e ->
  nth_error (E x) k = Some e \/ (x = c /\ k = length (E c) /\ e = en).
Proof.
  intros E c en x k e H. destruct (chan_eq_dec x c) as [-> | Hne].
  - rewrite upd_same in H. apply nth_error_snoc_inv in H as [[_ H] | [Hk He]].
    + left. exact H.
    + right. split; [reflexivity | split; assumption].
  - rewrite upd_other in H by exact Hne. left. exact H.
Qed.

Lemma E_step_old : forall (E : Chan -> list event) c en x k e,
  nth_error (E x) k = Some e -> nth_error (upd E c (E c ++ [en]) x) k = Some e.
Proof.
  intros E c en x k e H. destruct (chan_eq_dec x c) as [-> | Hne].
  - rewrite upd_same. rewrite nth_error_snoc_old; [exact H |].
    eapply nth_error_some_lt. exact H.
  - rewrite upd_other by exact Hne. exact H.
Qed.

Lemma E_step_new : forall (E : Chan -> list event) c en,
  nth_error (upd E c (E c ++ [en]) c) (length (E c)) = Some en.
Proof. intros E c en. rewrite upd_same. apply nth_error_snoc_new. Qed.

Lemma state_at_step : forall (E : Chan -> list event) c en x k,
  k <= length (E x) -> state_at x (upd E c (E c ++ [en]) x) k = state_at x (E x) k.
Proof.
  intros E c en x k Hk. destruct (chan_eq_dec x c) as [-> | Hne].
  - rewrite upd_same. destruct k as [| k]; cbn [state_at]; [reflexivity |].
    rewrite nth_error_snoc_old by lia. reflexivity.
  - rewrite upd_other by exact Hne. reflexivity.
Qed.

Lemma h_step_old : forall (h : nat -> list R) t r u i,
  i < length (h u) ->
  nth_error (updt h t (h t ++ [r]) u) i = nth_error (h u) i /\
  firstn i (updt h t (h t ++ [r]) u) = firstn i (h u).
Proof.
  intros h t r u i Hi. destruct (Nat.eq_dec u t) as [-> | Hne].
  - rewrite updt_same. split.
    + apply nth_error_snoc_old. exact Hi.
    + apply firstn_snoc_prefix. lia.
  - rewrite updt_other by exact Hne. split; reflexivity.
Qed.

Lemma h_step_len : forall (h : nat -> list R) t r u,
  length (h u) <= length (updt h t (h t ++ [r]) u).
Proof.
  intros h t r u. destruct (Nat.eq_dec u t) as [-> | Hne].
  - rewrite updt_same, len_snoc. lia.
  - rewrite updt_other by exact Hne. lia.
Qed.

Lemma play_facts_step : forall s h ch E n t c f v r,
  play_facts s h ch E n ->
  prog t (h t) = Some (c, f) ->
  f (s c) = (v, r) ->
  play_facts (upd s c v) (updt h t (h t ++ [r])) (charge_after ch t r)
             (upd E c (E c ++ [mk_event t (length (h t)) (s c) v r n])) (S n).
Proof.
  intros s h ch E n t c f v r IH Hp Hf.
  destruct IH as [Hbefore Hstate Hgen Hcover Hctime Htbound Httime Huniq Hcharge].
  remember (mk_event t (length (h t)) (s c) v r n) as en eqn:Hen.
  assert (Hidx : forall x k e, nth_error (E x) k = Some e ->
                 ev_index e < length (h (ev_task e))).
  { intros x k e He. destruct (Hgen x k e He) as [Hn _].
    eapply nth_error_some_lt. exact Hn. }
  constructor.
  - intros x k e He.
    destruct (E_step_inv E c en x k e He) as [Ho | (Hx & Hk & He')].
    + rewrite state_at_step
        by (apply Nat.lt_le_incl; eapply nth_error_some_lt; exact Ho).
      exact (Hbefore x k e Ho).
    + subst x k e. rewrite state_at_step by lia. rewrite Hen. cbn [ev_before].
      apply Hstate.
  - intros x. destruct (chan_eq_dec x c) as [-> | Hne].
    + rewrite upd_same, upd_same, len_snoc. cbn [state_at].
      rewrite nth_error_snoc_new. rewrite Hen. reflexivity.
    + rewrite upd_other by exact Hne. rewrite upd_other by exact Hne. apply Hstate.
  - intros x k e He.
    destruct (E_step_inv E c en x k e He) as [Ho | (Hx & Hk & He')].
    + destruct (Hgen x k e Ho) as [Hn [g [Hg Hge]]].
      pose proof (Hidx x k e Ho) as Hi.
      destruct (h_step_old h t r (ev_task e) (ev_index e) Hi) as [Hn' Hf'].
      split; [rewrite Hn'; exact Hn |].
      exists g. rewrite Hf'. split; [exact Hg | exact Hge].
    + subst x k e. rewrite Hen. unfold generated.
      cbn [ev_task ev_index ev_before ev_after ev_result].
      rewrite updt_same. split.
      * apply nth_error_snoc_new.
      * exists f. rewrite firstn_snoc_len. split; [exact Hp | exact Hf].
  - intros u i Hi. destruct (Nat.eq_dec u t) as [-> | Hne].
    + rewrite updt_same, len_snoc in Hi.
      destruct (Nat.lt_ge_cases i (length (h t))) as [Hlt | Hge].
      * destruct (Hcover t i Hlt) as (x & k & e & He & Ht & Hi').
        exists x, k, e. split; [apply E_step_old; exact He | split; assumption].
      * exists c, (length (E c)), en. split; [apply E_step_new |].
        rewrite Hen. cbn [ev_task ev_index]. split; [reflexivity | lia].
    + rewrite updt_other in Hi by exact Hne.
      destruct (Hcover u i Hi) as (x & k & e & He & Ht & Hi').
      exists x, k, e. split; [apply E_step_old; exact He | split; assumption].
  - intros x k1 k2 e1 e2 Hk H1 H2.
    destruct (E_step_inv E c en x k1 e1 H1) as [O1 | (Hx1 & Hk1 & He1)];
    destruct (E_step_inv E c en x k2 e2 H2) as [O2 | (Hx2 & Hk2 & He2)].
    + exact (Hctime x k1 k2 e1 e2 Hk O1 O2).
    + subst e2. rewrite Hen. cbn [ev_time]. exact (Htbound x k1 e1 O1).
    + subst x. pose proof (nth_error_some_lt _ _ _ _ O2) as L2. lia.
    + lia.
  - intros x k e He. destruct (E_step_inv E c en x k e He) as [Ho | (Hx & Hk & He')].
    + pose proof (Htbound x k e Ho). lia.
    + subst e. rewrite Hen. cbn [ev_time]. lia.
  - intros x1 k1 e1 x2 k2 e2 H1 H2 Ht Hi.
    destruct (E_step_inv E c en x1 k1 e1 H1) as [O1 | (Hx1 & Hk1 & He1)];
    destruct (E_step_inv E c en x2 k2 e2 H2) as [O2 | (Hx2 & Hk2 & He2)].
    + exact (Httime x1 k1 e1 x2 k2 e2 O1 O2 Ht Hi).
    + subst e2. rewrite Hen. cbn [ev_time]. exact (Htbound x1 k1 e1 O1).
    + subst e1. pose proof (Hidx x2 k2 e2 O2) as I2.
      rewrite Hen in Ht, Hi. cbn [ev_task ev_index] in Ht, Hi. rewrite <- Ht in I2. lia.
    + subst e1 e2. lia.
  - intros x1 k1 e1 x2 k2 e2 H1 H2 Ht Hi.
    destruct (E_step_inv E c en x1 k1 e1 H1) as [O1 | (Hx1 & Hk1 & He1)];
    destruct (E_step_inv E c en x2 k2 e2 H2) as [O2 | (Hx2 & Hk2 & He2)].
    + exact (Huniq x1 k1 e1 x2 k2 e2 O1 O2 Ht Hi).
    + subst e2. pose proof (Hidx x1 k1 e1 O1) as I1.
      rewrite Hen in Ht, Hi. cbn [ev_task ev_index] in Ht, Hi. rewrite Ht in I1. lia.
    + subst e1. pose proof (Hidx x2 k2 e2 O2) as I2.
      rewrite Hen in Ht, Hi. cbn [ev_task ev_index] in Ht, Hi. rewrite <- Ht in I2. lia.
    + subst x1 x2 k1 k2. split; reflexivity.
  - apply charge_exact_step. exact Hcharge.
Qed.

Lemma play_facts_hold : forall s h ch E n, play s h ch E n -> play_facts s h ch E n.
Proof.
  intros s h ch E n H. induction H as [| s h ch E n t c f v r Hplay IH Hp Hf].
  - exact play_facts_start.
  - exact (play_facts_step s h ch E n t c f v r IH Hp Hf).
Qed.

(** ** Facts of replay with the lists of a play *)

Record replay_facts (E : Chan -> list event) (hp : nat -> list R)
       (s : Chan -> V) (h : nat -> list R) (ch : nat -> option nat) (cur : Chan -> nat)
  : Prop := {
  rf_bound : forall c, cur c <= length (E c);
  rf_state : forall c, s c = state_at c (E c) (cur c);
  rf_prefix : forall t, length (h t) <= length (hp t) /\ h t = firstn (length (h t)) (hp t);
  rf_done : forall t i, i < length (h t) ->
    exists c k e, k < cur c /\ nth_error (E c) k = Some e /\ ev_task e = t /\ ev_index e = i;
  rf_past : forall c k e, k < cur c -> nth_error (E c) k = Some e ->
    ev_index e < length (h (ev_task e));
  rf_charge : charge_exact h ch
}.

Lemma replay_facts_hold : forall sp hp chp E n s h ch cur,
  play_facts sp hp chp E n ->
  replay (lists E) s h ch cur ->
  replay_facts E hp s h ch cur.
Proof.
  intros sp hp chp E n s h ch cur Hpf Hr.
  destruct Hpf as [Hbefore Hstate Hgen Hcover Hctime Htbound Httime Huniq Hcharge].
  induction Hr as [| s h ch cur t c f v r Hr IH Hp Hl Hf].
  - constructor.
    + intros c. lia.
    + intros c. reflexivity.
    + intros t. cbn. split; [lia | reflexivity].
    + intros t i Hi. cbn in Hi. lia.
    + intros c k e Hk. lia.
    + exact charge_exact_start.
  - destruct IH as [Rbound Rstate Rprefix Rdone Rpast Rcharge].
    unfold lists in Hl. rewrite nth_error_map in Hl.
    destruct (nth_error (E c) (cur c)) as [e |] eqn:He; cbn [option_map] in Hl;
      [| discriminate Hl].
    unfold step_id in Hl. injection Hl as Htask Hidx.
    destruct (Hgen c (cur c) e He) as [Hn [g [Hg Hge]]].
    rewrite Htask, Hidx in Hn, Hg.
    destruct (Rprefix t) as [Hlen Hpre].
    rewrite <- Hpre in Hg. rewrite Hp in Hg. injection Hg as Hfg. subst g.
    assert (Hbe : ev_before e = s c).
    { rewrite (Hbefore c (cur c) e He). symmetry. apply Rstate. }
    rewrite Hbe, Hf in Hge. injection Hge as Hv Hr'.
    pose proof (nth_error_some_lt _ _ _ _ He) as Hcl.
    pose proof (nth_error_some_lt _ _ _ _ Hn) as Hhl.
    constructor.
    + intros x. destruct (chan_eq_dec x c) as [-> | Hne].
      * rewrite upd_same. lia.
      * rewrite upd_other by exact Hne. apply Rbound.
    + intros x. destruct (chan_eq_dec x c) as [-> | Hne].
      * rewrite upd_same, upd_same. cbn [state_at]. rewrite He. exact Hv.
      * rewrite upd_other by exact Hne. rewrite upd_other by exact Hne. apply Rstate.
    + intros u. destruct (Nat.eq_dec u t) as [-> | Hne].
      * rewrite updt_same, len_snoc. split; [lia |].
        rewrite (firstn_S_nth _ (hp t) (length (h t)) (ev_result e) Hn).
        rewrite <- Hpre, Hr'. reflexivity.
      * rewrite updt_other by exact Hne. apply Rprefix.
    + intros u i Hi. destruct (Nat.eq_dec u t) as [-> | Hne].
      * rewrite updt_same, len_snoc in Hi.
        destruct (Nat.lt_ge_cases i (length (h t))) as [Hlt | Hge'].
        -- destruct (Rdone t i Hlt) as (x & k & e0 & Hk & He0 & Ht0 & Hi0).
           exists x, k, e0. split; [| split; [exact He0 | split; assumption]].
           destruct (chan_eq_dec x c) as [-> | Hne'].
           ++ rewrite upd_same. lia.
           ++ rewrite upd_other by exact Hne'. exact Hk.
        -- exists c, (cur c), e. split; [rewrite upd_same; lia |].
           split; [exact He | split; [exact Htask | lia]].
      * rewrite updt_other in Hi by exact Hne.
        destruct (Rdone u i Hi) as (x & k & e0 & Hk & He0 & Ht0 & Hi0).
        exists x, k, e0. split; [| split; [exact He0 | split; assumption]].
        destruct (chan_eq_dec x c) as [-> | Hne'].
        -- rewrite upd_same. lia.
        -- rewrite upd_other by exact Hne'. exact Hk.
    + intros x k e0 Hk He0.
      assert (Hmono : length (h (ev_task e0)) <= length (updt h t (h t ++ [r]) (ev_task e0)))
        by apply h_step_len.
      destruct (chan_eq_dec x c) as [-> | Hne].
      * rewrite upd_same in Hk.
        destruct (Nat.eq_dec k (cur c)) as [-> | Hk'].
        -- rewrite He in He0. injection He0 as <-.
           rewrite Htask, updt_same, len_snoc, Hidx. lia.
        -- pose proof (Rpast c k e0 ltac:(lia) He0). lia.
      * rewrite upd_other in Hk by exact Hne.
        pose proof (Rpast x k e0 Hk He0). lia.
    + apply charge_exact_step. exact Rcharge.
Qed.

(** ** Replay follows the recorded order *)

Theorem close_replay_follows_recorded_order :
  forall sp hp chp E n s h ch cur,
    play sp hp chp E n ->
    replay (lists E) s h ch cur ->
    (forall t, h t = firstn (length (h t)) (hp t)) /\
    (forall c, s c = state_at c (E c) (cur c)) /\
    ((forall c, cur c = length (E c)) ->
     (forall c, s c = sp c) /\ (forall t, h t = hp t) /\ (forall t, ch t = chp t)).
Proof.
  intros sp hp chp E n s h ch cur Hplay Hr.
  pose proof (play_facts_hold _ _ _ _ _ Hplay) as Hpf.
  pose proof (replay_facts_hold _ _ _ _ _ _ _ _ _ Hpf Hr) as Hrf.
  destruct Hpf as [Hbefore Hstate Hgen Hcover Hctime Htbound Httime Huniq Hcharge].
  destruct Hrf as [Rbound Rstate Rprefix Rdone Rpast Rcharge].
  split; [intros t; apply Rprefix |].
  split; [exact Rstate |].
  intros Hcons.
  assert (Hh : forall t, h t = hp t).
  { intros t. destruct (Rprefix t) as [Hle Hpre].
    destruct (Nat.lt_ge_cases (length (h t)) (length (hp t))) as [Hlt | Hge].
    - destruct (Hcover t (length (h t)) Hlt) as (x & k & e & He & Ht & Hi).
      pose proof (nth_error_some_lt _ _ _ _ He) as Hk.
      rewrite <- Hcons in Hk.
      pose proof (Rpast x k e Hk He) as Hp'. rewrite Ht, Hi in Hp'. lia.
    - rewrite Hpre. replace (length (h t)) with (length (hp t)) by lia. apply firstn_all. }
  split; [| split; [exact Hh |]].
  - intros c. rewrite Rstate, Hcons. symmetry. apply Hstate.
  - intros t. rewrite (Rcharge t), (Hcharge t), (Hh t). reflexivity.
Qed.

(** ** The waits of an honest record are acyclic *)

Lemma unexecuted_step : forall sp hp chp E n s h ch cur,
  play_facts sp hp chp E n -> replay_facts E hp s h ch cur ->
  forall c k e, cur c <= k -> nth_error (E c) k = Some e ->
  (exists t c' f, prog t (h t) = Some (c', f) /\
                  nth_error (lists E c') (cur c') = Some (t, length (h t))) \/
  (exists c' k' e', cur c' <= k' /\ nth_error (E c') k' = Some e' /\ ev_time e' < ev_time e).
Proof.
  intros sp hp chp E n s h ch cur Hpf Hrf c k e Hk He.
  destruct Hpf as [Hbefore Hstate Hgen Hcover Hctime Htbound Httime Huniq Hcharge].
  destruct Hrf as [Rbound Rstate Rprefix Rdone Rpast Rcharge].
  destruct (Nat.eq_dec k (cur c)) as [Hkc | Hkc].
  - subst k.
    destruct (Hgen c (cur c) e He) as [Hn [g [Hg Hge]]].
    pose proof (nth_error_some_lt _ _ _ _ Hn) as Hlen.
    destruct (Nat.lt_trichotomy (ev_index e) (length (h (ev_task e))))
      as [Hlt | [Heq | Hgt]].
    + exfalso.
      destruct (Rdone (ev_task e) (ev_index e) Hlt) as (x & k' & e' & Hk' & He' & Ht' & Hi').
      destruct (Huniq x k' e' c (cur c) e He' He Ht' Hi') as [-> ->]. lia.
    + left. exists (ev_task e), c, g. split.
      * destruct (Rprefix (ev_task e)) as [_ Hpre]. rewrite Hpre, <- Heq. exact Hg.
      * assert (Hid : step_id e = (ev_task e, length (h (ev_task e))))
          by (unfold step_id; rewrite Heq; reflexivity).
        unfold lists. rewrite nth_error_map, He. exact (f_equal Some Hid).
    + right.
      assert (Hj : length (h (ev_task e)) < length (hp (ev_task e))) by lia.
      destruct (Hcover (ev_task e) (length (h (ev_task e))) Hj)
        as (x & k' & e' & He' & Ht' & Hi').
      exists x, k', e'.
      destruct (Nat.lt_ge_cases k' (cur x)) as [Hlt' | Hge'].
      * exfalso. pose proof (Rpast x k' e' Hlt' He') as Hp'. rewrite Ht', Hi' in Hp'. lia.
      * split; [exact Hge' | split; [exact He' |]].
        apply (Httime x k' e' c (cur c) e He' He Ht'). lia.
  - right.
    assert (Hlt : cur c < length (E c)).
    { pose proof (nth_error_some_lt _ _ _ _ He). lia. }
    destruct (lt_nth_error_some _ (E c) (cur c) Hlt) as [e0 He0].
    exists c, (cur c), e0. split; [lia | split; [exact He0 |]].
    apply (Hctime c (cur c) k e0 e); [lia | exact He0 | exact He].
Qed.

Lemma enabled_below : forall sp hp chp E n s h ch cur,
  play_facts sp hp chp E n -> replay_facts E hp s h ch cur ->
  forall m c k e, cur c <= k -> nth_error (E c) k = Some e -> ev_time e <= m ->
  exists t c' f, prog t (h t) = Some (c', f) /\
                 nth_error (lists E c') (cur c') = Some (t, length (h t)).
Proof.
  intros sp hp chp E n s h ch cur Hpf Hrf m.
  induction m as [| m IH]; intros c k e Hk He Hm.
  - destruct (unexecuted_step _ _ _ _ _ _ _ _ _ Hpf Hrf c k e Hk He)
      as [Hen | (c' & k' & e' & Hk' & He' & Ht')]; [exact Hen | lia].
  - destruct (unexecuted_step _ _ _ _ _ _ _ _ _ Hpf Hrf c k e Hk He)
      as [Hen | (c' & k' & e' & Hk' & He' & Ht')]; [exact Hen |].
    apply (IH c' k' e' Hk' He'). lia.
Qed.

Theorem close_turn_waits_acyclic :
  forall sp hp chp E n s h ch cur,
    play sp hp chp E n ->
    replay (lists E) s h ch cur ->
    (exists c, cur c < length (E c)) ->
    exists t c f, prog t (h t) = Some (c, f) /\
                  nth_error (lists E c) (cur c) = Some (t, length (h t)).
Proof.
  intros sp hp chp E n s h ch cur Hplay Hr [c Hc].
  pose proof (play_facts_hold _ _ _ _ _ Hplay) as Hpf.
  pose proof (replay_facts_hold _ _ _ _ _ _ _ _ _ Hpf Hr) as Hrf.
  destruct (lt_nth_error_some _ (E c) (cur c) Hc) as [e He].
  exact (enabled_below _ _ _ _ _ _ _ _ _ Hpf Hrf (ev_time e) c (cur c) e
           (le_n _) He (le_n _)).
Qed.

(** ** The charges are order free (F9, T8) *)

Lemma play_charge_exact : forall s h ch E n, play s h ch E n -> charge_exact h ch.
Proof.
  intros s h ch E n H.
  destruct (play_facts_hold _ _ _ _ _ H) as [_ _ _ _ _ _ _ _ Hc]. exact Hc.
Qed.

Lemma replay_charge_exact : forall L s h ch cur, replay L s h ch cur -> charge_exact h ch.
Proof.
  intros L s h ch cur H. induction H as [| s h ch cur t c f v r H IH Hp Hl Hf].
  - exact charge_exact_start.
  - apply charge_exact_step. exact IH.
Qed.

Definition draw_over (ts : list nat) (o : nat) (ch : nat -> option nat) : nat :=
  fold_right (fun t acc => match ch t with
                           | Some x => if Nat.eqb (owner t) o then x + acc else acc
                           | None => acc
                           end) 0 ts.

(** The close draw of owner [o]: the charges of the calls that [o] owns. *)
Definition draw (o : nat) (ch : nat -> option nat) : nat := draw_over tasks o ch.

Lemma draw_over_ext : forall ts o ch1 ch2,
  (forall t, ch1 t = ch2 t) -> draw_over ts o ch1 = draw_over ts o ch2.
Proof.
  intros ts o ch1 ch2 Hext. unfold draw_over.
  induction ts as [| t ts IH]; cbn [fold_right]; [reflexivity |].
  rewrite IH, Hext. reflexivity.
Qed.

Theorem close_charge_is_order_free :
  forall h1 ch1 h2 ch2,
    ((exists s E n, play s h1 ch1 E n) \/ (exists L s cur, replay L s h1 ch1 cur)) ->
    ((exists s E n, play s h2 ch2 E n) \/ (exists L s cur, replay L s h2 ch2 cur)) ->
    (forall t, wrote (h1 t) = wrote (h2 t)) ->
    (forall t, ch1 t = (if wrote (h1 t) then Some (f9 pre t) else None)) /\
    (forall t, ch1 t = ch2 t) /\
    (forall o, draw o ch1 = draw o ch2).
Proof.
  intros h1 ch1 h2 ch2 H1 H2 Hw.
  assert (C1 : charge_exact h1 ch1).
  { destruct H1 as [(s & E & n & H) | (L & s & cur & H)].
    - eapply play_charge_exact. exact H.
    - eapply replay_charge_exact. exact H. }
  assert (C2 : charge_exact h2 ch2).
  { destruct H2 as [(s & E & n & H) | (L & s & cur & H)].
    - eapply play_charge_exact. exact H.
    - eapply replay_charge_exact. exact H. }
  assert (Hext : forall t, ch1 t = ch2 t).
  { intros t. rewrite (C1 t), (C2 t), (Hw t). reflexivity. }
  split; [exact C1 |]. split; [exact Hext |].
  intros o. apply draw_over_ext. exact Hext.
Qed.

(** ** Verdicts of the close's replay *)

Inductive verdict : Type := Accepted | Differs.

Definition live (h : nat -> list R) (t : nat) : Prop := prog t (h t) <> None.

Definition enabled (L : Chan -> list (nat * nat)) (h : nat -> list R) (cur : Chan -> nat)
    (t : nat) : Prop :=
  exists c f, prog t (h t) = Some (c, f) /\ nth_error (L c) (cur c) = Some (t, length (h t)).

Definition consumed (L : Chan -> list (nat * nat)) (cur : Chan -> nat) : Prop :=
  forall c, cur c = length (L c).

(** The verdict of the close's replay against a record with the lists [L]
    and the claimed outcomes: the channel states, the results of the calls
    and their charges. With the progress word, a state in which a call of
    the close is live and every live call is parked is the stall: Differs
    (refinement 1: a stall never passes as a failed close). When every call
    has ended, the replay is Accepted if every list is consumed and the
    outcomes equal the claims, and Differs otherwise. *)
Inductive close_verdict (progress_word : bool) (L : Chan -> list (nat * nat))
    (claim_s : Chan -> V) (claim_h : nat -> list R) (claim_ch : nat -> option nat) :
    verdict -> Prop :=
| verdict_stall : forall s h ch cur,
    progress_word = true ->
    replay L s h ch cur ->
    (exists t, In t tasks /\ live h t) ->
    (forall t, In t tasks -> live h t -> ~ enabled L h cur t) ->
    close_verdict progress_word L claim_s claim_h claim_ch Differs
| verdict_accept : forall s h ch cur,
    replay L s h ch cur ->
    (forall t, In t tasks -> ~ live h t) ->
    consumed L cur ->
    (forall c, s c = claim_s c) ->
    (forall t, h t = claim_h t) ->
    (forall t, ch t = claim_ch t) ->
    close_verdict progress_word L claim_s claim_h claim_ch Accepted
| verdict_mismatch : forall s h ch cur,
    replay L s h ch cur ->
    (forall t, In t tasks -> ~ live h t) ->
    ~ (consumed L cur /\ (forall c, s c = claim_s c) /\
       (forall t, h t = claim_h t) /\ (forall t, ch t = claim_ch t)) ->
    close_verdict progress_word L claim_s claim_h claim_ch Differs.

Lemma enabled_is_live : forall L h cur t, enabled L h cur t -> live h t.
Proof. intros L h cur t (c & f & Hp & _) Hn. rewrite Hp in Hn. discriminate Hn. Qed.

Lemma behind_enabled : forall sp hp chp E n s h ch cur,
  (forall t hist, ~ In t tasks -> prog t hist = None) ->
  play_facts sp hp chp E n -> replay_facts E hp s h ch cur ->
  forall t, length (h t) < length (hp t) ->
  exists t', In t' tasks /\ enabled (lists E) h cur t'.
Proof.
  intros sp hp chp E n s h ch cur Hout Hpf Hrf t Hlt.
  pose proof Hpf as Hpf'. pose proof Hrf as Hrf'.
  destruct Hpf' as [Hbefore Hstate Hgen Hcover Hctime Htbound Httime Huniq Hcharge].
  destruct Hrf' as [Rbound Rstate Rprefix Rdone Rpast Rcharge].
  destruct (Hcover t (length (h t)) Hlt) as (c & k & e & He & Ht & Hi).
  assert (Hk : cur c <= k).
  { destruct (Nat.lt_ge_cases k (cur c)) as [Hkc | Hkc]; [| exact Hkc].
    pose proof (Rpast c k e Hkc He) as Hp. rewrite Ht, Hi in Hp. lia. }
  destruct (enabled_below _ _ _ _ _ _ _ _ _ Hpf Hrf (ev_time e) c k e Hk He (le_n _))
    as (t' & c' & f & Hp & Hl).
  exists t'. split.
  - destruct (in_dec Nat.eq_dec t' tasks) as [Hin | Hnin]; [exact Hin |].
    rewrite (Hout t' (h t') Hnin) in Hp. discriminate Hp.
  - exists c', f. split; assumption.
Qed.

Lemma caught_up : forall sp hp chp E n s h ch cur,
  (forall t hist, ~ In t tasks -> prog t hist = None) ->
  play_facts sp hp chp E n -> replay_facts E hp s h ch cur ->
  (forall t, In t tasks -> ~ enabled (lists E) h cur t) ->
  forall t, h t = hp t.
Proof.
  intros sp hp chp E n s h ch cur Hout Hpf Hrf Hnone t.
  pose proof Hrf as Hrf'.
  destruct Hrf' as [Rbound Rstate Rprefix Rdone Rpast Rcharge].
  destruct (Rprefix t) as [Hle Hpre].
  destruct (Nat.lt_ge_cases (length (h t)) (length (hp t))) as [Hlt | Hge].
  - exfalso.
    destruct (behind_enabled _ _ _ _ _ _ _ _ _ Hout Hpf Hrf t Hlt) as (t' & Hin & Hen).
    exact (Hnone t' Hin Hen).
  - rewrite Hpre. replace (length (h t)) with (length (hp t)) by lia. apply firstn_all.
Qed.

Lemma consumed_when_caught_up : forall sp hp chp E n s h ch cur,
  play_facts sp hp chp E n -> replay_facts E hp s h ch cur ->
  (forall t, h t = hp t) -> forall c, cur c = length (E c).
Proof.
  intros sp hp chp E n s h ch cur Hpf Hrf Hh c.
  destruct Hpf as [Hbefore Hstate Hgen Hcover Hctime Htbound Httime Huniq Hcharge].
  destruct Hrf as [Rbound Rstate Rprefix Rdone Rpast Rcharge].
  pose proof (Rbound c) as Hb.
  destruct (Nat.lt_ge_cases (cur c) (length (E c))) as [Hlt | Hge]; [| lia].
  exfalso.
  destruct (lt_nth_error_some _ (E c) (cur c) Hlt) as [e He].
  destruct (Hgen c (cur c) e He) as [Hn _].
  pose proof (nth_error_some_lt _ _ _ _ Hn) as Hi.
  rewrite <- Hh in Hi.
  destruct (Rdone (ev_task e) (ev_index e) Hi) as (x & k & e' & Hk & He' & Ht & Hi').
  destruct (Huniq x k e' c (cur c) e He' He Ht Hi') as [-> ->]. lia.
Qed.

Theorem honest_close_replay_accepts :
  (forall t hist, ~ In t tasks -> prog t hist = None) ->
  forall sp hp chp E n v,
    play sp hp chp E n ->
    (forall t, In t tasks -> prog t (hp t) = None) ->
    close_verdict true (lists E) sp hp chp v -> v = Accepted.
Proof.
  intros Hout sp hp chp E n v Hplay Hdone Hv.
  pose proof (play_facts_hold _ _ _ _ _ Hplay) as Hpf.
  destruct Hv as [s h ch cur _ Hr (t & Hin & Hlive) Hpark
                 | s h ch cur Hr _ _ _ _ _
                 | s h ch cur Hr Hend Hmis].
  - exfalso.
    pose proof (replay_facts_hold _ _ _ _ _ _ _ _ _ Hpf Hr) as Hrf.
    assert (Hnone : forall u, In u tasks -> ~ enabled (lists E) h cur u).
    { intros u Hu Hen. exact (Hpark u Hu (enabled_is_live _ _ _ _ Hen) Hen). }
    pose proof (caught_up _ _ _ _ _ _ _ _ _ Hout Hpf Hrf Hnone t) as Ht.
    apply Hlive. rewrite Ht. exact (Hdone t Hin).
  - reflexivity.
  - exfalso.
    pose proof (replay_facts_hold _ _ _ _ _ _ _ _ _ Hpf Hr) as Hrf.
    assert (Hnone : forall u, In u tasks -> ~ enabled (lists E) h cur u).
    { intros u Hu Hen. exact (Hend u Hu (enabled_is_live _ _ _ _ Hen)). }
    pose proof (caught_up _ _ _ _ _ _ _ _ _ Hout Hpf Hrf Hnone) as Hh.
    pose proof (consumed_when_caught_up _ _ _ _ _ _ _ _ _ Hpf Hrf Hh) as Hcons.
    destruct (close_replay_follows_recorded_order _ _ _ _ _ _ _ _ _ Hplay Hr)
      as (_ & _ & Hfin).
    destruct (Hfin Hcons) as (Hs & _ & Hch).
    apply Hmis. split; [| split; [exact Hs | split; [exact Hh | exact Hch]]].
    intros c. unfold lists. rewrite length_map. apply Hcons.
Qed.

(** ** Schedules: a play driven by a list of calls *)

Definition exec_state : Type :=
  ((Chan -> V) * (nat -> list R) * (nat -> option nat) * (Chan -> list event) * nat)%type.

Definition exec_step (t : nat) (st : exec_state) : option exec_state :=
  match st with
  | (s, h, ch, E, n) =>
      match prog t (h t) with
      | Some (c, f) =>
          match f (s c) with
          | (v, r) => Some (upd s c v, updt h t (h t ++ [r]), charge_after ch t r,
                            upd E c (E c ++ [mk_event t (length (h t)) (s c) v r n]), S n)
          end
      | None => None
      end
  end.

Fixpoint run (sched : list nat) (st : exec_state) : option exec_state :=
  match sched with
  | [] => Some st
  | t :: rest => match exec_step t st with
                 | Some st' => run rest st'
                 | None => None
                 end
  end.

Definition start_state : exec_state := (pre, (fun _ => []), (fun _ => None), (fun _ => []), 0).

Definition play_state (st : exec_state) : Prop :=
  match st with (s, h, ch, E, n) => play s h ch E n end.

Lemma start_state_play : play_state start_state.
Proof. exact play_start. Qed.

Lemma run_play : forall sched st st',
  play_state st -> run sched st = Some st' -> play_state st'.
Proof.
  induction sched as [| t rest IH]; intros st st' Hst Hrun.
  - cbn in Hrun. injection Hrun as <-. exact Hst.
  - cbn in Hrun. destruct (exec_step t st) as [st1 |] eqn:Hex; [| discriminate Hrun].
    apply (IH st1 st'); [| exact Hrun].
    destruct st as [[[[s h] ch] E] n]. cbn in Hex.
    destruct (prog t (h t)) as [[c f] |] eqn:Hp; [| discriminate Hex].
    destruct (f (s c)) as [v r] eqn:Hf.
    injection Hex as <-. exact (play_step s h ch E n t c f v r Hst Hp Hf).
Qed.


(** ** Rule A (model 6.5; case 2 arbitration record of 2026-11-28, C2-1)

    In the close, a metered call whose meter is on first runs its
    journal-closed effect alone on an overlay of closePre. The dry run takes
    no turn. [dry_ok pre t] is its verdict: true when the dry run accepts,
    and true for a call whose meter is off (A3 is not adopted). When the dry
    run refuses, the call is refused at once: its reply is the reply of the
    dry run, and it takes no step, writes nothing and pays nothing. A
    program obeys Rule A when a call whose dry run refuses has no step
    ([rule_a_holds]); [rule_a_prog], after the section, gives such a program
    for any program. The results above hold for every program, so they hold
    for a program that obeys Rule A. A charge that the owner refuses (R8)
    is a step whose result is not an accepted write and after which the
    program ends; under option alpha (C2-2) its verdict depends on the call
    and closePre only, so the program can hold it. *)

Variable dry_ok : (Chan -> V) -> nat -> bool.

Definition rule_a_holds : Prop :=
  forall t hist, dry_ok pre t = false -> prog t hist = None.

Lemma play_no_step_empty :
  forall t, (forall hist, prog t hist = None) ->
  forall s h ch E n, play s h ch E n -> h t = [].
Proof.
  intros t Hnone s h ch E n H.
  induction H as [| s h ch E n u c f v r Hplay IH Hp Hf].
  - reflexivity.
  - destruct (Nat.eq_dec u t) as [-> | Hne].
    + rewrite Hnone in Hp. discriminate Hp.
    + rewrite (updt_other (list R)) by (intros Heq; apply Hne; symmetry; exact Heq).
      exact IH.
Qed.

Lemma replay_no_step_empty :
  forall t, (forall hist, prog t hist = None) ->
  forall L s h ch cur, replay L s h ch cur -> h t = [].
Proof.
  intros t Hnone L s h ch cur H.
  induction H as [| s h ch cur u c f v r Hr IH Hp Hl Hf].
  - reflexivity.
  - destruct (Nat.eq_dec u t) as [-> | Hne].
    + rewrite Hnone in Hp. discriminate Hp.
    + rewrite (updt_other (list R)) by (intros Heq; apply Hne; symmetry; exact Heq).
      exact IH.
Qed.

(** Every id that a cursor of replay has passed names a step that its call
    has taken. *)
Lemma replay_consumed_named :
  forall L s h ch cur, replay L s h ch cur ->
  forall c k, k < cur c ->
    exists u i, nth_error (L c) k = Some (u, i) /\ i < length (h u).
Proof.
  intros L s h ch cur H.
  induction H as [| s h ch cur u c f v r Hr IH Hp Hl Hf].
  - intros c k Hk. cbn in Hk. lia.
  - intros c' k Hk.
    assert (Hgrow : forall u' i, i < length (h u') ->
              i < length (updt h u (h u ++ [r]) u')).
    { intros u' i Hi. destruct (Nat.eq_dec u' u) as [-> | Hu].
      - rewrite (updt_same (list R)), len_snoc. lia.
      - rewrite (updt_other (list R)) by exact Hu. exact Hi. }
    destruct (chan_eq_dec c' c) as [-> | Hne].
    + rewrite (upd_same nat) in Hk.
      destruct (Nat.eq_dec k (cur c)) as [-> | Hk'].
      * exists u, (length (h u)). split; [exact Hl |].
        rewrite (updt_same (list R)), len_snoc. lia.
      * destruct (IH c k ltac:(lia)) as (u' & i & Hn & Hi).
        exists u', i. split; [exact Hn | exact (Hgrow u' i Hi)].
    + rewrite (upd_other nat) in Hk by exact Hne.
      destruct (IH c' k Hk) as (u' & i & Hn & Hi).
      exists u', i. split; [exact Hn | exact (Hgrow u' i Hi)].
Qed.

(** A call whose dry run on closePre refuses takes no step and pays nothing
    in play and in replay; no id of it is in a list of play, and no cursor
    of replay passes an id of it. *)
Theorem pre_refusal_takes_no_turn :
  rule_a_holds ->
  forall t, dry_ok pre t = false ->
    (forall s h ch E n, play s h ch E n ->
       h t = [] /\ ch t = None /\
       forall c k x, nth_error (lists E c) k = Some x -> fst x <> t) /\
    (forall L s h ch cur, replay L s h ch cur ->
       h t = [] /\ ch t = None /\
       forall c k i, k < cur c -> nth_error (L c) k <> Some (t, i)).
Proof.
  intros Hrule t Hdry.
  assert (Hnone : forall hist, prog t hist = None)
    by (intros hist; exact (Hrule t hist Hdry)).
  split.
  - intros s h ch E n Hplay.
    pose proof (play_no_step_empty t Hnone s h ch E n Hplay) as Hh.
    pose proof (play_charge_exact s h ch E n Hplay t) as Hch.
    rewrite Hh in Hch. cbn in Hch.
    split; [exact Hh |]. split; [exact Hch |].
    intros c k x Hx Heq.
    unfold lists in Hx. rewrite nth_error_map in Hx.
    destruct (nth_error (E c) k) as [e |] eqn:He; [| discriminate Hx].
    cbn in Hx. injection Hx as <-. cbn in Heq.
    destruct (play_facts_hold s h ch E n Hplay) as [_ _ Hgen _ _ _ _ _ _].
    destruct (Hgen c k e He) as [Hnth _].
    rewrite Heq, Hh in Hnth. destruct (ev_index e); cbn in Hnth; discriminate Hnth.
  - intros L s h ch cur Hr.
    pose proof (replay_no_step_empty t Hnone L s h ch cur Hr) as Hh.
    pose proof (replay_charge_exact L s h ch cur Hr t) as Hch.
    rewrite Hh in Hch. cbn in Hch.
    split; [exact Hh |]. split; [exact Hch |].
    intros c k i Hk Hn.
    destruct (replay_consumed_named L s h ch cur Hr c k Hk) as (u & j & Hn' & Hj).
    rewrite Hn in Hn'. injection Hn' as <- <-.
    rewrite Hh in Hj. cbn in Hj. lia.
Qed.

(** Every call that wrote in play or in replay passed its dry run on
    closePre and pays its F9 charge. *)
Theorem metered_write_is_paid :
  rule_a_holds ->
  forall h ch,
    ((exists s E n, play s h ch E n) \/ (exists L s cur, replay L s h ch cur)) ->
    forall t, wrote (h t) = true -> dry_ok pre t = true /\ ch t = Some (f9 pre t).
Proof.
  intros Hrule h ch Hrun t Hw.
  assert (Hc : charge_exact h ch).
  { destruct Hrun as [(s & E & n & H) | (L & s & cur & H)].
    - eapply play_charge_exact. exact H.
    - eapply replay_charge_exact. exact H. }
  split.
  - destruct (dry_ok pre t) eqn:Hdry; [reflexivity | exfalso].
    assert (Hnone : forall hist, prog t hist = None)
      by (intros hist; exact (Hrule t hist Hdry)).
    assert (Hh : h t = []).
    { destruct Hrun as [(s & E & n & H) | (L & s & cur & H)].
      - exact (play_no_step_empty t Hnone s h ch E n H).
      - exact (replay_no_step_empty t Hnone L s h ch cur H). }
    rewrite Hh in Hw. unfold wrote in Hw. cbn in Hw. discriminate Hw.
  - rewrite (Hc t), Hw. reflexivity.
Qed.

End CloseOrder.

(** Rule A as a program: the program [base] for a call whose dry run on
    closePre accepts, and no step for a call whose dry run refuses. *)
Definition rule_a_prog {Chan V R : Type} (dry_ok : (Chan -> V) -> nat -> bool)
    (pre : Chan -> V) (base : nat -> list R -> option (Chan * (V -> V * R)))
    : nat -> list R -> option (Chan * (V -> V * R)) :=
  fun t hist => if dry_ok pre t then base t hist else None.

Lemma rule_a_prog_holds :
  forall (Chan V R : Type) (dry_ok : (Chan -> V) -> nat -> bool) (pre : Chan -> V)
         (base : nat -> list R -> option (Chan * (V -> V * R))),
    rule_a_holds Chan V R (rule_a_prog dry_ok pre base) pre dry_ok.
Proof.
  intros Chan V R dry_ok pre base t hist Hdry. unfold rule_a_prog. rewrite Hdry. reflexivity.
Qed.

(** ** The traces of the negative controls and of the forged cycle *)

Definition nat_dec (x y : nat) : {x = y} + {x <> y}.
Proof.
  destruct (Nat.eqb x y) eqn:Hxy.
  - left. apply Nat.eqb_eq. exact Hxy.
  - right. apply Nat.eqb_neq. exact Hxy.
Defined.

Definition wallet_a : nat := 0.
Definition wallet_b : nat := 1.

(** A spend under [RevStacks::lock] ([spend_keeping]): refused when the cells
    hold less than the amount; otherwise the cells are rewritten into one
    remainder cell, or none when nothing remains. *)
Definition spend (amt : nat) (cells : list nat) : list nat * bool :=
  let total := list_sum cells in
  if Nat.ltb total amt then (cells, false)
  else ((if Nat.eqb (total - amt) 0 then [] else [total - amt]), true).

(** A deposit puts one cell. *)
Definition deposit (amt : nat) (cells : list nat) : list nat * bool := (amt :: cells, true).

(** A transfer: the spend on the source wallet, then, if it was accepted,
    the deposit on the destination wallet. *)
Definition transfer (from to amt : nat) (hist : list bool)
  : option (nat * (list nat -> list nat * bool)) :=
  match hist with
  | [] => Some (from, spend amt)
  | [true] => Some (to, deposit amt)
  | _ => None
  end.

(** Q7: wallet b holds cells 1 and 1; call 1 moves 1 from b to a, call 2
    moves 2 from b to a. *)
Definition q7 (t : nat) (hist : list bool) : option (nat * (list nat -> list nat * bool)) :=
  match t with
  | 1 => transfer wallet_b wallet_a 1 hist
  | 2 => transfer wallet_b wallet_a 2 hist
  | _ => None
  end.

Definition q7_pre (c : nat) : list nat := match c with 1 => [1; 1] | _ => [] end.

(** BothWays: a holds 1 and b holds 2; call 1 moves 1 from a to b, call 2
    moves 1 from b to a. *)
Definition both_ways (t : nat) (hist : list bool)
  : option (nat * (list nat -> list nat * bool)) :=
  match t with
  | 1 => transfer wallet_a wallet_b 1 hist
  | 2 => transfer wallet_b wallet_a 1 hist
  | _ => None
  end.

Definition both_ways_pre (c : nat) : list nat :=
  match c with 0 => [1] | 1 => [2] | _ => [] end.

Definition accepted_bool (r : bool) : bool := r.
Definition no_charge (_ : nat -> list nat) (_ : nat) : nat := 0.

Definition q7_play := play nat (list nat) bool nat_dec q7 q7_pre accepted_bool no_charge.
Definition q7_run := run nat (list nat) bool nat_dec q7 q7_pre accepted_bool no_charge.
Definition q7_start := start_state nat (list nat) bool q7_pre.
Definition q7_lists := lists nat (list nat) bool.

Definition bw_play :=
  play nat (list nat) bool nat_dec both_ways both_ways_pre accepted_bool no_charge.
Definition bw_replay :=
  replay nat (list nat) bool nat_dec both_ways both_ways_pre accepted_bool no_charge.
Definition bw_run := run nat (list nat) bool nat_dec both_ways both_ways_pre accepted_bool no_charge.
Definition bw_start := start_state nat (list nat) bool both_ways_pre.
Definition bw_lists := lists nat (list nat) bool.
Definition bw_live := live nat (list nat) bool both_ways.
Definition bw_enabled := enabled nat (list nat) bool both_ways.
Definition bw_verdict (progress_word : bool) :=
  close_verdict nat (list nat) bool nat_dec both_ways both_ways_pre accepted_bool no_charge
    [1; 2] progress_word.

(** Design O1: only the spends (step 0 of a transfer) are ordered, in the
    list of their source wallet. *)
Definition source_lists (E : nat -> list (event (list nat) bool)) (c : nat)
  : list (nat * nat) :=
  map (step_id (list nat) bool)
      (filter (fun e => Nat.eqb (ev_index (list nat) bool e) 0) (E c)).

(** The cyclic forged order of C1, with X = a and Y = b: call 1 steps on a
    then b, call 2 on b then a; X: [b2, a1] and Y: [a2, b1]. *)
Definition cyclic_lists (c : nat) : list (nat * nat) :=
  match c with
  | 0 => [(2, 1); (1, 0)]
  | 1 => [(1, 1); (2, 0)]
  | _ => []
  end.

Theorem nc_close_order_dropped_differs :
  exists s1 h1 ch1 E1 n1 s2 h2 ch2 E2 n2,
    q7_play s1 h1 ch1 E1 n1 /\ q7_play s2 h2 ch2 E2 n2 /\
    (forall t, q7 t (h1 t) = None) /\ (forall t, q7 t (h2 t) = None) /\
    s1 wallet_b = [1] /\ s2 wallet_b = [] /\
    h1 2 = [false] /\ h2 2 = [true; true] /\
    q7_lists E1 wallet_b = [(1, 0); (2, 0)] /\ q7_lists E2 wallet_b = [(2, 0); (1, 0)].
Proof.
  destruct (q7_run [1; 1; 2] q7_start) as [[[[[s1 h1] ch1] E1] n1] |] eqn:R1;
    [| vm_compute in R1; discriminate R1].
  destruct (q7_run [2; 2; 1] q7_start) as [[[[[s2 h2] ch2] E2] n2] |] eqn:R2;
    [| vm_compute in R2; discriminate R2].
  pose proof (run_play _ _ _ _ _ _ _ _ [1; 1; 2] q7_start _
                (start_state_play _ _ _ _ _ _ _ _) R1) as P1.
  pose proof (run_play _ _ _ _ _ _ _ _ [2; 2; 1] q7_start _
                (start_state_play _ _ _ _ _ _ _ _) R2) as P2.
  exists s1, h1, ch1, E1, n1, s2, h2, ch2, E2, n2.
  split; [exact P1 |]. split; [exact P2 |].
  vm_compute in R1, R2.
  inversion R1; subst; clear R1. inversion R2; subst; clear R2.
  split; [intros t; destruct t as [| [| [| t]]]; vm_compute; reflexivity |].
  split; [intros t; destruct t as [| [| [| t]]]; vm_compute; reflexivity |].
  repeat split; vm_compute; reflexivity.
Qed.

Theorem nc_source_only_order_misorders_deposit :
  exists s1 h1 ch1 E1 n1 s2 h2 ch2 E2 n2,
    bw_play s1 h1 ch1 E1 n1 /\ bw_play s2 h2 ch2 E2 n2 /\
    (forall t, both_ways t (h1 t) = None) /\ (forall t, both_ways t (h2 t) = None) /\
    (forall c, source_lists E1 c = source_lists E2 c) /\
    s1 wallet_b = [2] /\ s2 wallet_b = [1; 1] /\
    bw_lists E1 wallet_b <> bw_lists E2 wallet_b.
Proof.
  destruct (bw_run [1; 1; 2; 2] bw_start) as [[[[[s1 h1] ch1] E1] n1] |] eqn:R1;
    [| vm_compute in R1; discriminate R1].
  destruct (bw_run [2; 1; 1; 2] bw_start) as [[[[[s2 h2] ch2] E2] n2] |] eqn:R2;
    [| vm_compute in R2; discriminate R2].
  pose proof (run_play _ _ _ _ _ _ _ _ [1; 1; 2; 2] bw_start _
                (start_state_play _ _ _ _ _ _ _ _) R1) as P1.
  pose proof (run_play _ _ _ _ _ _ _ _ [2; 1; 1; 2] bw_start _
                (start_state_play _ _ _ _ _ _ _ _) R2) as P2.
  exists s1, h1, ch1, E1, n1, s2, h2, ch2, E2, n2.
  split; [exact P1 |]. split; [exact P2 |].
  vm_compute in R1, R2.
  inversion R1; subst; clear R1. inversion R2; subst; clear R2.
  split; [intros t; destruct t as [| [| [| t]]]; vm_compute; reflexivity |].
  split; [intros t; destruct t as [| [| [| t]]]; vm_compute; reflexivity |].
  split; [intros c; destruct c as [| [| c]]; vm_compute; reflexivity |].
  split; [vm_compute; reflexivity |].
  split; [vm_compute; reflexivity |].
  vm_compute. intros Heq. discriminate Heq.
Qed.

Lemma cyclic_replay_stuck : forall s h ch cur,
  bw_replay cyclic_lists s h ch cur -> (forall t, h t = []) /\ (forall c, cur c = 0).
Proof.
  intros s h ch cur H. unfold bw_replay in H.
  induction H as [| s h ch cur t c f v r H IH Hp Hl Hf].
  - split; intros; reflexivity.
  - exfalso. destruct IH as [Hh Hc]. rewrite Hh in Hp, Hl. rewrite Hc in Hl.
    destruct t as [| [| [| t]]]; cbn in Hp; try discriminate Hp;
      injection Hp as <- <-; vm_compute in Hl; discriminate Hl.
Qed.

Theorem forged_cycle_stalls :
  forall claim_s claim_h claim_ch,
    bw_verdict true cyclic_lists claim_s claim_h claim_ch Differs /\
    (forall v, bw_verdict true cyclic_lists claim_s claim_h claim_ch v -> v = Differs).
Proof.
  intros claim_s claim_h claim_ch. split.
  - unfold bw_verdict.
    apply (verdict_stall nat (list nat) bool nat_dec both_ways both_ways_pre accepted_bool
             no_charge [1; 2] true cyclic_lists claim_s claim_h claim_ch
             both_ways_pre (fun _ => []) (fun _ => None) (fun _ => 0)).
    + reflexivity.
    + apply replay_start.
    + exists 1. split; [cbn; left; reflexivity | unfold live; cbn; discriminate].
    + intros t Hin _ (c & f & Hp & Hl).
      destruct Hin as [<- | [<- | []]]; cbn in Hp; injection Hp as <- <-;
        vm_compute in Hl; discriminate Hl.
  - intros v Hv. unfold bw_verdict in Hv.
    destruct Hv as [? ? ? ? _ _ _ _ | s h ch cur Hr Hend _ _ _ _ | ? ? ? ? _ _ _].
    + reflexivity.
    + exfalso. destruct (cyclic_replay_stuck s h ch cur Hr) as [Hh _].
      apply (Hend 1 (or_introl eq_refl)). unfold live. rewrite Hh. cbn. discriminate.
    + reflexivity.
Qed.

Theorem nc_cyclic_order_hangs_without_progress :
  forall claim_s claim_h claim_ch,
    (forall v, ~ bw_verdict false cyclic_lists claim_s claim_h claim_ch v) /\
    (forall s h ch cur, bw_replay cyclic_lists s h ch cur ->
       bw_live h 1 /\ bw_live h 2 /\ (forall t, ~ bw_enabled cyclic_lists h cur t)).
Proof.
  intros claim_s claim_h claim_ch. split.
  - intros v Hv. unfold bw_verdict in Hv.
    destruct Hv as [? ? ? ? Hpw _ _ _ | s h ch cur Hr Hend _ _ _ _ | s h ch cur Hr Hend _].
    + discriminate Hpw.
    + destruct (cyclic_replay_stuck s h ch cur Hr) as [Hh _].
      apply (Hend 1 (or_introl eq_refl)). unfold live. rewrite Hh. cbn. discriminate.
    + destruct (cyclic_replay_stuck s h ch cur Hr) as [Hh _].
      apply (Hend 1 (or_introl eq_refl)). unfold live. rewrite Hh. cbn. discriminate.
  - intros s h ch cur Hr. destruct (cyclic_replay_stuck s h ch cur Hr) as [Hh Hc].
    unfold bw_live, bw_enabled, live, enabled.
    split; [rewrite Hh; cbn; discriminate |].
    split; [rewrite Hh; cbn; discriminate |].
    intros t (c & f & Hp & Hl). rewrite Hh in Hp, Hl. rewrite Hc in Hl.
    destruct t as [| [| [| t]]]; cbn in Hp; try discriminate Hp;
      injection Hp as <- <-; vm_compute in Hl; discriminate Hl.
Qed.

(** ** The close step of the record's replay, with the close's cost (fix F-1)

    Added by the ca-canary merge of 2026-11-30 (DR-139; fix F-1, from the
    close-failure check of lane DOC). After the outcome of the close order
    (refinement 1; the verdicts above), the close step of [replay_record]
    (casper v6 executor.rs) reads the void reason (d) of the record against
    the end of the replayed close ([close_failed]), then the post-state
    root, then the close's cost: the value in the gate's cell against the
    record's kappa (tag 20 of the record). The close step of the block
    report ([report_record_close]) makes the same comparisons in the same
    order.

    The runtime writes the cell when the evaluation of the close returns
    (casper rholang/runtime.rs, [evaluate_system_source]), before
    [eval_system_deploy] checks the errors of the evaluation, so the cell
    holds the measure of a failed close too. Play records kappa = 0 for a
    failed close ([with_failed_close], block_record.rs), and [from_proto]
    refuses a void record whose kappa is not 0.

    [MeasuredCost] is the rule of the merged tree before fix F-1: the step
    compares the cell with the record's kappa in each arm. The corrected
    rule [VoidCostZero] (FX-20 D1) takes kappa = 0 for an accepted failed
    close and keeps the comparison in the other arm. *)

(** The end of the replayed close, as the close step sees it: the close
    ran and gave a post-state root, or it failed with an error that
    [close_failed] accepts (UnexpectedSystemErrors or ConsumeFailed), or it
    failed with another error. *)
Inductive replayed_close_end : Type :=
| ReplayedCloseRan (post_root : nat)
| ReplayedCloseFailedAccepted
| ReplayedCloseFailedOther.

(** The parts of a block record that the close step reads: the void reason
    (d), the pre-state root, the post-state root and the close's cost. *)
Record close_record : Type := {
  claims_failed_close : bool;
  record_pre_root : nat;
  record_post_root : nat;
  record_close_cost : nat
}.

(** [with_failed_close] (block_record.rs): the post-state root is the
    pre-state root, the void reason is (d), and kappa is 0. *)
Definition with_failed_close (r : close_record) : close_record :=
  {| claims_failed_close := true;
     record_pre_root := record_pre_root r;
     record_post_root := record_pre_root r;
     record_close_cost := 0 |}.

Inductive close_cost_rule : Type := MeasuredCost | VoidCostZero.

Inductive close_step_verdict : Type :=
| CloseStepAccepted (post_root : nat)
| CloseStepRejected.

(** The arm of the void reason: the post-state root and the close's cost
    that the step compares with the record, or no arm, when the step
    returns the error of the close or the mismatch "the record is void for
    reason (d), and the close runs". [measured] is the value in the gate's
    cell. *)
Definition close_arm (rule : close_cost_rule) (r : close_record)
    (e : replayed_close_end) (measured : nat) : option (nat * nat) :=
  match claims_failed_close r, e with
  | true, ReplayedCloseFailedAccepted =>
      Some (record_pre_root r,
            match rule with MeasuredCost => measured | VoidCostZero => 0 end)
  | true, _ => None
  | false, ReplayedCloseRan post => Some (post, measured)
  | false, _ => None
  end.

(** The close step after the outcome of the close order: the arm, then the
    post-state root, then the close's cost. *)
Definition close_step (rule : close_cost_rule) (r : close_record)
    (e : replayed_close_end) (measured : nat) : close_step_verdict :=
  match close_arm rule r e measured with
  | Some (post, cost) =>
      if Nat.eqb post (record_post_root r) && Nat.eqb cost (record_close_cost r)
      then CloseStepAccepted post else CloseStepRejected
  | None => CloseStepRejected
  end.

(** The record of play's close: [with_failed_close] when the close of play
    failed, and otherwise play's post-state root and play's measure
    ([with_close_phlo], executor.rs). *)
Definition played_record (failed : bool) (pre post measured : nat) : close_record :=
  let r := {| claims_failed_close := false;
              record_pre_root := pre;
              record_post_root := post;
              record_close_cost := measured |} in
  if failed then with_failed_close r else r.

(** The end of a replayed close that repeats play's close: a failure that
    [close_failed] accepts when the close of play failed (play and replay
    trace the same failure with the same message), and play's post-state
    root otherwise. *)
Definition repeated_close (failed : bool) (post : nat) : replayed_close_end :=
  if failed then ReplayedCloseFailedAccepted else ReplayedCloseRan post.

(** Fix F-1, the matching property of the close step: under the corrected
    rule, the record of a play replays. A failed close is the void block,
    whose post-state root is the pre-state root, whatever measure the cell
    holds. A close that ran replays when the replayed measure is play's
    measure. *)
Theorem honest_close_record_replays :
  forall failed pre post measured_play measured_replay,
    (failed = false -> measured_replay = measured_play) ->
    close_step VoidCostZero (played_record failed pre post measured_play)
      (repeated_close failed post) measured_replay
    = CloseStepAccepted (if failed then pre else post).
Proof.
  intros [|] pre post mp mr Hm;
    unfold close_step, close_arm, played_record, repeated_close, with_failed_close; cbn.
  - rewrite Nat.eqb_refl. reflexivity.
  - rewrite (Hm eq_refl), !Nat.eqb_refl. reflexivity.
Qed.

(** Negative control (the merged tree before fix F-1): with the measure of
    the failed close in the cell, the record of a play whose close failed
    does not replay when the measure is above 0. Each failed close with a
    meter has a measure above 0, because the close's PoS code makes COMMs
    under the Unit signature before the failure. *)
Theorem nc_measured_failed_close_cost_rejects_honest :
  forall pre post measured_play measured_replay,
    measured_replay <> 0 ->
    close_step MeasuredCost (played_record true pre post measured_play)
      (repeated_close true post) measured_replay
    = CloseStepRejected.
Proof.
  intros pre post mp mr Hm.
  unfold close_step, close_arm, played_record, repeated_close, with_failed_close; cbn.
  rewrite Nat.eqb_refl.
  destruct mr as [| m]; [contradiction Hm; reflexivity | reflexivity].
Qed.

(** The corrected rule changes only the arm of an accepted failed close: on
    a record that claims no failed close, both rules give the same verdict,
    so the comparison with the measured cost stays (the test
    a_record_with_another_close_cost_does_not_replay,
    casper/tests/v6/close_charge_spec.rs). *)
Theorem void_cost_zero_keeps_the_measured_check :
  forall r e measured,
    claims_failed_close r = false ->
    close_step VoidCostZero r e measured = close_step MeasuredCost r e measured.
Proof.
  intros r e measured Hc. unfold close_step, close_arm. rewrite Hc. reflexivity.
Qed.

(** The corrected rule keeps the check of the record's kappa: a record that
    claims a failed close and carries a kappa above 0 does not replay
    ([from_proto] refuses such a record too). *)
Theorem void_cost_zero_rejects_a_void_record_with_cost :
  forall r e measured,
    claims_failed_close r = true ->
    record_close_cost r <> 0 ->
    close_step VoidCostZero r e measured = CloseStepRejected.
Proof.
  intros r e measured Hc Hk. unfold close_step, close_arm. rewrite Hc.
  destruct e as [post | |]; cbn; try reflexivity.
  destruct (record_close_cost r) as [| k]; [contradiction Hk; reflexivity |].
  rewrite Bool.andb_false_r. reflexivity.
Qed.
