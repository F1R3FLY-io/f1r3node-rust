(** * NativeCellStorage: the stored bytes of the native REV cells

    The model-first check of rule S1a of step 5 of the ca-canary merge
    of 2026-11-25 (DR-139; lane I, step5-design.md, "S1a. Native wallet
    bytes", N1-N6, and risk K14). It is the Rocq version of
    formal/tlaplus/cost_accounted_rho/NativeCellStorage.tla.

    The natives keep REV in cells. A cell is one datum on the wallet
    channel of its owner. The process wallet [WalletP] also has a funder
    ledger: one record for each funder with a nonzero share. A move
    spends from its payer and deposits one cell on its receiver. When
    the receiver is the process, the move credits the share of the
    payer. When the payer is the process, the move draws the shares pro
    rata. The module runs the write functions of the code as steps that
    remove a sub-multiset of the state and put new datums
    ([spend_step], [deposit_step], [credit_step], [draw_step]).

    The rules of the design:
    - N1: a move charges one ProduceIntroduction for each datum in
      written(move) ([written]): the puts of the journal-closed effect
      of the move on an overlay of the state that the call reads, less
      each put that is byte-identical to a datum that the same effect
      removed. The measure of a datum is |channel| + |datum| + 2 * 32
      bytes ([produce_introduction_bytes]).
    - N2: the payer is the resolved region of the call ([resolve]).
    - N3: the charge comes at the call, in play and in replay
      ([call_charge], [play], [replay]). A refused move pays nothing. A
      run that is not kept keeps its charge ([settle_charges]).
    - N5: unmetered contexts and settlement pay nothing.
    - Removals, rewrites and combines credit nothing ([settle_credits]).
    - F9 (round 3 arbitration, added by the ca-canary merge of
      2026-11-25): the journal-closed metered moves are the moves of the
      close. A move of the close charges written(move) on the pre-state
      of the close, for this move alone ([close_charges] with
      [PreStateRule]). The rule before F9 measured it on the state that
      the move reads ([ReadStateOverlayRule]).
    - Rule A (model 6.5, added by the ca-canary merge of 2026-11-28; the
      case 2 arbitration record, C2-1 and C2-3): in the close, a move
      whose dry run on closePre refuses is refused, and every other move
      runs live and pays written(move) on closePre
      ([close_charges_pre_live], [close_final_pre_live]). The rule before
      Rule A accepted every move that fits the live state and charged
      nothing when the dry run refused ([close_charges_live_only]).
    - F6 (recording format V4, added by the ca-canary merge of
      2026-11-25): a user run has the rows of its native operation
      journal and a user log. Each datum of the charge of a call is its
      own row, which completes with [NativeStored], has width 0 and logs
      no event ([run_rows], [run_log], [bind_trace]).

    The module proves, with no axiom:
    - [native_charge_is_canonical_introduction]: the charge of a datum
      is the v1 debit of the canonical introduction event of
      VaultBackedByteAccounting, and the charge of a move is the trace
      debit of one such event for each written datum;
    - [stored_growth_is_written]: for every effect whose steps remove
      only datums that are present, the datums that the state gains are
      exactly written(effect);
    - [native_charge_is_a_function_of_the_call] (ReplayMatchesPlay);
    - [rewrites_and_combines_credit_nothing] (NoRemovalCredit);
    - [residue_call_charges_firing_payer] (ChargedToResolvedRegion);
    - [kept_storage_is_paid] (StoredBytesPaid): after the close, the
      bytes on each channel grow by at most what the moves of the close
      paid on that channel, and a journaled move pays for its written
      content;
    - [close_charge_is_order_free] (ReplayMatchesPlay for the close):
      when the moves of the close leave one wallet and fit its pre-state
      together, the charges of the close are the same for every order of
      the moves, so the close draws of each owner are the same;
    - [close_bytes_paid_per_channel]: the per-channel bound for every
      length of the amounts that is monotone and subadditive (the
      premise that test T14 binds); [amount_bytes_monotone] and
      [amount_bytes_subadditive] show that the binary length of the code
      meets it ([close_bytes_paid_per_channel_binary]);
    - [close_charges_pre_live_eq]: when the moves of the close leave one
      wallet and fit its pre-state together, the close under Rule A is the
      close of F9, so the charges are the same for every order
      ([close_charge_is_order_free_pre_live]);
    - [close_bytes_paid_per_channel_rule_a] (ChannelBytesPaid, A4): under
      Rule A, the per-channel bound holds for every list of moves in every
      order, with no premise on the moves, for every length of the amounts
      that is monotone and subadditive
      ([close_bytes_paid_per_channel_rule_a_binary] for the binary length).
      The calls refuse and returnGrant, the mints and replaceHook are
      outside it; NativeCloseOrder.tla checks the bound for refuse,
      replaceHook and a mint;
    - [not_kept_runs_keep_their_charge] (NotKeptStillCharged);
    - [charge_is_written_content] (ChargeIsWrittenContent and
      UnitContextsFree);
    - [native_store_rows_add_no_events] (NativeStoreRowsLogNoEvent): a
      [NativeStored] row in any slot leaves the result of bind_trace
      unchanged, and the user log of a run has no event of a native
      store;
    - [trace_coverage_with_native_rows] (TraceCoverage): the sum of the
      widths of the rows of a run equals the length of its user log, and
      replay binds every deploy log that continues the user log.

    Eleven proved negative controls refute eleven wrong rules. The first
    ten match the failing configurations of the TLA+ model; the eleventh
    matches the configuration DryRunFailureLive of NativeCloseOrder.tla
    (model 6.5):
    - [nc_unmetered_cells_leave_kept_storage_unpaid] (Unmetered);
    - [nc_unit_valued_cells_charge_no_lane] (UnitPayer);
    - [nc_combine_credit_lowers_the_paid_total] (CombineCredit);
    - [nc_replay_drops_misses_the_play_charges] (ReplayDrops);
    - [nc_settlement_charge_frees_failed_runs] (ChargeAtSettlement);
    - [nc_re_put_charge_exceeds_written_content] (RePutCharged);
    - [nc_deposit_only_leaves_the_remainder_unpaid] (DepositOnly);
    - [nc_read_state_overlay_draws_depend_on_order] (ReadStateOverlay);
    - [nc_stored_native_row_misbinds_the_trace] (NativeStoredWidthOne);
    - [nc_native_store_event_enters_the_user_log] (NativeStoreLogsEvent);
    - [nc_live_only_acceptance_leaves_unpaid_bytes] (DryRunFailureLive).

    Bound to: rholang/src/rust/interpreter/accounting/rev_stack/ops.rs
    (spend_keeping, deposit, combine), funders.rs (write, credit, draw,
    pro_rata) and native.rs (move_rev); casper/src/rust/v6/settle.rs
    (apply, settle_funders); the step-5 design, S1a N1-N6; for F6,
    accounting/native_runtime/checked_operations/trace.rs (width,
    bind_trace) and casper costacc/offered_evidence.rs
    (native_user_event_count); for Rule A,
    rev_stack/store_meter.rs (move_charge), native.rs (handle_close) and
    close_steps.rs (charged_spend). *)

From Stdlib Require Import Arith.PeanoNat Bool.Bool Lists.List Lia.
(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9). *)
From Stdlib Require Import Sorting.Permutation.
From CostAccountedRho Require Import VaultBackedByteAccounting.
Import ListNotations.

(** ** Datums and their bytes *)

Inductive wallet : Type :=
  | WalletA
  | WalletB
  | WalletP.

Definition wallet_eq_dec (x y : wallet) : {x = y} + {x <> y}.
Proof. decide equality. Defined.

Inductive channel : Type :=
  | WalletChannel (owner : wallet)
  | LedgerChannel.

Definition channel_eq_dec (x y : channel) : {x = y} + {x <> y}.
Proof. decide equality. apply wallet_eq_dec. Defined.

Record datum : Type := {
  datum_channel : channel;
  datum_funder : option wallet;
  datum_amount : nat
}.

Definition datum_eq_dec (x y : datum) : {x = y} + {x <> y}.
Proof.
  decide equality;
    first [ apply Nat.eq_dec
          | apply channel_eq_dec
          | decide equality; apply wallet_eq_dec ].
Defined.

Definition cell (owner : wallet) (amount : nat) : datum :=
  {| datum_channel := WalletChannel owner;
     datum_funder := None;
     datum_amount := amount |}.

Definition share_record (funder : wallet) (amount : nat) : datum :=
  {| datum_channel := LedgerChannel;
     datum_funder := Some funder;
     datum_amount := amount |}.

(** The byte length of an amount is its number of binary digits. *)
Definition amount_bytes (amount : nat) : nat := S (Nat.log2 amount).

Definition channel_bytes (c : channel) : nat := 1.

Definition datum_bytes (d : datum) : nat :=
  match datum_channel d with
  | LedgerChannel => 2
  | WalletChannel _ => 1
  end + amount_bytes (datum_amount d).

(** byte_accounting.rs, produce_introduction_charge. *)
Definition produce_introduction_bytes (d : datum) : nat :=
  channel_bytes (datum_channel d) + datum_bytes d + 2 * 32.

Fixpoint bag_bytes (l : list datum) : nat :=
  match l with
  | [] => 0
  | d :: rest => produce_introduction_bytes d + bag_bytes rest
  end.

Definition native_store_event (identity : nat) (d : datum)
  : byte_accounting_event :=
  introduction_event identity (produce_introduction_bytes d) false.

Fixpoint native_store_events (first_identity : nat) (l : list datum)
  : list byte_accounting_event :=
  match l with
  | [] => []
  | d :: rest =>
      native_store_event first_identity d
        :: native_store_events (S first_identity) rest
  end.

Theorem native_charge_is_canonical_introduction :
  (forall identity d,
      quantitative_byte_debit byte_cost_schedule_v1
        (native_store_event identity d) = produce_introduction_bytes d /\
      total_event_debit byte_cost_schedule_v1
        (native_store_event identity d) = produce_introduction_bytes d /\
      event_well_formed (native_store_event identity d)) /\
  (forall l first_identity,
      trace_debit byte_cost_schedule_v1
        (native_store_events first_identity l) = bag_bytes l).
Proof.
  split.
  - intros identity d.
    unfold native_store_event, total_event_debit, comm_execution_debit,
      quantitative_byte_debit, event_well_formed, introduction_event,
      byte_cost_schedule_v1.
    cbn [introduction_rate transfer_rate trace_rate introduction_byte_count
         transfer_participant_bytes committed_trace_byte_count
         byte_event_kind_of sum_nat].
    repeat split; lia.
  - induction l as [| d rest IH]; intros first_identity; cbn [native_store_events trace_debit bag_bytes].
    + reflexivity.
    + rewrite IH.
      unfold native_store_event, total_event_debit, comm_execution_debit,
        quantitative_byte_debit, introduction_event, byte_cost_schedule_v1.
      cbn [introduction_rate transfer_rate trace_rate introduction_byte_count
           transfer_participant_bytes committed_trace_byte_count
           byte_event_kind_of sum_nat].
      lia.
Qed.

(** ** Multisets of datums *)

Definition count (x : datum) (l : list datum) : nat := count_occ datum_eq_dec l x.

Fixpoint remove_one (d : datum) (l : list datum) : list datum :=
  match l with
  | [] => []
  | y :: rest => if datum_eq_dec y d then rest else y :: remove_one d rest
  end.

Fixpoint bag_diff (l r : list datum) : list datum :=
  match r with
  | [] => l
  | d :: rest => bag_diff (remove_one d l) rest
  end.

Lemma count_app :
  forall x l1 l2, count x (l1 ++ l2) = count x l1 + count x l2.
Proof.
  intros x l1 l2. unfold count.
  induction l1 as [| y rest IH]; cbn [app count_occ]; [reflexivity |].
  destruct (datum_eq_dec y x); rewrite IH; reflexivity.
Qed.

Lemma count_remove_one :
  forall x d l,
    count x (remove_one d l) = count x l - (if datum_eq_dec d x then 1 else 0).
Proof.
  intros x d l. unfold count.
  induction l as [| y rest IH]; cbn [remove_one count_occ].
  - reflexivity.
  - destruct (datum_eq_dec y d) as [Hyd | Hyd].
    + subst y. destruct (datum_eq_dec d x); lia.
    + cbn [count_occ]. rewrite IH.
      destruct (datum_eq_dec y x) as [Hyx | Hyx];
        destruct (datum_eq_dec d x) as [Hdx | Hdx]; try lia.
      exfalso. apply Hyd. congruence.
Qed.

Lemma count_bag_diff :
  forall r l x, count x (bag_diff l r) = count x l - count x r.
Proof.
  induction r as [| d rest IH]; intros l x; cbn [bag_diff].
  - unfold count. cbn [count_occ]. lia.
  - rewrite IH, count_remove_one. unfold count. cbn [count_occ].
    destruct (datum_eq_dec d x); lia.
Qed.

Lemma count_filter_le :
  forall x p l, count x (filter p l) <= count x l.
Proof.
  intros x p l. unfold count.
  induction l as [| y rest IH]; cbn [filter count_occ]; [lia |].
  destruct (p y); cbn [count_occ]; destruct (datum_eq_dec y x); lia.
Qed.

(** ** Effects *)

Record step : Type := {
  step_removed : list datum;
  step_added : list datum
}.

Definition no_step : step := {| step_removed := []; step_added := [] |}.

Definition apply_step (view : list datum) (s : step) : list datum :=
  bag_diff view (step_removed s) ++ step_added s.

Fixpoint effect_steps (view : list datum) (fs : list (list datum -> step))
  : list step :=
  match fs with
  | [] => []
  | f :: rest => f view :: effect_steps (apply_step view (f view)) rest
  end.

Fixpoint final_view (view : list datum) (fs : list (list datum -> step))
  : list datum :=
  match fs with
  | [] => view
  | f :: rest => final_view (apply_step view (f view)) rest
  end.

Definition puts (ss : list step) : list datum := flat_map step_added ss.
Definition removes (ss : list step) : list datum := flat_map step_removed ss.

(** N1: written(effect) is the puts, less each put that is byte-identical
    to a removed datum. *)
Definition written (ss : list step) : list datum := bag_diff (puts ss) (removes ss).

Definition removes_present (f : list datum -> step) : Prop :=
  forall view x, count x (step_removed (f view)) <= count x view.

Lemma final_view_counts :
  forall fs view,
    Forall removes_present fs ->
    forall x,
      count x (final_view view fs) + count x (removes (effect_steps view fs))
        = count x view + count x (puts (effect_steps view fs)).
Proof.
  induction fs as [| f rest IH]; intros view Hfs x;
    cbn [final_view effect_steps].
  - reflexivity.
  - inversion Hfs as [| ? ? Hf Hrest]; subst.
    unfold removes, puts. cbn [flat_map].
    rewrite !count_app.
    specialize (IH (apply_step view (f view)) Hrest x).
    unfold removes, puts in IH.
    assert (Hview :
      count x (apply_step view (f view))
        = count x view - count x (step_removed (f view))
          + count x (step_added (f view))).
    { unfold apply_step. rewrite count_app, count_bag_diff. reflexivity. }
    specialize (Hf view x).
    lia.
Qed.

Theorem stored_growth_is_written :
  forall fs view,
    Forall removes_present fs ->
    forall x,
      count x (bag_diff (final_view view fs) view)
        = count x (written (effect_steps view fs)).
Proof.
  intros fs view Hfs x. unfold written.
  rewrite !count_bag_diff.
  pose proof (final_view_counts fs view Hfs x).
  lia.
Qed.

(** ** The write functions of the natives *)

Definition on_channel (c : channel) (d : datum) : bool :=
  if channel_eq_dec (datum_channel d) c then true else false.

Definition cells_of (view : list datum) (owner : wallet) : list datum :=
  filter (on_channel (WalletChannel owner)) view.

Definition ledger_of (view : list datum) : list datum :=
  filter (on_channel LedgerChannel) view.

Fixpoint total (l : list datum) : nat :=
  match l with
  | [] => 0
  | d :: rest => datum_amount d + total rest
  end.

Definition balance (view : list datum) (owner : wallet) : nat :=
  total (cells_of view owner).

(** RevStacks::spend_keeping with keep = 0. *)
Definition spend_step (owner : wallet) (amount : nat) (view : list datum) : step :=
  let cells := cells_of view owner in
  let remaining := total cells - amount in
  if (1 <? length cells) || negb (remaining =? total cells)
  then {| step_removed := cells;
          step_added := if remaining =? 0 then [] else [cell owner remaining] |}
  else no_step.

(** RevStacks::deposit. *)
Definition deposit_step (owner : wallet) (amount : nat) (view : list datum) : step :=
  {| step_removed := []; step_added := [cell owner amount] |}.

Definition is_record_of (funder : wallet) (d : datum) : bool :=
  match datum_funder d with
  | Some g => if wallet_eq_dec g funder then true else false
  | None => false
  end.

Definition share_of (view : list datum) (funder : wallet) : nat :=
  total (filter (is_record_of funder) (ledger_of view)).

Definition ledger_records (share_a share_b : nat) : list datum :=
  (if share_a =? 0 then [] else [share_record WalletA share_a])
    ++ (if share_b =? 0 then [] else [share_record WalletB share_b]).

(** funders::write. *)
Definition write_step (share_a share_b : nat) (view : list datum) : step :=
  {| step_removed := ledger_of view; step_added := ledger_records share_a share_b |}.

(** funders::credit. *)
Definition credit_step (funder : wallet) (amount : nat) (view : list datum) : step :=
  let share_a := share_of view WalletA in
  let share_b := share_of view WalletB in
  match funder with
  | WalletA => write_step (share_a + amount) share_b view
  | WalletB => write_step share_a (share_b + amount) view
  | WalletP => write_step share_a share_b view
  end.

(** funders::pro_rata, the largest-remainder split, for two funders. *)
Definition pro_rata (share_a share_b amount : nat) : nat * nat :=
  let all := share_a + share_b in
  if all =? 0 then (0, 0)
  else
    let x := Nat.min amount all in
    let part_a := (x * share_a) / all in
    let part_b := (x * share_b) / all in
    if x - part_a - part_b =? 0 then (part_a, part_b)
    else if (x * share_b) mod all <=? (x * share_a) mod all
         then (S part_a, part_b)
         else (part_a, S part_b).

(** funders::draw. *)
Definition draw_step (amount : nat) (view : list datum) : step :=
  let share_a := share_of view WalletA in
  let share_b := share_of view WalletB in
  let parts := pro_rata share_a share_b amount in
  write_step (share_a - fst parts) (share_b - snd parts) view.

Record move : Type := {
  move_from : wallet;
  move_to : wallet;
  move_amount : nat
}.

Definition is_process (owner : wallet) : bool :=
  match owner with
  | WalletP => true
  | _ => false
  end.

(** native.rs, move_rev with the journal closed. *)
Definition move_steps (m : move) : list (list datum -> step) :=
  [spend_step (move_from m) (move_amount m);
   deposit_step (move_to m) (move_amount m)]
  ++ (if is_process (move_to m)
      then [credit_step (move_from m) (move_amount m)] else [])
  ++ (if is_process (move_from m) then [draw_step (move_amount m)] else []).

Lemma spend_present : forall owner amount, removes_present (spend_step owner amount).
Proof.
  intros owner amount view x. unfold spend_step.
  match goal with
  | |- context [if ?b then _ else _] => destruct b
  end; cbn [step_removed no_step].
  - apply count_filter_le.
  - unfold count. cbn [count_occ]. lia.
Qed.

Lemma deposit_present : forall owner amount, removes_present (deposit_step owner amount).
Proof.
  intros owner amount view x. unfold deposit_step, count.
  cbn [step_removed count_occ]. lia.
Qed.

Lemma write_present : forall share_a share_b, removes_present (write_step share_a share_b).
Proof.
  intros share_a share_b view x. unfold write_step.
  cbn [step_removed]. apply count_filter_le.
Qed.

Lemma credit_present : forall funder amount, removes_present (credit_step funder amount).
Proof.
  intros funder amount view x. unfold credit_step.
  destruct funder; apply write_present.
Qed.

Lemma draw_present : forall amount, removes_present (draw_step amount).
Proof.
  intros amount view x. unfold draw_step. apply write_present.
Qed.

Lemma move_steps_remove_present :
  forall m, Forall removes_present (move_steps m).
Proof.
  intros m. unfold move_steps.
  apply Forall_app. split.
  - constructor; [apply spend_present |].
    constructor; [apply deposit_present | constructor].
  - apply Forall_app. split.
    + destruct (is_process (move_to m));
        [constructor; [apply credit_present | constructor] | constructor].
    + destruct (is_process (move_from m));
        [constructor; [apply draw_present | constructor] | constructor].
Qed.

Definition move_effect (view : list datum) (m : move) : list step :=
  effect_steps view (move_steps m).

Definition move_written (view : list datum) (m : move) : list datum :=
  written (move_effect view m).

Definition move_final (view : list datum) (m : move) : list datum :=
  final_view view (move_steps m).

(** ** Calls, charges, play and replay *)

Inductive rule : Type :=
  | DesignRule
  | UnmeteredRule
  | UnitPayerRule
  | CombineCreditRule
  | ReplayDropsRule
  | ChargeAtSettlementRule
  | RePutChargedRule
  | DepositOnlyRule.

(** [SystemContext] is unmetered. [DirectRun] is metered with the
    journal closed. [UserRun1] and [UserRun2] are user runs with the
    journal open. *)
Inductive calling_context : Type :=
  | SystemContext
  | DirectRun
  | UserRun1
  | UserRun2.

Inductive seal_kind : Type :=
  | SignedSeal
  | ResidueSeal
  | OwnerSeal.

Inductive region : Type :=
  | Deployment (index : nat)
  | OwnerRegion
  | UnitRegion.

Definition firing_deployment (c : calling_context) : region :=
  match c with
  | SystemContext => UnitRegion
  | DirectRun => Deployment 0
  | UserRun1 => Deployment 1
  | UserRun2 => Deployment 2
  end.

(** N2: the resolved region of a call. *)
Definition resolve (c : calling_context) (s : seal_kind) : region :=
  match s with
  | OwnerSeal => OwnerRegion
  | ResidueSeal => firing_deployment c
  | SignedSeal => firing_deployment c
  end.

Definition charged_region (r : rule) (c : calling_context) (s : seal_kind) : region :=
  match r, s with
  | UnitPayerRule, ResidueSeal => UnitRegion
  | _, _ => resolve c s
  end.

(** Unit work is valued at 0 units. *)
Definition region_pays (g : region) : bool :=
  match g with
  | UnitRegion => false
  | _ => true
  end.

Record call : Type := {
  call_context : calling_context;
  call_seal : seal_kind;
  call_move : move
}.

Record charge : Type := {
  charge_region : region;
  charge_datums : list datum
}.

Definition metered (c : calling_context) : bool :=
  match c with
  | SystemContext => false
  | _ => true
  end.

Definition journal_open (c : calling_context) : bool :=
  match c with
  | UserRun1 | UserRun2 => true
  | _ => false
  end.

Definition spendable (view : list datum) (m : move) : bool :=
  move_amount m <=? balance view (move_from m).

Definition charge_bag (r : rule) (view : list datum) (m : move) : list datum :=
  match r with
  | RePutChargedRule => puts (move_effect view m)
  | DepositOnlyRule => [cell (move_to m) (move_amount m)]
  | _ => move_written view m
  end.

Definition charges_at_call (r : rule) : bool :=
  match r with
  | UnmeteredRule | ChargeAtSettlementRule => false
  | _ => true
  end.

(** N3: the charge of a call, made at the call from the state that the
    call reads. *)
Definition call_charge (r : rule) (view : list datum) (k : call) : option charge :=
  if metered (call_context k) && spendable view (call_move k) && charges_at_call r
  then Some {| charge_region := charged_region r (call_context k) (call_seal k);
               charge_datums := charge_bag r view (call_move k) |}
  else None.

(** A direct context writes the effect at the call. A user run records a
    journal entry, so the cells do not change until settlement. *)
Definition next_view (view : list datum) (k : call) : list datum :=
  if spendable view (call_move k) && negb (journal_open (call_context k))
  then move_final view (call_move k)
  else view.

Fixpoint play (r : rule) (view : list datum) (calls : list call)
  : list (option charge) :=
  match calls with
  | [] => []
  | k :: rest => call_charge r view k :: play r (next_view view k) rest
  end.

Definition replay_charge (r : rule) (view : list datum) (k : call) : option charge :=
  match r with
  | ReplayDropsRule => None
  | _ => call_charge r view k
  end.

(** Replay re-runs the calls from the start state, in the order of
    play. It reads no recorded charge. *)
Fixpoint replay (r : rule) (view : list datum) (calls : list call)
  : list (option charge) :=
  match calls with
  | [] => []
  | k :: rest => replay_charge r view k :: replay r (next_view view k) rest
  end.

(** ** Settlement *)

Fixpoint settlement_charges (view : list datum) (calls : list call)
  (kept : calling_context -> bool) : list (option charge) :=
  match calls with
  | [] => []
  | k :: rest =>
      (if journal_open (call_context k) && kept (call_context k)
          && spendable view (call_move k)
       then Some {| charge_region := resolve (call_context k) (call_seal k);
                    charge_datums := move_written view (call_move k) |}
       else None)
        :: settlement_charges (next_view view k) rest kept
  end.

Definition settle_charges (r : rule) (view : list datum) (calls : list call)
  (kept : calling_context -> bool) (charges : list (option charge))
  : list (option charge) :=
  match r with
  | ChargeAtSettlementRule => settlement_charges view calls kept
  | _ => charges
  end.

(** RevStacks::combine. *)
Definition combine_step (owner : wallet) (view : list datum) : step :=
  let cells := cells_of view owner in
  if 1 <? length cells
  then {| step_removed := cells; step_added := [cell owner (total cells)] |}
  else no_step.

Definition combine_credit (owner : wallet) (view : list datum) : nat :=
  bag_bytes (step_removed (combine_step owner view))
    - bag_bytes (step_added (combine_step owner view)).

Definition settle_credits (r : rule) (view : list datum) (debited : list wallet)
  : list nat :=
  match r with
  | CombineCreditRule => map (fun owner => combine_credit owner view) debited
  | _ => []
  end.

Fixpoint charged_bytes (l : list (option charge)) : nat :=
  match l with
  | [] => 0
  | Some c :: rest =>
      (if region_pays (charge_region c) then bag_bytes (charge_datums c) else 0)
        + charged_bytes rest
  | None :: rest => charged_bytes rest
  end.

Definition paid_total (charges : list (option charge)) (credits : list nat) : nat :=
  charged_bytes charges - sum_nat credits.

(** ** The close (round 3 arbitration, F9)

    Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3
    arbitration, F9). The journal is open only around user runs (casper
    v6/executor.rs:297-305 and :377-384). Thus the only metered context
    with the journal closed is the owner-only mode of the close (S1a N5,
    S7b). Each call of the close is a fired body that charges its owner.
    Its move writes the cells at the call (rev_stack ops.rs:149-219). The
    per-wallet lock (ops.rs:40-43) serializes the moves of one wallet,
    but it does not order them. Thus replay can apply the moves of the
    close in an order that is not the order of play (inference: the
    natives that the close fires run at the same time).

    Under the rule of F9 ([PreStateRule]), the charge of a move of the
    close is written(move) on the pre-state of the close, for this move
    alone. Under the rule before F9 ([ReadStateOverlayRule]), it is
    written(move) on the state that the move reads. The close draws
    ([close_draw]) are the bytes that each owner pays in the close: one
    OwnerDrawProto row of close_draws for each owner. *)

Record close_call : Type := {
  close_owner : nat;
  close_move : move
}.

Inductive close_rule : Type :=
  | PreStateRule
  | ReadStateOverlayRule.

Definition close_charge (r : close_rule) (pre view : list datum) (m : move)
  : list datum :=
  match r with
  | PreStateRule => move_written pre m
  | ReadStateOverlayRule => move_written view m
  end.

(** The close in one order, from the state [view]. A move that fits
    writes its effect and pays [close_charge] to its owner. A refused
    move writes nothing and pays nothing. *)
Fixpoint close_charges (r : close_rule) (pre view : list datum)
  (calls : list close_call) : list (nat * list datum) :=
  match calls with
  | [] => []
  | k :: rest =>
      if spendable view (close_move k)
      then (close_owner k, close_charge r pre view (close_move k))
             :: close_charges r pre (move_final view (close_move k)) rest
      else close_charges r pre view rest
  end.

Fixpoint close_final (view : list datum) (calls : list close_call)
  : list datum :=
  match calls with
  | [] => view
  | k :: rest =>
      close_final
        (if spendable view (close_move k)
         then move_final view (close_move k) else view) rest
  end.

Fixpoint close_draw (owner : nat) (charges : list (nat * list datum)) : nat :=
  match charges with
  | [] => 0
  | (o, ds) :: rest =>
      (if Nat.eqb o owner then bag_bytes ds else 0) + close_draw owner rest
  end.

(** The moves of the close leave one wallet [w]: each has a positive
    amount and a receiver other than [w]. *)
Definition leaves (w : wallet) (calls : list close_call) : Prop :=
  forall k, In k calls ->
    move_from (close_move k) = w /\ move_to (close_move k) <> w /\
    0 < move_amount (close_move k).

Fixpoint close_total (calls : list close_call) : nat :=
  match calls with
  | [] => 0
  | k :: rest => move_amount (close_move k) + close_total rest
  end.

(** *** Weighted sums of datums *)

Fixpoint wsum (wt : datum -> nat) (l : list datum) : nat :=
  match l with
  | [] => 0
  | d :: rest => wt d + wsum wt rest
  end.

Lemma wsum_app :
  forall wt l1 l2, wsum wt (l1 ++ l2) = wsum wt l1 + wsum wt l2.
Proof.
  intros wt l1 l2. induction l1 as [| d rest IH]; cbn [app wsum].
  - reflexivity.
  - rewrite IH. lia.
Qed.

Lemma wsum_perm :
  forall wt l1 l2, Permutation l1 l2 -> wsum wt l1 = wsum wt l2.
Proof.
  intros wt l1 l2 Hperm. induction Hperm; cbn [wsum]; lia.
Qed.

Lemma wsum_ext :
  forall wt1 wt2 l, (forall d, wt1 d = wt2 d) -> wsum wt1 l = wsum wt2 l.
Proof.
  intros wt1 wt2 l Hext. induction l as [| d rest IH]; cbn [wsum].
  - reflexivity.
  - rewrite Hext, IH. reflexivity.
Qed.

Lemma wsum_filter :
  forall wt p l,
    wsum wt (filter p l) = wsum (fun d => if p d then wt d else 0) l.
Proof.
  intros wt p l. induction l as [| d rest IH]; cbn [filter wsum].
  - reflexivity.
  - destruct (p d); cbn [wsum]; rewrite IH; lia.
Qed.

Lemma wsum_member :
  forall wt x l, 0 < count x l -> wt x <= wsum wt l.
Proof.
  intros wt x l. unfold count.
  induction l as [| d rest IH]; cbn [count_occ wsum]; intros Hcount.
  - lia.
  - destruct (datum_eq_dec d x) as [Hdx | Hdx].
    + subst d. lia.
    + specialize (IH Hcount). lia.
Qed.

Lemma total_wsum : forall l, total l = wsum datum_amount l.
Proof.
  induction l as [| d rest IH]; cbn [total wsum]; [reflexivity |].
  rewrite IH. reflexivity.
Qed.

Lemma bag_bytes_wsum :
  forall l, bag_bytes l = wsum produce_introduction_bytes l.
Proof.
  induction l as [| d rest IH]; cbn [bag_bytes wsum]; [reflexivity |].
  rewrite IH. reflexivity.
Qed.

Lemma count_filter :
  forall p x l, count x (filter p l) = if p x then count x l else 0.
Proof.
  intros p x l. unfold count.
  induction l as [| d rest IH]; cbn [filter count_occ].
  - destruct (p x); reflexivity.
  - destruct (p d) eqn:Hpd; cbn [count_occ];
      destruct (datum_eq_dec d x) as [Hdx | Hdx].
    + subst d. rewrite IH, Hpd. reflexivity.
    + rewrite IH. destruct (p x); reflexivity.
    + subst d. rewrite IH, Hpd. reflexivity.
    + rewrite IH. destruct (p x); reflexivity.
Qed.

Lemma count_not_in : forall x l, ~ In x l -> count x l = 0.
Proof.
  intros x l Hnot. unfold count. apply (count_occ_not_In datum_eq_dec). exact Hnot.
Qed.

Lemma count_in : forall x l, In x l -> 0 < count x l.
Proof.
  intros x l Hin. unfold count. apply (count_occ_In datum_eq_dec). exact Hin.
Qed.

(** A step removes datums that are present: the state with the removed
    datums is a permutation of the state before with the added datums. *)
Lemma apply_step_perm :
  forall view s,
    (forall x, count x (step_removed s) <= count x view) ->
    Permutation (apply_step view s ++ step_removed s) (view ++ step_added s).
Proof.
  intros view s Hpresent.
  apply (Permutation_count_occ datum_eq_dec). intros x.
  change (count x (apply_step view s ++ step_removed s)
          = count x (view ++ step_added s)).
  unfold apply_step. rewrite !count_app, count_bag_diff.
  specialize (Hpresent x). lia.
Qed.

Lemma wsum_apply_step :
  forall wt view s,
    (forall x, count x (step_removed s) <= count x view) ->
    wsum wt (apply_step view s) + wsum wt (step_removed s)
      = wsum wt view + wsum wt (step_added s).
Proof.
  intros wt view s Hpresent.
  rewrite <- !wsum_app. apply wsum_perm, apply_step_perm, Hpresent.
Qed.

(** *** Weights on one channel *)

Definition on_weight (c : channel) (wt : datum -> nat) (d : datum) : nat :=
  if on_channel c d then wt d else 0.

Lemma on_channel_true :
  forall c d, datum_channel d = c -> on_channel c d = true.
Proof.
  intros c d H. unfold on_channel.
  destruct (channel_eq_dec (datum_channel d) c); [reflexivity | contradiction].
Qed.

Lemma on_channel_false :
  forall c d, datum_channel d <> c -> on_channel c d = false.
Proof.
  intros c d H. unfold on_channel.
  destruct (channel_eq_dec (datum_channel d) c); [contradiction | reflexivity].
Qed.

Lemma in_filter_channel :
  forall c d l, In d (filter (on_channel c) l) -> datum_channel d = c.
Proof.
  intros c d l Hin. apply filter_In in Hin. destruct Hin as [_ Hon].
  unfold on_channel in Hon.
  destruct (channel_eq_dec (datum_channel d) c); [assumption | discriminate].
Qed.

Lemma wsum_on_elsewhere :
  forall c wt l,
    (forall d, In d l -> datum_channel d <> c) ->
    wsum (on_weight c wt) l = 0.
Proof.
  intros c wt l Hl. induction l as [| d rest IH]; cbn [wsum]; [reflexivity |].
  unfold on_weight at 1.
  rewrite on_channel_false by (apply Hl; left; reflexivity).
  rewrite IH by (intros d' Hd'; apply Hl; right; exact Hd').
  reflexivity.
Qed.

Lemma wsum_on_here :
  forall c wt l,
    (forall d, In d l -> datum_channel d = c) ->
    wsum (on_weight c wt) l = wsum wt l.
Proof.
  intros c wt l Hl. induction l as [| d rest IH]; cbn [wsum]; [reflexivity |].
  unfold on_weight at 1.
  rewrite on_channel_true by (apply Hl; left; reflexivity).
  rewrite IH by (intros d' Hd'; apply Hl; right; exact Hd').
  reflexivity.
Qed.

Lemma wsum_on_filter :
  forall c c' wt l,
    wsum (on_weight c wt) (filter (on_channel c') l)
      = if channel_eq_dec c c' then wsum (on_weight c wt) l else 0.
Proof.
  intros c c' wt l. destruct (channel_eq_dec c c') as [Heq | Hne].
  - subst c'. rewrite wsum_filter. apply wsum_ext. intros d. unfold on_weight.
    destruct (on_channel c d); reflexivity.
  - apply wsum_on_elsewhere. intros d Hd. apply in_filter_channel in Hd.
    congruence.
Qed.

Lemma wsum_on_member :
  forall c wt x l,
    datum_channel x = c -> 0 < count x l -> wt x <= wsum (on_weight c wt) l.
Proof.
  intros c wt x l Hx Hcount.
  pose proof (wsum_member (on_weight c wt) x l Hcount) as H.
  unfold on_weight at 1 in H. rewrite on_channel_true in H by exact Hx.
  exact H.
Qed.

Lemma balance_wsum :
  forall view w,
    balance view w = wsum (on_weight (WalletChannel w) datum_amount) view.
Proof.
  intros view w. unfold balance, cells_of. rewrite total_wsum, wsum_filter.
  apply wsum_ext. intros d. reflexivity.
Qed.

Lemma total_filter_perm :
  forall p l1 l2, Permutation l1 l2 -> total (filter p l1) = total (filter p l2).
Proof.
  intros p l1 l2 Hperm. rewrite !total_wsum, !wsum_filter.
  apply wsum_perm. exact Hperm.
Qed.

(** *** The channels of the written datums *)

Definition remainder_cells (owner : wallet) (rest : nat) : list datum :=
  if rest =? 0 then [] else [cell owner rest].

Lemma in_remainder_cells :
  forall d owner rest,
    In d (remainder_cells owner rest) -> datum_channel d = WalletChannel owner.
Proof.
  intros d owner rest Hin. unfold remainder_cells in Hin.
  destruct (rest =? 0); cbn [In] in Hin; [contradiction |].
  destruct Hin as [<- | []]. reflexivity.
Qed.

Lemma in_ledger_records :
  forall d share_a share_b,
    In d (ledger_records share_a share_b) -> datum_channel d = LedgerChannel.
Proof.
  intros d share_a share_b Hin. unfold ledger_records in Hin.
  apply in_app_or in Hin.
  destruct Hin as [Hin | Hin];
    [destruct (share_a =? 0) | destruct (share_b =? 0)];
    cbn [In] in Hin; try contradiction;
    destruct Hin as [<- | []]; reflexivity.
Qed.

Lemma remainder_weight :
  forall c wt owner rest,
    wsum (on_weight c wt) (remainder_cells owner rest)
      = if channel_eq_dec c (WalletChannel owner)
        then wsum wt (remainder_cells owner rest) else 0.
Proof.
  intros c wt owner rest.
  destruct (channel_eq_dec c (WalletChannel owner)) as [Heq | Hne].
  - apply wsum_on_here. intros d Hd. apply in_remainder_cells in Hd. congruence.
  - apply wsum_on_elsewhere. intros d Hd. apply in_remainder_cells in Hd.
    congruence.
Qed.

Lemma records_weight_wallet :
  forall owner wt share_a share_b,
    wsum (on_weight (WalletChannel owner) wt) (ledger_records share_a share_b) = 0.
Proof.
  intros owner wt share_a share_b. apply wsum_on_elsewhere.
  intros d Hd. apply in_ledger_records in Hd. rewrite Hd. discriminate.
Qed.

Lemma records_weight_ledger :
  forall wt share_a share_b,
    wsum (on_weight LedgerChannel wt) (ledger_records share_a share_b)
      = wsum wt (ledger_records share_a share_b).
Proof.
  intros wt share_a share_b. apply wsum_on_here.
  intros d Hd. apply in_ledger_records in Hd. exact Hd.
Qed.

(** *** The steps of a move, one channel at a time *)

Lemma spend_step_rewrites :
  forall owner amount view,
    0 < amount -> amount <= balance view owner ->
    spend_step owner amount view
      = {| step_removed := cells_of view owner;
           step_added := remainder_cells owner (balance view owner - amount) |}.
Proof.
  intros owner amount view Hpos Hfit.
  unfold spend_step, remainder_cells, balance in *. cbv zeta.
  assert (Hne : (total (cells_of view owner) - amount
                 =? total (cells_of view owner)) = false)
    by (apply Nat.eqb_neq; lia).
  rewrite Hne. cbn [negb]. rewrite orb_true_r. reflexivity.
Qed.

Lemma weight_after_spend :
  forall c wt owner amount view,
    0 < amount -> amount <= balance view owner ->
    wsum (on_weight c wt) (apply_step view (spend_step owner amount view))
      = (if channel_eq_dec c (WalletChannel owner)
         then 0 else wsum (on_weight c wt) view)
        + wsum (on_weight c wt) (remainder_cells owner (balance view owner - amount)).
Proof.
  intros c wt owner amount view Hpos Hfit.
  pose proof (wsum_apply_step (on_weight c wt) view (spend_step owner amount view)
                (spend_present owner amount view)) as H.
  rewrite spend_step_rewrites in H by assumption.
  rewrite spend_step_rewrites by assumption.
  cbn [step_removed step_added] in H.
  assert (Hc : wsum (on_weight c wt) (cells_of view owner)
               = if channel_eq_dec c (WalletChannel owner)
                 then wsum (on_weight c wt) view else 0)
    by (unfold cells_of; apply wsum_on_filter).
  rewrite Hc in H.
  destruct (channel_eq_dec c (WalletChannel owner)); lia.
Qed.

Lemma weight_after_deposit :
  forall c wt owner amount view,
    wsum (on_weight c wt) (apply_step view (deposit_step owner amount view))
      = wsum (on_weight c wt) view + on_weight c wt (cell owner amount).
Proof.
  intros c wt owner amount view.
  pose proof (wsum_apply_step (on_weight c wt) view (deposit_step owner amount view)
                (deposit_present owner amount view)) as H.
  unfold deposit_step in H. cbn [step_removed step_added wsum] in H.
  unfold deposit_step. lia.
Qed.

Lemma wallet_weight_after_write :
  forall owner wt share_a share_b view,
    wsum (on_weight (WalletChannel owner) wt)
      (apply_step view (write_step share_a share_b view))
      = wsum (on_weight (WalletChannel owner) wt) view.
Proof.
  intros owner wt share_a share_b view.
  pose proof (wsum_apply_step (on_weight (WalletChannel owner) wt) view
                (write_step share_a share_b view)
                (write_present share_a share_b view)) as H.
  unfold write_step in H. cbn [step_removed step_added] in H.
  assert (Hl : wsum (on_weight (WalletChannel owner) wt) (ledger_of view) = 0)
    by (unfold ledger_of; rewrite wsum_on_filter;
        destruct (channel_eq_dec (WalletChannel owner) LedgerChannel);
        [discriminate | reflexivity]).
  rewrite Hl, records_weight_wallet in H.
  unfold write_step. lia.
Qed.

Lemma credit_is_write :
  forall funder amount view,
    exists share_a share_b,
      credit_step funder amount view = write_step share_a share_b view.
Proof.
  intros funder amount view. unfold credit_step.
  destruct funder; do 2 eexists; reflexivity.
Qed.

Lemma draw_is_write :
  forall amount view,
    exists share_a share_b, draw_step amount view = write_step share_a share_b view.
Proof.
  intros amount view. unfold draw_step. do 2 eexists. reflexivity.
Qed.

Lemma move_final_steps :
  forall view m,
    move_final view m =
      let v1 := apply_step view (spend_step (move_from m) (move_amount m) view) in
      let v2 := apply_step v1 (deposit_step (move_to m) (move_amount m) v1) in
      let v3 := if is_process (move_to m)
                then apply_step v2 (credit_step (move_from m) (move_amount m) v2)
                else v2 in
      if is_process (move_from m)
      then apply_step v3 (draw_step (move_amount m) v3)
      else v3.
Proof.
  intros view m. unfold move_final, move_steps.
  destruct (is_process (move_to m)), (is_process (move_from m)); reflexivity.
Qed.

Lemma move_effect_steps :
  forall view m,
    move_effect view m =
      let s1 := spend_step (move_from m) (move_amount m) view in
      let v1 := apply_step view s1 in
      let s2 := deposit_step (move_to m) (move_amount m) v1 in
      let v2 := apply_step v1 s2 in
      let s3 := credit_step (move_from m) (move_amount m) v2 in
      let v3 := if is_process (move_to m) then apply_step v2 s3 else v2 in
      [s1; s2]
        ++ (if is_process (move_to m) then [s3] else [])
        ++ (if is_process (move_from m)
            then [draw_step (move_amount m) v3] else []).
Proof.
  intros view m. unfold move_effect, move_steps.
  destruct (is_process (move_to m)), (is_process (move_from m)); reflexivity.
Qed.

(** A wallet channel other than the payer's gains exactly the deposit. *)
Lemma other_weight_after_move :
  forall wt view m x,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    x <> move_from m ->
    wsum (on_weight (WalletChannel x) wt) (move_final view m)
      = wsum (on_weight (WalletChannel x) wt) view
        + on_weight (WalletChannel x) wt (cell (move_to m) (move_amount m)).
Proof.
  intros wt view m x Hpos Hfit Hx.
  rewrite move_final_steps. cbv zeta.
  assert (Hv1 : forall v1,
            wsum (on_weight (WalletChannel x) wt)
              (if is_process (move_from m)
               then apply_step
                      (if is_process (move_to m)
                       then apply_step v1 (credit_step (move_from m) (move_amount m) v1)
                       else v1)
                      (draw_step (move_amount m)
                         (if is_process (move_to m)
                          then apply_step v1 (credit_step (move_from m) (move_amount m) v1)
                          else v1))
               else if is_process (move_to m)
                    then apply_step v1 (credit_step (move_from m) (move_amount m) v1)
                    else v1)
            = wsum (on_weight (WalletChannel x) wt) v1).
  { intros v1.
    assert (Hv3 : wsum (on_weight (WalletChannel x) wt)
                    (if is_process (move_to m)
                     then apply_step v1 (credit_step (move_from m) (move_amount m) v1)
                     else v1)
                  = wsum (on_weight (WalletChannel x) wt) v1).
    { destruct (is_process (move_to m)); [| reflexivity].
      destruct (credit_is_write (move_from m) (move_amount m) v1) as [sa [sb ->]].
      apply wallet_weight_after_write. }
    destruct (is_process (move_from m)); [| exact Hv3].
    destruct (draw_is_write (move_amount m)
                (if is_process (move_to m)
                 then apply_step v1 (credit_step (move_from m) (move_amount m) v1)
                 else v1)) as [sa [sb ->]].
    rewrite wallet_weight_after_write. exact Hv3. }
  rewrite Hv1, weight_after_deposit, weight_after_spend by assumption.
  rewrite remainder_weight.
  destruct (channel_eq_dec (WalletChannel x) (WalletChannel (move_from m)))
    as [Heq | _]; [congruence |].
  lia.
Qed.

(** The payer's channel holds exactly the remainder after the move. *)
Lemma payer_weight_after_move :
  forall wt view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    move_to m <> move_from m ->
    wsum (on_weight (WalletChannel (move_from m)) wt) (move_final view m)
      = wsum (on_weight (WalletChannel (move_from m)) wt)
          (remainder_cells (move_from m)
             (balance view (move_from m) - move_amount m)).
Proof.
  intros wt view m Hpos Hfit Hto.
  rewrite move_final_steps. cbv zeta.
  set (c := WalletChannel (move_from m)).
  set (v1 := apply_step view (spend_step (move_from m) (move_amount m) view)).
  set (v2 := apply_step v1 (deposit_step (move_to m) (move_amount m) v1)).
  assert (H1 : wsum (on_weight c wt) v1
               = wsum (on_weight c wt)
                   (remainder_cells (move_from m)
                      (balance view (move_from m) - move_amount m))).
  { subst v1 c. rewrite weight_after_spend by assumption.
    destruct (channel_eq_dec (WalletChannel (move_from m))
                (WalletChannel (move_from m))) as [_ | Hne];
      [lia | contradiction]. }
  assert (H2 : wsum (on_weight c wt) v2 = wsum (on_weight c wt) v1).
  { subst v2. rewrite weight_after_deposit. unfold on_weight at 2.
    rewrite on_channel_false; [lia |].
    subst c. cbn [cell datum_channel]. congruence. }
  assert (H3 : wsum (on_weight c wt)
                 (if is_process (move_to m)
                  then apply_step v2 (credit_step (move_from m) (move_amount m) v2)
                  else v2)
               = wsum (on_weight c wt) v2).
  { destruct (is_process (move_to m)); [| reflexivity].
    destruct (credit_is_write (move_from m) (move_amount m) v2) as [sa [sb ->]].
    apply wallet_weight_after_write. }
  destruct (is_process (move_from m)); [| lia].
  destruct (draw_is_write (move_amount m)
              (if is_process (move_to m)
               then apply_step v2 (credit_step (move_from m) (move_amount m) v2)
               else v2)) as [sa [sb ->]].
  subst c. rewrite wallet_weight_after_write. lia.
Qed.

Lemma balance_after_move :
  forall view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    move_to m <> move_from m ->
    balance (move_final view m) (move_from m)
      = balance view (move_from m) - move_amount m.
Proof.
  intros view m Hpos Hfit Hto.
  rewrite !balance_wsum, payer_weight_after_move by assumption.
  rewrite remainder_weight.
  destruct (channel_eq_dec (WalletChannel (move_from m))
              (WalletChannel (move_from m))) as [_ | Hne]; [| contradiction].
  unfold remainder_cells.
  destruct (Nat.eqb_spec (balance view (move_from m) - move_amount m) 0) as [H0 | H0].
  - cbn [wsum]. rewrite <- balance_wsum. lia.
  - cbn [wsum cell datum_amount]. rewrite <- balance_wsum. lia.
Qed.

(** *** The ledger of the process wallet *)

(** The ledger is canonical when it is the ledger that funders::write
    puts for its shares: one record for each funder with a nonzero
    share. *)
Definition ledger_canonical (view : list datum) : Prop :=
  Permutation (ledger_of view)
    (ledger_records (share_of view WalletA) (share_of view WalletB)).

Lemma share_of_ledger_perm :
  forall view1 view2 funder,
    Permutation (ledger_of view1) (ledger_of view2) ->
    share_of view1 funder = share_of view2 funder.
Proof.
  intros view1 view2 funder Hperm. unfold share_of.
  apply total_filter_perm. exact Hperm.
Qed.

Lemma ledger_of_after_off_ledger :
  forall view s,
    (forall x, count x (step_removed s) <= count x view) ->
    (forall d, In d (step_removed s) -> datum_channel d <> LedgerChannel) ->
    (forall d, In d (step_added s) -> datum_channel d <> LedgerChannel) ->
    Permutation (ledger_of (apply_step view s)) (ledger_of view).
Proof.
  intros view s Hpresent Hrm Had.
  apply (Permutation_count_occ datum_eq_dec). intros x.
  change (count x (ledger_of (apply_step view s)) = count x (ledger_of view)).
  unfold ledger_of. rewrite !count_filter.
  destruct (on_channel LedgerChannel x) eqn:Hx; [| reflexivity].
  assert (Hxl : datum_channel x = LedgerChannel).
  { unfold on_channel in Hx.
    destruct (channel_eq_dec (datum_channel x) LedgerChannel);
      [assumption | discriminate]. }
  unfold apply_step. rewrite count_app, count_bag_diff.
  rewrite (count_not_in x (step_removed s))
    by (intros Hin; exact (Hrm x Hin Hxl)).
  rewrite (count_not_in x (step_added s))
    by (intros Hin; exact (Had x Hin Hxl)).
  lia.
Qed.

Lemma ledger_of_after_write :
  forall share_a share_b view,
    Permutation (ledger_of (apply_step view (write_step share_a share_b view)))
      (ledger_records share_a share_b).
Proof.
  intros share_a share_b view.
  apply (Permutation_count_occ datum_eq_dec). intros x.
  change (count x (ledger_of (apply_step view (write_step share_a share_b view)))
          = count x (ledger_records share_a share_b)).
  unfold apply_step, write_step, ledger_of. cbn [step_removed step_added].
  rewrite count_filter, count_app, count_bag_diff, count_filter.
  destruct (on_channel LedgerChannel x) eqn:Hx.
  - lia.
  - symmetry. apply count_not_in. intros Hin. apply in_ledger_records in Hin.
    rewrite on_channel_true in Hx by exact Hin. discriminate.
Qed.

Definition records_share (funder : wallet) (share_a share_b : nat) : nat :=
  match funder with
  | WalletA => share_a
  | WalletB => share_b
  | WalletP => 0
  end.

Lemma share_of_records :
  forall funder share_a share_b,
    total (filter (is_record_of funder) (ledger_records share_a share_b))
      = records_share funder share_a share_b.
Proof.
  intros funder share_a share_b. unfold ledger_records.
  destruct (Nat.eqb_spec share_a 0), (Nat.eqb_spec share_b 0);
    destruct funder; cbn; lia.
Qed.

Lemma share_after_write :
  forall share_a share_b view funder,
    share_of (apply_step view (write_step share_a share_b view)) funder
      = records_share funder share_a share_b.
Proof.
  intros share_a share_b view funder. unfold share_of.
  rewrite (total_filter_perm _ _ _ (ledger_of_after_write share_a share_b view)).
  apply share_of_records.
Qed.

Lemma canonical_after_write :
  forall share_a share_b view,
    ledger_canonical (apply_step view (write_step share_a share_b view)).
Proof.
  intros share_a share_b view. unfold ledger_canonical.
  rewrite !share_after_write. cbn [records_share].
  apply ledger_of_after_write.
Qed.

Lemma canonical_after_off_ledger :
  forall view s,
    (forall x, count x (step_removed s) <= count x view) ->
    (forall d, In d (step_removed s) -> datum_channel d <> LedgerChannel) ->
    (forall d, In d (step_added s) -> datum_channel d <> LedgerChannel) ->
    ledger_canonical view ->
    ledger_canonical (apply_step view s) /\
    (forall f, share_of (apply_step view s) f = share_of view f).
Proof.
  intros view s Hpresent Hrm Had Hcanon.
  pose proof (ledger_of_after_off_ledger view s Hpresent Hrm Had) as Hperm.
  assert (Hshare : forall f, share_of (apply_step view s) f = share_of view f)
    by (intros f; apply share_of_ledger_perm; exact Hperm).
  split; [| exact Hshare].
  unfold ledger_canonical in *. rewrite !Hshare.
  eapply perm_trans; [exact Hperm | exact Hcanon].
Qed.

Lemma ledger_weight_canonical :
  forall wt view,
    ledger_canonical view ->
    wsum (on_weight LedgerChannel wt) view
      = wsum wt (ledger_records (share_of view WalletA) (share_of view WalletB)).
Proof.
  intros wt view Hcanon.
  rewrite <- records_weight_ledger.
  rewrite <- (wsum_perm (on_weight LedgerChannel wt) _ _ Hcanon).
  unfold ledger_of. rewrite wsum_on_filter.
  destruct (channel_eq_dec LedgerChannel LedgerChannel); [reflexivity | contradiction].
Qed.

(** The spend and the deposit of a move do not touch the ledger. *)
Lemma spend_off_ledger :
  forall owner amount view,
    0 < amount -> amount <= balance view owner ->
    (forall d, In d (step_removed (spend_step owner amount view)) ->
               datum_channel d <> LedgerChannel) /\
    (forall d, In d (step_added (spend_step owner amount view)) ->
               datum_channel d <> LedgerChannel).
Proof.
  intros owner amount view Hpos Hfit.
  rewrite spend_step_rewrites by assumption. cbn [step_removed step_added].
  split; intros d Hd.
  - unfold cells_of in Hd. apply in_filter_channel in Hd. rewrite Hd. discriminate.
  - apply in_remainder_cells in Hd. rewrite Hd. discriminate.
Qed.

Lemma deposit_off_ledger :
  forall owner amount view,
    (forall d, In d (step_removed (deposit_step owner amount view)) ->
               datum_channel d <> LedgerChannel) /\
    (forall d, In d (step_added (deposit_step owner amount view)) ->
               datum_channel d <> LedgerChannel).
Proof.
  intros owner amount view. cbn [deposit_step step_removed step_added].
  split; intros d Hd; cbn [In] in Hd; [contradiction |].
  destruct Hd as [<- | []]. discriminate.
Qed.

(** The spend and the deposit of a move keep the ledger and its shares. *)
Lemma ledger_after_spend_deposit :
  forall view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    ledger_canonical view ->
    let v1 := apply_step view (spend_step (move_from m) (move_amount m) view) in
    let v2 := apply_step v1 (deposit_step (move_to m) (move_amount m) v1) in
    ledger_canonical v2 /\ (forall f, share_of v2 f = share_of view f).
Proof.
  intros view m Hpos Hfit Hcanon v1 v2.
  destruct (spend_off_ledger (move_from m) (move_amount m) view Hpos Hfit)
    as [Hrm1 Had1].
  destruct (canonical_after_off_ledger view
              (spend_step (move_from m) (move_amount m) view)
              (spend_present (move_from m) (move_amount m) view)
              Hrm1 Had1 Hcanon) as [Hc1 Hs1].
  destruct (deposit_off_ledger (move_to m) (move_amount m) v1) as [Hrm2 Had2].
  destruct (canonical_after_off_ledger v1
              (deposit_step (move_to m) (move_amount m) v1)
              (deposit_present (move_to m) (move_amount m) v1)
              Hrm2 Had2 Hc1) as [Hc2 Hs2].
  split; [exact Hc2 |].
  intros f. subst v2. rewrite Hs2. apply Hs1.
Qed.


Lemma is_process_true : forall owner, is_process owner = true -> owner = WalletP.
Proof. intros owner H. destruct owner; [discriminate | discriminate | reflexivity]. Qed.

Lemma wallet_if_same :
  forall (f : wallet) (a b : nat), (if wallet_eq_dec f f then a else b) = a.
Proof. intros f a b. destruct (wallet_eq_dec f f); [reflexivity | contradiction]. Qed.

Lemma wallet_if_other :
  forall (f g : wallet) (a b : nat), f <> g -> (if wallet_eq_dec f g then a else b) = b.
Proof. intros f g a b H. destruct (wallet_eq_dec f g); [contradiction | reflexivity]. Qed.

Lemma canonical_share :
  forall view funder,
    ledger_canonical view ->
    share_of view funder
      = records_share funder (share_of view WalletA) (share_of view WalletB).
Proof.
  intros view funder Hcanon.
  destruct funder; [reflexivity | reflexivity |].
  unfold share_of at 1. rewrite (total_filter_perm _ _ _ Hcanon).
  apply share_of_records.
Qed.

Lemma credit_shares :
  forall funder amount view,
    funder <> WalletP ->
    exists share_a share_b,
      credit_step funder amount view = write_step share_a share_b view /\
      forall f,
        records_share f share_a share_b
          = records_share f (share_of view WalletA) (share_of view WalletB)
            + (if wallet_eq_dec f funder then amount else 0).
Proof.
  intros funder amount view Hfunder.
  destruct funder; [| | contradiction].
  - exists (share_of view WalletA + amount), (share_of view WalletB).
    split; [reflexivity |].
    intros f; destruct f; cbn [records_share];
      match goal with
      | |- context [wallet_eq_dec ?x ?y] => destruct (wallet_eq_dec x y)
      end; first [discriminate | lia | congruence].
  - exists (share_of view WalletA), (share_of view WalletB + amount).
    split; [reflexivity |].
    intros f; destruct f; cbn [records_share];
      match goal with
      | |- context [wallet_eq_dec ?x ?y] => destruct (wallet_eq_dec x y)
      end; first [discriminate | lia | congruence].
Qed.

Lemma draw_shares :
  forall amount view,
    exists share_a share_b,
      draw_step amount view = write_step share_a share_b view /\
      share_a <= share_of view WalletA /\ share_b <= share_of view WalletB.
Proof.
  intros amount view.
  exists (share_of view WalletA
          - fst (pro_rata (share_of view WalletA) (share_of view WalletB) amount)),
         (share_of view WalletB
          - snd (pro_rata (share_of view WalletA) (share_of view WalletB) amount)).
  split; [reflexivity | split; lia].
Qed.

(** After a move, the ledger is canonical. A move to the process
    credits the payer's share. A move from the process draws the
    shares, so no share grows. Any other move keeps the shares. *)
Lemma ledger_after_move :
  forall view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    move_to m <> move_from m ->
    ledger_canonical view ->
    ledger_canonical (move_final view m) /\
    (is_process (move_to m) = true ->
     forall f, share_of (move_final view m) f
                 = share_of view f
                   + (if wallet_eq_dec f (move_from m) then move_amount m else 0)) /\
    (is_process (move_from m) = true ->
     forall f, share_of (move_final view m) f <= share_of view f) /\
    (is_process (move_to m) = false -> is_process (move_from m) = false ->
     forall f, share_of (move_final view m) f = share_of view f).
Proof.
  intros view m Hpos Hfit Hto Hcanon.
  pose proof (ledger_after_spend_deposit view m Hpos Hfit Hcanon) as Hsd.
  cbv zeta in Hsd. destruct Hsd as [Hc2 Hs2].
  rewrite move_final_steps. cbv zeta.
  set (v1 := apply_step view (spend_step (move_from m) (move_amount m) view)) in *.
  set (v2 := apply_step v1 (deposit_step (move_to m) (move_amount m) v1)) in *.
  destruct (is_process (move_to m)) eqn:Hpt;
    destruct (is_process (move_from m)) eqn:Hpf; cbv iota.
  - exfalso. apply Hto.
    rewrite (is_process_true _ Hpt), (is_process_true _ Hpf). reflexivity.
  - assert (Hfrom : move_from m <> WalletP)
      by (intros Heq; rewrite Heq in Hpf; discriminate).
    destruct (credit_shares (move_from m) (move_amount m) v2 Hfrom)
      as [sa [sb [Heq Hsh]]].
    rewrite Heq.
    split; [apply canonical_after_write |].
    split; [| split; intros; discriminate].
    intros _ f. rewrite share_after_write, Hsh, !Hs2.
    rewrite <- (canonical_share view f Hcanon). reflexivity.
  - destruct (draw_shares (move_amount m) v2) as [sa [sb [Heq [Ha Hb]]]].
    rewrite Heq.
    split; [apply canonical_after_write |].
    split; [intros; discriminate |].
    split; [| intros; discriminate].
    intros _ f. rewrite share_after_write, (canonical_share view f Hcanon).
    rewrite !Hs2 in Ha, Hb.
    destruct f; cbn [records_share]; lia.
  - split; [exact Hc2 |].
    split; [intros; discriminate |].
    split; [intros; discriminate |].
    intros _ _ f. apply Hs2.
Qed.

(** *** The close, move by move *)

Lemma close_final_cons :
  forall view k rest,
    spendable view (close_move k) = true ->
    close_final view (k :: rest) = close_final (move_final view (close_move k)) rest.
Proof. intros view k rest H. cbn [close_final]. rewrite H. reflexivity. Qed.

Lemma close_charges_cons :
  forall r pre view k rest,
    spendable view (close_move k) = true ->
    close_charges r pre view (k :: rest)
      = (close_owner k, close_charge r pre view (close_move k))
          :: close_charges r pre (move_final view (close_move k)) rest.
Proof. intros r pre view k rest H. cbn [close_charges]. rewrite H. reflexivity. Qed.

Lemma leaves_tail :
  forall w k rest, leaves w (k :: rest) -> leaves w rest.
Proof. intros w k rest H k' Hin. apply H. right. exact Hin. Qed.

Lemma leaves_head :
  forall w k rest,
    leaves w (k :: rest) ->
    move_from (close_move k) = w /\ move_to (close_move k) <> w /\
    0 < move_amount (close_move k).
Proof. intros w k rest H. apply H. left. reflexivity. Qed.

(** One move of a close whose moves fit together: its facts in the terms
    of the lemmas above. *)
Lemma close_step_facts :
  forall w k rest view,
    leaves w (k :: rest) ->
    close_total (k :: rest) <= balance view w ->
    0 < move_amount (close_move k) /\
    move_amount (close_move k) <= balance view (move_from (close_move k)) /\
    move_to (close_move k) <> move_from (close_move k) /\
    spendable view (close_move k) = true /\
    close_total rest <= balance (move_final view (close_move k)) w.
Proof.
  intros w k rest view Hleaves Hfit.
  destruct (leaves_head w k rest Hleaves) as [Hfrom [Hto Hpos]].
  cbn [close_total] in Hfit.
  assert (Hfit1 : move_amount (close_move k) <= balance view (move_from (close_move k)))
    by (rewrite Hfrom; lia).
  assert (Hto1 : move_to (close_move k) <> move_from (close_move k))
    by (rewrite Hfrom; exact Hto).
  split; [exact Hpos |]. split; [exact Hfit1 |]. split; [exact Hto1 |].
  split; [unfold spendable; apply Nat.leb_le; exact Hfit1 |].
  rewrite <- Hfrom, balance_after_move by assumption. rewrite Hfrom. lia.
Qed.

(** When the moves fit together, each move fits in its turn, so the
    close charges each move under the rule of F9. *)
Lemma close_charges_all :
  forall pre w calls view,
    leaves w calls ->
    close_total calls <= balance view w ->
    close_charges PreStateRule pre view calls
      = map (fun k => (close_owner k, move_written pre (close_move k))) calls.
Proof.
  intros pre w calls. induction calls as [| k rest IH]; intros view Hleaves Hfit.
  - reflexivity.
  - destruct (close_step_facts w k rest view Hleaves Hfit)
      as [_ [_ [_ [Hsp Hrest]]]].
    rewrite (close_charges_cons PreStateRule pre view k rest Hsp).
    cbn [map close_charge].
    f_equal. apply IH; [exact (leaves_tail w k rest Hleaves) | exact Hrest].
Qed.

Lemma close_payer_weight :
  forall wt w calls view,
    leaves w calls ->
    close_total calls <= balance view w ->
    calls <> [] ->
    wsum (on_weight (WalletChannel w) wt) (close_final view calls)
      = wsum (on_weight (WalletChannel w) wt)
          (remainder_cells w (balance view w - close_total calls)).
Proof.
  intros wt w calls. induction calls as [| k rest IH]; intros view Hleaves Hfit Hne.
  - contradiction.
  - destruct (close_step_facts w k rest view Hleaves Hfit)
      as [Hpos [Hfit1 [Hto1 [Hsp Hrest]]]].
    destruct (leaves_head w k rest Hleaves) as [Hfrom _].
    pose proof (balance_after_move view (close_move k) Hpos Hfit1 Hto1) as Hbal.
    rewrite Hfrom in Hbal.
    rewrite (close_final_cons view k rest Hsp). cbn [close_total].
    destruct rest as [| k' rest'].
    + cbn [close_final close_total]. rewrite <- Hfrom.
      rewrite (payer_weight_after_move wt view (close_move k) Hpos Hfit1 Hto1).
      rewrite Nat.add_0_r. reflexivity.
    + rewrite IH.
      * rewrite Hbal. f_equal. f_equal. lia.
      * exact (leaves_tail w k (k' :: rest') Hleaves).
      * exact Hrest.
      * discriminate.
Qed.

Fixpoint deposits_on (x : wallet) (wt : datum -> nat) (calls : list close_call)
  : nat :=
  match calls with
  | [] => 0
  | k :: rest =>
      on_weight (WalletChannel x) wt
        (cell (move_to (close_move k)) (move_amount (close_move k)))
      + deposits_on x wt rest
  end.

Lemma close_other_weight :
  forall wt w x calls view,
    leaves w calls ->
    close_total calls <= balance view w ->
    x <> w ->
    wsum (on_weight (WalletChannel x) wt) (close_final view calls)
      = wsum (on_weight (WalletChannel x) wt) view + deposits_on x wt calls.
Proof.
  intros wt w x calls. induction calls as [| k rest IH]; intros view Hleaves Hfit Hx.
  - cbn [close_final deposits_on]. lia.
  - destruct (close_step_facts w k rest view Hleaves Hfit)
      as [Hpos [Hfit1 [Hto1 [Hsp Hrest]]]].
    destruct (leaves_head w k rest Hleaves) as [Hfrom _].
    rewrite (close_final_cons view k rest Hsp). cbn [deposits_on].
    rewrite (IH (move_final view (close_move k)) (leaves_tail w k rest Hleaves)
               Hrest Hx).
    rewrite other_weight_after_move by (try assumption; congruence).
    lia.
Qed.

Fixpoint credits_of (calls : list close_call) : nat :=
  match calls with
  | [] => 0
  | k :: rest =>
      (if is_process (move_to (close_move k)) then move_amount (close_move k) else 0)
      + credits_of rest
  end.

Lemma close_ledger_not_process :
  forall w calls view,
    leaves w calls ->
    close_total calls <= balance view w ->
    is_process w = false ->
    ledger_canonical view ->
    ledger_canonical (close_final view calls) /\
    forall f, share_of (close_final view calls) f
                = share_of view f
                  + (if wallet_eq_dec f w then credits_of calls else 0).
Proof.
  intros w calls. induction calls as [| k rest IH]; intros view Hleaves Hfit Hw Hcanon.
  - split; [exact Hcanon |]. intros f. cbn [close_final credits_of].
    destruct (wallet_eq_dec f w); lia.
  - destruct (close_step_facts w k rest view Hleaves Hfit)
      as [Hpos [Hfit1 [Hto1 [Hsp Hrest]]]].
    destruct (leaves_head w k rest Hleaves) as [Hfrom _].
    assert (Hpf : is_process (move_from (close_move k)) = false)
      by (rewrite Hfrom; exact Hw).
    destruct (ledger_after_move view (close_move k) Hpos Hfit1 Hto1 Hcanon)
      as [Hc1 [Hcredit [_ Hkeep]]].
    destruct (IH (move_final view (close_move k)) (leaves_tail w k rest Hleaves)
                Hrest Hw Hc1) as [Hc Hs].
    rewrite (close_final_cons view k rest Hsp). cbn [credits_of].
    split; [exact Hc |].
    intros f. rewrite Hs.
    destruct (is_process (move_to (close_move k))) eqn:Hpt.
    + rewrite (Hcredit eq_refl f), Hfrom.
      destruct (wallet_eq_dec f w); lia.
    + rewrite (Hkeep eq_refl Hpf f).
      destruct (wallet_eq_dec f w); lia.
Qed.

Lemma close_ledger_process :
  forall calls view,
    leaves WalletP calls ->
    close_total calls <= balance view WalletP ->
    ledger_canonical view ->
    ledger_canonical (close_final view calls) /\
    forall f, share_of (close_final view calls) f <= share_of view f.
Proof.
  intros calls. induction calls as [| k rest IH]; intros view Hleaves Hfit Hcanon.
  - split; [exact Hcanon | intros f; cbn [close_final]; lia].
  - destruct (close_step_facts WalletP k rest view Hleaves Hfit)
      as [Hpos [Hfit1 [Hto1 [Hsp Hrest]]]].
    destruct (leaves_head WalletP k rest Hleaves) as [Hfrom _].
    assert (Hp : is_process (move_from (close_move k)) = true)
      by (rewrite Hfrom; reflexivity).
    destruct (ledger_after_move view (close_move k) Hpos Hfit1 Hto1 Hcanon)
      as [Hc1 [_ [Hdraw _]]].
    destruct (IH (move_final view (close_move k)) (leaves_tail WalletP k rest Hleaves)
                Hrest Hc1) as [Hc Hs].
    rewrite (close_final_cons view k rest Hsp).
    split; [exact Hc |].
    intros f. specialize (Hs f). specialize (Hdraw Hp f). lia.
Qed.

(** *** Byte lengths *)

(** The bytes of a datum, for a length [len] of its amount. With
    [amount_bytes] (binary digits) it is [produce_introduction_bytes]. *)
Definition datum_bytes_with (len : nat -> nat) (d : datum) : nat :=
  channel_bytes (datum_channel d)
  + (match datum_channel d with
     | LedgerChannel => 2
     | WalletChannel _ => 1
     end + len (datum_amount d))
  + 2 * 32.

Lemma datum_bytes_binary :
  forall d, datum_bytes_with amount_bytes d = produce_introduction_bytes d.
Proof. intros d. reflexivity. Qed.

(** The premise of the length that test T14 binds: the length of an
    amount does not decrease as the amount grows, and the length of a
    sum is at most the sum of the lengths. *)
Definition length_monotone (len : nat -> nat) : Prop :=
  forall x y, x <= y -> len x <= len y.

Definition length_subadditive (len : nat -> nat) : Prop :=
  forall x y, len (x + y) <= len x + len y.

Lemma amount_bytes_monotone : length_monotone amount_bytes.
Proof.
  intros x y Hxy. unfold amount_bytes.
  pose proof (Nat.log2_le_mono x y Hxy). lia.
Qed.

Lemma amount_bytes_subadditive : length_subadditive amount_bytes.
Proof.
  intros x y. unfold amount_bytes.
  destruct x as [| x']; [cbn [Nat.add]; lia |].
  destruct y as [| y']; [rewrite Nat.add_0_r; lia |].
  destruct (Nat.le_ge_cases (S x') (S y')) as [Hxy | Hxy].
  - assert (H2 : Nat.log2 (S x' + S y') <= Nat.log2 (2 * S y'))
      by (apply Nat.log2_le_mono; lia).
    rewrite Nat.log2_double in H2 by lia. lia.
  - assert (H2 : Nat.log2 (S x' + S y') <= Nat.log2 (2 * S x'))
      by (apply Nat.log2_le_mono; lia).
    rewrite Nat.log2_double in H2 by lia. lia.
Qed.

Lemma remainder_bytes_mono :
  forall len, length_monotone len ->
  forall owner r1 r2, r1 <= r2 ->
    wsum (datum_bytes_with len) (remainder_cells owner r1)
      <= wsum (datum_bytes_with len) (remainder_cells owner r2).
Proof.
  intros len Hmono owner r1 r2 Hr. unfold remainder_cells.
  destruct (Nat.eqb_spec r1 0), (Nat.eqb_spec r2 0); cbn [wsum]; try lia.
  unfold datum_bytes_with. cbn [cell datum_channel datum_amount channel_bytes].
  pose proof (Hmono r1 r2 Hr). lia.
Qed.

Lemma records_bytes :
  forall len share_a share_b,
    wsum (datum_bytes_with len) (ledger_records share_a share_b)
      = (if share_a =? 0 then 0 else 67 + len share_a)
        + (if share_b =? 0 then 0 else 67 + len share_b).
Proof.
  intros len share_a share_b. unfold ledger_records.
  destruct (share_a =? 0), (share_b =? 0);
    cbn [app wsum]; unfold datum_bytes_with, share_record, channel_bytes;
    cbn [datum_channel datum_amount channel_bytes]; lia.
Qed.

Lemma records_bytes_mono :
  forall len, length_monotone len ->
  forall a1 b1 a2 b2, a1 <= a2 -> b1 <= b2 ->
    wsum (datum_bytes_with len) (ledger_records a1 b1)
      <= wsum (datum_bytes_with len) (ledger_records a2 b2).
Proof.
  intros len Hmono a1 b1 a2 b2 Ha Hb. rewrite !records_bytes.
  pose proof (Hmono a1 a2 Ha). pose proof (Hmono b1 b2 Hb).
  destruct (Nat.eqb_spec a1 0), (Nat.eqb_spec a2 0),
    (Nat.eqb_spec b1 0), (Nat.eqb_spec b2 0); lia.
Qed.

(** A share credited by several moves: the record of the sum is at
    most the records that the moves pay, one for each credit. *)
Fixpoint record_bytes_of (len : nat -> nat) (s : nat) (amounts : list nat) : nat :=
  match amounts with
  | [] => 0
  | a :: rest => (67 + len (s + a)) + record_bytes_of len s rest
  end.

Lemma list_sum_cons : forall a l, list_sum (a :: l) = a + list_sum l.
Proof. reflexivity. Qed.

Lemma credited_record_bound :
  forall len, length_monotone len -> length_subadditive len ->
  forall s amounts,
    amounts <> [] ->
    67 + len (s + list_sum amounts) <= record_bytes_of len s amounts.
Proof.
  intros len Hmono Hsub s amounts.
  induction amounts as [| a rest IH]; intros Hne; [contradiction |].
  rewrite list_sum_cons. cbn [record_bytes_of].
  destruct rest as [| a' rest'].
  - replace (list_sum []) with 0 by reflexivity.
    cbn [record_bytes_of]. rewrite Nat.add_0_r. lia.
  - specialize (IH ltac:(discriminate)).
    pose proof (Hmono (s + (a + list_sum (a' :: rest')))
                      ((s + a) + (s + list_sum (a' :: rest')))
                      ltac:(lia)) as H1.
    pose proof (Hsub (s + a) (s + list_sum (a' :: rest'))) as H2.
    lia.
Qed.

(** *** The paid bytes of the moves of the close *)

Fixpoint paid_on (wt : datum -> nat) (c : channel)
  (charges : list (nat * list datum)) : nat :=
  match charges with
  | [] => 0
  | (_, ds) :: rest => wsum (on_weight c wt) ds + paid_on wt c rest
  end.

(** One datum counted as a weight. *)
Definition indicator (x d : datum) : nat := if datum_eq_dec d x then 1 else 0.

Lemma wsum_indicator : forall x l, wsum (indicator x) l = count x l.
Proof.
  intros x l. induction l as [| d rest IH]; [reflexivity |].
  cbn [wsum]. unfold count in *. cbn [count_occ]. rewrite IH. unfold indicator.
  destruct (datum_eq_dec d x); lia.
Qed.

Lemma on_weight_here :
  forall c wt d, datum_channel d = c -> on_weight c wt d = wt d.
Proof. intros c wt d H. unfold on_weight. rewrite (on_channel_true c d H). reflexivity. Qed.

Lemma indicator_self : forall x, indicator x x = 1.
Proof. intros x. unfold indicator. destruct (datum_eq_dec x x); [reflexivity | contradiction]. Qed.

Lemma wsum_on_indicator :
  forall c x l, datum_channel x = c -> wsum (on_weight c (indicator x)) l = count x l.
Proof.
  intros c x l Hx. rewrite <- wsum_indicator. apply wsum_ext. intros d.
  unfold on_weight, indicator.
  destruct (datum_eq_dec d x) as [Heq | Hne].
  - subst d. rewrite (on_channel_true c x Hx). reflexivity.
  - destruct (on_channel c d); reflexivity.
Qed.

Lemma count_perm : forall x l1 l2, Permutation l1 l2 -> count x l1 = count x l2.
Proof.
  intros x l1 l2 H. unfold count.
  exact (proj1 (Permutation_count_occ datum_eq_dec l1 l2) H x).
Qed.

(** The written datums of one move are the datums that its final state
    gains ([stored_growth_is_written]). *)
Lemma written_count :
  forall view m x,
    count x (move_written view m) = count x (move_final view m) - count x view.
Proof.
  intros view m x. unfold move_written, move_final, move_effect.
  rewrite <- (stored_growth_is_written (move_steps m) view
                (move_steps_remove_present m) x).
  apply count_bag_diff.
Qed.

Lemma in_ledger_records_cases :
  forall d share_a share_b,
    In d (ledger_records share_a share_b) ->
    d = share_record WalletA share_a \/ d = share_record WalletB share_b.
Proof.
  intros d share_a share_b Hin. unfold ledger_records in Hin.
  apply in_app_or in Hin.
  destruct Hin as [Hin | Hin].
  - destruct (share_a =? 0); cbn in Hin; [contradiction |].
    destruct Hin as [H | []]. left. symmetry. exact H.
  - destruct (share_b =? 0); cbn in Hin; [contradiction |].
    destruct Hin as [H | []]. right. symmetry. exact H.
Qed.

Lemma records_in :
  forall f share_a share_b,
    f <> WalletP -> 0 < records_share f share_a share_b ->
    In (share_record f (records_share f share_a share_b))
      (ledger_records share_a share_b).
Proof.
  intros f share_a share_b Hf Hpos. unfold ledger_records.
  apply in_or_app.
  destruct f; [| | contradiction]; cbn [records_share] in *.
  - left. destruct (Nat.eqb_spec share_a 0) as [H | H]; [lia |].
    left. reflexivity.
  - right. destruct (Nat.eqb_spec share_b 0) as [H | H]; [lia |].
    left. reflexivity.
Qed.

Lemma records_not_in :
  forall f v share_a share_b,
    v <> records_share f share_a share_b ->
    ~ In (share_record f v) (ledger_records share_a share_b).
Proof.
  intros f v share_a share_b Hv Hin.
  destruct (in_ledger_records_cases _ _ _ Hin) as [H | H];
    unfold share_record in H; injection H; intros; subst;
    cbn [records_share] in Hv; apply Hv; reflexivity.
Qed.

(** *** What one move pays, measured on the pre-state *)

(** The payer: the remainder of one move is a datum of its written
    content, or a datum of the pre-state that has the same bytes. *)
Lemma payer_paid_bound :
  forall wt view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    move_to m <> move_from m ->
    wsum (on_weight (WalletChannel (move_from m)) wt)
      (remainder_cells (move_from m) (balance view (move_from m) - move_amount m))
      <= wsum (on_weight (WalletChannel (move_from m)) wt) view
         + wsum (on_weight (WalletChannel (move_from m)) wt) (move_written view m).
Proof.
  intros wt view m Hpos Hfit Hto.
  destruct (Nat.eqb_spec (balance view (move_from m) - move_amount m) 0) as [Hz | Hnz].
  - unfold remainder_cells. rewrite Hz. cbn [Nat.eqb wsum]. lia.
  - remember (cell (move_from m) (balance view (move_from m) - move_amount m)) as r eqn:Hr.
    assert (Hch : datum_channel r = WalletChannel (move_from m)) by (subst r; reflexivity).
    assert (Hrem : remainder_cells (move_from m)
                     (balance view (move_from m) - move_amount m) = [r]).
    { unfold remainder_cells.
      destruct (Nat.eqb_spec (balance view (move_from m) - move_amount m) 0);
        [contradiction | subst r; reflexivity]. }
    assert (Hfinal : count r (move_final view m) = 1).
    { rewrite <- (wsum_on_indicator (WalletChannel (move_from m)) r (move_final view m) Hch).
      rewrite (payer_weight_after_move (indicator r) view m Hpos Hfit Hto), Hrem.
      cbn [wsum]. rewrite (on_weight_here _ _ r Hch), indicator_self. reflexivity. }
    pose proof (written_count view m r) as Hw. rewrite Hfinal in Hw.
    rewrite Hrem. cbn [wsum]. rewrite (on_weight_here _ wt r Hch).
    destruct (Nat.eq_dec (count r view) 0) as [H0 | H0].
    + assert (Hpos' : 0 < count r (move_written view m)) by lia.
      pose proof (wsum_on_member (WalletChannel (move_from m)) wt r
                    (move_written view m) Hch Hpos').
      lia.
    + assert (Hpos' : 0 < count r view) by lia.
      pose proof (wsum_on_member (WalletChannel (move_from m)) wt r view Hch Hpos').
      lia.
Qed.

(** Another wallet: the deposit of one move is a datum of its written
    content. *)
Lemma deposit_paid_bound :
  forall wt view m x,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    x <> move_from m ->
    on_weight (WalletChannel x) wt (cell (move_to m) (move_amount m))
      <= wsum (on_weight (WalletChannel x) wt) (move_written view m).
Proof.
  intros wt view m x Hpos Hfit Hx.
  destruct (wallet_eq_dec (move_to m) x) as [Heq | Hne].
  - remember (cell (move_to m) (move_amount m)) as y eqn:Hy.
    assert (Hch : datum_channel y = WalletChannel x)
      by (subst y; cbn [cell datum_channel]; rewrite Heq; reflexivity).
    assert (Hfinal : count y (move_final view m) = count y view + 1).
    { rewrite <- (wsum_on_indicator (WalletChannel x) y (move_final view m) Hch),
              <- (wsum_on_indicator (WalletChannel x) y view Hch).
      rewrite (other_weight_after_move (indicator y) view m x Hpos Hfit Hx).
      rewrite <- Hy, (on_weight_here _ _ y Hch), indicator_self. reflexivity. }
    pose proof (written_count view m y) as Hw. rewrite Hfinal in Hw.
    assert (Hpos' : 0 < count y (move_written view m)) by lia.
    rewrite (on_weight_here _ wt y Hch).
    exact (wsum_on_member (WalletChannel x) wt y (move_written view m) Hch Hpos').
  - assert (H0 : on_weight (WalletChannel x) wt (cell (move_to m) (move_amount m)) = 0).
    { unfold on_weight. rewrite on_channel_false; [reflexivity |].
      cbn [cell datum_channel]. congruence. }
    lia.
Qed.

(** The ledger: a move to the process from a funder pays the funder's
    new record. *)
Lemma ledger_paid_bound :
  forall wt view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    move_to m <> move_from m ->
    is_process (move_to m) = true ->
    ledger_canonical view ->
    wt (share_record (move_from m) (share_of view (move_from m) + move_amount m))
      <= wsum (on_weight LedgerChannel wt) (move_written view m).
Proof.
  intros wt view m Hpos Hfit Hto Hpt Hcanon.
  assert (Hfrom : move_from m <> WalletP).
  { intros Heq. apply Hto. rewrite (is_process_true _ Hpt), Heq. reflexivity. }
  destruct (ledger_after_move view m Hpos Hfit Hto Hcanon) as [Hc1 [Hcredit _]].
  assert (Hshare : share_of (move_final view m) (move_from m)
                     = share_of view (move_from m) + move_amount m).
  { rewrite (Hcredit Hpt (move_from m)), wallet_if_same. reflexivity. }
  remember (share_record (move_from m) (share_of view (move_from m) + move_amount m))
    as y eqn:Hy.
  assert (Hch : datum_channel y = LedgerChannel) by (subst y; reflexivity).
  assert (Hledger : forall v, count y (ledger_of v) = count y v).
  { intros v. unfold ledger_of. rewrite count_filter, (on_channel_true _ y Hch).
    reflexivity. }
  assert (Hfinal : 0 < count y (move_final view m)).
  { rewrite <- Hledger, (count_perm y _ _ Hc1).
    rewrite Hy, <- Hshare, (canonical_share (move_final view m) (move_from m) Hc1).
    apply count_in, records_in; [exact Hfrom |].
    rewrite <- (canonical_share (move_final view m) (move_from m) Hc1), Hshare. lia. }
  assert (Hpre : count y view = 0).
  { rewrite <- Hledger, (count_perm y _ _ Hcanon).
    apply count_not_in. rewrite Hy. apply records_not_in.
    rewrite <- (canonical_share view (move_from m) Hcanon). lia. }
  pose proof (written_count view m y) as Hw.
  assert (Hpos' : 0 < count y (move_written view m)) by lia.
  exact (wsum_on_member LedgerChannel wt y (move_written view m) Hch Hpos').
Qed.

(** *** The close: each channel grows by at most what its moves paid *)

Lemma remainder_weight_self :
  forall owner wt rest,
    wsum (on_weight (WalletChannel owner) wt) (remainder_cells owner rest)
      = wsum wt (remainder_cells owner rest).
Proof.
  intros owner wt rest. rewrite remainder_weight.
  destruct (channel_eq_dec (WalletChannel owner) (WalletChannel owner));
    [reflexivity | contradiction].
Qed.

Lemma close_payer_paid :
  forall len, length_monotone len ->
  forall w pre calls,
    leaves w calls ->
    close_total calls <= balance pre w ->
    wsum (on_weight (WalletChannel w) (datum_bytes_with len)) (close_final pre calls)
      <= wsum (on_weight (WalletChannel w) (datum_bytes_with len)) pre
         + paid_on (datum_bytes_with len) (WalletChannel w)
             (close_charges PreStateRule pre pre calls).
Proof.
  intros len Hmono w pre calls Hleaves Hfit.
  destruct calls as [| k rest].
  - cbn [close_final close_charges paid_on]. lia.
  - rewrite (close_charges_all pre w (k :: rest) pre Hleaves Hfit).
    rewrite (close_payer_weight (datum_bytes_with len) w (k :: rest) pre
               Hleaves Hfit ltac:(discriminate)).
    destruct (leaves_head w k rest Hleaves) as [Hfrom [Hto Hpos]].
    assert (Hfit1 : move_amount (close_move k) <= balance pre (move_from (close_move k)))
      by (rewrite Hfrom; cbn [close_total] in Hfit; lia).
    assert (Hto1 : move_to (close_move k) <> move_from (close_move k))
      by (rewrite Hfrom; exact Hto).
    pose proof (payer_paid_bound (datum_bytes_with len) pre (close_move k)
                  Hpos Hfit1 Hto1) as Hpaid.
    rewrite Hfrom in Hpaid.
    rewrite remainder_weight_self in Hpaid.
    rewrite remainder_weight_self.
    pose proof (remainder_bytes_mono len Hmono w
                  (balance pre w - close_total (k :: rest))
                  (balance pre w - move_amount (close_move k))
                  ltac:(cbn [close_total]; lia)) as Hmono'.
    cbn [map paid_on]. lia.
Qed.

Lemma deposits_on_paid :
  forall wt w x pre calls,
    leaves w calls ->
    close_total calls <= balance pre w ->
    x <> w ->
    deposits_on x wt calls
      <= paid_on wt (WalletChannel x)
           (map (fun k => (close_owner k, move_written pre (close_move k))) calls).
Proof.
  intros wt w x pre calls. induction calls as [| k rest IH]; intros Hleaves Hfit Hx.
  - cbn [deposits_on map paid_on]. lia.
  - destruct (leaves_head w k rest Hleaves) as [Hfrom [_ Hpos]].
    cbn [close_total] in Hfit.
    assert (Hfit1 : move_amount (close_move k) <= balance pre (move_from (close_move k)))
      by (rewrite Hfrom; lia).
    assert (Hx1 : x <> move_from (close_move k)) by (rewrite Hfrom; exact Hx).
    pose proof (deposit_paid_bound wt pre (close_move k) x Hpos Hfit1 Hx1) as Hk.
    specialize (IH (leaves_tail w k rest Hleaves) ltac:(lia) Hx).
    cbn [deposits_on map paid_on]. lia.
Qed.

Lemma close_other_paid :
  forall wt w x pre calls,
    leaves w calls ->
    close_total calls <= balance pre w ->
    x <> w ->
    wsum (on_weight (WalletChannel x) wt) (close_final pre calls)
      <= wsum (on_weight (WalletChannel x) wt) pre
         + paid_on wt (WalletChannel x) (close_charges PreStateRule pre pre calls).
Proof.
  intros wt w x pre calls Hleaves Hfit Hx.
  rewrite (close_other_weight wt w x calls pre Hleaves Hfit Hx).
  rewrite (close_charges_all pre w calls pre Hleaves Hfit).
  pose proof (deposits_on_paid wt w x pre calls Hleaves Hfit Hx). lia.
Qed.

Fixpoint credited_amounts (calls : list close_call) : list nat :=
  match calls with
  | [] => []
  | k :: rest =>
      if is_process (move_to (close_move k))
      then move_amount (close_move k) :: credited_amounts rest
      else credited_amounts rest
  end.

Lemma credited_sum : forall calls, list_sum (credited_amounts calls) = credits_of calls.
Proof.
  induction calls as [| k rest IH]; [reflexivity |].
  cbn [credited_amounts credits_of].
  destruct (is_process (move_to (close_move k))).
  - rewrite list_sum_cons, IH. reflexivity.
  - rewrite IH. reflexivity.
Qed.

Lemma credited_paid :
  forall len w pre calls,
    leaves w calls ->
    close_total calls <= balance pre w ->
    ledger_canonical pre ->
    record_bytes_of len (share_of pre w) (credited_amounts calls)
      <= paid_on (datum_bytes_with len) LedgerChannel
           (map (fun k => (close_owner k, move_written pre (close_move k))) calls).
Proof.
  intros len w pre calls. induction calls as [| k rest IH]; intros Hleaves Hfit Hcanon.
  - cbn [credited_amounts record_bytes_of map paid_on]. lia.
  - destruct (leaves_head w k rest Hleaves) as [Hfrom [Hto Hpos]].
    cbn [close_total] in Hfit.
    assert (Hfit1 : move_amount (close_move k) <= balance pre (move_from (close_move k)))
      by (rewrite Hfrom; lia).
    assert (Hto1 : move_to (close_move k) <> move_from (close_move k))
      by (rewrite Hfrom; exact Hto).
    specialize (IH (leaves_tail w k rest Hleaves) ltac:(lia) Hcanon).
    cbn [credited_amounts map paid_on].
    destruct (is_process (move_to (close_move k))) eqn:Hpt.
    + cbn [record_bytes_of].
      pose proof (ledger_paid_bound (datum_bytes_with len) pre (close_move k)
                    Hpos Hfit1 Hto1 Hpt Hcanon) as Hk.
      rewrite Hfrom in Hk.
      assert (Hb : datum_bytes_with len
                     (share_record w (share_of pre w + move_amount (close_move k)))
                   = 67 + len (share_of pre w + move_amount (close_move k)))
        by (unfold datum_bytes_with, share_record, channel_bytes;
            cbn [datum_channel datum_amount channel_bytes]; lia).
      lia.
    + lia.
Qed.

Lemma close_ledger_paid_not_process :
  forall len, length_monotone len -> length_subadditive len ->
  forall w pre calls,
    leaves w calls ->
    close_total calls <= balance pre w ->
    is_process w = false ->
    ledger_canonical pre ->
    wsum (on_weight LedgerChannel (datum_bytes_with len)) (close_final pre calls)
      <= wsum (on_weight LedgerChannel (datum_bytes_with len)) pre
         + paid_on (datum_bytes_with len) LedgerChannel
             (close_charges PreStateRule pre pre calls).
Proof.
  intros len Hmono Hsub w pre calls Hleaves Hfit Hw Hcanon.
  destruct (close_ledger_not_process w calls pre Hleaves Hfit Hw Hcanon) as [Hc Hs].
  rewrite (ledger_weight_canonical _ _ Hc), (ledger_weight_canonical _ _ Hcanon).
  rewrite (close_charges_all pre w calls pre Hleaves Hfit).
  pose proof (credited_paid len w pre calls Hleaves Hfit Hcanon) as Hpaid.
  destruct (Nat.eq_dec (credits_of calls) 0) as [Hc0 | Hc0].
  - assert (Heq : forall f, share_of (close_final pre calls) f = share_of pre f)
      by (intros f; rewrite Hs, Hc0; destruct (wallet_eq_dec f w); lia).
    rewrite !Heq. lia.
  - assert (Hsum : list_sum (credited_amounts calls) = credits_of calls)
      by apply credited_sum.
    assert (Hne : credited_amounts calls <> []).
    { intros Hnil. rewrite Hnil in Hsum. cbn in Hsum. lia. }
    pose proof (credited_record_bound len Hmono Hsub (share_of pre w) _ Hne) as Hrec.
    rewrite Hsum in Hrec.
    rewrite !Hs, !records_bytes.
    destruct w; [| | discriminate].
    + rewrite wallet_if_same, (wallet_if_other WalletB WalletA) by discriminate.
      rewrite Nat.add_0_r.
      destruct (Nat.eqb_spec (share_of pre WalletA + credits_of calls) 0),
        (Nat.eqb_spec (share_of pre WalletA) 0),
        (Nat.eqb_spec (share_of pre WalletB) 0); lia.
    + rewrite wallet_if_same, (wallet_if_other WalletA WalletB) by discriminate.
      rewrite Nat.add_0_r.
      destruct (Nat.eqb_spec (share_of pre WalletB + credits_of calls) 0),
        (Nat.eqb_spec (share_of pre WalletA) 0),
        (Nat.eqb_spec (share_of pre WalletB) 0); lia.
Qed.

Lemma close_ledger_paid_process :
  forall len, length_monotone len ->
  forall pre calls,
    leaves WalletP calls ->
    close_total calls <= balance pre WalletP ->
    ledger_canonical pre ->
    wsum (on_weight LedgerChannel (datum_bytes_with len)) (close_final pre calls)
      <= wsum (on_weight LedgerChannel (datum_bytes_with len)) pre.
Proof.
  intros len Hmono pre calls Hleaves Hfit Hcanon.
  destruct (close_ledger_process calls pre Hleaves Hfit Hcanon) as [Hc Hs].
  rewrite (ledger_weight_canonical _ _ Hc), (ledger_weight_canonical _ _ Hcanon).
  apply records_bytes_mono; [exact Hmono | apply Hs | apply Hs].
Qed.

Lemma close_total_perm :
  forall calls1 calls2, Permutation calls1 calls2 -> close_total calls1 = close_total calls2.
Proof. intros calls1 calls2 H. induction H; cbn [close_total]; lia. Qed.

Lemma leaves_perm :
  forall w calls1 calls2, Permutation calls1 calls2 -> leaves w calls1 -> leaves w calls2.
Proof.
  intros w calls1 calls2 Hp H k Hin. apply H.
  eapply Permutation_in; [apply Permutation_sym; exact Hp | exact Hin].
Qed.

Lemma close_draw_perm :
  forall owner c1 c2, Permutation c1 c2 -> close_draw owner c1 = close_draw owner c2.
Proof.
  intros owner c1 c2 H.
  induction H as [| x l l' H IH | x y l | l l' l'' H1 IH1 H2 IH2].
  - reflexivity.
  - destruct x as [o ds]. cbn [close_draw]. rewrite IH. reflexivity.
  - destruct x as [o1 ds1], y as [o2 ds2]. cbn [close_draw]. lia.
  - rewrite IH1, IH2. reflexivity.
Qed.

(** ** Results of the rule of F9 *)

(** (i) The charges of the close are the same for every order of its
    moves, so replay computes the close draws of play in any order. *)
Theorem close_charge_is_order_free :
  forall pre w calls1 calls2,
    Permutation calls1 calls2 ->
    leaves w calls1 ->
    close_total calls1 <= balance pre w ->
    Permutation (close_charges PreStateRule pre pre calls1)
                (close_charges PreStateRule pre pre calls2) /\
    forall owner,
      close_draw owner (close_charges PreStateRule pre pre calls1)
        = close_draw owner (close_charges PreStateRule pre pre calls2).
Proof.
  intros pre w calls1 calls2 Hp Hleaves Hfit.
  assert (Hleaves2 : leaves w calls2) by exact (leaves_perm w _ _ Hp Hleaves).
  assert (Hfit2 : close_total calls2 <= balance pre w)
    by (rewrite <- (close_total_perm _ _ Hp); exact Hfit).
  rewrite (close_charges_all pre w calls1 pre Hleaves Hfit),
          (close_charges_all pre w calls2 pre Hleaves2 Hfit2).
  assert (Hmap : Permutation
                   (map (fun k => (close_owner k, move_written pre (close_move k))) calls1)
                   (map (fun k => (close_owner k, move_written pre (close_move k))) calls2))
    by (apply Permutation_map; exact Hp).
  split; [exact Hmap |].
  intros owner. apply close_draw_perm. exact Hmap.
Qed.

(** (ii) After the close, the bytes on each channel grow by at most
    what the moves of the close paid on that channel, for every length
    of the amounts that is monotone and subadditive. *)
Theorem close_bytes_paid_per_channel :
  forall len, length_monotone len -> length_subadditive len ->
  forall w pre calls c,
    leaves w calls ->
    close_total calls <= balance pre w ->
    ledger_canonical pre ->
    wsum (on_weight c (datum_bytes_with len)) (close_final pre calls)
      <= wsum (on_weight c (datum_bytes_with len)) pre
         + paid_on (datum_bytes_with len) c (close_charges PreStateRule pre pre calls).
Proof.
  intros len Hmono Hsub w pre calls c Hleaves Hfit Hcanon.
  destruct c as [x |].
  - destruct (wallet_eq_dec x w) as [Heq | Hx].
    + subst x. exact (close_payer_paid len Hmono w pre calls Hleaves Hfit).
    + exact (close_other_paid (datum_bytes_with len) w x pre calls Hleaves Hfit Hx).
  - destruct (is_process w) eqn:Hw.
    + assert (HwP : w = WalletP) by (apply is_process_true; exact Hw). subst w.
      pose proof (close_ledger_paid_process len Hmono pre calls Hleaves Hfit Hcanon).
      lia.
    + exact (close_ledger_paid_not_process len Hmono Hsub w pre calls
               Hleaves Hfit Hw Hcanon).
Qed.

(** The binary byte length of the code ([amount_bytes]) is monotone and
    subadditive, so (ii) holds for [produce_introduction_bytes]. *)
Corollary close_bytes_paid_per_channel_binary :
  forall w pre calls c,
    leaves w calls ->
    close_total calls <= balance pre w ->
    ledger_canonical pre ->
    wsum (on_weight c produce_introduction_bytes) (close_final pre calls)
      <= wsum (on_weight c produce_introduction_bytes) pre
         + paid_on produce_introduction_bytes c (close_charges PreStateRule pre pre calls).
Proof.
  intros w pre calls c Hleaves Hfit Hcanon.
  exact (close_bytes_paid_per_channel amount_bytes amount_bytes_monotone
           amount_bytes_subadditive w pre calls c Hleaves Hfit Hcanon).
Qed.


(** ** Rule A in the close (model 6.5)

    Added by the ca-canary merge of 2026-11-28 (DR-139, model 6.5; the
    case 2 arbitration record, C2-1 and C2-3). In the close, a metered
    call first runs its journal-closed effect alone on an overlay of
    closePre. When this dry run refuses, the call is refused: it writes
    nothing and pays nothing (A1). Otherwise the call runs live, and a
    live refusal leaves it uncharged (A2). The dry run refuses a move of
    amount 0 (rev_stack/ops.rs InvalidAmount) and a move that does not
    fit the payer's balance on closePre ([dry_run_accepts]). An accepted
    move pays written(move) on closePre, the charge of F9.

    [close_charges_pre_live] and [close_final_pre_live] are the close
    under Rule A in one order. Under [leaves] and fit they are
    [close_charges] and [close_final] ([close_charges_pre_live_eq]), so
    the results of F9 above hold for them
    ([close_charge_is_order_free_pre_live]). The per-channel claim (A4)
    holds with no premise on the moves
    ([close_bytes_paid_per_channel_rule_a]): for every list of moves in
    every order, and for every length of the amounts that is monotone and
    subadditive, the bytes on each channel after the close are at most
    its bytes on closePre plus the bytes that the accepted moves paid on
    it. A live move can write more than its dry run, because the live
    remainder of the payer and the live share of a funder include what
    the earlier moves of the close deposited and credited. The proof
    bounds this excess by the deposits and credits that those earlier
    moves paid for.

    The moves are those of [move_steps]: a payer, a receiver, an amount,
    a credit of the payer's share when the receiver is the process, and a
    pro-rata draw when the payer is the process, with a payer that may be
    the receiver. refuse and returnGrant are outside the theorem: their
    amounts are read live from the ledger, which a [move] does not model.
    The mints and replaceHook are outside too: they are not moves. The
    TLA+ model NativeCloseOrder.tla checks ChannelBytesPaid for refuse
    (traces refuseFund, fundThenRefuse and lenCross), for replaceHook
    (hookWrite and purseRace) and for a mint (purseRace). *)

Definition dry_run_accepts (pre : list datum) (m : move) : bool :=
  (0 <? move_amount m) && spendable pre m.

Definition rule_a_accepts (pre view : list datum) (m : move) : bool :=
  dry_run_accepts pre m && spendable view m.

Fixpoint close_charges_pre_live (pre view : list datum) (calls : list close_call)
  : list (nat * list datum) :=
  match calls with
  | [] => []
  | k :: rest =>
      if rule_a_accepts pre view (close_move k)
      then (close_owner k, move_written pre (close_move k))
             :: close_charges_pre_live pre (move_final view (close_move k)) rest
      else close_charges_pre_live pre view rest
  end.

Fixpoint close_final_pre_live (pre view : list datum) (calls : list close_call)
  : list datum :=
  match calls with
  | [] => view
  | k :: rest =>
      close_final_pre_live pre
        (if rule_a_accepts pre view (close_move k)
         then move_final view (close_move k) else view) rest
  end.

Lemma rule_a_accepts_true :
  forall pre view m,
    rule_a_accepts pre view m = true ->
    0 < move_amount m /\ move_amount m <= balance pre (move_from m) /\
    move_amount m <= balance view (move_from m).
Proof.
  intros pre view m H. unfold rule_a_accepts, dry_run_accepts, spendable in H.
  apply andb_true_iff in H. destruct H as [H Hv].
  apply andb_true_iff in H. destruct H as [Hp Hs].
  apply Nat.ltb_lt in Hp. apply Nat.leb_le in Hs. apply Nat.leb_le in Hv.
  split; [exact Hp |]. split; [exact Hs | exact Hv].
Qed.

(** *** Rule A under [leaves] and fit *)

Lemma close_pre_live_agrees :
  forall pre w calls view,
    leaves w calls ->
    close_total calls <= balance view w ->
    close_total calls <= balance pre w ->
    close_charges_pre_live pre view calls = close_charges PreStateRule pre view calls /\
    close_final_pre_live pre view calls = close_final view calls.
Proof.
  intros pre w calls. induction calls as [| k rest IH]; intros view Hleaves Hfit Hpre.
  - split; reflexivity.
  - destruct (close_step_facts w k rest view Hleaves Hfit)
      as [Hpos [_ [_ [Hsp Hrest]]]].
    destruct (leaves_head w k rest Hleaves) as [Hfrom _].
    assert (Hacc : rule_a_accepts pre view (close_move k) = true).
    { unfold rule_a_accepts, dry_run_accepts. rewrite Hsp, andb_true_r.
      apply andb_true_iff. split; [apply Nat.ltb_lt; exact Hpos |].
      unfold spendable. apply Nat.leb_le. rewrite Hfrom.
      cbn [close_total] in Hpre. lia. }
    cbn [close_charges_pre_live close_final_pre_live].
    rewrite Hacc, (close_charges_cons PreStateRule pre view k rest Hsp),
      (close_final_cons view k rest Hsp).
    cbn [close_charge].
    destruct (IH (move_final view (close_move k)) (leaves_tail w k rest Hleaves) Hrest
                ltac:(cbn [close_total] in Hpre; lia)) as [Hc Hf].
    rewrite Hc, Hf. split; reflexivity.
Qed.

(** When the moves of the close leave one wallet and fit its pre-state
    together, Rule A accepts every move, so the close under Rule A is the
    close of F9. *)
Lemma close_charges_pre_live_eq :
  forall pre w calls,
    leaves w calls ->
    close_total calls <= balance pre w ->
    close_charges_pre_live pre pre calls = close_charges PreStateRule pre pre calls /\
    close_final_pre_live pre pre calls = close_final pre calls.
Proof.
  intros pre w calls Hleaves Hfit.
  exact (close_pre_live_agrees pre w calls pre Hleaves Hfit Hfit).
Qed.

Corollary close_charge_is_order_free_pre_live :
  forall pre w calls1 calls2,
    Permutation calls1 calls2 ->
    leaves w calls1 ->
    close_total calls1 <= balance pre w ->
    Permutation (close_charges_pre_live pre pre calls1)
                (close_charges_pre_live pre pre calls2) /\
    forall owner,
      close_draw owner (close_charges_pre_live pre pre calls1)
        = close_draw owner (close_charges_pre_live pre pre calls2).
Proof.
  intros pre w calls1 calls2 Hp Hleaves Hfit.
  assert (Hleaves2 : leaves w calls2) by exact (leaves_perm w _ _ Hp Hleaves).
  assert (Hfit2 : close_total calls2 <= balance pre w)
    by (rewrite <- (close_total_perm _ _ Hp); exact Hfit).
  rewrite (proj1 (close_charges_pre_live_eq pre w calls1 Hleaves Hfit)),
          (proj1 (close_charges_pre_live_eq pre w calls2 Hleaves2 Hfit2)).
  exact (close_charge_is_order_free pre w calls1 calls2 Hp Hleaves Hfit).
Qed.

(** *** Facts of one move with no premise on its receiver *)

Lemma cell_bytes_with :
  forall len owner amount, datum_bytes_with len (cell owner amount) = 66 + len amount.
Proof.
  intros len owner amount. unfold datum_bytes_with, cell, channel_bytes.
  cbn [datum_channel datum_amount]. lia.
Qed.

Lemma remove_one_perm :
  forall d l, In d l -> Permutation l (d :: remove_one d l).
Proof.
  intros d l. induction l as [| y rest IH]; intros Hin.
  - destruct Hin.
  - cbn [remove_one]. destruct (datum_eq_dec y d) as [Hyd | Hyd].
    + subst y. apply Permutation_refl.
    + destruct Hin as [Hyd' | Hin]; [contradiction |].
      eapply perm_trans; [apply perm_skip, IH, Hin | apply perm_swap].
Qed.

(** A sub-multiset weighs at most the multiset. *)
Lemma wsum_sub_bag :
  forall wt l1 l2, (forall y, count y l1 <= count y l2) -> wsum wt l1 <= wsum wt l2.
Proof.
  intros wt l1. induction l1 as [| d rest IH]; intros l2 Hsub.
  - cbn [wsum]. lia.
  - assert (Hin : In d l2).
    { apply (count_occ_In datum_eq_dec). specialize (Hsub d).
      unfold count in Hsub. cbn [count_occ] in Hsub.
      destruct (datum_eq_dec d d) as [_ | Hne]; [lia | contradiction]. }
    rewrite (wsum_perm wt l2 _ (remove_one_perm d l2 Hin)). cbn [wsum].
    assert (Hrest : forall y, count y rest <= count y (remove_one d l2)).
    { intros y. rewrite count_remove_one. specialize (Hsub y).
      unfold count in Hsub |- *. cbn [count_occ] in Hsub.
      destruct (datum_eq_dec d y); lia. }
    specialize (IH (remove_one d l2) Hrest). lia.
Qed.

(** The state after a move weighs at most the state before it and its
    written content. *)
Lemma final_le_view_written :
  forall wt view m,
    wsum wt (move_final view m) <= wsum wt view + wsum wt (move_written view m).
Proof.
  intros wt view m. rewrite <- wsum_app. apply wsum_sub_bag.
  intros y. rewrite count_app, written_count. lia.
Qed.

(** A wallet channel after a move: the remainder of the payer replaces
    the payer's cells, and the receiver gains the deposit. *)
Lemma wallet_weight_after_move :
  forall wt view m x,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    wsum (on_weight (WalletChannel x) wt) (move_final view m)
      = (if wallet_eq_dec x (move_from m)
         then wsum wt (remainder_cells (move_from m)
                         (balance view (move_from m) - move_amount m))
         else wsum (on_weight (WalletChannel x) wt) view)
        + on_weight (WalletChannel x) wt (cell (move_to m) (move_amount m)).
Proof.
  intros wt view m x Hpos Hfit.
  rewrite move_final_steps. cbv zeta.
  set (c := WalletChannel x).
  set (v1 := apply_step view (spend_step (move_from m) (move_amount m) view)).
  set (v2 := apply_step v1 (deposit_step (move_to m) (move_amount m) v1)).
  assert (H1 : wsum (on_weight c wt) v1
               = if wallet_eq_dec x (move_from m)
                 then wsum wt (remainder_cells (move_from m)
                                 (balance view (move_from m) - move_amount m))
                 else wsum (on_weight c wt) view).
  { subst v1 c. rewrite weight_after_spend by assumption.
    rewrite remainder_weight.
    destruct (wallet_eq_dec x (move_from m)) as [Hx | Hx].
    - subst x.
      destruct (channel_eq_dec (WalletChannel (move_from m))
                  (WalletChannel (move_from m))) as [_ | Hne];
        [lia | contradiction].
    - destruct (channel_eq_dec (WalletChannel x) (WalletChannel (move_from m)))
        as [Heq | _]; [congruence | lia]. }
  assert (H2 : wsum (on_weight c wt) v2
               = wsum (on_weight c wt) v1
                 + on_weight c wt (cell (move_to m) (move_amount m)))
    by (subst v2; apply weight_after_deposit).
  assert (H3 : wsum (on_weight c wt)
                 (if is_process (move_to m)
                  then apply_step v2 (credit_step (move_from m) (move_amount m) v2)
                  else v2)
               = wsum (on_weight c wt) v2).
  { destruct (is_process (move_to m)); [| reflexivity].
    destruct (credit_is_write (move_from m) (move_amount m) v2) as [sa [sb ->]].
    apply wallet_weight_after_write. }
  destruct (is_process (move_from m)).
  - destruct (draw_is_write (move_amount m)
                (if is_process (move_to m)
                 then apply_step v2 (credit_step (move_from m) (move_amount m) v2)
                 else v2)) as [sa [sb ->]].
    subst c. rewrite wallet_weight_after_write. rewrite H3, H2, H1. reflexivity.
  - rewrite H3, H2, H1. reflexivity.
Qed.

Lemma on_weight_cell :
  forall wt x owner amount,
    on_weight (WalletChannel x) wt (cell owner amount)
      = if wallet_eq_dec x owner then wt (cell owner amount) else 0.
Proof.
  intros wt x owner amount. unfold on_weight, on_channel. cbn [cell datum_channel].
  destruct (channel_eq_dec (WalletChannel owner) (WalletChannel x)) as [Heq | Hne];
    destruct (wallet_eq_dec x owner) as [Hx | Hx]; try reflexivity.
  - exfalso. apply Hx. injection Heq as Heq. symmetry. exact Heq.
  - exfalso. apply Hne. rewrite Hx. reflexivity.
Qed.

Lemma remainder_amount :
  forall owner r, wsum datum_amount (remainder_cells owner r) = r.
Proof.
  intros owner r. unfold remainder_cells.
  destruct (Nat.eqb_spec r 0) as [H0 | H0]; cbn [wsum cell datum_amount]; lia.
Qed.

Lemma balance_after_move_any :
  forall view m x,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    balance (move_final view m) x
      = (if wallet_eq_dec x (move_from m)
         then balance view (move_from m) - move_amount m
         else balance view x)
        + (if wallet_eq_dec x (move_to m) then move_amount m else 0).
Proof.
  intros view m x Hpos Hfit.
  rewrite (balance_wsum (move_final view m) x),
    (wallet_weight_after_move datum_amount view m x Hpos Hfit), on_weight_cell.
  destruct (wallet_eq_dec x (move_from m)) as [Hx | Hx].
  - rewrite remainder_amount.
    destruct (wallet_eq_dec x (move_to m)); cbn [cell datum_amount]; lia.
  - rewrite <- balance_wsum.
    destruct (wallet_eq_dec x (move_to m)); cbn [cell datum_amount]; lia.
Qed.

(** After the spend and the deposit of a move from a wallet to itself,
    the ledger is canonical and no share grows. *)
Lemma ledger_after_self_move :
  forall view m,
    0 < move_amount m -> move_amount m <= balance view (move_from m) ->
    move_to m = move_from m ->
    ledger_canonical view ->
    ledger_canonical (move_final view m) /\
    forall f, share_of (move_final view m) f <= share_of view f.
Proof.
  intros view m Hpos Hfit Hself Hcanon.
  pose proof (ledger_after_spend_deposit view m Hpos Hfit Hcanon) as Hsd.
  cbv zeta in Hsd. destruct Hsd as [Hc2 Hs2].
  rewrite move_final_steps. cbv zeta.
  set (v1 := apply_step view (spend_step (move_from m) (move_amount m) view)) in *.
  set (v2 := apply_step v1 (deposit_step (move_to m) (move_amount m) v1)) in *.
  rewrite Hself.
  destruct (is_process (move_from m)) eqn:Hp; cbv iota.
  - assert (HP : move_from m = WalletP) by (apply is_process_true; exact Hp).
    assert (Hcr : credit_step (move_from m) (move_amount m) v2
                  = write_step (share_of v2 WalletA) (share_of v2 WalletB) v2)
      by (rewrite HP; reflexivity).
    rewrite Hcr.
    set (v3 := apply_step v2 (write_step (share_of v2 WalletA) (share_of v2 WalletB) v2)).
    destruct (draw_shares (move_amount m) v3) as [sa [sb [Heq [Ha Hb]]]].
    rewrite Heq.
    split; [apply canonical_after_write |].
    intros f. rewrite share_after_write.
    assert (H3 : forall g, share_of v3 g
                   = records_share g (share_of v2 WalletA) (share_of v2 WalletB))
      by (intros g; subst v3; apply share_after_write).
    rewrite !H3 in Ha, Hb. cbn [records_share] in Ha, Hb.
    rewrite !Hs2 in Ha, Hb.
    destruct f; cbn [records_share]; lia.
  - split; [exact Hc2 |]. intros f. rewrite Hs2. lia.
Qed.

(** *** Byte lengths of several deposits and credits *)

Fixpoint deposit_bytes (len : nat -> nat) (ds : list nat) : nat :=
  match ds with
  | [] => 0
  | d :: rest => (66 + len d) + deposit_bytes len rest
  end.

Lemma deposit_bytes_sum :
  forall len, length_subadditive len ->
  forall ds, ds <> [] -> 66 + len (list_sum ds) <= deposit_bytes len ds.
Proof.
  intros len Hsub ds. induction ds as [| d rest IH]; intros Hne; [contradiction |].
  rewrite list_sum_cons. cbn [deposit_bytes].
  destruct rest as [| d' rest'].
  - replace (list_sum []) with 0 by reflexivity. rewrite Nat.add_0_r.
    cbn [deposit_bytes]. lia.
  - specialize (IH ltac:(discriminate)).
    pose proof (Hsub d (list_sum (d' :: rest'))). lia.
Qed.

(** A remainder that the earlier deposits of the close enlarged: its
    bytes are at most the bytes of the remainder on closePre plus the
    bytes of those deposits. *)
Lemma remainder_growth :
  forall len, length_monotone len -> length_subadditive len ->
  forall owner r_live r_pre ds,
    r_live <= r_pre + list_sum ds ->
    wsum (datum_bytes_with len) (remainder_cells owner r_live)
      <= wsum (datum_bytes_with len) (remainder_cells owner r_pre)
         + deposit_bytes len ds.
Proof.
  intros len Hmono Hsub owner r_live r_pre ds Hr.
  unfold remainder_cells.
  destruct (Nat.eqb_spec r_live 0) as [Hl | Hl]; [cbn [wsum]; lia |].
  cbn [wsum]. rewrite cell_bytes_with.
  destruct ds as [| d rest].
  - replace (list_sum []) with 0 in Hr by reflexivity.
    destruct (Nat.eqb_spec r_pre 0) as [Hp | Hp]; [lia |].
    cbn [wsum deposit_bytes]. rewrite cell_bytes_with.
    pose proof (Hmono r_live r_pre ltac:(lia)). lia.
  - pose proof (deposit_bytes_sum len Hsub (d :: rest) ltac:(discriminate)) as Hd.
    destruct (Nat.eqb_spec r_pre 0) as [Hp | Hp].
    + cbn [wsum]. pose proof (Hmono r_live (list_sum (d :: rest)) ltac:(lia)). lia.
    + cbn [wsum]. rewrite cell_bytes_with.
      pose proof (Hmono r_live (r_pre + list_sum (d :: rest)) Hr).
      pose proof (Hsub r_pre (list_sum (d :: rest))). lia.
Qed.

(** The record of a share after the credits [cs] of the close: its bytes
    are at most the bytes of the record on closePre plus the records that
    the credits paid. *)
Lemma record_term_bound :
  forall len, length_monotone len -> length_subadditive len ->
  forall s p cs,
    s <= p + list_sum cs ->
    (if s =? 0 then 0 else 67 + len s)
      <= (if p =? 0 then 0 else 67 + len p) + record_bytes_of len p cs.
Proof.
  intros len Hmono Hsub s p cs Hs.
  destruct (Nat.eqb_spec s 0) as [H0 | H0]; [lia |].
  destruct cs as [| c rest].
  - replace (list_sum []) with 0 in Hs by reflexivity.
    destruct (Nat.eqb_spec p 0) as [Hp | Hp]; [lia |].
    cbn [record_bytes_of]. pose proof (Hmono s p ltac:(lia)). lia.
  - pose proof (credited_record_bound len Hmono Hsub p (c :: rest) ltac:(discriminate))
      as Hrec.
    pose proof (Hmono s (p + list_sum (c :: rest)) Hs).
    destruct (Nat.eqb_spec p 0); lia.
Qed.

(** *** The close under Rule A, one channel at a time *)

(** One accepted move on a wallet channel [x]. The invariant of the
    close: the bytes on [x] are at most its bytes on closePre plus the
    paid bytes; the balance of [x] is at most its balance on closePre
    plus the deposits [ds] that moves from other wallets made to [x];
    and those deposits are paid. *)
Lemma wallet_step_rule_a :
  forall len, length_monotone len -> length_subadditive len ->
  forall pre view m x ds paid,
    0 < move_amount m -> move_amount m <= balance pre (move_from m) ->
    move_amount m <= balance view (move_from m) ->
    wsum (on_weight (WalletChannel x) (datum_bytes_with len)) view
      <= wsum (on_weight (WalletChannel x) (datum_bytes_with len)) pre + paid ->
    balance view x <= balance pre x + list_sum ds ->
    deposit_bytes len ds <= paid ->
    let W := wsum (on_weight (WalletChannel x) (datum_bytes_with len))
               (move_written pre m) in
    let ds' := if wallet_eq_dec x (move_from m) then ds
               else if wallet_eq_dec x (move_to m) then move_amount m :: ds
               else ds in
    wsum (on_weight (WalletChannel x) (datum_bytes_with len)) (move_final view m)
      <= wsum (on_weight (WalletChannel x) (datum_bytes_with len)) pre + (paid + W) /\
    balance (move_final view m) x <= balance pre x + list_sum ds' /\
    deposit_bytes len ds' <= paid + W.
Proof.
  intros len Hmono Hsub pre view m x ds paid Hpos Hpre Hlive HB Hbal Hds W ds'.
  pose proof (final_le_view_written
                (on_weight (WalletChannel x) (datum_bytes_with len)) pre m) as Hfin.
  fold W in Hfin.
  pose proof (wallet_weight_after_move (datum_bytes_with len) view m x Hpos Hlive) as Hv.
  pose proof (wallet_weight_after_move (datum_bytes_with len) pre m x Hpos Hpre) as Hp.
  pose proof (balance_after_move_any view m x Hpos Hlive) as Hb.
  rewrite on_weight_cell in Hv, Hp.
  subst ds'.
  destruct (wallet_eq_dec x (move_from m)) as [Hx | Hx].
  - subst x.
    pose proof (remainder_growth len Hmono Hsub (move_from m)
                  (balance view (move_from m) - move_amount m)
                  (balance pre (move_from m) - move_amount m) ds
                  ltac:(lia)) as Hg.
    split; [| split].
    + rewrite Hv. rewrite Hp in Hfin. lia.
    + rewrite Hb. destruct (wallet_eq_dec (move_from m) (move_to m)); lia.
    + lia.
  - destruct (wallet_eq_dec x (move_to m)) as [Ht | Ht].
    + subst x.
      rewrite cell_bytes_with in Hv, Hp.
      rewrite list_sum_cons. cbn [deposit_bytes].
      split; [| split]; lia.
    + split; [| split]; lia.
Qed.

Lemma close_wallet_rule_a :
  forall len, length_monotone len -> length_subadditive len ->
  forall pre x calls view ds paid,
    wsum (on_weight (WalletChannel x) (datum_bytes_with len)) view
      <= wsum (on_weight (WalletChannel x) (datum_bytes_with len)) pre + paid ->
    balance view x <= balance pre x + list_sum ds ->
    deposit_bytes len ds <= paid ->
    wsum (on_weight (WalletChannel x) (datum_bytes_with len))
      (close_final_pre_live pre view calls)
      <= wsum (on_weight (WalletChannel x) (datum_bytes_with len)) pre + paid
         + paid_on (datum_bytes_with len) (WalletChannel x)
             (close_charges_pre_live pre view calls).
Proof.
  intros len Hmono Hsub pre x calls.
  induction calls as [| k rest IH]; intros view ds paid HB Hbal Hds.
  - cbn [close_final_pre_live close_charges_pre_live paid_on]. lia.
  - cbn [close_final_pre_live close_charges_pre_live].
    destruct (rule_a_accepts pre view (close_move k)) eqn:Hacc.
    + destruct (rule_a_accepts_true pre view (close_move k) Hacc)
        as [Hpos [Hpre Hlive]].
      destruct (wallet_step_rule_a len Hmono Hsub pre view (close_move k) x ds paid
                  Hpos Hpre Hlive HB Hbal Hds) as [HB' [Hbal' Hds']].
      cbn [paid_on].
      pose proof (IH _ _ _ HB' Hbal' Hds') as Hrest.
      lia.
    + exact (IH view ds paid HB Hbal Hds).
Qed.

(** One accepted move on the ledger channel. The invariant of the close:
    the ledger is canonical; the share of each funder is at most its
    share on closePre plus the credits [csA] or [csB] of the close; and
    the records of those credits are paid. *)
Lemma ledger_step_rule_a :
  forall len pre view m csA csB paid,
    0 < move_amount m -> move_amount m <= balance pre (move_from m) ->
    move_amount m <= balance view (move_from m) ->
    ledger_canonical pre -> ledger_canonical view ->
    share_of view WalletA <= share_of pre WalletA + list_sum csA ->
    share_of view WalletB <= share_of pre WalletB + list_sum csB ->
    record_bytes_of len (share_of pre WalletA) csA
      + record_bytes_of len (share_of pre WalletB) csB <= paid ->
    exists csA' csB',
      ledger_canonical (move_final view m) /\
      share_of (move_final view m) WalletA <= share_of pre WalletA + list_sum csA' /\
      share_of (move_final view m) WalletB <= share_of pre WalletB + list_sum csB' /\
      record_bytes_of len (share_of pre WalletA) csA'
        + record_bytes_of len (share_of pre WalletB) csB'
        <= paid + wsum (on_weight LedgerChannel (datum_bytes_with len))
                    (move_written pre m).
Proof.
  intros len pre view m csA csB paid Hpos Hpre Hlive Hcpre Hcview HA HB Hrec.
  destruct (wallet_eq_dec (move_to m) (move_from m)) as [Hself | Hto].
  - destruct (ledger_after_self_move view m Hpos Hlive Hself Hcview) as [Hc Hs].
    exists csA, csB. split; [exact Hc |].
    pose proof (Hs WalletA). pose proof (Hs WalletB). lia.
  - destruct (ledger_after_move view m Hpos Hlive Hto Hcview)
      as [Hc [Hcredit [Hdraw Hkeep]]].
    destruct (is_process (move_to m)) eqn:Hpt.
    + pose proof (ledger_paid_bound (datum_bytes_with len) pre m Hpos Hpre Hto Hpt Hcpre)
        as Hk.
      assert (Hbytes : datum_bytes_with len
                         (share_record (move_from m)
                            (share_of pre (move_from m) + move_amount m))
                       = 67 + len (share_of pre (move_from m) + move_amount m))
        by (unfold datum_bytes_with, share_record, channel_bytes;
            cbn [datum_channel datum_amount]; lia).
      rewrite Hbytes in Hk.
      pose proof (Hcredit eq_refl WalletA) as HcA.
      pose proof (Hcredit eq_refl WalletB) as HcB.
      destruct (move_from m) eqn:Hf.
      * rewrite wallet_if_same in HcA.
        rewrite (wallet_if_other WalletB WalletA) in HcB by discriminate.
        exists (move_amount m :: csA), csB.
        rewrite list_sum_cons. cbn [record_bytes_of].
        split; [exact Hc |]. split; [lia |]. split; [lia |]. lia.
      * rewrite (wallet_if_other WalletA WalletB) in HcA by discriminate.
        rewrite wallet_if_same in HcB.
        exists csA, (move_amount m :: csB).
        rewrite list_sum_cons. cbn [record_bytes_of].
        split; [exact Hc |]. split; [lia |]. split; [lia |]. lia.
      * exfalso. apply Hto. rewrite (is_process_true _ Hpt). rewrite ?Hf. reflexivity.
    + destruct (is_process (move_from m)) eqn:Hpf.
      * exists csA, csB. split; [exact Hc |].
        pose proof (Hdraw eq_refl WalletA). pose proof (Hdraw eq_refl WalletB). lia.
      * exists csA, csB. split; [exact Hc |].
        rewrite (Hkeep eq_refl eq_refl WalletA), (Hkeep eq_refl eq_refl WalletB). lia.
Qed.

Lemma close_ledger_rule_a :
  forall len, length_monotone len -> length_subadditive len ->
  forall pre calls view csA csB paid,
    ledger_canonical pre -> ledger_canonical view ->
    share_of view WalletA <= share_of pre WalletA + list_sum csA ->
    share_of view WalletB <= share_of pre WalletB + list_sum csB ->
    record_bytes_of len (share_of pre WalletA) csA
      + record_bytes_of len (share_of pre WalletB) csB <= paid ->
    wsum (on_weight LedgerChannel (datum_bytes_with len))
      (close_final_pre_live pre view calls)
      <= wsum (on_weight LedgerChannel (datum_bytes_with len)) pre + paid
         + paid_on (datum_bytes_with len) LedgerChannel
             (close_charges_pre_live pre view calls).
Proof.
  intros len Hmono Hsub pre calls.
  induction calls as [| k rest IH]; intros view csA csB paid Hcpre Hcview HA HB Hrec.
  - cbn [close_final_pre_live close_charges_pre_live paid_on].
    rewrite (ledger_weight_canonical _ _ Hcview), (ledger_weight_canonical _ _ Hcpre),
      !records_bytes.
    pose proof (record_term_bound len Hmono Hsub _ _ _ HA).
    pose proof (record_term_bound len Hmono Hsub _ _ _ HB).
    lia.
  - cbn [close_final_pre_live close_charges_pre_live].
    destruct (rule_a_accepts pre view (close_move k)) eqn:Hacc.
    + destruct (rule_a_accepts_true pre view (close_move k) Hacc)
        as [Hpos [Hpre Hlive]].
      destruct (ledger_step_rule_a len pre view (close_move k) csA csB paid
                  Hpos Hpre Hlive Hcpre Hcview HA HB Hrec)
        as [csA' [csB' [Hc' [HA' [HB' Hrec']]]]].
      cbn [paid_on].
      pose proof (IH _ _ _ _ Hcpre Hc' HA' HB' Hrec') as Hrest.
      lia.
    + exact (IH view csA csB paid Hcpre Hcview HA HB Hrec).
Qed.

(** (iii) Under Rule A, after the close, the bytes on each channel grow by
    at most what the accepted moves paid on that channel, for every list
    of moves in every order and for every length of the amounts that is
    monotone and subadditive (A4, C2-3). Unlike (ii), it needs no premise
    on the moves: they may leave several wallets, enter the payer itself,
    and fit only in some orders. *)
Theorem close_bytes_paid_per_channel_rule_a :
  forall len, length_monotone len -> length_subadditive len ->
  forall pre calls c,
    ledger_canonical pre ->
    wsum (on_weight c (datum_bytes_with len)) (close_final_pre_live pre pre calls)
      <= wsum (on_weight c (datum_bytes_with len)) pre
         + paid_on (datum_bytes_with len) c (close_charges_pre_live pre pre calls).
Proof.
  intros len Hmono Hsub pre calls c Hcanon.
  destruct c as [x |].
  - pose proof (close_wallet_rule_a len Hmono Hsub pre x calls pre [] 0
                  ltac:(lia) ltac:(lia) ltac:(cbn [deposit_bytes]; lia)) as H.
    lia.
  - pose proof (close_ledger_rule_a len Hmono Hsub pre calls pre [] [] 0 Hcanon Hcanon
                  ltac:(lia) ltac:(lia) ltac:(cbn [record_bytes_of]; lia)) as H.
    lia.
Qed.

Corollary close_bytes_paid_per_channel_rule_a_binary :
  forall pre calls c,
    ledger_canonical pre ->
    wsum (on_weight c produce_introduction_bytes) (close_final_pre_live pre pre calls)
      <= wsum (on_weight c produce_introduction_bytes) pre
         + paid_on produce_introduction_bytes c (close_charges_pre_live pre pre calls).
Proof.
  intros pre calls c Hcanon.
  exact (close_bytes_paid_per_channel_rule_a amount_bytes amount_bytes_monotone
           amount_bytes_subadditive pre calls c Hcanon).
Qed.

(** ** Results of the design rule *)

Theorem native_charge_is_a_function_of_the_call :
  forall r,
    r <> ReplayDropsRule ->
    forall view calls, replay r view calls = play r view calls.
Proof.
  intros r Hr view calls. revert view.
  induction calls as [| k rest IH]; intros view; cbn [replay play].
  - reflexivity.
  - rewrite IH. f_equal. unfold replay_charge.
    destruct r; try reflexivity. congruence.
Qed.

Theorem rewrites_and_combines_credit_nothing :
  forall view debited calls kept,
    settle_credits DesignRule view debited = [] /\
    settle_charges DesignRule view calls kept (play DesignRule view calls)
      = play DesignRule view calls /\
    paid_total
      (settle_charges DesignRule view calls kept (play DesignRule view calls))
      (settle_credits DesignRule view debited)
      = charged_bytes (play DesignRule view calls).
Proof.
  intros view debited calls kept.
  cbn [settle_credits settle_charges]. unfold paid_total.
  cbn [sum_nat]. repeat split. lia.
Qed.

Theorem residue_call_charges_firing_payer :
  forall c,
    (forall view m,
        metered c = true ->
        spendable view m = true ->
        call_charge DesignRule view
          {| call_context := c; call_seal := ResidueSeal; call_move := m |}
          = Some {| charge_region := firing_deployment c;
                    charge_datums := move_written view m |}) /\
    resolve c OwnerSeal = OwnerRegion /\
    resolve c SignedSeal = firing_deployment c.
Proof.
  intros c. split; [| split; reflexivity].
  intros view m Hmetered Hspendable.
  unfold call_charge. cbn [call_context call_move call_seal].
  rewrite Hmetered, Hspendable. reflexivity.
Qed.

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9):
   part 1 is restated for the close. The journal-closed metered moves are the moves of the
   close, and the rule of F9 measures the charge of each move on the pre-state of the close,
   so the datums that one move adds to the state that it reads need not be its charge. After
   the close, the bytes on each channel grow by at most what the moves paid on that channel.
   Part 2 is unchanged. It was:
Theorem kept_storage_is_paid :
  (forall view k,
      call_context k = DirectRun ->
      spendable view (call_move k) = true ->
      exists c,
        call_charge DesignRule view k = Some c /\
        region_pays (charge_region c) = true /\
        forall x,
          count x (bag_diff (next_view view k) view) = count x (charge_datums c)) /\
  (forall view k,
      journal_open (call_context k) = true ->
      spendable view (call_move k) = true ->
      exists c,
        call_charge DesignRule view k = Some c /\
        region_pays (charge_region c) = true /\
        charge_datums c = move_written view (call_move k)).
Proof.
  split.
  - intros view k Hdirect Hspendable.
    exists {| charge_region := resolve DirectRun (call_seal k);
              charge_datums := move_written view (call_move k) |}.
    split; [| split].
    + unfold call_charge. rewrite Hdirect, Hspendable. reflexivity.
    + cbn [charge_region]. destruct (call_seal k); reflexivity.
    + intros x. unfold next_view. rewrite Hdirect, Hspendable.
      cbn [journal_open negb andb charge_datums].
      unfold move_final, move_written, move_effect.
      apply stored_growth_is_written, move_steps_remove_present.
  - intros view k Hopen Hspendable.
    exists {| charge_region := resolve (call_context k) (call_seal k);
              charge_datums := move_written view (call_move k) |}.
    split; [| split].
    + unfold call_charge. rewrite Hspendable.
      destruct (call_context k); try discriminate; reflexivity.
    + cbn [charge_region].
      destruct (call_context k); try discriminate;
        destruct (call_seal k); reflexivity.
    + reflexivity.
Qed.
*)
Theorem kept_storage_is_paid :
  (forall w pre calls c,
      leaves w calls ->
      close_total calls <= balance pre w ->
      ledger_canonical pre ->
      wsum (on_weight c produce_introduction_bytes) (close_final pre calls)
        <= wsum (on_weight c produce_introduction_bytes) pre
           + paid_on produce_introduction_bytes c
               (close_charges PreStateRule pre pre calls)) /\
  (forall view k,
      journal_open (call_context k) = true ->
      spendable view (call_move k) = true ->
      exists c,
        call_charge DesignRule view k = Some c /\
        region_pays (charge_region c) = true /\
        charge_datums c = move_written view (call_move k)).
Proof.
  split.
  - exact close_bytes_paid_per_channel_binary.
  - intros view k Hopen Hspendable.
    exists {| charge_region := resolve (call_context k) (call_seal k);
              charge_datums := move_written view (call_move k) |}.
    split; [| split].
    + unfold call_charge. rewrite Hspendable.
      destruct (call_context k); try discriminate; reflexivity.
    + cbn [charge_region].
      destruct (call_context k); try discriminate;
        destruct (call_seal k); reflexivity.
    + reflexivity.
Qed.

Theorem not_kept_runs_keep_their_charge :
  (forall view calls kept,
      settle_charges DesignRule view calls kept (play DesignRule view calls)
        = play DesignRule view calls) /\
  (forall view k rest,
      metered (call_context k) = true ->
      spendable view (call_move k) = true ->
      hd_error (play DesignRule view (k :: rest))
        = Some (Some {| charge_region := resolve (call_context k) (call_seal k);
                        charge_datums := move_written view (call_move k) |})).
Proof.
  split.
  - reflexivity.
  - intros view k rest Hmetered Hspendable.
    cbn [play hd_error]. unfold call_charge.
    rewrite Hmetered, Hspendable. reflexivity.
Qed.

Theorem charge_is_written_content :
  (forall view k,
      call_charge DesignRule view k
        = if metered (call_context k) && spendable view (call_move k)
          then Some {| charge_region := resolve (call_context k) (call_seal k);
                       charge_datums := move_written view (call_move k) |}
          else None) /\
  (forall view m x,
      count x (move_written view m)
        = count x (puts (move_effect view m)) - count x (removes (move_effect view m))) /\
  move_written
    [cell WalletA 2; cell WalletB 1; cell WalletB 1; cell WalletP 1;
     share_record WalletA 1]
    {| move_from := WalletB; move_to := WalletP; move_amount := 1 |}
    = [cell WalletP 1; share_record WalletB 1].
Proof.
  split; [| split].
  - intros view k. unfold call_charge.
    destruct (metered (call_context k)), (spendable view (call_move k));
      reflexivity.
  - intros view m x. unfold move_written, written.
    apply count_bag_diff.
  - vm_compute. reflexivity.
Qed.

(** ** Negative controls *)

Definition start_store : list datum :=
  [cell WalletA 2; cell WalletB 1; cell WalletB 1; cell WalletP 1;
   share_record WalletA 1].

Definition move_b_to_a : move :=
  {| move_from := WalletB; move_to := WalletA; move_amount := 1 |}.

Definition move_a_to_b : move :=
  {| move_from := WalletA; move_to := WalletB; move_amount := 1 |}.

Definition move_b_to_p : move :=
  {| move_from := WalletB; move_to := WalletP; move_amount := 1 |}.

Definition direct_call (s : seal_kind) (m : move) : call :=
  {| call_context := DirectRun; call_seal := s; call_move := m |}.

Definition user_call (m : move) : call :=
  {| call_context := UserRun1; call_seal := SignedSeal; call_move := m |}.

Theorem nc_unmetered_cells_leave_kept_storage_unpaid :
  call_charge UnmeteredRule start_store (direct_call SignedSeal move_b_to_a) = None /\
  count (cell WalletA 1)
    (bag_diff (next_view start_store (direct_call SignedSeal move_b_to_a)) start_store)
    = 1.
Proof. split; vm_compute; reflexivity. Qed.

Theorem nc_unit_valued_cells_charge_no_lane :
  option_map charge_region
    (call_charge UnitPayerRule start_store (direct_call ResidueSeal move_b_to_a))
    = Some UnitRegion /\
  resolve DirectRun ResidueSeal = Deployment 0 /\
  charged_bytes
    [call_charge UnitPayerRule start_store (direct_call ResidueSeal move_b_to_a)]
    = 0 /\
  0 < bag_bytes (move_written start_store move_b_to_a).
Proof.
  split; [vm_compute; reflexivity |].
  split; [reflexivity |].
  split; [vm_compute; reflexivity |].
  vm_compute. lia.
Qed.

Theorem nc_combine_credit_lowers_the_paid_total :
  paid_total
    (settle_charges CombineCreditRule start_store [user_call move_b_to_a]
       (fun _ => true) (play CombineCreditRule start_store [user_call move_b_to_a]))
    (settle_credits CombineCreditRule start_store [WalletB])
  < paid_total (play CombineCreditRule start_store [user_call move_b_to_a]) [].
Proof. vm_compute. lia. Qed.

Theorem nc_replay_drops_misses_the_play_charges :
  replay ReplayDropsRule start_store [direct_call SignedSeal move_b_to_a]
    <> play ReplayDropsRule start_store [direct_call SignedSeal move_b_to_a].
Proof. vm_compute. discriminate. Qed.

Theorem nc_settlement_charge_frees_failed_runs :
  settle_charges ChargeAtSettlementRule start_store [user_call move_b_to_a]
    (fun _ => false)
    (play ChargeAtSettlementRule start_store [user_call move_b_to_a])
    = [None] /\
  move_written start_store move_b_to_a <> [].
Proof. split; vm_compute; [reflexivity | discriminate]. Qed.

Theorem nc_re_put_charge_exceeds_written_content :
  charge_bag RePutChargedRule start_store move_b_to_a
    <> move_written start_store move_b_to_a /\
  bag_bytes (move_written start_store move_b_to_a)
    < bag_bytes (charge_bag RePutChargedRule start_store move_b_to_a).
Proof. split; vm_compute; [discriminate | lia]. Qed.

Theorem nc_deposit_only_leaves_the_remainder_unpaid :
  count (cell WalletA 1)
    (bag_diff (next_view start_store (direct_call SignedSeal move_a_to_b)) start_store)
    = 1 /\
  count (cell WalletA 1) (charge_bag DepositOnlyRule start_store move_a_to_b) = 0 /\
  count (share_record WalletB 1)
    (bag_diff (next_view start_store (direct_call SignedSeal move_b_to_p)) start_store)
    = 1 /\
  count (share_record WalletB 1) (charge_bag DepositOnlyRule start_store move_b_to_p) = 0.
Proof. repeat split; vm_compute; reflexivity. Qed.

(** Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3
    arbitration, F9): the rule before F9 ([ReadStateOverlayRule]). Two
    owners each fire a move of 1 out of wallet b, which holds two cells
    of 1. The first move in an order pays the deposit p:1 and the record
    b:1 (135 bytes); its remainder b:1 has the bytes of a removed cell.
    The second move pays p:1 and the record b:2 (136 bytes). Thus the
    close draw of owner 0 depends on the order, and replay in the other
    order does not compute the close draws of play. Under the rule of F9
    each move pays 135 bytes in both orders. *)
Definition close_owner0_b_to_p : close_call :=
  {| close_owner := 0; close_move := move_b_to_p |}.

Definition close_owner1_b_to_p : close_call :=
  {| close_owner := 1; close_move := move_b_to_p |}.

Theorem nc_read_state_overlay_draws_depend_on_order :
  leaves WalletB [close_owner0_b_to_p; close_owner1_b_to_p] /\
  close_total [close_owner0_b_to_p; close_owner1_b_to_p]
    <= balance start_store WalletB /\
  ledger_canonical start_store /\
  close_draw 0 (close_charges ReadStateOverlayRule start_store start_store
                  [close_owner0_b_to_p; close_owner1_b_to_p]) = 135 /\
  close_draw 0 (close_charges ReadStateOverlayRule start_store start_store
                  [close_owner1_b_to_p; close_owner0_b_to_p]) = 136 /\
  close_draw 0 (close_charges PreStateRule start_store start_store
                  [close_owner0_b_to_p; close_owner1_b_to_p]) = 135 /\
  close_draw 0 (close_charges PreStateRule start_store start_store
                  [close_owner1_b_to_p; close_owner0_b_to_p]) = 135.
Proof.
  split.
  - intros k Hin. cbn in Hin.
    destruct Hin as [Hk | [Hk | []]]; subst k; cbn;
      repeat split; first [reflexivity | discriminate | lia].
  - split; [vm_compute; lia |].
    split; [unfold ledger_canonical; vm_compute; apply Permutation_refl |].
    repeat split; vm_compute; reflexivity.
Qed.

(** Added by the ca-canary merge of 2026-11-28 (DR-139, model 6.5): the
    rule before Rule A ([close_charges_live_only] and [close_final]). A
    move of the close is accepted when it fits the live state, and a move
    whose dry run on closePre refuses pays nothing (move_charge returns
    MoveCharge::Free). Wallet a holds 1 and wallet b holds 1 on closePre.
    The move a->b 1 fits closePre and pays the deposit b:1. The move
    b->a 2 fits only after it: its dry run refuses, so it pays nothing,
    and its live run writes the deposit a:2. The channel of a ends with
    68 bytes, while it held 67 bytes on closePre and was paid 0 bytes.
    Under Rule A the dry run refuses b->a 2, and the channel of a ends
    empty. This is the configuration DryRunFailureLive of
    NativeCloseOrder.tla (model 6.5). *)
Fixpoint close_charges_live_only (pre view : list datum) (calls : list close_call)
  : list (nat * list datum) :=
  match calls with
  | [] => []
  | k :: rest =>
      if spendable view (close_move k)
      then (close_owner k,
            if dry_run_accepts pre (close_move k)
            then move_written pre (close_move k) else [])
             :: close_charges_live_only pre (move_final view (close_move k)) rest
      else close_charges_live_only pre view rest
  end.

Definition close_pre_a1_b1 : list datum := [cell WalletA 1; cell WalletB 1].

Definition close_a_to_b_1 : close_call :=
  {| close_owner := 0;
     close_move := {| move_from := WalletA; move_to := WalletB; move_amount := 1 |} |}.

Definition close_b_to_a_2 : close_call :=
  {| close_owner := 0;
     close_move := {| move_from := WalletB; move_to := WalletA; move_amount := 2 |} |}.

Theorem nc_live_only_acceptance_leaves_unpaid_bytes :
  dry_run_accepts close_pre_a1_b1 (close_move close_b_to_a_2) = false /\
  wsum (on_weight (WalletChannel WalletA) produce_introduction_bytes)
    (close_final close_pre_a1_b1 [close_a_to_b_1; close_b_to_a_2]) = 68 /\
  wsum (on_weight (WalletChannel WalletA) produce_introduction_bytes)
    close_pre_a1_b1 = 67 /\
  paid_on produce_introduction_bytes (WalletChannel WalletA)
    (close_charges_live_only close_pre_a1_b1 close_pre_a1_b1
       [close_a_to_b_1; close_b_to_a_2]) = 0 /\
  wsum (on_weight (WalletChannel WalletA) produce_introduction_bytes)
    (close_final close_pre_a1_b1 [close_a_to_b_1; close_b_to_a_2])
    > wsum (on_weight (WalletChannel WalletA) produce_introduction_bytes) close_pre_a1_b1
      + paid_on produce_introduction_bytes (WalletChannel WalletA)
          (close_charges_live_only close_pre_a1_b1 close_pre_a1_b1
             [close_a_to_b_1; close_b_to_a_2]) /\
  wsum (on_weight (WalletChannel WalletA) produce_introduction_bytes)
    (close_final_pre_live close_pre_a1_b1 close_pre_a1_b1
       [close_a_to_b_1; close_b_to_a_2]) = 0.
Proof.
  split; [vm_compute; reflexivity |].
  split; [vm_compute; reflexivity |].
  split; [vm_compute; reflexivity |].
  split; [vm_compute; reflexivity |].
  split; [vm_compute; lia | vm_compute; reflexivity].
Qed.

(** ** Rows and the user log (recording format V4, F6)

    Added by the ca-canary merge of 2026-11-25 (DR-139, step 5,
    recording format V4, F6; lanes/I/recfmt-design.md, F6 and section
    6). A user run has the rows of its native operation journal and a
    user log: the prefix of the deploy log that replay binds to the rows
    (casper costacc/direct_wallet_funding/execution/replay.rs:1847-1853).
    - A call adds its own row ([call_row]). The module takes a Matched
      row, which logs a Produce event and a COMM event (inference: the
      send to the native matches the receive that the runtime installs).
    - Each datum of the charge of a call adds its own row ([store_row]),
      which completes with [NativeStored] and logs no event
      (ISpace::observe_native_store).
    - [bind_trace] is the check of accounting/native_runtime/
      checked_operations/trace.rs:283-423. The trace must have exactly
      the sum of the widths of the rows (Coverage, :288-294). Then each
      row takes its width of events, in the order of the slots. The
      first event of a row must be a Produce or Consume event of the
      row's source (Source, :380-393), and the second event of a Matched
      row must be its COMM event (:394-413). A row of width 0 takes no
      event and passes (record_placement, :415, checks no event).
    - [replay_binds] first takes the prefix of the deploy log whose
      length is the sum of the widths (native_user_event_count, casper
      costacc/offered_evidence.rs:125-140), then binds it.
    The module lists the rows in the order of their slots, and the
    events in the order of the log (inference: for one run, play logs
    the events of the rows in the order of their slots). The results
    [native_store_rows_add_no_events] and [bind_slots_middle_zero] do not
    depend on that order: a row of width 0 can stand in any slot. *)

Inductive row_source : Type :=
  | CallSource (index : nat)
  | StoreSource (index : nat) (d : datum).

Definition row_source_eq_dec (x y : row_source) : {x = y} + {x <> y}.
Proof. decide equality; first [apply Nat.eq_dec | apply datum_eq_dec]. Defined.

Inductive completion : Type :=
  | Stored
  | Matched
  | Rejected
  | NativeStored.

(** trace.rs:94-100 and offered_evidence.rs:125-140, with the arm of F6
    for [NativeStored]. *)
Definition width (c : completion) : nat :=
  match c with
  | Stored => 1
  | Matched => 2
  | Rejected => 0
  | NativeStored => 0
  end.

(** The failing configuration NativeStoredWidthOne of the TLA+ model. *)
Definition width_one (c : completion) : nat :=
  match c with
  | NativeStored => 1
  | _ => width c
  end.

Record op_row : Type := {
  op_row_source : row_source;
  op_row_completion : completion
}.

Inductive user_event : Type :=
  | ProduceEvent (s : row_source)
  | ConsumeEvent (s : row_source)
  | CommEvent (s : row_source).

Fixpoint width_sum (w : completion -> nat) (rows : list op_row) : nat :=
  match rows with
  | [] => 0
  | r :: rest => w (op_row_completion r) + width_sum w rest
  end.

Inductive trace_result : Type :=
  | Bound
  | CoverageError
  | SourceError
  | ShortLog.

Definition same_source (s t : row_source) : bool :=
  if row_source_eq_dec s t then true else false.

(** The events of one slot (trace.rs:373-417). *)
Definition check_slot (r : op_row) (events : list user_event) : trace_result :=
  match events with
  | [] => Bound
  | CommEvent _ :: _ => CoverageError
  | (ProduceEvent s | ConsumeEvent s) :: more =>
      if same_source s (op_row_source r)
      then match op_row_completion r with
           | Matched =>
               match more with
               | CommEvent c :: _ =>
                   if same_source c (op_row_source r) then Bound else SourceError
               | _ => CoverageError
               end
           | _ => Bound
           end
      else SourceError
  end.

Fixpoint bind_slots (w : completion -> nat) (rows : list op_row)
    (trace : list user_event) : trace_result :=
  match rows with
  | [] => Bound
  | r :: rest =>
      match check_slot r (firstn (w (op_row_completion r)) trace) with
      | Bound => bind_slots w rest (skipn (w (op_row_completion r)) trace)
      | failure => failure
      end
  end.

Definition bind_trace (w : completion -> nat) (rows : list op_row)
    (trace : list user_event) : trace_result :=
  if Nat.eqb (length trace) (width_sum w rows) then bind_slots w rows trace
  else CoverageError.

Definition replay_binds (w : completion -> nat) (rows : list op_row)
    (deploy_log : list user_event) : trace_result :=
  if width_sum w rows <=? length deploy_log
  then bind_trace w rows (firstn (width_sum w rows) deploy_log)
  else ShortLog.

(** The rows and the user events of the calls of a user run. [k] is the
    index of the first call. [comp] is the completion of the row of a
    datum: [NativeStored] under F6; the rejected alternative finishes it
    as [Stored]. *)
Definition call_row (k : nat) : op_row :=
  {| op_row_source := CallSource k; op_row_completion := Matched |}.

Definition store_row (comp : completion) (k : nat) (d : datum) : op_row :=
  {| op_row_source := StoreSource k d; op_row_completion := comp |}.

Definition charged_datums (ch : option charge) : list datum :=
  match ch with
  | Some c => charge_datums c
  | None => []
  end.

Definition call_rows (comp : completion) (k : nat) (ch : option charge)
  : list op_row :=
  call_row k :: map (store_row comp k) (charged_datums ch).

Definition call_events (k : nat) : list user_event :=
  [ProduceEvent (CallSource k); CommEvent (CallSource k)].

Fixpoint run_rows (comp : completion) (k : nat) (charges : list (option charge))
  : list op_row :=
  match charges with
  | [] => []
  | ch :: rest => call_rows comp k ch ++ run_rows comp (S k) rest
  end.

Fixpoint run_log (k : nat) (charges : list (option charge)) : list user_event :=
  match charges with
  | [] => []
  | _ :: rest => call_events k ++ run_log (S k) rest
  end.

Definition store_sourced (e : user_event) : bool :=
  match e with
  | ProduceEvent (StoreSource _ _)
  | ConsumeEvent (StoreSource _ _)
  | CommEvent (StoreSource _ _) => true
  | _ => false
  end.

Lemma width_sum_app :
  forall w l1 l2, width_sum w (l1 ++ l2) = width_sum w l1 + width_sum w l2.
Proof.
  intros w l1 l2. induction l1 as [| r rest IH]; cbn [app width_sum].
  - reflexivity.
  - rewrite IH. lia.
Qed.

Lemma bind_slots_zero_width :
  forall w zs rows trace,
    (forall z, In z zs -> w (op_row_completion z) = 0) ->
    bind_slots w (zs ++ rows) trace = bind_slots w rows trace.
Proof.
  intros w zs. induction zs as [| z rest IH]; intros rows trace Hz.
  - reflexivity.
  - cbn [app bind_slots]. rewrite (Hz z (or_introl eq_refl)).
    cbn [firstn skipn check_slot].
    apply IH. intros y Hy. apply Hz. right. exact Hy.
Qed.

(** A row of width 0 can stand in any slot: it changes no result of the
    slots. *)
Lemma bind_slots_middle_zero :
  forall w rows1 z rows2 trace,
    w (op_row_completion z) = 0 ->
    bind_slots w (rows1 ++ z :: rows2) trace = bind_slots w (rows1 ++ rows2) trace.
Proof.
  intros w rows1. induction rows1 as [| r rest IH]; intros z rows2 trace Hz.
  - cbn [app]. apply (bind_slots_zero_width w [z] rows2 trace).
    intros y [Hy | []]. subst y. exact Hz.
  - cbn [app bind_slots].
    destruct (check_slot r (firstn (w (op_row_completion r)) trace));
      try reflexivity.
    apply IH. exact Hz.
Qed.

Lemma native_rows_width_zero :
  forall k l, width_sum width (map (store_row NativeStored k) l) = 0.
Proof.
  intros k l. induction l as [| d rest IH]; cbn [map width_sum].
  - reflexivity.
  - cbn [store_row op_row_completion width]. exact IH.
Qed.

Lemma call_rows_width :
  forall k ch, width_sum width (call_rows NativeStored k ch) = 2.
Proof.
  intros k ch. unfold call_rows. cbn [width_sum call_row op_row_completion width].
  rewrite native_rows_width_zero. reflexivity.
Qed.

Lemma run_coverage :
  forall charges k,
    width_sum width (run_rows NativeStored k charges) = length (run_log k charges).
Proof.
  induction charges as [| ch rest IH]; intros k; cbn [run_rows run_log].
  - reflexivity.
  - rewrite width_sum_app, call_rows_width, length_app, IH. reflexivity.
Qed.

Lemma call_slot_binds :
  forall k rows t,
    bind_slots width (call_row k :: rows) (call_events k ++ t) = bind_slots width rows t.
Proof.
  intros k rows t. unfold call_events, call_row.
  cbn [bind_slots op_row_completion op_row_source width app firstn skipn check_slot].
  unfold same_source.
  destruct (row_source_eq_dec (CallSource k) (CallSource k)) as [_ | Hne].
  - reflexivity.
  - exfalso. apply Hne. reflexivity.
Qed.

Lemma run_binds :
  forall charges k rows' t,
    bind_slots width (run_rows NativeStored k charges ++ rows') (run_log k charges ++ t)
    = bind_slots width rows' t.
Proof.
  induction charges as [| ch rest IH]; intros k rows' t.
  - reflexivity.
  - cbn [run_rows run_log]. rewrite <- !app_assoc.
    unfold call_rows. cbn [app]. rewrite call_slot_binds.
    rewrite bind_slots_zero_width.
    + apply IH.
    + intros z Hz. apply in_map_iff in Hz. destruct Hz as [d [Hd _]].
      subst z. reflexivity.
Qed.

Lemma firstn_length_app :
  forall (l rest : list user_event), firstn (length l) (l ++ rest) = l.
Proof.
  induction l as [| e l IH]; intros rest; cbn [length firstn app].
  - reflexivity.
  - rewrite IH. reflexivity.
Qed.

Lemma run_log_has_no_store_event :
  forall charges k e, In e (run_log k charges) -> store_sourced e = false.
Proof.
  induction charges as [| ch rest IH]; intros k e Hin; cbn [run_log] in Hin.
  - contradiction.
  - apply in_app_or in Hin. destruct Hin as [Hin | Hin].
    + cbn in Hin. destruct Hin as [He | [He | []]]; subst e; reflexivity.
    + exact (IH (S k) e Hin).
Qed.

(** NativeStoreRowsLogNoEvent. A row of a native store adds no event:
    in any journal, a [NativeStored] row in any slot leaves the result of
    bind_trace unchanged; the user log of a run has no event of a native
    store, and its log and the sum of its widths do not depend on the
    datums that its calls charge. *)
Theorem native_store_rows_add_no_events :
  (forall rows1 s rows2 trace,
     bind_trace width
       (rows1 ++ {| op_row_source := s; op_row_completion := NativeStored |} :: rows2)
       trace
     = bind_trace width (rows1 ++ rows2) trace) /\
  (forall k charges e, In e (run_log k charges) -> store_sourced e = false) /\
  (forall k charges,
     run_log k charges = run_log k (map (fun _ => None) charges) /\
     width_sum width (run_rows NativeStored k charges)
       = width_sum width (run_rows NativeStored k (map (fun _ => None) charges))).
Proof.
  split; [| split].
  - intros rows1 s rows2 trace. unfold bind_trace.
    rewrite (bind_slots_middle_zero width rows1 _ rows2 trace) by reflexivity.
    rewrite !width_sum_app. cbn [width_sum op_row_completion width].
    replace (width_sum width rows1 + (0 + width_sum width rows2))
      with (width_sum width rows1 + width_sum width rows2) by lia.
    reflexivity.
  - intros k charges e Hin. exact (run_log_has_no_store_event charges k e Hin).
  - intros k charges. split.
    + revert k. induction charges as [| ch rest IH]; intros k; cbn [run_log map].
      * reflexivity.
      * rewrite (IH (S k)). reflexivity.
    + rewrite !run_coverage. revert k.
      induction charges as [| ch rest IH]; intros k; cbn [run_log map].
      * reflexivity.
      * rewrite !length_app, (IH (S k)). reflexivity.
Qed.

(** TraceCoverage. For every list of call charges (in particular the
    charges of [play]), the sum of the widths of the rows of the run
    equals the length of its user log, bind_trace binds the user log,
    and replay binds every deploy log that continues the user log. *)
Theorem trace_coverage_with_native_rows :
  forall k charges after,
    width_sum width (run_rows NativeStored k charges) = length (run_log k charges) /\
    bind_trace width (run_rows NativeStored k charges) (run_log k charges) = Bound /\
    replay_binds width (run_rows NativeStored k charges) (run_log k charges ++ after)
      = Bound.
Proof.
  intros k charges after.
  pose proof (run_coverage charges k) as Hcov.
  assert (Hbind : bind_slots width (run_rows NativeStored k charges) (run_log k charges)
                  = Bound).
  { pose proof (run_binds charges k [] []) as H. rewrite !app_nil_r in H.
    rewrite H. reflexivity. }
  assert (Htrace : bind_trace width (run_rows NativeStored k charges) (run_log k charges)
                   = Bound).
  { unfold bind_trace. rewrite Hcov, Nat.eqb_refl. exact Hbind. }
  split; [exact Hcov | split; [exact Htrace |]].
  unfold replay_binds. rewrite Hcov, length_app.
  replace (length (run_log k charges) <=? length (run_log k charges) + length after)
    with true by (symmetry; apply Nat.leb_le; lia).
  rewrite firstn_length_app. exact Htrace.
Qed.

(** The logging alternative (failing configuration NativeStoreLogsEvent):
    each datum row is a Stored row that logs a Produce event. *)
Definition logging_call_events (k : nat) (ch : option charge) : list user_event :=
  call_events k ++ map (fun d => ProduceEvent (StoreSource k d)) (charged_datums ch).

Fixpoint logging_run_log (k : nat) (charges : list (option charge)) : list user_event :=
  match charges with
  | [] => []
  | ch :: rest => logging_call_events k ch ++ logging_run_log (S k) rest
  end.

(** Non-user events that follow the user log in the deploy log. *)
Definition f6_after (n : nat) : list user_event :=
  repeat (ProduceEvent (CallSource 9)) n.

(** Negative control for NativeStoredWidthOne and the rejected
    alternative "Stored with width 1 and no event" (arb F6). The user
    call [user_call move_b_to_a] charges one datum (a:1), and
    [user_call move_a_to_b] two more (a:1 and b:1).
    - One call. With the [NativeStored] row, bind_trace binds the user
      log, and replay binds the deploy log that continues with one
      non-user event. With a [Stored] row for the datum (width 1, no
      event), bind_trace fails with Coverage on the user log. Replay
      takes one event more, so the datum row takes the next event, a
      non-user event: Source. [width_one] gives the same failures.
    - Two calls. With [Stored] rows, the datum row of the first call
      takes the Produce event of the second call: Source. *)
Theorem nc_stored_native_row_misbinds_the_trace :
  let one := play DesignRule start_store [user_call move_b_to_a] in
  let two := play DesignRule start_store [user_call move_b_to_a; user_call move_a_to_b] in
  bind_trace width (run_rows NativeStored 0 one) (run_log 0 one) = Bound /\
  replay_binds width (run_rows NativeStored 0 one) (run_log 0 one ++ f6_after 1) = Bound /\
  bind_trace width (run_rows Stored 0 one) (run_log 0 one) = CoverageError /\
  replay_binds width (run_rows Stored 0 one) (run_log 0 one ++ f6_after 1) = SourceError /\
  bind_trace width_one (run_rows NativeStored 0 one) (run_log 0 one) = CoverageError /\
  replay_binds width_one (run_rows NativeStored 0 one) (run_log 0 one ++ f6_after 1)
    = SourceError /\
  charged_datums (hd None one) = [cell WalletA 1] /\
  replay_binds width (run_rows NativeStored 0 two) (run_log 0 two ++ f6_after 3) = Bound /\
  firstn 3 (run_log 0 two) = [ProduceEvent (CallSource 0); CommEvent (CallSource 0);
                              ProduceEvent (CallSource 1)] /\
  replay_binds width (run_rows Stored 0 two) (run_log 0 two ++ f6_after 3) = SourceError.
Proof. cbv zeta. repeat split; vm_compute; reflexivity. Qed.

(** Negative control for NativeStoreLogsEvent and the rejected alternative
    "log a Produce event per datum": bind_trace still binds, so Coverage
    does not see it, but the user log gains an event of a native store,
    which the merge index and conflict detection would read. *)
Theorem nc_native_store_event_enters_the_user_log :
  let one := play DesignRule start_store [user_call move_b_to_a] in
  bind_trace width (run_rows Stored 0 one) (logging_run_log 0 one) = Bound /\
  logging_run_log 0 one = [ProduceEvent (CallSource 0); CommEvent (CallSource 0);
                           ProduceEvent (StoreSource 0 (cell WalletA 1))] /\
  store_sourced (ProduceEvent (StoreSource 0 (cell WalletA 1))) = true /\
  length (logging_run_log 0 one) = S (length (run_log 0 one)).
Proof. cbv zeta. repeat split; vm_compute; reflexivity. Qed.
