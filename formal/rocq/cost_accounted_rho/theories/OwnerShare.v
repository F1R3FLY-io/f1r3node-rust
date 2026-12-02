(** * OwnerShare: the owner share of a wallet among the runs of one block

    Model M2 of the ca-canary merge of 2026-11-25 (DR-139). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/OwnerShare.tla.

    A firing of stored code draws on the wallet W of its seal owner. Its bound
    is held against W until its run ends (f1r3lang-cost-accounting.tex,
    "Stored code and firings"). The n admitted runs of a block run
    concurrently from the pre-state root R0. Each run may hold at most
    free(W)/n, where free(W) is the balance of W at R0 less the gate's
    commitments on W, so the runs together never overdraw W (Decisions 125,
    126 and 129; casper/src/rust/v6/surface.rs, [EnvelopeFunding::limit]).
    A firing whose bound does not fit does not fire.

    Runs are numbered 0 .. n-1. A play is any interleaving of hold requests
    [(run, bound)]; the fold grants a request when the run's holds plus the
    bound stay within the run's budget.

    The module proves, with no axiom:
    - [fold_holds_within_budget]: in every interleaving, each run holds at
      most its budget;
    - [owner_no_overdraft]: in every interleaving, the holds of all runs
      together stay within free(W) when the budget is free(W)/n;
    - [share_fixed_at_r0]: the budget of every request of every interleaving
      is free(W)/n, so play and replay test alike.
    Two proved negative controls refute two wrong rules: a sequential cap
    (DR-135's R_{i-1} cap) under concurrent runs overdraws W, and a budget
    from the live free amount differs between two interleavings. *)

From Stdlib Require Import ZArith Lia Lists.List Arith.PeanoNat.
Import ListNotations.

Open Scope Z_scope.

Definition holds := nat -> Z.

Definition no_holds : holds := fun _ => 0.

Definition add_hold (held : holds) (run : nat) (bound : Z) : holds :=
  fun r => if Nat.eqb r run then held r + bound else held r.

(** One hold request with the budget given by [budget]: the request fires
    when the run's holds plus the bound stay within the budget. *)
Definition request (budget : holds -> nat -> Z) (held : holds) (event : nat * Z) : holds :=
  let (run, bound) := event in
  if held run + bound <=? budget held run then add_hold held run bound else held.

Definition play (budget : holds -> nat -> Z) (held : holds) (events : list (nat * Z)) : holds :=
  fold_left (request budget) events held.

(** The budget of the merged design: free(W)/n of R0, for every run. *)
Definition fixed_share (free0 : Z) (n : nat) : holds -> nat -> Z :=
  fun _ _ => free0 / Z.of_nat n.

(** ** Each run holds at most its budget *)

Lemma request_within : forall cap held event,
  0 <= snd event ->
  (forall r, 0 <= held r <= cap) ->
  (forall r, 0 <= request (fun _ _ => cap) held event r <= cap).
Proof.
  intros cap held [run bound] nonneg inside r. simpl in nonneg. unfold request.
  destruct (Z.leb_spec (held run + bound) cap) as [fits|over].
  - unfold add_hold. destruct (Nat.eqb_spec r run) as [same|other].
    + subst r. specialize (inside run). lia.
    + exact (inside r).
  - exact (inside r).
Qed.

Theorem fold_holds_within_budget : forall cap events held,
  (forall event, In event events -> 0 <= snd event) ->
  (forall r, 0 <= held r <= cap) ->
  (forall r, 0 <= play (fun _ _ => cap) held events r <= cap).
Proof.
  intros cap events. induction events as [|event rest IH]; intros held nonneg inside r; simpl.
  - exact (inside r).
  - apply IH.
    + intros e inside_rest. apply nonneg. right. exact inside_rest.
    + apply request_within; [apply nonneg; left; reflexivity | exact inside].
Qed.

(** ** No overdraft *)

Definition sum_runs (held : holds) (n : nat) : Z :=
  fold_right Z.add 0 (map held (seq 0 n)).

Lemma sum_runs_bounded : forall held cap n,
  (forall r, held r <= cap) -> sum_runs held n <= Z.of_nat n * cap.
Proof.
  intros held cap n each. unfold sum_runs.
  generalize 0%nat as start.
  induction n as [|n IH]; intros start.
  - simpl. lia.
  - rewrite Nat2Z.inj_succ, Z.mul_succ_l.
    cbn [seq map fold_right].
    specialize (IH (S start)). specialize (each start). lia.
Qed.

Theorem owner_no_overdraft : forall free0 n events,
  (0 < n)%nat -> 0 <= free0 ->
  (forall event, In event events -> 0 <= snd event) ->
  sum_runs (play (fixed_share free0 n) no_holds events) n <= free0.
Proof.
  intros free0 n events positive nonneg_free nonneg_bounds.
  assert (0 <= free0 / Z.of_nat n) as nonneg_share.
  { apply Z.div_pos; lia. }
  assert (forall r, 0 <= play (fixed_share free0 n) no_holds events r <= free0 / Z.of_nat n)
    as each.
  { unfold fixed_share. apply fold_holds_within_budget; [exact nonneg_bounds|].
    intros r. unfold no_holds. lia. }
  eapply Z.le_trans.
  - apply sum_runs_bounded. intros r. apply (each r).
  - apply Z.mul_div_le. lia.
Qed.

(** ** The share is fixed at R0 *)

(** The budgets that the requests of a play test. *)
Fixpoint budgets_seen (budget : holds -> nat -> Z) (held : holds) (events : list (nat * Z))
  : list Z :=
  match events with
  | [] => []
  | (run, bound) :: rest =>
      budget held run :: budgets_seen budget (request budget held (run, bound)) rest
  end.

Theorem share_fixed_at_r0 : forall free0 n events held,
  Forall (fun seen => seen = free0 / Z.of_nat n) (budgets_seen (fixed_share free0 n) held events).
Proof.
  intros free0 n events. induction events as [|[run bound] rest IH]; intros held; simpl.
  - constructor.
  - constructor; [reflexivity | apply IH].
Qed.

(** ** Negative controls *)

(** N1: a sequential cap under concurrent runs. Both runs start together at
    R0, so each one caps its holds at all of free(W) = 4. Each holds 4, and
    the holds sum to 8. The fixed share of 2 lets each hold only 2. *)
Theorem nc_sequential_cap_overdraws :
  sum_runs (play (fun _ _ => 4) no_holds [(0%nat, 4); (1%nat, 4)]) 2 = 8 /\
  sum_runs (play (fixed_share 4 2) no_holds [(0%nat, 4); (1%nat, 4)]) 2 = 0 /\
  sum_runs (play (fixed_share 4 2) no_holds [(0%nat, 2); (1%nat, 2)]) 2 = 4.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** The budget that divides the live free amount by n. *)
Definition live_share (free0 : Z) (n : nat) : holds -> nat -> Z :=
  fun held _ => (free0 - sum_runs held n) / Z.of_nat n.

(** N2: a live budget depends on the interleaving. With free(W) = 4 and two
    runs, the request (1, 1) tests the budget 2 when it comes first and the
    budget 1 after the request (0, 2), so play and replay can test
    differently. The fixed share tests 2 in both orders. *)
Theorem nc_live_free_changes_the_share :
  hd 0 (budgets_seen (live_share 4 2) no_holds [(1%nat, 1); (0%nat, 2)]) = 2 /\
  last (budgets_seen (live_share 4 2) no_holds [(0%nat, 2); (1%nat, 1)]) 0 = 1 /\
  hd 0 (budgets_seen (fixed_share 4 2) no_holds [(1%nat, 1); (0%nat, 2)]) = 2 /\
  last (budgets_seen (fixed_share 4 2) no_holds [(0%nat, 2); (1%nat, 1)]) 0 = 2.
Proof. vm_compute. repeat split; reflexivity. Qed.
