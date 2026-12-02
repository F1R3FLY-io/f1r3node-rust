(** * WalletOutflowAdmission: cumulative outflow admission of one wallet

    The ca-canary merge of 2026-11-25 (DR-139), the red-team finding R10 and
    Decision 49 (stall-loop-design-r28.tex:650 and :1046). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/WalletOutflowAdmission.tla.

    Note of the ca-canary merge of 2026-11-30 (DR-139; ruling 6 of the
    coordinator's rulings of 2026-11-30): the code has had no close draws
    since DR-139 item 20. The close checks each owner charge alone against
    the close hold of its owner and draws nothing ("The close is recorded,
    not charged": F:448, decision 119). No apply_close_draws remains in
    casper or rholang (test
    a_continuation_fired_in_the_close_charges_its_installer,
    casper/tests/v6/close_charge_spec.rs). This module keeps its claims as
    an over-approximation of the code. [close_no_overdraw] holds for each
    close draw from 0 to the room, and [upfront_close_no_overdraw] and
    [upfront_close_never_short] hold for each list of close steps, the
    lists of moves only included. So they hold for the close of the code,
    whose moves read the close hold (rholang rev_stack/close_hold.rs,
    kept). The close draws and apply_close_draws below describe the model
    only.

    One wallet W in one protocol-6 block. The first-come gate commits
    [commit r] of the pre-state balance of W for each admitted run r; the
    commitments fit the balance, and [free] is the balance less their sum.
    Each run pays a client charge of at most its commitment, makes native
    moves out of W of at most [free] (Decision 48), and draws on W for the
    work under the seals of W at most [free / n] (Decisions 125 and 126).
    Settlement charges every admitted run its client charge and its owner
    draws, and applies the moves of kept runs only.

    Decision 49 keeps the moves cumulatively in block order: the moves of a
    run are kept while they fit [free] less all owner draws less the moves
    kept earlier. A run that does not fit moves nothing and still pays.

    The close (risk K10 of the step-5 design). After settlement, the run
    reservations are released, and the close-block system deploy fires
    stored code whose seal owner is W. W pays for it (FX-19 sections 3 and
    5). The close may draw on W up to its room: [free] less all owner draws
    less the kept moves (CloseBudgets of the step-5 design, S7b). Native
    moves out of W can also happen during the close (review round 1,
    finding 3). Under the upfront hold of the step-5 design, W is held at
    its whole room when the close starts, and a move is admitted only if
    its amount is at most the live balance of W less the larger of the
    held close draws and the room. An escrow wallet owns no seal, so the
    close draws nothing from it, and its moves read no close hold.

    The module proves, with no axiom:
    - [fit_moves_within_room]: the kept moves stay within the room;
    - [cumulative_no_overdraw]: the client charges, the owner draws and the
      kept moves never exceed the pre-state balance of W;
    - [close_room_nonneg]: the close's room is never negative;
    - [close_no_overdraw]: with a close that draws at most its room, the
      outflow, the close included, never exceeds the pre-state balance;
    - [upfront_close_no_overdraw] and [upfront_close_never_short]: under
      the upfront hold, for any order of close draws and moves, the outflow
      never exceeds the pre-state balance, and the live balance covers the
      held close draws, so the close is never void;
    - [escrow_close_no_overdraw] and [escrow_close_never_short]: the same
      for a wallet that the close does not draw on, when its moves read no
      close hold;
    - [cumulative_no_overdraw_from_lanes] (round 3, added by the ca-canary
      merge of 2026-11-25, DR-139, model-first for step 5; Plan agent A, F3
      (4)): the bound of [cumulative_no_overdraw] when the client charge of
      each run comes from its lanes under the lane_payers rule. It derives
      the premise that each client charge is at most its commitment from
      [FirstComeGate.client_charge_within_share] and
      [FirstComeGate.client_charge_within_reservation]. Changed by the
      ca-canary merge of 2026-11-30 (R-17): the lane premises are
      once <= delta and mult <= 1.
    Seven proved negative controls refute seven wrong rules:
    - the one-payer rule of ca-canary 3c5d4fe4c (one kept mover per wallet,
      draws not counted) and the rule that admits only the owner draws
      cumulatively;
    - the close funding of ca-canary 3c5d4fe4c, whose room is [free] less
      the runs' holds and ignores the kept moves
      ([nc_close_ignores_moves_overdraws]);
    - the rule of review round 1, which holds the close draws only as they
      are made ([nc_close_holds_as_made_comes_up_short]);
    - the close of ca-canary 3c5d4fe4c, where a move reads no hold
      ([nc_close_moves_read_no_hold_overdraws]);
    - an escrow that the close draws on
      ([nc_escrow_with_a_close_draw_overdraws]);
    - a client charge above its commitment, from a gate that commits a
      repeated component once ([nc_charge_above_commit_overdraws], round 3).
    [close_ignoring_moves_overdraws_iff] shows that the close funding of
    ca-canary overdraws W exactly when the kept moves exceed the
    commitments that the client charges leave unused. Two proved
    reachability witnesses show that Decision 49 keeps two movers while a
    third run draws on W, and that the close draws on W after a kept move
    and an owner draw, up to the balance. *)

From Stdlib Require Import ZArith Lia Bool Lists.List.
Import ListNotations.
From CostAccountedRho Require FirstComeGate.

Open Scope Z_scope.

Record run := {
  commit : Z;
  charge : Z;
  move : Z;
  draw : Z;
  conflicted : bool
}.

Definition sum_of (f : run -> Z) (runs : list run) : Z :=
  fold_right (fun r acc => f r + acc) 0 runs.

Definition held (runs : list run) : Z := sum_of commit runs.

Definition free (balance : Z) (runs : list run) : Z := balance - held runs.

(** Decision 49: the total of the moves kept in block order within [room]. *)
Fixpoint fit_moves (room : Z) (runs : list run) : Z :=
  match runs with
  | [] => 0
  | r :: rest =>
      if conflicted r then fit_moves room rest
      else if move r <=? room then move r + fit_moves (room - move r) rest
      else fit_moves room rest
  end.

Definition outflow (balance : Z) (runs : list run) : Z :=
  sum_of charge runs + sum_of draw runs +
  fit_moves (free balance runs - sum_of draw runs) runs.

(** ** The cumulative rule never overdraws *)

Lemma fit_moves_within_room : forall runs room,
  0 <= room -> (forall r, In r runs -> 0 <= move r) ->
  0 <= fit_moves room runs <= room.
Proof.
  induction runs as [|r rest IH]; intros room nonneg_room nonneg_moves; simpl; [lia|].
  assert (forall r', In r' rest -> 0 <= move r') as nonneg_rest.
  { intros r' inside. apply nonneg_moves. right. exact inside. }
  assert (0 <= move r) as nonneg_move by (apply nonneg_moves; left; reflexivity).
  destruct (conflicted r).
  - exact (IH room nonneg_room nonneg_rest).
  - destruct (Z.leb_spec (move r) room) as [fits|over].
    + pose proof (IH (room - move r) ltac:(lia) nonneg_rest). lia.
    + exact (IH room nonneg_room nonneg_rest).
Qed.

Lemma sum_of_le : forall f g runs,
  (forall r, In r runs -> f r <= g r) -> sum_of f runs <= sum_of g runs.
Proof.
  intros f g runs each. induction runs as [|r rest IH]; simpl; [lia|].
  assert (f r <= g r) by (apply each; left; reflexivity).
  assert (sum_of f rest <= sum_of g rest).
  { apply IH. intros r' inside. apply each. right. exact inside. }
  lia.
Qed.

Lemma sum_of_bounded : forall f runs cap,
  (forall r, In r runs -> f r <= cap) -> sum_of f runs <= Z.of_nat (length runs) * cap.
Proof.
  intros f runs cap each. induction runs as [|r rest IH].
  - simpl. lia.
  - change (length (r :: rest)) with (S (length rest)).
    rewrite Nat2Z.inj_succ, Z.mul_succ_l. simpl.
    assert (f r <= cap) by (apply each; left; reflexivity).
    assert (sum_of f rest <= Z.of_nat (length rest) * cap).
    { apply IH. intros r' inside. apply each. right. exact inside. }
    lia.
Qed.

Lemma sum_of_nonneg : forall f runs,
  (forall r, In r runs -> 0 <= f r) -> 0 <= sum_of f runs.
Proof.
  intros f runs each. induction runs as [|r rest IH]; simpl; [lia|].
  assert (0 <= f r) by (apply each; left; reflexivity).
  assert (0 <= sum_of f rest).
  { apply IH. intros r' inside. apply each. right. exact inside. }
  lia.
Qed.

Theorem cumulative_no_overdraw : forall balance runs,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  outflow balance runs <= balance.
Proof.
  intros balance runs some within each.
  assert (0 < Z.of_nat (length runs)) as positive.
  { destruct runs as [|r rest]; [contradiction|]. simpl. lia. }
  assert (sum_of charge runs <= held runs) as charges.
  { apply sum_of_le. intros r inside. specialize (each r inside). lia. }
  assert (sum_of draw runs <= free balance runs) as draws.
  { eapply Z.le_trans.
    - apply (sum_of_bounded draw runs (free balance runs / Z.of_nat (length runs))).
      intros r inside. specialize (each r inside). lia.
    - apply Z.mul_div_le. exact positive. }
  assert (0 <= sum_of draw runs) as nonneg_draws.
  { apply sum_of_nonneg. intros r inside. specialize (each r inside). lia. }
  pose proof (fit_moves_within_room runs (free balance runs - sum_of draw runs)
                ltac:(lia) ltac:(intros r inside; specialize (each r inside); lia))
    as kept.
  unfold outflow, free in *. lia.
Qed.

(** ** Negative controls *)

Definition still (commit charge move draw : Z) : run :=
  {| commit := commit; charge := charge; move := move; draw := draw; conflicted := false |}.

(** The one-payer rule of ca-canary: at most one kept run moves from W, and
    the owner draws are not counted against the kept moves. *)
Fixpoint one_payer_moves (debited : bool) (runs : list run) : Z :=
  match runs with
  | [] => 0
  | r :: rest =>
      if conflicted r then one_payer_moves debited rest
      else if (0 <? move r) && debited then one_payer_moves debited rest
      else move r + one_payer_moves (debited || (0 <? move r)) rest
  end.

Definition one_payer_outflow (runs : list run) : Z :=
  sum_of charge runs + sum_of draw runs + one_payer_moves false runs.

(** Balance 3, no commitment; every run draws 1 (free / 3) and the third
    run moves 1. *)
Definition three_drawers_one_mover : list run :=
  [still 0 0 0 1; still 0 0 0 1; still 0 0 1 1].

Theorem nc_one_payer_overdraws :
  one_payer_outflow three_drawers_one_mover = 4 /\
  3 < one_payer_outflow three_drawers_one_mover /\
  outflow 3 three_drawers_one_mover = 3.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** The rule that admits only the owner draws cumulatively keeps every
    move. *)
Definition draws_only_outflow (runs : list run) : Z :=
  sum_of charge runs + sum_of draw runs +
  sum_of (fun r => if conflicted r then 0 else move r) runs.

(** Balance 2, no commitment; each run draws 1 (free / 2) and the first run
    moves 1. *)
Definition two_drawers_one_mover : list run := [still 0 0 1 1; still 0 0 0 1].

Theorem nc_draws_only_overdraws :
  draws_only_outflow two_drawers_one_mover = 3 /\
  2 < draws_only_outflow two_drawers_one_mover /\
  outflow 2 two_drawers_one_mover = 2.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** Reachability witness: with balance 4 and no commitment, the third run
    draws 1 and the first two runs move 1 each. Decision 49 keeps both
    moves, which the one-payer rule cannot. *)
Definition two_movers_one_drawer : list run := [still 0 0 1 0; still 0 0 1 0; still 0 0 0 1].

Theorem cumulative_keeps_two_movers_and_a_drawer :
  fit_moves (free 4 two_movers_one_drawer - sum_of draw two_movers_one_drawer)
            two_movers_one_drawer = 2 /\
  one_payer_moves false two_movers_one_drawer = 1 /\
  outflow 4 two_movers_one_drawer = 3.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** The close (risk K10 of the step-5 design) *)

(** The moves that Decision 49 keeps. *)
Definition kept_moves (balance : Z) (runs : list run) : Z :=
  fit_moves (free balance runs - sum_of draw runs) runs.

(** The close's room on W after the Decision 49 scan: [free] less all owner
    draws less the kept moves (CloseBudgets of the step-5 design, S7b). *)
Definition close_room (balance : Z) (runs : list run) : Z :=
  free balance runs - sum_of draw runs - kept_moves balance runs.

(** The outflow of W with the close's draws on W. *)
Definition outflow_with_close (balance : Z) (runs : list run) (close : Z) : Z :=
  outflow balance runs + close.

(** The owner draws of the runs fit [free], since each is at most
    [free / n]. *)
Lemma draws_within_free : forall balance runs,
  runs <> [] ->
  (forall r, In r runs -> 0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  0 <= sum_of draw runs <= free balance runs.
Proof.
  intros balance runs some each.
  assert (0 < Z.of_nat (length runs)) as positive.
  { destruct runs as [|r rest]; [contradiction|]. simpl. lia. }
  split.
  - apply sum_of_nonneg. intros r inside. specialize (each r inside). lia.
  - eapply Z.le_trans.
    + apply (sum_of_bounded draw runs (free balance runs / Z.of_nat (length runs))).
      intros r inside. specialize (each r inside). lia.
    + apply Z.mul_div_le. exact positive.
Qed.

(** The close's room is never negative, so the subtraction of the room never
    underflows. *)
Theorem close_room_nonneg : forall balance runs,
  runs <> [] ->
  (forall r, In r runs ->
     0 <= move r /\ 0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  0 <= close_room balance runs.
Proof.
  intros balance runs some each.
  pose proof (draws_within_free balance runs some
                ltac:(intros r inside; specialize (each r inside); lia)) as draws.
  pose proof (fit_moves_within_room runs (free balance runs - sum_of draw runs)
                ltac:(lia) ltac:(intros r inside; specialize (each r inside); lia))
    as kept.
  unfold close_room, kept_moves. lia.
Qed.

(** A close that draws at most its room never overdraws W. *)
Theorem close_no_overdraw : forall balance runs close,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  0 <= close <= close_room balance runs ->
  outflow_with_close balance runs close <= balance.
Proof.
  intros balance runs close some within each closing.
  assert (sum_of charge runs <= held runs) as charges.
  { apply sum_of_le. intros r inside. specialize (each r inside). lia. }
  unfold outflow_with_close, outflow, close_room, kept_moves, free in *. lia.
Qed.

(** ** Negative control and witness of the close *)

(** The close funding of ca-canary 3c5d4fe4c (surface.rs,
    [CloseFunding::limit]; executor.rs, [close_gate]): [free] less the
    runs' holds, at least 0. The holds are the owner draws here. The kept
    moves are not subtracted. *)
Definition close_room_ignoring_moves (balance : Z) (runs : list run) : Z :=
  Z.max 0 (free balance runs - sum_of draw runs).

(** The close funding of ca-canary overdraws W exactly when the kept moves
    exceed the commitments that the client charges leave unused. *)
Theorem close_ignoring_moves_overdraws_iff : forall balance runs,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  (balance < outflow_with_close balance runs (close_room_ignoring_moves balance runs) <->
   held runs - sum_of charge runs < kept_moves balance runs).
Proof.
  intros balance runs some within each.
  pose proof (draws_within_free balance runs some
                ltac:(intros r inside; specialize (each r inside); lia)) as draws.
  assert (close_room_ignoring_moves balance runs = free balance runs - sum_of draw runs)
    as unsaturated.
  { unfold close_room_ignoring_moves. apply Z.max_r. lia. }
  rewrite unsaturated.
  unfold outflow_with_close, outflow, kept_moves, free in *. lia.
Qed.

(** The counterexample that lane I suspected: balance 2, no commitment, one
    run moves 2 and draws nothing. Decision 49 keeps the move. The close
    room of ca-canary is 2, and a close that draws it makes the outflow 4.
    The close room of the step-5 design is 0. *)
Definition one_mover_of_two : list run := [still 0 0 2 0].

Theorem nc_close_ignores_moves_overdraws :
  kept_moves 2 one_mover_of_two = 2 /\
  close_room_ignoring_moves 2 one_mover_of_two = 2 /\
  outflow_with_close 2 one_mover_of_two
    (close_room_ignoring_moves 2 one_mover_of_two) = 4 /\
  2 < outflow_with_close 2 one_mover_of_two
        (close_room_ignoring_moves 2 one_mover_of_two) /\
  close_room 2 one_mover_of_two = 0.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** Reachability witness: balance 4, no commitment; the third run moves 1
    and draws 1. Decision 49 keeps the move, the close's room is 2, and a
    close that draws its room brings the outflow to the balance. *)
Definition mover_and_drawer : list run :=
  [still 0 0 0 0; still 0 0 0 0; still 0 0 1 1].

Theorem close_draws_after_a_move_and_a_draw :
  kept_moves 4 mover_and_drawer = 1 /\
  sum_of draw mover_and_drawer = 1 /\
  close_room 4 mover_and_drawer = 2 /\
  outflow_with_close 4 mover_and_drawer (close_room 4 mover_and_drawer) = 4.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** Moves during the close (risk K10, review round 1, finding 3) *)

(** How a native move out of W during the close reads the close's holds
    on W. *)
Inductive move_hold :=
  | HoldUpfront
  | HoldAsMade
  | NoHold.

(** A step of the close: an owner draw on W or a native move out of W. *)
Inductive close_step :=
  | CloseDraw (amount : Z)
  | CloseMove (amount : Z).

(** The close's draws on W held so far and the close's moves out of W. *)
Record close_state := {
  close_held : Z;
  close_moved : Z
}.

Definition close_start : close_state := {| close_held := 0; close_moved := 0 |}.

(** The largest move that a rule admits from the live balance [live].
    [HoldUpfront] is the upfront hold of the step-5 design (S7b): W is
    held at its whole room when the close starts. [HoldAsMade] is the rule
    of review round 1: only the close draws made so far are held.
    [NoHold] is the close of ca-canary 3c5d4fe4c and the escrow natives:
    a move reads no close hold. *)
Definition move_room (rule : move_hold) (live held room : Z) : Z :=
  match rule with
  | HoldUpfront => live - Z.max held room
  | HoldAsMade => live - held
  | NoHold => live
  end.

(** One step of the close. [draws] is false for an escrow wallet, which
    owns no seal, so the close draws nothing from it. [room] is the
    close's room and [live] is the live balance of W when the close
    starts. A refused step changes nothing: a refused native move is a
    soft reply, so it does not fail the close. *)
Definition close_step_apply (rule : move_hold) (draws : bool) (room live : Z)
    (state : close_state) (step : close_step) : close_state :=
  match step with
  | CloseDraw amount =>
      if draws && (0 <? amount) && (close_held state + amount <=? room)
      then {| close_held := close_held state + amount;
              close_moved := close_moved state |}
      else state
  | CloseMove amount =>
      if (0 <? amount) &&
         (amount <=? move_room rule (live - close_moved state) (close_held state) room)
      then {| close_held := close_held state;
              close_moved := close_moved state + amount |}
      else state
  end.

Definition close_run (rule : move_hold) (draws : bool) (room live : Z)
    (steps : list close_step) : close_state :=
  fold_left (close_step_apply rule draws room live) steps close_start.

(** The live balance of W when the close starts: the balance less what
    the runs paid and moved. The run reservations are released before the
    close. *)
Definition live_after_runs (balance : Z) (runs : list run) : Z :=
  balance - outflow balance runs.

Definition close_after (rule : move_hold) (draws : bool) (balance : Z)
    (runs : list run) (steps : list close_step) : close_state :=
  close_run rule draws (close_room balance runs) (live_after_runs balance runs) steps.

(** The outflow of W with the close's draws and the close's moves. *)
Definition outflow_after_close (rule : move_hold) (draws : bool) (balance : Z)
    (runs : list run) (steps : list close_step) : Z :=
  outflow balance runs + close_held (close_after rule draws balance runs steps) +
  close_moved (close_after rule draws balance runs steps).

(** The close is short when, at apply_close_draws, the live balance of W
    does not cover the held close draws. A short close voids the block
    (CloseFailed). *)
Definition close_short (rule : move_hold) (draws : bool) (balance : Z)
    (runs : list run) (steps : list close_step) : bool :=
  live_after_runs balance runs - close_moved (close_after rule draws balance runs steps)
    <? close_held (close_after rule draws balance runs steps).

(** The close's room fits the live balance of W when the close starts:
    the difference is the part of the commitments that the client charges
    did not use. *)
Lemma close_room_within_live : forall balance runs,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  0 <= close_room balance runs <= live_after_runs balance runs.
Proof.
  intros balance runs some within each.
  pose proof (close_room_nonneg balance runs some
                ltac:(intros r inside; specialize (each r inside); lia)) as room_nonneg.
  assert (sum_of charge runs <= held runs) as charges.
  { apply sum_of_le. intros r inside. specialize (each r inside). lia. }
  split; [exact room_nonneg|].
  unfold close_room, live_after_runs, outflow, kept_moves, free in *. lia.
Qed.

(** Under the upfront hold, each step keeps the held close draws within
    the room and the close's moves within the live balance less the
    room. *)
Lemma upfront_step_keeps_bounds : forall draws room live state step,
  0 <= close_held state <= room ->
  0 <= close_moved state <= live - room ->
  0 <= close_held (close_step_apply HoldUpfront draws room live state step) <= room /\
  0 <= close_moved (close_step_apply HoldUpfront draws room live state step) <= live - room.
Proof.
  intros draws room live [held_draws moved_out] step held_bounds moved_bounds.
  cbn [close_held close_moved] in held_bounds, moved_bounds.
  destruct step as [amount | amount]; unfold close_step_apply, move_room;
    cbn [close_held close_moved].
  - match goal with |- context [if ?c then _ else _] => destruct c eqn:admitted end;
      cbn [close_held close_moved].
    + apply andb_prop in admitted as [admitted fits].
      apply andb_prop in admitted as [_ positive].
      apply Z.ltb_lt in positive. apply Z.leb_le in fits. lia.
    + lia.
  - pose proof (Z.le_max_r held_draws room) as above_room.
    match goal with |- context [if ?c then _ else _] => destruct c eqn:admitted end;
      cbn [close_held close_moved].
    + apply andb_prop in admitted as [positive fits].
      apply Z.ltb_lt in positive. apply Z.leb_le in fits. lia.
    + lia.
Qed.

Lemma upfront_run_keeps_bounds : forall draws room live steps state,
  0 <= close_held state <= room ->
  0 <= close_moved state <= live - room ->
  0 <= close_held (fold_left (close_step_apply HoldUpfront draws room live) steps state)
    <= room /\
  0 <= close_moved (fold_left (close_step_apply HoldUpfront draws room live) steps state)
    <= live - room.
Proof.
  intros draws room live steps.
  induction steps as [|step rest IH]; intros state held_bounds moved_bounds.
  - cbn [fold_left]. lia.
  - cbn [fold_left].
    destruct (upfront_step_keeps_bounds draws room live state step held_bounds moved_bounds)
      as [next_held next_moved].
    exact (IH _ next_held next_moved).
Qed.

Lemma upfront_close_bounds : forall draws balance runs steps,
  0 <= close_room balance runs <= live_after_runs balance runs ->
  0 <= close_held (close_after HoldUpfront draws balance runs steps)
    <= close_room balance runs /\
  0 <= close_moved (close_after HoldUpfront draws balance runs steps)
    <= live_after_runs balance runs - close_room balance runs.
Proof.
  intros draws balance runs steps room_bounds.
  unfold close_after, close_run.
  apply upfront_run_keeps_bounds; cbn [close_start close_held close_moved]; lia.
Qed.

(** NoOverdraw under the upfront hold: for any order of close draws and
    moves, the client charges, the owner draws, the kept moves, the
    close's draws and the close's moves never exceed the pre-state balance
    of W. *)
Theorem upfront_close_no_overdraw : forall draws balance runs steps,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  outflow_after_close HoldUpfront draws balance runs steps <= balance.
Proof.
  intros draws balance runs steps some within each.
  pose proof (close_room_within_live balance runs some within each) as room_bounds.
  destruct (upfront_close_bounds draws balance runs steps room_bounds)
    as [held_bounds moved_bounds].
  unfold outflow_after_close. unfold live_after_runs in room_bounds, moved_bounds. lia.
Qed.

(** CloseNeverShort under the upfront hold: at apply_close_draws, the live
    balance of W covers the held close draws, so the close is never
    void. *)
Theorem upfront_close_never_short : forall draws balance runs steps,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  close_short HoldUpfront draws balance runs steps = false.
Proof.
  intros draws balance runs steps some within each.
  pose proof (close_room_within_live balance runs some within each) as room_bounds.
  destruct (upfront_close_bounds draws balance runs steps room_bounds)
    as [held_bounds moved_bounds].
  unfold close_short. apply Z.ltb_ge. lia.
Qed.

(** ** An escrow wallet during the close *)

(** The close draws nothing from an escrow wallet, so each step keeps the
    held close draws at 0 and the close's moves within the live balance,
    even when the moves read no close hold. *)
Lemma escrow_step_keeps_bounds : forall room live state step,
  close_held state = 0 ->
  0 <= close_moved state <= live ->
  close_held (close_step_apply NoHold false room live state step) = 0 /\
  0 <= close_moved (close_step_apply NoHold false room live state step) <= live.
Proof.
  intros room live [held_draws moved_out] step no_draws moved_bounds.
  cbn [close_held close_moved] in no_draws, moved_bounds.
  destruct step as [amount | amount]; unfold close_step_apply, move_room;
    cbn [close_held close_moved].
  - match goal with |- context [if ?c then _ else _] => destruct c eqn:admitted end;
      cbn [close_held close_moved].
    + cbn in admitted. discriminate admitted.
    + lia.
  - match goal with |- context [if ?c then _ else _] => destruct c eqn:admitted end;
      cbn [close_held close_moved].
    + apply andb_prop in admitted as [positive fits].
      apply Z.ltb_lt in positive. apply Z.leb_le in fits. lia.
    + lia.
Qed.

Lemma escrow_run_keeps_bounds : forall room live steps state,
  close_held state = 0 ->
  0 <= close_moved state <= live ->
  close_held (fold_left (close_step_apply NoHold false room live) steps state) = 0 /\
  0 <= close_moved (fold_left (close_step_apply NoHold false room live) steps state) <= live.
Proof.
  intros room live steps.
  induction steps as [|step rest IH]; intros state no_draws moved_bounds.
  - cbn [fold_left]. lia.
  - cbn [fold_left].
    destruct (escrow_step_keeps_bounds room live state step no_draws moved_bounds)
      as [next_held next_moved].
    exact (IH _ next_held next_moved).
Qed.

Lemma escrow_close_bounds : forall balance runs steps,
  0 <= live_after_runs balance runs ->
  close_held (close_after NoHold false balance runs steps) = 0 /\
  0 <= close_moved (close_after NoHold false balance runs steps)
    <= live_after_runs balance runs.
Proof.
  intros balance runs steps live_nonneg.
  unfold close_after, close_run.
  apply escrow_run_keeps_bounds; cbn [close_start close_held close_moved]; lia.
Qed.

(** NoOverdraw for an escrow wallet: when the close does not draw on W,
    the moves of W during the close keep the outflow within the pre-state
    balance, even when they read no close hold. *)
Theorem escrow_close_no_overdraw : forall balance runs steps,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  outflow_after_close NoHold false balance runs steps <= balance.
Proof.
  intros balance runs steps some within each.
  pose proof (cumulative_no_overdraw balance runs some within each) as runs_fit.
  destruct (escrow_close_bounds balance runs steps ltac:(unfold live_after_runs; lia))
    as [no_draws moved_bounds].
  unfold outflow_after_close. unfold live_after_runs in moved_bounds. lia.
Qed.

(** CloseNeverShort for an escrow wallet: the close holds no draw on W, so
    it is never short. *)
Theorem escrow_close_never_short : forall balance runs steps,
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= charge r <= commit r /\ 0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  close_short NoHold false balance runs steps = false.
Proof.
  intros balance runs steps some within each.
  pose proof (cumulative_no_overdraw balance runs some within each) as runs_fit.
  destruct (escrow_close_bounds balance runs steps ltac:(unfold live_after_runs; lia))
    as [no_draws moved_bounds].
  unfold close_short. apply Z.ltb_ge. lia.
Qed.

(** ** Negative controls of the moves during the close *)

(** Balance 2, no commitment; one run draws 1. The close's room is 1 and
    the live balance is 1. Under the rule of review round 1, a move of 1
    before the close draw is admitted, the close then draws 1, and the
    live balance 0 is short of the held draw 1: the close is void, and
    the outflow 3 exceeds the balance. The upfront hold refuses the
    move. *)
Definition one_drawer : list run := [still 0 0 0 1].

Definition move_then_draw : list close_step := [CloseMove 1; CloseDraw 1].

Theorem nc_close_holds_as_made_comes_up_short :
  close_after HoldAsMade true 2 one_drawer move_then_draw =
    {| close_held := 1; close_moved := 1 |} /\
  close_short HoldAsMade true 2 one_drawer move_then_draw = true /\
  outflow_after_close HoldAsMade true 2 one_drawer move_then_draw = 3 /\
  2 < outflow_after_close HoldAsMade true 2 one_drawer move_then_draw /\
  close_after HoldUpfront true 2 one_drawer move_then_draw =
    {| close_held := 1; close_moved := 0 |} /\
  close_short HoldUpfront true 2 one_drawer move_then_draw = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** Balance 2, no commitment; one run draws nothing. The close's room is
    2. In the close of ca-canary 3c5d4fe4c, the close draws 1, and a move
    of 2 that reads no hold is admitted: the outflow 3 exceeds the
    balance, and the close is short. The upfront hold refuses the
    move. *)
Definition idle_run : list run := [still 0 0 0 0].

Definition draw_then_move : list close_step := [CloseDraw 1; CloseMove 2].

Theorem nc_close_moves_read_no_hold_overdraws :
  close_after NoHold true 2 idle_run draw_then_move =
    {| close_held := 1; close_moved := 2 |} /\
  outflow_after_close NoHold true 2 idle_run draw_then_move = 3 /\
  2 < outflow_after_close NoHold true 2 idle_run draw_then_move /\
  close_short NoHold true 2 idle_run draw_then_move = true /\
  close_after HoldUpfront true 2 idle_run draw_then_move =
    {| close_held := 1; close_moved := 0 |} /\
  close_short HoldUpfront true 2 idle_run draw_then_move = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** The escrow exemption without its premise: the close draws 2 on an
    escrow wallet of balance 2, whose move of 2 reads no close hold. The
    outflow 4 exceeds the balance, and the close is short. This is the
    rule [NoHold] with close draws, as in the close of ca-canary
    3c5d4fe4c. Without the close draw, the same move keeps the outflow at
    the balance. *)
Definition draw_all_then_move_all : list close_step := [CloseDraw 2; CloseMove 2].

Theorem nc_escrow_with_a_close_draw_overdraws :
  close_after NoHold true 2 idle_run draw_all_then_move_all =
    {| close_held := 2; close_moved := 2 |} /\
  outflow_after_close NoHold true 2 idle_run draw_all_then_move_all = 4 /\
  2 < outflow_after_close NoHold true 2 idle_run draw_all_then_move_all /\
  close_short NoHold true 2 idle_run draw_all_then_move_all = true /\
  close_after NoHold false 2 idle_run draw_all_then_move_all =
    {| close_held := 0; close_moved := 2 |} /\
  outflow_after_close NoHold false 2 idle_run draw_all_then_move_all = 2 /\
  close_short NoHold false 2 idle_run draw_all_then_move_all = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** The client charge from the lanes (round 3)

    Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
    5, round 3; Plan agent A, F3 (4)). [cumulative_no_overdraw] assumes that
    the client charge of each run is at most its commitment. The corollary
    below derives that premise from the lane_payers rule of FirstComeGate:
    the gate commits on W the price of the run times the share of W, and the
    run is charged on W by its outcome (Plan agent A, F3 (1)):
    - a charged run (Completed or Conflicted) with a complete estimate: the
      share is [FirstComeGate.committed_share], the per-lane check holds,
      the region count [FirstComeGate.once] is at most the reservation
      delta, and the charge is the price times the client usage of W;
    - a charged run with an incomplete estimate: the share is delta, the
      region count is at most delta, and the charge is the price times the
      client usage of W;
    - a failed run is debited exactly its commitment;
    - a CertificateOverrun charges no one.
    Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration
    verdict): the run bound counts each region once, and the gate and
    settlement count each payer once, so the premises are once <= delta and
    mult <= 1 (they were kappa <= delta and mult <= units). *)
Definition charged_from_lanes (price : Z) (lanes : list FirstComeGate.lane) (delta : Z)
    (r : run) : Prop :=
  (commit r = price * FirstComeGate.committed_share lanes delta /\
   (forall s, In s lanes ->
      0 <= FirstComeGate.usage s <= FirstComeGate.layer s /\
      0 <= FirstComeGate.mult s <= 1) /\
   FirstComeGate.once lanes <= delta /\
   charge r = price * FirstComeGate.client_usage lanes) \/
  (commit r = price * delta /\
   (forall s, In s lanes ->
      0 <= FirstComeGate.usage s /\ 0 <= FirstComeGate.mult s <= 1) /\
   FirstComeGate.once lanes <= delta /\
   charge r = price * FirstComeGate.client_usage lanes) \/
  charge r = commit r \/
  charge r = 0.

Lemma lane_charge_within_commit : forall price lanes delta r,
  0 <= price -> 0 <= commit r ->
  charged_from_lanes price lanes delta r ->
  0 <= charge r <= commit r.
Proof.
  intros price lanes delta r nonneg_price nonneg_commit outcome.
  destruct outcome as [[committed [bounds [reserved charged]]]
                      |[[committed [bounds [reserved charged]]]|[failed|overrun]]].
  - pose proof (FirstComeGate.client_charge_within_share lanes delta bounds reserved)
      as within_share.
    assert (0 <= FirstComeGate.client_usage lanes) as nonneg_usage.
    { apply FirstComeGate.client_usage_nonneg.
      intros s inside. specialize (bounds s inside). lia. }
    rewrite charged, committed. split.
    + apply Z.mul_nonneg_nonneg; lia.
    + apply Z.mul_le_mono_nonneg_l; lia.
  - pose proof (FirstComeGate.client_charge_within_reservation lanes delta bounds reserved)
      as within_reservation.
    assert (0 <= FirstComeGate.client_usage lanes) as nonneg_usage.
    { apply FirstComeGate.client_usage_nonneg.
      intros s inside. specialize (bounds s inside). lia. }
    rewrite charged, committed. split.
    + apply Z.mul_nonneg_nonneg; lia.
    + apply Z.mul_le_mono_nonneg_l; lia.
  - lia.
  - lia.
Qed.

(** The corollary: with each run charged from its lanes, the client
    charges, the owner draws and the kept moves never exceed the pre-state
    balance of W. Each run has its own price, lanes and reservation. *)
Theorem cumulative_no_overdraw_from_lanes :
  forall balance runs (price_of : run -> Z) (lanes_of : run -> list FirstComeGate.lane)
         (delta_of : run -> Z),
  runs <> [] ->
  held runs <= balance ->
  (forall r, In r runs ->
     0 <= price_of r /\ 0 <= commit r /\
     charged_from_lanes (price_of r) (lanes_of r) (delta_of r) r /\
     0 <= move r /\
     0 <= draw r <= free balance runs / Z.of_nat (length runs)) ->
  outflow balance runs <= balance.
Proof.
  intros balance runs price_of lanes_of delta_of some within each.
  apply cumulative_no_overdraw; [exact some | exact within |].
  intros r inside.
  destruct (each r inside) as [nonneg_price [nonneg_commit [outcome [nonneg_move drawn]]]].
  split; [|split; [exact nonneg_move | exact drawn]].
  exact (lane_charge_within_commit (price_of r) (lanes_of r) (delta_of r) r
           nonneg_price nonneg_commit outcome).
Qed.

(** N7 (round 3): a client charge above its commitment overdraws W. The
    gate that commits a repeated component once commits 1 on wallet a for
    the unfunded lane a (x) a of FirstComeGate N6, at price 1 and with the
    reservation 2, while the run charges a its multiplicity times its usage,
    2. With the balance 1, the commitment fits, and the outflow is 2. *)
Definition dedup_commit_multiplicity_charge : run :=
  still (FirstComeGate.committed_share
           (map FirstComeGate.dedup_lane [FirstComeGate.lane_a_tensor_a]) 2)
        (FirstComeGate.client_usage [FirstComeGate.lane_a_tensor_a]) 0 0.

Theorem nc_charge_above_commit_overdraws :
  held [dedup_commit_multiplicity_charge] = 1 /\
  commit dedup_commit_multiplicity_charge = 1 /\
  charge dedup_commit_multiplicity_charge = 2 /\
  commit dedup_commit_multiplicity_charge < charge dedup_commit_multiplicity_charge /\
  outflow 1 [dedup_commit_multiplicity_charge] = 2 /\
  1 < outflow 1 [dedup_commit_multiplicity_charge].
Proof. vm_compute. repeat split; reflexivity. Qed.
