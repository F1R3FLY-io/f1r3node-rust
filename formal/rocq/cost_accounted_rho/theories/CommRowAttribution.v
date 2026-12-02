(** * The attribution of a COMM row: design C+

    Added by the ca-canary merge of 2026-11-28 (DR-139; design C+ of the
    attribution ruling of 2026-11-28, with the coordinator's decisions on
    its red-team; lane K3, task K3-3). Changed by the ca-canary merge of
    2026-11-29 for decision 9 of the coordinator's decisions on lane K3's
    report of 2026-11-28 (lane K3, task K3-4): rule (ii) applies in a held
    reducer whose held seal recomputes under (i) with the running deploy
    id. Narrowed by the ca-canary merge of 2026-11-30 for ruling 5 of the
    coordinator's rulings of 2026-11-30 (lane K3, task K3-5): decision 9
    applies only in a held reducer of path 1 (a held variable or method
    target, whose holder comes from a data seal or a match segment). A
    held term (path 2) and a process that a system body holds for its
    caller (path 3) are at the opaque held place, whose regions keep the
    entropy identity. The TLA+ model is CommRowAttribution.tla.
    NativeOwnerRefusal.tla models the shares and the item test of the role
    split.

    Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305;
    the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3 verdict of
    2026-12-01, Q5 output (10)). No held reducer exists: a received value
    runs in the place of its context. So the held places, decision 9, the
    opaque held place and residual (g') go ("Remove the held places, retire
    their two controls and the (g') lemma"). No send records a caller: a
    send that recorded one (the SendRecord::Caller arm) records none, and
    its region is the region that its context opens. The code of the change
    is in the tree (the ca-canary merge of 2026-12-01, lane F305, DR-146),
    and the control nc_caller_recorded_keeps_two_regions is the code before
    the change.

    The rule, per COMM row. C is the set of regions of the resolved
    continuation seal, and D is the set of the data-seal regions that are
    not in C. The guard holds when some region of C has units > 0. Under
    the guard, each region of C pays the whole measurement (its cell and
    the byte measures), and each region of D pays only its cell (F:264,
    F:265). When the guard fails, every region pays the whole measurement,
    as today (F:267). One membrane (one owner and one origin) is one region
    (F:204, F:529).

    Results:
    - metered_identity: the native total is the client part plus the owner
      part (casper's v6/meter.rs, check_metered_usage). Changed by the
      ca-canary merge of 2026-11-30 (R-21, the arbitration verdict of
      2026-11-30, section 3): a region has a price. The client part is
      kappa (native_kappa, the caller's bound): the client's regions and
      the owner regions at price 0. The owner part is the owner regions at
      a price of at least 1, each leaf counted (DR-141 item 1). The three
      sums take the usage of the same filtered regions, and every region
      with a lane is in exactly one of the two parts, for any units, so the
      identity covers a priced compound owner
      (metered_identity_counts_each_leaf_of_a_priced_compound_owner). It
      was: "the native total is the client part plus the owner part,
      because all three sum the usage of the same filtered regions".
    - fold_identity (added by the ca-canary merge of 2026-11-30 for R-21):
      the native total is the client's REV row (the regions of the
      client's lane) plus the owner usage of the fold of G-4 (every owner
      region), the identity of this module before R-21.
    - bytes_once_under_guard: under the guard, when C is one region,
      exactly one region pays the byte measures (F:265, F:288).
    - bytes_never_vanish: when some region has units > 0, some region pays
      the byte measures (F:267). Its counterexample,
      nc_all_unit_continuation_loses_bytes: a mask that is set without the
      guard leaves the byte measures of an all-Unit continuation unpaid
      (guard_fails_for_all_unit_continuation: design C+ sets no mask
      there).
    - one_cell_per_membrane: after the collapse (iii), two occurrences
      opened at a top level or in an own-origin fired body, with one owner
      and one origin and, for an earlier origin, one encoding, have one
      region, so their membrane pays one cell. The claim covers a received
      value, which runs in the place of its context, and a send that
      recorded a caller before. Changed by the ca-canary merge of
      2026-12-01 (lane K5, part 2). It was: "after the collapse (iii), two
      caller-less occurrences opened at a top level, in an own-origin fired
      body, or in a held reducer of path 1 whose held seal recomputes under
      (i) with the running deploy id (decision 9 for path 1), with one
      owner and one origin and, for an earlier origin, one encoding, have
      one region, so their membrane pays one cell."
    - membrane_is_one_origin: two distinct occurrences with one region have
      one origin. The collapse merges only own-origin regions, and every
      other region keeps the entropy identity of its occurrence. Changed by
      the ca-canary merge of 2026-12-01 (lane K5, part 2). It was: "two
      distinct occurrences with one region have one origin, held and opaque
      held occurrences included. The collapse merges only own-origin
      regions, a held region is own-origin only when its held seal
      recomputes with the running deploy id, and an opaque held region is
      never own-origin."
    - Retired by the ca-canary merge of 2026-12-01 (lane K5, part 2; the
      ARB3 verdict of 2026-12-01, Q5): the lemma of residual (g'). It was:
      "residual_g_prime_opaque_held_of_the_run_keeps_its_own_region
      (residual (g'), ruling 5): an opaque held occurrence of the run and
      the run's top-level code have one owner and one origin, but they are
      not claimed, and they keep two regions, so the membrane pays two
      cells."
    - Negative controls: nc_every_region_pays_bytes_twice (today's rule),
      nc_paid_usage_routing_breaks_identity (the first ruling's item 3),
      nc_price_zero_twice_breaks_identity (added by the ca-canary merge of
      2026-11-30 for R-21: the owner term of the identity counts every
      owner region, at price 0 too, as the fold of G-4 does),
      nc_per_region_cell_keeps_two_regions (no rule (ii)),
      nc_encoding_split_keeps_two_regions (no collapse (iii)),
      nc_client_lane_wide_joins_origins (rule (ii) on the whole client
      lane) and nc_caller_recorded_keeps_two_regions (added by the ca-canary
      merge of 2026-12-01, lane K5, part 2: the SendRecord::Caller arm that
      lane F305 removed, DR-146, whose region kept the entropy identity).
      nc_all_unit_continuation_instance is the
      counterexample of bytes_never_vanish on one row: genesis code meets a
      client's send. Changed by the ca-canary merge of 2026-12-01 (lane
      K5, part 2; the ARB3 verdict of 2026-12-01, Q5): the controls of the
      held places are retired. They were
      nc_held_never_origin_keeps_two_regions (rule (ii) in no held reducer
      of path 1: decision 2 without decision 9) and
      nc_held_always_origin_joins_origins (rule (ii) in every held reducer
      of path 1, with the running deploy id).

    Outside the claims: the residuals (a) to (f) of design C+ (listed in
    CommRowAttribution.tla). The sums are phlo usage, as in the exact
    identity. Changed by the ca-canary merge of 2026-12-01 (lane K5, part
    2; F:305; the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3 verdict of
    2026-12-01, Q5 output (10)): no region records a caller, and no held
    reducer exists, so the cases that the claims left out for them go. It
    was: "Outside the claims: the residuals (a) to (f) and (g') of design
    C+ (listed in CommRowAttribution.tla), a region with a caller (decision
    1: it keeps its own cell, as today), the regions of a held reducer
    whose held seal does not recompute under (i) with the running deploy id
    (decisions 2 and 9: a held process of an earlier origin keeps its
    entropy identity), and the regions of the opaque held place (residual
    (g'), ruling 5: a held term carries no origin, and a residue-held
    process has no held seal, so each keeps its entropy identity whatever
    its origin, which overcharges one cell and never undercharges). The
    sums are phlo usage, as in the exact identity." Changed by the
    ca-canary merge of 2026-11-30 (R-21): a region has a price, and only
    the price of an owner region plays a part (the client part holds the
    owner regions at price 0). It was: "Prices are not modelled: the sums
    are phlo usage, as in the exact identity."

    No axiom, parameter or admission is used.

    Rust correspondence (rholang/src/rust/interpreter/, by function name;
    the code of design C+, decision 9 for path 1 included, is in the tree:
    the ca-canary merge of 2026-11-29, DR-139 item 14, lane S5-R):
    accounting/observation_construction.rs comm_authority (C, D, the merge,
    the guard, the mask and the collapse: authority::merge_canonical,
    collapse_own_origin, continuation_pays, data_only_positions),
    accounting/native_phlo_rules/execution.rs signature_leaf_units (the
    units of the guard),
    accounting/native_phlo_rules/measurements/regions.rs pays, occurrences
    and indexed_occurrences (the filter, through one helper),
    accounting/authority.rs (origin_cost_region for identity (i), and
    canonical_regions), accounting/owner_funding.rs signed_region and
    opens_origin_regions (rule (ii); fired_body_context and
    seal_is_own_origin), reduce.rs eval_send (opened_region; the
    SendRecord::Caller arm and entropy_opened_region, which lane F305
    removed, DR-146, are the control nc_caller_recorded_keeps_two_regions),
    and casper's v6/meter.rs check_metered_usage (the exact identity).
    Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): the held
    reducers go with F:305. It was: "accounting/owner_funding.rs
    held_reducer, HeldSpan and data_spans (decisions 2 and 9, path 1),
    reduce.rs eval_cost_signed_term and held_process_reducer (paths 2 and 3,
    residual (g')), and casper's v6/meter.rs check_metered_usage (the exact
    identity)." The parts of the identity (R-21; R21-1, the ca-canary
    merge of 2026-12-01): client_part is native_kappa
    (accounting/native_phlo_rules/execution.rs), which takes the priced
    owner usage out of the run's usage; owner_part is
    OwnerTotals::priced_usage (accounting/owner_funding.rs), the sum of
    OwnerCharge::priced_usage that OwnerReservation keeps in grant,
    bill_reservation and bill_firing (execution.rs), each leaf counted,
    which metered_run (v6/meter.rs) adds to kappa; fold_owner_part is
    OwnerTotals::usage, the owner phlo of G-4, the owner term of the
    identity before R21-1; client_row is the REV row of the client
    (by_wallet, client_usage in v6/meter.rs). *)

From Stdlib Require Import Arith.PeanoNat Bool.Bool Lists.List Lia.
Import ListNotations.

(** ** Regions and payments

    A region of a row after the merge and the collapse has a side, a lane
    and units. The lane is the client's lane, the lane of another owner,
    or none for a Unit region (genesis code or unresolved foreign residue),
    which has no units. *)

Inductive side := SideC | SideD.

Inductive lane := ClientLane | OwnerLane | NoLane.

(* Changed by the ca-canary merge of 2026-11-30 (R-21, the arbitration
   verdict of 2026-11-30, section 3): a region has a price, 0 or at least
   1, the price of its origin. It was:
   Record region := { r_side : side; r_lane : lane; r_units : nat }. *)
Record region := { r_side : side; r_lane : lane; r_units : nat; r_price : nat }.

Definition is_c (r : region) : bool :=
  match r_side r with SideC => true | SideD => false end.

Definition positive (r : region) : bool := 0 <? r_units r.

Definition is_client (r : region) : bool :=
  match r_lane r with ClientLane => true | _ => false end.

Definition is_owner (r : region) : bool :=
  match r_lane r with OwnerLane => true | _ => false end.

(** A region without a lane is a Unit region. *)
Definition laned (r : region) : Prop := r_lane r = NoLane -> r_units r = 0.

(** The guard (signature_leaf_units): some region of C has units > 0. *)
Definition guard (row : list region) : bool :=
  existsb (fun r => is_c r && positive r) row.

(** Design C+: under the guard, a region of D pays only its cell. *)
Definition masked (row : list region) (r : region) : bool :=
  guard row && negb (is_c r).

Definition pays_bytes (row : list region) (r : region) : bool :=
  positive r && negb (masked row r).

(** The usage of a region over the filtered pairs: its cell and, unless
    the mask covers it, the byte measures, times its units. *)
Definition usage (cell bytes : nat) (row : list region) (r : region) : nat :=
  r_units r * cell + (if masked row r then 0 else r_units r * bytes).

Fixpoint total (cell bytes : nat) (row : list region) (rs : list region) : nat :=
  match rs with
  | [] => 0
  | r :: rest => usage cell bytes row r + total cell bytes row rest
  end.

Definition native (cell bytes : nat) (row : list region) : nat :=
  total cell bytes row row.

(* Added by the ca-canary merge of 2026-11-30 (R-21): a region of kappa
   (native_kappa): a region of the client's lane, or an owner region at
   price 0 (DR-135 item 13: "Owner work at price 0 still counts against
   the caller's bound"). A priced owner region: an owner region at a price
   of at least 1. *)
Definition is_kappa (r : region) : bool :=
  is_client r || (is_owner r && (r_price r =? 0)).

Definition is_priced_owner (r : region) : bool :=
  is_owner r && (0 <? r_price r).

(* Changed by the ca-canary merge of 2026-11-30 (R-21): the client part is
   kappa, and the owner part sums the owner regions at a price of at least
   1, each leaf counted (DR-141 item 1). It was:
   Definition client_part (cell bytes : nat) (row : list region) : nat :=
     total cell bytes row (filter is_client row).

   Definition owner_part (cell bytes : nat) (row : list region) : nat :=
     total cell bytes row (filter is_owner row). *)
Definition client_part (cell bytes : nat) (row : list region) : nat :=
  total cell bytes row (filter is_kappa row).

Definition owner_part (cell bytes : nat) (row : list region) : nat :=
  total cell bytes row (filter is_priced_owner row).

(* Added by the ca-canary merge of 2026-11-30 (R-21): the REV row of the
   client (by_wallet: the regions of the client's lane), and the owner
   usage of the fold of G-4 (OwnerTotals.usage: every owner region). *)
Definition client_row (cell bytes : nat) (row : list region) : nat :=
  total cell bytes row (filter is_client row).

Definition fold_owner_part (cell bytes : nat) (row : list region) : nat :=
  total cell bytes row (filter is_owner row).

Lemma total_split : forall cell bytes row rs,
  (forall r, In r rs -> laned r) ->
  total cell bytes row rs
  = total cell bytes row (filter is_client rs)
    + total cell bytes row (filter is_owner rs).
Proof.
  intros cell bytes row rs. induction rs as [|r rest IH]; intros Hl.
  - reflexivity.
  - assert (Hrest : forall x, In x rest -> laned x)
      by (intros x Hx; apply Hl; right; exact Hx).
    specialize (IH Hrest). cbn [total filter].
    destruct (r_lane r) eqn:Lr.
    + replace (is_client r) with true by (unfold is_client; rewrite Lr; reflexivity).
      replace (is_owner r) with false by (unfold is_owner; rewrite Lr; reflexivity).
      cbn [total]. lia.
    + replace (is_client r) with false by (unfold is_client; rewrite Lr; reflexivity).
      replace (is_owner r) with true by (unfold is_owner; rewrite Lr; reflexivity).
      cbn [total]. lia.
    + replace (is_client r) with false by (unfold is_client; rewrite Lr; reflexivity).
      replace (is_owner r) with false by (unfold is_owner; rewrite Lr; reflexivity).
      cbn [total].
      assert (U : r_units r = 0) by exact (Hl r (or_introl eq_refl) Lr).
      unfold usage. rewrite U. destruct (masked row r); lia.
Qed.

(** Added by the ca-canary merge of 2026-11-30 (R-21): every region with a
    lane is in kappa or is a priced owner region, and in only one of them,
    whatever its units. *)
Lemma total_split_kappa : forall cell bytes row rs,
  (forall r, In r rs -> laned r) ->
  total cell bytes row rs
  = total cell bytes row (filter is_kappa rs)
    + total cell bytes row (filter is_priced_owner rs).
Proof.
  intros cell bytes row rs. induction rs as [|r rest IH]; intros Hl.
  - reflexivity.
  - assert (Hrest : forall x, In x rest -> laned x)
      by (intros x Hx; apply Hl; right; exact Hx).
    specialize (IH Hrest). cbn [total filter].
    destruct (r_lane r) eqn:Lr.
    + replace (is_kappa r) with true
        by (unfold is_kappa, is_client; rewrite Lr; reflexivity).
      replace (is_priced_owner r) with false
        by (unfold is_priced_owner, is_owner; rewrite Lr; reflexivity).
      cbn [total]. lia.
    + destruct (r_price r) as [| price] eqn:Pr.
      * replace (is_kappa r) with true
          by (unfold is_kappa, is_client, is_owner; rewrite Lr, Pr; reflexivity).
        replace (is_priced_owner r) with false
          by (unfold is_priced_owner, is_owner; rewrite Lr, Pr; reflexivity).
        cbn [total]. lia.
      * replace (is_kappa r) with false
          by (unfold is_kappa, is_client, is_owner; rewrite Lr, Pr; reflexivity).
        replace (is_priced_owner r) with true
          by (unfold is_priced_owner, is_owner; rewrite Lr, Pr; reflexivity).
        cbn [total]. lia.
    + replace (is_kappa r) with false
        by (unfold is_kappa, is_client, is_owner; rewrite Lr; reflexivity).
      replace (is_priced_owner r) with false
        by (unfold is_priced_owner, is_owner; rewrite Lr; reflexivity).
      cbn [total].
      assert (U : r_units r = 0) by exact (Hl r (or_introl eq_refl) Lr).
      unfold usage. rewrite U. destruct (masked row r); lia.
Qed.

(** The exact identity (v6/meter.rs:1556-1575): the native total is the
    client part plus the owner part.
    Changed by the ca-canary merge of 2026-11-30 (R-21): the client part is
    kappa and the owner part the priced owner regions, so the proof splits
    by total_split_kappa. It was:
    Proof.
      intros cell bytes row Hl. unfold native, client_part, owner_part.
      apply total_split. exact Hl.
    Qed. *)
Theorem metered_identity : forall cell bytes row,
  (forall r, In r row -> laned r) ->
  native cell bytes row = client_part cell bytes row + owner_part cell bytes row.
Proof.
  intros cell bytes row Hl. unfold native, client_part, owner_part.
  apply total_split_kappa. exact Hl.
Qed.

(** Added by the ca-canary merge of 2026-11-30 (R-21): the identity of this
    module before R-21, with its parts named for what they are: the native
    total is the client's REV row plus the owner usage of the fold of G-4. *)
Theorem fold_identity : forall cell bytes row,
  (forall r, In r row -> laned r) ->
  native cell bytes row = client_row cell bytes row + fold_owner_part cell bytes row.
Proof.
  intros cell bytes row Hl. unfold native, client_row, fold_owner_part.
  apply total_split. exact Hl.
Qed.

Lemma filter_conj : forall (A : Type) (f g : A -> bool) (l : list A),
  filter (fun x => f x && g x) l = filter g (filter f l).
Proof.
  intros A f g l. induction l as [|x rest IH]; cbn [filter]; [reflexivity|].
  destruct (f x); cbn [andb filter].
  - destruct (g x); rewrite IH; reflexivity.
  - exact IH.
Qed.

Lemma existsb_conj : forall (A : Type) (f g : A -> bool) (l : list A),
  existsb (fun x => f x && g x) l = existsb g (filter f l).
Proof.
  intros A f g l. induction l as [|x rest IH]; cbn [existsb filter]; [reflexivity|].
  destruct (f x); cbn [andb orb existsb].
  - rewrite IH. reflexivity.
  - exact IH.
Qed.

(** Under the guard, when C is one region, exactly one region pays the
    byte measures: the region of C. *)
Theorem bytes_once_under_guard : forall row,
  guard row = true ->
  length (filter is_c row) = 1 ->
  length (filter (pays_bytes row) row) = 1.
Proof.
  intros row G One.
  assert (E : filter (pays_bytes row) row = filter positive (filter is_c row)).
  { rewrite <- filter_conj. apply filter_ext. intros r.
    unfold pays_bytes, masked. rewrite G. cbn [andb].
    destruct (is_c r), (positive r); reflexivity. }
  rewrite E. revert One.
  destruct (filter is_c row) as [|c [|c' rest]] eqn:F; cbn [length]; intros One; try lia.
  assert (Pc : positive c = true).
  { unfold guard in G. rewrite existsb_conj, F in G. cbn [existsb] in G.
    rewrite orb_false_r in G. exact G. }
  cbn [filter]. rewrite Pc. reflexivity.
Qed.

(** When some region has units > 0, some region pays the byte measures:
    the region of C with units > 0 under the guard, and every region with
    units > 0 when the guard fails. *)
Theorem bytes_never_vanish : forall row,
  existsb positive row = true -> existsb (pays_bytes row) row = true.
Proof.
  intros row P. destruct (guard row) eqn:G.
  - pose proof G as G0. unfold guard in G0. apply existsb_exists in G0.
    destruct G0 as [c [Hin Hc]]. cbv beta in Hc.
    apply andb_true_iff in Hc. destruct Hc as [Cc Pc].
    apply existsb_exists. exists c. split; [exact Hin|].
    unfold pays_bytes, masked. rewrite G, Cc, Pc. reflexivity.
  - apply existsb_exists in P. destruct P as [r [Hin Pr]].
    apply existsb_exists. exists r. split; [exact Hin|].
    unfold pays_bytes, masked. rewrite G, Pr. reflexivity.
Qed.

(** A continuation whose regions all have no units fails the guard, so
    design C+ sets no mask for it. *)
Lemma guard_fails_for_all_unit_continuation : forall row,
  (forall r, In r row -> is_c r = true -> r_units r = 0) -> guard row = false.
Proof.
  intros row H. unfold guard. apply not_true_is_false. intros E.
  apply existsb_exists in E. destruct E as [r [Hin Hr]]. cbv beta in Hr.
  apply andb_true_iff in Hr. destruct Hr as [Cr Pr].
  unfold positive in Pr. rewrite (H r Hin Cr) in Pr. cbn in Pr. discriminate Pr.
Qed.

(** Control "NoGuard": the mask without the guard. *)
Definition pays_bytes_without_guard (r : region) : bool :=
  positive r && is_c r.

(** The counterexample of bytes_never_vanish without the guard: for an
    all-Unit continuation, no region pays the byte measures. *)
Lemma nc_all_unit_continuation_loses_bytes : forall row,
  (forall r, In r row -> is_c r = true -> r_units r = 0) ->
  existsb pays_bytes_without_guard row = false.
Proof.
  intros row H. apply not_true_is_false. intros E.
  apply existsb_exists in E. destruct E as [r [Hin Hr]].
  unfold pays_bytes_without_guard in Hr.
  apply andb_true_iff in Hr. destruct Hr as [Pr Cr].
  unfold positive in Pr. rewrite (H r Hin Cr) in Pr. cbn in Pr. discriminate Pr.
Qed.

(** A Unit continuation (genesis code) and a client's send. *)
(* Changed by the ca-canary merge of 2026-11-30 (R-21): each region has a
   price. It was:
   Definition genesis_row : list region :=
     [ {| r_side := SideC; r_lane := NoLane; r_units := 0 |};
       {| r_side := SideD; r_lane := ClientLane; r_units := 1 |} ]. *)
Definition genesis_row : list region :=
  [ {| r_side := SideC; r_lane := NoLane; r_units := 0; r_price := 1 |};
    {| r_side := SideD; r_lane := ClientLane; r_units := 1; r_price := 1 |} ].

Lemma nc_all_unit_continuation_instance :
  existsb positive genesis_row = true
  /\ existsb pays_bytes_without_guard genesis_row = false
  /\ existsb (pays_bytes genesis_row) genesis_row = true.
Proof. repeat split; reflexivity. Qed.

(** The datum-peek shape: the client's continuation and an owner's datum. *)
(* Changed by the ca-canary merge of 2026-11-30 (R-21): each region has a
   price, and the owner of the datum has a price of at least 1. It was:
   Definition peek_row : list region :=
     [ {| r_side := SideC; r_lane := ClientLane; r_units := 1 |};
       {| r_side := SideD; r_lane := OwnerLane; r_units := 1 |} ]. *)
Definition peek_row : list region :=
  [ {| r_side := SideC; r_lane := ClientLane; r_units := 1; r_price := 1 |};
    {| r_side := SideD; r_lane := OwnerLane; r_units := 1; r_price := 1 |} ].

(** Control "EveryRegion" (today's rule): every region pays the byte
    measures, so a row with one region in C pays them twice. *)
Definition pays_bytes_every_region (r : region) : bool := positive r.

Lemma nc_every_region_pays_bytes_twice :
  guard peek_row = true
  /\ length (filter is_c peek_row) = 1
  /\ length (filter pays_bytes_every_region peek_row) = 2
  /\ length (filter (pays_bytes peek_row) peek_row) = 1.
Proof. repeat split; reflexivity. Qed.

(** Control "PaidUsageRouting" (the first ruling's item 3): the native
    total and the client part sum the priced usage, and the owner part sums
    the paid usage. *)
Definition priced (cell bytes : nat) (r : region) : nat :=
  r_units r * (cell + bytes).

Fixpoint total_priced (cell bytes : nat) (rs : list region) : nat :=
  match rs with
  | [] => 0
  | r :: rest => priced cell bytes r + total_priced cell bytes rest
  end.

Lemma nc_paid_usage_routing_breaks_identity : forall cell bytes,
  0 < bytes ->
  total_priced cell bytes peek_row
  <> total_priced cell bytes (filter is_client peek_row) + owner_part cell bytes peek_row.
Proof. intros cell bytes Hb. unfold owner_part. cbn. lia. Qed.

(** Added by the ca-canary merge of 2026-11-30 (R-21, the arbitration
    verdict of 2026-11-30, section 3). The datum-peek shape with an owner
    of the datum at price 0: the client's continuation and the owner's
    datum. *)
Definition price_zero_peek_row : list region :=
  [ {| r_side := SideC; r_lane := ClientLane; r_units := 1; r_price := 1 |};
    {| r_side := SideD; r_lane := OwnerLane; r_units := 1; r_price := 0 |} ].

(** Control "PriceZeroTwice" (today's code): the owner term of the
    identity counts every owner region, at price 0 too, as the fold of G-4
    does. kappa already holds the cell of the owner at price 0, so the cell
    is counted twice, and the identity fails whenever the cell is
    positive. *)
Lemma nc_price_zero_twice_breaks_identity : forall cell bytes,
  0 < cell ->
  native cell bytes price_zero_peek_row
  <> client_part cell bytes price_zero_peek_row
     + fold_owner_part cell bytes price_zero_peek_row
  /\ native cell bytes price_zero_peek_row
     = client_part cell bytes price_zero_peek_row
       + owner_part cell bytes price_zero_peek_row.
Proof.
  intros cell bytes Hc.
  unfold native, client_part, owner_part, fold_owner_part. cbn. lia.
Qed.

(** The datum-peek shape with an owner of the datum at a price of at least
    1 whose signature has two leaves (units 2): the owner part counts each
    leaf, and the identity holds (R21-1). *)
Definition priced_compound_peek_row : list region :=
  [ {| r_side := SideC; r_lane := ClientLane; r_units := 1; r_price := 1 |};
    {| r_side := SideD; r_lane := OwnerLane; r_units := 2; r_price := 1 |} ].

Lemma metered_identity_counts_each_leaf_of_a_priced_compound_owner :
  forall cell bytes,
    owner_part cell bytes priced_compound_peek_row = 2 * cell
    /\ native cell bytes priced_compound_peek_row
       = client_part cell bytes priced_compound_peek_row
         + owner_part cell bytes priced_compound_peek_row.
Proof.
  intros cell bytes.
  unfold native, client_part, owner_part. cbn. lia.
Qed.

(** ** Occurrences, identity and the collapse

    A region occurrence has the entropy of its occurrence (an index), an
    owner, a Unit flag, the origin of its membrane, an encoding (a Ground
    or a Name signature; it also stands for a declared firing limit), and
    the place where it was opened. *)
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the RT3
   verdict of 2026-12-01, Q5 output (10); the ARB3 verdict of 2026-12-01,
   output 7: "datums and residues carry no caller"): an occurrence has no
   caller flag, because no send records a caller. The paragraph above was:
   "A region occurrence has the entropy of its occurrence (an index), an
   owner, a Unit flag, the origin of its membrane, an encoding (a Ground
   or a Name signature; it also stands for a declared firing limit), a
   caller flag (decision 1), and the place where it was opened." *)

Inductive origin := Run | Earlier (deploy : nat).

Inductive encoding := Ground | Name.

(* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5 of the
   coordinator's rulings of 2026-11-30): the opaque held place of paths 2
   and 3 (a held term, a process that a system body holds for its caller)
   is added, and Held is the held reducer of path 1 (a held variable or
   method target). It was:
Inductive place := Top | OwnBody | EarlierBody | Held.
*)
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305;
   the ARB3 verdict of 2026-12-01, Q4: "The held places of
   CommRowAttribution merge into the places of the context", and Q5:
   "Remove the held places"): no held reducer exists, so a received value
   runs in the place of its context. It was:
Inductive place := Top | OwnBody | EarlierBody | Held | OpaqueHeld.
*)
Inductive place := Top | OwnBody | EarlierBody.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the RT3
   verdict of 2026-12-01, Q5 output (10)): no send records a caller (the
   SendRecord::Caller arm goes with H5), so an occurrence has no caller
   flag. It was:
Record occurrence := {
  o_index : nat;
  o_owner : nat;
  o_unit : bool;
  o_origin : origin;
  o_enc : encoding;
  o_caller : bool;
  o_place : place
}.
*)
Record occurrence := {
  o_index : nat;
  o_owner : nat;
  o_unit : bool;
  o_origin : origin;
  o_enc : encoding;
  o_place : place
}.

(* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9):
   own_place takes the occurrence, because a held reducer is an own place
   only when its held seal recomputes under (i) with the running deploy id.
   The new definition follows is_run. It was:
Definition own_place (p : place) : bool :=
  match p with Top | OwnBody => true | EarlierBody | Held => false end.
*)

Definition is_run (o : origin) : bool :=
  match o with Run => true | Earlier _ => false end.

(* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5): the
   opaque held place is never an own place. It was:
Definition own_place (x : occurrence) : bool :=
  match o_place x with
  | Top | OwnBody => true
  | Held => is_run (o_origin x)
  | EarlierBody => false
  end.
*)

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4: "Decision 9, paths 1 to 3 and residual (g')
   ... become moot, because no held reducer exists"): the held places are
   removed. The comment and the definition were:
(** The places where rule (ii) applies: a top level, an own-origin fired
    body, and a held reducer of path 1 whose held seal recomputes under (i)
    with the running deploy id (decision 9 for path 1). The origin of a
    held occurrence is the origin of its held seal, so a held process of an
    earlier origin is not at an own place (decision 2). The opaque held
    place of paths 2 and 3 is never an own place (ruling 5): a held term
    carries no origin, and a residue-held process has no held seal. *)
Definition own_place (x : occurrence) : bool :=
  match o_place x with
  | Top | OwnBody => true
  | Held => is_run (o_origin x)
  | EarlierBody | OpaqueHeld => false
  end.
*)

(** The places where rule (ii) applies: a top level and an own-origin
    fired body. A received value runs in the place of its context (F:305),
    so it has no place of its own. *)
Definition own_place (x : occurrence) : bool :=
  match o_place x with
  | Top | OwnBody => true
  | EarlierBody => false
  end.

(** The identity of a region, and the key that the collapse gives the
    own-origin regions of one owner. The price and the firing limit are in
    the preimage of identity (i), so the origin and the encoding fix them. *)
Inductive region_key :=
| OriginKey (owner : nat) (o : origin) (e : encoding)
| EntropyKey (index : nat)
| OwnKey (owner : nat).

(* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9):
   own_place takes the occurrence, and the rule names decision 9. The rule
   was: "Rule (ii), as decisions 1 and 2 narrow it: a caller-less region
   that its deployment opens at its top level or in an own-origin fired
   body takes identity (i). Every other region keeps its entropy
   identity." The definition was:
Definition takes_origin_id (x : occurrence) : bool :=
  negb (o_unit x) && negb (o_caller x) && own_place (o_place x).
*)

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4 and Q5; the RT3 verdict of 2026-12-01, Q5
   output (10)): no held reducer exists and no send records a caller, so
   rule (ii) applies to every region that is not a Unit region and is
   opened at an own place. The comment and the definition were:
(** Rule (ii), as decisions 1, 2 and 9 narrow it, with decision 9 for path
    1 only (ruling 5): a caller-less region that its deployment opens at
    its top level, in an own-origin fired body, or in a held reducer of
    path 1 whose held seal recomputes under (i) with the running deploy id
    takes identity (i). Every other region keeps its entropy identity, the
    regions of the opaque held place included. *)
Definition takes_origin_id (x : occurrence) : bool :=
  negb (o_unit x) && negb (o_caller x) && own_place x.
*)

(** Rule (ii), as decision 2 narrows it: a region that its deployment
    opens at its top level or in an own-origin fired body takes identity
    (i). Every other region keeps its entropy identity. A send of such a
    body that carries code of another holder records no caller, so its
    region takes identity (i) too: decision 1 has no region left to
    cover. *)
Definition takes_origin_id (x : occurrence) : bool :=
  negb (o_unit x) && own_place x.

Definition identity (x : occurrence) : region_key :=
  if takes_origin_id x then OriginKey (o_owner x) (o_origin x) (o_enc x)
  else EntropyKey (o_index x).

(** Rule (iii): a region is own-origin when its identity recomputes under
    (i) with the running deploy id. *)
Definition own_origin (x : occurrence) : bool :=
  takes_origin_id x && is_run (o_origin x).

(** The region of an occurrence after the merge by identity and the
    collapse (iii). *)
Definition final_key (x : occurrence) : region_key :=
  if own_origin x then OwnKey (o_owner x) else identity x.

(* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9):
   own_place takes the occurrence, so the claim covers a held reducer whose
   held seal recomputes under (i) with the running deploy id. It was:
Definition claimed (x y : occurrence) : Prop :=
  o_caller x = false /\ o_caller y = false /\
  own_place (o_place x) = true /\ own_place (o_place y) = true /\
  o_unit x = false /\ o_unit y = false /\
  o_owner x = o_owner y /\ o_origin x = o_origin y /\
  (o_origin x = Run \/ o_enc x = o_enc y).
*)

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4 and Q5; the RT3 verdict of 2026-12-01, Q5
   output (10)): no occurrence records a caller, so the claim covers every
   occurrence at an own place, a send that recorded a caller before
   included. The comment and the definition were:
(** Two occurrences that design C+ puts under one region. Residual (d)
    excludes earlier-origin occurrences of different encodings, and
    residual (g') the opaque held place (own_place is false there). *)
Definition claimed (x y : occurrence) : Prop :=
  o_caller x = false /\ o_caller y = false /\
  own_place x = true /\ own_place y = true /\
  o_unit x = false /\ o_unit y = false /\
  o_owner x = o_owner y /\ o_origin x = o_origin y /\
  (o_origin x = Run \/ o_enc x = o_enc y).
*)

(** Two occurrences that design C+ puts under one region. Residual (d)
    excludes earlier-origin occurrences of different encodings. *)
Definition claimed (x y : occurrence) : Prop :=
  own_place x = true /\ own_place y = true /\
  o_unit x = false /\ o_unit y = false /\
  o_owner x = o_owner y /\ o_origin x = o_origin y /\
  (o_origin x = Run \/ o_enc x = o_enc y).

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): the
   comment, and the proof destructures no caller conjunct. The comment
   was: "The claimed occurrences have one region. With decision 9 for path
   1 the claim covers a held occurrence of path 1 of the running
   deployment's origin, so a held process of path 1 of the run and the
   run's own code pay one cell. An opaque held occurrence is never
   claimed (residual (g'))." The first lines of the proof were:
  destruct H as (Cx & Cy & Px & Py & Ux & Uy & Ow & Or & Enc).
  assert (Tx : takes_origin_id x = true)
    by (unfold takes_origin_id; rewrite Ux, Cx, Px; reflexivity).
  assert (Ty : takes_origin_id y = true)
    by (unfold takes_origin_id; rewrite Uy, Cy, Py; reflexivity).
*)

(** The claimed occurrences have one region, so their membrane pays one
    cell (F:204, F:265, F:529). The claim covers a received value, which
    runs in the place of its context (F:305), and a send of an own-origin
    fired body that recorded a caller before. *)
Theorem one_cell_per_membrane : forall x y,
  claimed x y -> final_key x = final_key y.
Proof.
  intros x y H. unfold claimed in H.
  destruct H as (Px & Py & Ux & Uy & Ow & Or & Enc).
  assert (Tx : takes_origin_id x = true)
    by (unfold takes_origin_id; rewrite Ux, Px; reflexivity).
  assert (Ty : takes_origin_id y = true)
    by (unfold takes_origin_id; rewrite Uy, Py; reflexivity).
  unfold final_key, own_origin, identity. rewrite Tx, Ty. cbn [andb].
  rewrite <- Or, <- Ow.
  destruct (o_origin x) as [|d] eqn:Ox; cbn [is_run].
  - reflexivity.
  - destruct Enc as [Hrun | He].
    + congruence.
    + rewrite He. reflexivity.
Qed.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): the
   comment. It was: "Two distinct occurrences with one region have one
   origin, held and opaque held occurrences included: a held occurrence of
   an earlier origin and every opaque held occurrence keep their entropy
   identity, so each shares its region with no occurrence of another
   index." *)

(** Two distinct occurrences with one region have one origin: an
    occurrence that is not at an own place keeps its entropy identity, so
    it shares its region with no occurrence of another index. *)
Theorem membrane_is_one_origin : forall x y,
  final_key x = final_key y -> o_index x <> o_index y -> o_origin x = o_origin y.
Proof.
  intros x y E Hne. unfold final_key, own_origin, identity in E. revert E.
  destruct (takes_origin_id x) eqn:Tx, (takes_origin_id y) eqn:Ty; cbn [andb]; intros E.
  - revert E.
    destruct (o_origin x) as [|dx], (o_origin y) as [|dy]; cbn [is_run]; intros E.
    + reflexivity.
    + discriminate E.
    + discriminate E.
    + congruence.
  - revert E. destruct (is_run (o_origin x)); intros E; discriminate E.
  - revert E. destruct (is_run (o_origin y)); intros E; discriminate E.
  - exfalso. apply Hne. congruence.
Qed.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): the
   occurrences have no caller flag. Each definition below had the field
   o_caller := false. *)

(** The occurrences of the negative controls. The client is owner 0. *)
Definition client : nat := 0.

Definition client_send : occurrence :=
  {| o_index := 0; o_owner := client; o_unit := false; o_origin := Run;
     o_enc := Ground; o_place := Top |}.

Definition client_receive : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Run;
     o_enc := Ground; o_place := Top |}.

Definition client_named_seal : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Run;
     o_enc := Name; o_place := Top |}.

Definition client_earlier_body : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Earlier 0;
     o_enc := Ground; o_place := EarlierBody |}.

(** Control "PerRegionCell": no rule (ii), so every region keeps its
    entropy identity (shape (b): a send and a receive in one run). *)
Definition final_key_per_region (x : occurrence) : region_key :=
  EntropyKey (o_index x).

Lemma nc_per_region_cell_keeps_two_regions :
  claimed client_send client_receive
  /\ final_key_per_region client_send <> final_key_per_region client_receive
  /\ final_key client_send = final_key client_receive.
Proof.
  split; [|split].
  - unfold claimed. cbn. repeat split; try reflexivity. left. reflexivity.
  - cbn. discriminate.
  - reflexivity.
Qed.

(** Control "EncodingSplit": no collapse (iii) (term 2: a seal [d] and the
    implicit region). *)
Definition final_key_without_collapse (x : occurrence) : region_key :=
  identity x.

Lemma nc_encoding_split_keeps_two_regions :
  claimed client_send client_named_seal
  /\ final_key_without_collapse client_send
     <> final_key_without_collapse client_named_seal
  /\ final_key client_send = final_key client_named_seal.
Proof.
  split; [|split].
  - unfold claimed. cbn. repeat split; try reflexivity. left. reflexivity.
  - cbn. discriminate.
  - reflexivity.
Qed.

(** Control "ClientLaneWide": rule (ii) in every caller-less body of the
    run on the client's lane, with the running deploy id. *)
(* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9):
   own_place takes the occurrence. It was:
Definition takes_origin_id_wide (x : occurrence) : bool :=
  negb (o_unit x) && negb (o_caller x)
  && (own_place (o_place x) || Nat.eqb (o_owner x) client).
*)
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the RT3
   verdict of 2026-12-01, Q5 output (10)): no occurrence records a caller.
   It was:
Definition takes_origin_id_wide (x : occurrence) : bool :=
  negb (o_unit x) && negb (o_caller x)
  && (own_place x || Nat.eqb (o_owner x) client).
*)
Definition takes_origin_id_wide (x : occurrence) : bool :=
  negb (o_unit x) && (own_place x || Nat.eqb (o_owner x) client).

(* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5): the
   control takes the running deploy id in the opaque held place too,
   because the held reducers that it covered before the split include
   paths 2 and 3. It was:
Definition id_origin_wide (x : occurrence) : origin :=
  match o_place x with
  | EarlierBody | Held => Run
  | Top | OwnBody => o_origin x
  end.
*)
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4 and Q5): the held places are removed. It was:
Definition id_origin_wide (x : occurrence) : origin :=
  match o_place x with
  | EarlierBody | Held | OpaqueHeld => Run
  | Top | OwnBody => o_origin x
  end.
*)
Definition id_origin_wide (x : occurrence) : origin :=
  match o_place x with
  | EarlierBody => Run
  | Top | OwnBody => o_origin x
  end.

Definition identity_wide (x : occurrence) : region_key :=
  if takes_origin_id_wide x then OriginKey (o_owner x) (id_origin_wide x) (o_enc x)
  else EntropyKey (o_index x).

Definition final_key_wide (x : occurrence) : region_key :=
  if takes_origin_id_wide x && is_run (id_origin_wide x)
  then OwnKey (o_owner x) else identity_wide x.

Lemma nc_client_lane_wide_joins_origins :
  final_key_wide client_send = final_key_wide client_earlier_body
  /\ o_index client_send <> o_index client_earlier_body
  /\ o_origin client_send <> o_origin client_earlier_body
  /\ final_key client_send <> final_key client_earlier_body.
Proof. repeat split; cbn; try reflexivity; discriminate. Qed.

(** ** A send that recorded a caller

    Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the RT3
    verdict of 2026-12-01, Q5 output (10); the ARB3 verdict of 2026-12-01,
    output 7). Before the change, a send of a fired body whose datum
    carried code of another holder recorded a caller (the SendRecord::Caller
    arm of reduce.rs eval_send), on a region with the entropy identity of
    its occurrence (entropy_opened_region, decision 1). After the change it
    records none, so its region is the region that its context opens
    (opened_region): in an own-origin fired body, identity (i) with the
    running deploy id. *)
Definition client_own_body_send : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Run;
     o_enc := Ground; o_place := OwnBody |}.

(** Control "CallerRecorded": the SendRecord::Caller arm that lane F305
    removed (DR-146). The region of a send that records a caller keeps the
    entropy identity of its occurrence. *)
Definition final_key_caller_recorded (records_caller : bool) (x : occurrence)
    : region_key :=
  if records_caller then EntropyKey (o_index x) else final_key x.

(** The counterexample of one_cell_per_membrane with the removed arm: the
    send of an own-origin fired body and the run's top-level code are
    claimed, the control keeps them in two regions when the send records a
    caller, and design C+ gives them one. *)
Lemma nc_caller_recorded_keeps_two_regions :
  claimed client_send client_own_body_send
  /\ final_key_caller_recorded false client_send
     <> final_key_caller_recorded true client_own_body_send
  /\ final_key client_send = final_key client_own_body_send.
Proof.
  split; [|split].
  - unfold claimed. cbn. repeat split; try reflexivity. left. reflexivity.
  - cbn. discriminate.
  - reflexivity.
Qed.

(* Retired (lane K5, part 2, 2026-12-01): no held reducer exists after
   F:305, so the held places, their two controls and the (g') lemma go
   (the ARB3 verdict of 2026-12-01, Q4 and Q5: "Remove the held places,
   retire their two controls and the (g') lemma"). It was:
(** ** Held reducers (decision 9)

    Added by the ca-canary merge of 2026-11-29 (DR-139; decision 9; lane
    K3, task K3-4). A held process of the client runs in a held reducer on
    the client's lane. Its held seal recomputes under (i) with the running
    deploy id when the process has the origin of the run. Since ruling 5
    (2026-11-30), this section is about the held reducers of path 1 (a
    held variable or method target). *)
(* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5): the
   held place of the controls is the held reducer of path 1, and the
   opaque held place is not one. It was:
Definition held_place (p : place) : bool :=
  match p with Held => true | Top | OwnBody | EarlierBody => false end.
*)
Definition held_place (p : place) : bool :=
  match p with
  | Held => true
  | Top | OwnBody | EarlierBody | OpaqueHeld => false
  end.

Definition client_held_run : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Run;
     o_enc := Ground; o_caller := false; o_place := Held |}.

Definition client_held_earlier : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Earlier 0;
     o_enc := Ground; o_caller := false; o_place := Held |}.

(** Control "HeldNeverOrigin": rule (ii) in no held reducer of path 1
    (decision 2 without decision 9). *)
Definition takes_origin_id_held_never (x : occurrence) : bool :=
  takes_origin_id x && negb (held_place (o_place x)).

Definition identity_held_never (x : occurrence) : region_key :=
  if takes_origin_id_held_never x then OriginKey (o_owner x) (o_origin x) (o_enc x)
  else EntropyKey (o_index x).

Definition final_key_held_never (x : occurrence) : region_key :=
  if takes_origin_id_held_never x && is_run (o_origin x)
  then OwnKey (o_owner x) else identity_held_never x.

(** The counterexample of one_cell_per_membrane without decision 9: a held
    process of the run and the run's top-level code are claimed, the
    control keeps them in two regions, and design C+ gives them one. *)
Lemma nc_held_never_origin_keeps_two_regions :
  claimed client_send client_held_run
  /\ final_key_held_never client_send <> final_key_held_never client_held_run
  /\ final_key client_send = final_key client_held_run.
Proof.
  split; [|split].
  - unfold claimed. cbn. repeat split; try reflexivity. left. reflexivity.
  - cbn. discriminate.
  - reflexivity.
Qed.

(** Control "HeldAlwaysOrigin": rule (ii) in every caller-less held
    reducer of path 1, with the running deploy id. *)
Definition takes_origin_id_held_always (x : occurrence) : bool :=
  negb (o_unit x) && negb (o_caller x) && (own_place x || held_place (o_place x)).

(* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5): the
   opaque held place keeps the origin of its occurrence under the
   control. It was:
Definition id_origin_held_always (x : occurrence) : origin :=
  match o_place x with
  | Held => Run
  | Top | OwnBody | EarlierBody => o_origin x
  end.
*)
Definition id_origin_held_always (x : occurrence) : origin :=
  match o_place x with
  | Held => Run
  | Top | OwnBody | EarlierBody | OpaqueHeld => o_origin x
  end.

Definition identity_held_always (x : occurrence) : region_key :=
  if takes_origin_id_held_always x
  then OriginKey (o_owner x) (id_origin_held_always x) (o_enc x)
  else EntropyKey (o_index x).

Definition final_key_held_always (x : occurrence) : region_key :=
  if takes_origin_id_held_always x && is_run (id_origin_held_always x)
  then OwnKey (o_owner x) else identity_held_always x.

(** The counterexample of membrane_is_one_origin with rule (ii) in every
    held reducer: a held process of an earlier origin joins the region of
    the run's top-level code, and design C+ keeps them apart. *)
Lemma nc_held_always_origin_joins_origins :
  final_key_held_always client_send = final_key_held_always client_held_earlier
  /\ o_index client_send <> o_index client_held_earlier
  /\ o_origin client_send <> o_origin client_held_earlier
  /\ final_key client_send <> final_key client_held_earlier.
Proof. repeat split; cbn; try reflexivity; discriminate. Qed.

(** ** The opaque held place (ruling 5)

    Added by the ca-canary merge of 2026-11-30 (DR-139; ruling 5 of the
    coordinator's rulings of 2026-11-30; lane K3, task K3-5). A held term
    (path 2: reduce.rs eval_cost_signed_term; CostSignedTerm carries no
    origin) and a process that a system body holds for its caller (path 3:
    reduce.rs held_process_reducer; no held seal) run at the opaque held
    place. Rule (ii) never applies there, so their regions keep the
    entropy identity whatever their origin. *)
Definition client_opaque_held_run : occurrence :=
  {| o_index := 1; o_owner := client; o_unit := false; o_origin := Run;
     o_enc := Ground; o_caller := false; o_place := OpaqueHeld |}.

(** Residual (g'): an opaque held occurrence of the run and the run's
    top-level code have one owner and one origin, but they are not claimed
    and keep two regions, so their membrane pays two cells. Path 1 gives
    the same shape one region (the third part of
    nc_held_never_origin_keeps_two_regions), so the residual overcharges
    one cell and never undercharges. The Rust test
    a_held_term_of_the_running_deployment_keeps_its_own_cell
    (owner_replay/owner_pays.rs of the rholang replay-session tests) pins
    it: the row pays 4090, one cell more than the 4085 of one membrane. *)
Lemma residual_g_prime_opaque_held_of_the_run_keeps_its_own_region :
  ~ claimed client_send client_opaque_held_run
  /\ o_owner client_send = o_owner client_opaque_held_run
  /\ o_origin client_send = o_origin client_opaque_held_run
  /\ final_key client_send <> final_key client_opaque_held_run.
Proof.
  split; [|split; [|split]].
  - unfold claimed. cbn. intros (_ & _ & _ & Py & _). discriminate Py.
  - reflexivity.
  - reflexivity.
  - cbn. discriminate.
Qed.
*)
