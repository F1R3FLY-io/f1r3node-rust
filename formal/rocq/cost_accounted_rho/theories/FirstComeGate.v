(** * FirstComeGate: the first-come gate of protocol 6

    Model M1 of the ca-canary merge of 2026-11-25 (DR-139). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/FirstComeGate.tla, and it
    replaces the retired SameBlockFundingGroups.v for protocol 6.

    The gate decides the envelopes of a block in block order, before any run
    (f1r3lang-cost-accounting.tex, "Acceptance by linear proof"). For each
    wallet that an envelope draws on, the REV at that wallet in the block's
    pre-state, less what earlier envelopes of the block committed against it,
    must cover the envelope's need. One proof is made per purse,
    independently. An admitted envelope commits its need on each of its
    paying wallets (casper/src/rust/v6/gate.rs, [decide] and [gate_block]).

    The paying wallets of a signature (rev_stack/region.rs, [paying_owners];
    gate.rs, [resolve_joint_wallets]): one signature pays from its wallet; the
    compound a (x) b pays once from its joint wallet when the joint wallet
    holds REV in the pre-state (Decisions 25 and 43), and otherwise each
    component pays the full need (Decision 24).

    Round 3 (added by the ca-canary merge of 2026-11-25, DR-139, model-first
    for step 5; Plan agent A, F3 (4)): one lane_payers rule with
    multiplicity. A wallet pays a lane once for each time that it occurs in
    the lane's payers (r28:643, "With n components the work is paid n
    times"): an unfunded compound a (x) a is paid twice by a. The gate
    commits, and tests, the multiplicity times the need on each distinct
    paying wallet. A run charges wallet w the sum over the lanes s of
    mult_w(s) times the usage of s. The gate commits on w the share
    min (sum of mult_w(s) times the layer estimate of s, the reservation
    delta) for a complete estimate, and delta otherwise.

    The module proves, with no axiom:
    - [covers_iff_each_purse]: the gate test is the conjunction of one test
      per paying wallet, each on that wallet alone, with its multiplicity;
    - [gate_no_overdraft]: after the gate, the commitments on every wallet
      stay within its pre-state balance;
    - [compound_unfunded_charges_each_component] and
      [compound_funded_charges_the_joint_wallet_once]: the commitments of an
      admitted compound; an unfunded a (x) a commits twice the need on a;
    - [gate_reads_only_the_pre_state]: two gates over the same pre-state and
      the same envelopes decide alike, so replay agrees with play;
    - [client_charge_within_share] and [client_charge_within_reservation]:
      the client charge of a run on a wallet is at most the share that the
      gate committed on it, for a complete and for an incomplete estimate.
    Six proved negative controls refute six wrong rules: forgotten
    commitments (the template is
    nc_independent_capacity_overdraws of the retired SameBlockFundingGroups), pooled
    purses, a split compound, a joint wallet that pays once without REV, a
    gate that reads the live balance, and a gate that commits a repeated
    component once ([nc_dedup_payers_charge_exceeds_the_commitment]).

    Step 7 (added by the ca-canary merge of 2026-11-25, DR-139, model-first
    for step 7; note 30673, Q6 and Q12): the funding-intent guards. An
    envelope signs sources, each with a custody wallet, a hold cap and a debit
    cap. The gate admits it only when the custodies are exactly its paying
    wallets, the share of the custody of each source is at most both caps of
    that source (B1, exact), the guards that read only its own signed data
    pass ([plain]: fee_permitted false and no resources, no grant use, the
    conversion NoConversion, and a term that parses), and its paying wallets
    cover it. The module proves, with no axiom:
    - [sources_are_payers]: the custodies of an admitted envelope are its
      paying wallets;
    - [need_within_signed_caps]: the share of each source of an admitted
      envelope is within both caps of that source, and the gate commits that
      share on the wallet ([add_on_adds_the_share]);
    - [refusal_charges_nothing]: a refused envelope, whatever the cause,
      changes no commitment and no later verdict: the block decides as the
      block without it, with false at its place;
    - [admits_iff_each_purse], [signed_gate_no_overdraft] and
      [signed_gate_reads_only_the_pre_state]: per-purse independence, no
      overdraft and replay agreement still hold with the guards, and
      [signed_gate_with_holding_intents_is_the_gate]: when every intent holds,
      the guarded gate is the gate of rounds 1 to 3.
    Three proved negative controls refute three wrong rules: a gate without
    the source check, a gate without the cap check, and a gate that charges
    a refused envelope.

    R-17 (added by the ca-canary merge of 2026-11-30, arbitration verdict):
    the run bound counts each region once. Every paying wallet commits
    delta, and delta bounds the work of the run (F:329, F:334, F:343; r28:643,
    r28:651). The meter still records kappa, the sum of u_s times usage_s,
    so kappa can exceed delta. The gate and settlement count each payer of a
    lane once (gate.rs, envelope signers and paying wallets; region.rs,
    paying_owners), so mult_w(s) <= 1. The module proves, with no axiom:
    - [client_usage_within_once]: with mult_w(s) <= 1, the client usage of w
      is at most [once], the sum of usage_s;
    - [client_charge_within_share] and [client_charge_within_reservation]
      now take once <= delta and mult_w(s) <= 1 (they took kappa <= delta
      and mult_w(s) <= u_s).
    Two proved negative controls: the per-leaf count refuses a run within
    every wallet's commitment
    ([nc_per_leaf_count_refuses_a_run_within_every_wallet_commitment]), and
    a repeated payer with a commitment counted once is charged above it
    ([nc_repeated_payer_charge_exceeds_a_once_commitment]). The reading of
    r28:643 and r28:651 under which a repeated component pays again, which
    the gate theorems of round 3 model, is an open question for the author
    of the papers. *)

From Stdlib Require Import ZArith Lia Bool Lists.List Arith.PeanoNat.
Import ListNotations.

Open Scope Z_scope.

Definition wallet := nat.
Definition table := wallet -> Z.

(** An envelope after the joint-wallet resolution: its paying wallets and its
    need. A wallet occurs in [payers] once for each time that it pays the
    lane (with multiplicity): an unfunded a (x) a lists a twice. Changed by
    the ca-canary merge of 2026-11-25 (DR-139, model-first for step 5, round
    3; Plan agent A, F3 (4)). It was: its paying wallets, with no duplicate,
    and its need. *)
Record envelope := { payers : list wallet; need : Z }.

Definition member (w : wallet) (ws : list wallet) : bool := existsb (Nat.eqb w) ws.

Lemma member_true_iff : forall w ws, member w ws = true <-> In w ws.
Proof.
  intros w ws. unfold member. rewrite existsb_exists. split.
  - intros [x [inside same]]. apply Nat.eqb_eq in same. subst x. exact inside.
  - intros inside. exists w. split; [exact inside | apply Nat.eqb_refl].
Qed.

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   5, round 3; Plan agent A, F3 (4)): add_on adds the amount once for each
   occurrence of the wallet in ws. The membership rule below added it once
   for a repeated component, which is the dedup defect of region.rs
   paying_owners; it is kept as add_on_dedup for the control N6. It was:
Definition add_on (committed : table) (ws : list wallet) (amount : Z) : table :=
  fun w => if member w ws then committed w + amount else committed w.
*)

(** The commitments after adding [amount] on each wallet of [ws], once for
    each occurrence of the wallet in [ws]. *)
Definition add_on (committed : table) (ws : list wallet) (amount : Z) : table :=
  fun w => committed w + Z.of_nat (count_occ Nat.eq_dec ws w) * amount.

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   5, round 3; Plan agent A, F3 (4)): covers tests the multiplicity times
   the need, once for each distinct paying wallet. It was:
Definition covers (balance committed : table) (e : envelope) : bool :=
  forallb (fun w => need e <=? balance w - committed w) (payers e).
*)

(** The gate test of [decide]: each distinct paying wallet covers its
    multiplicity times the need. *)
Definition covers (balance committed : table) (e : envelope) : bool :=
  forallb (fun w => Z.of_nat (count_occ Nat.eq_dec (payers e) w) * need e <=? balance w - committed w)
          (nodup Nat.eq_dec (payers e)).

(** [gate_block]: the verdicts in block order and the final commitments. *)
Fixpoint gate (balance committed : table) (es : list envelope) : list bool * table :=
  match es with
  | [] => ([], committed)
  | e :: rest =>
      if covers balance committed e
      then let (verdicts, final) := gate balance (add_on committed (payers e) (need e)) rest in
           (true :: verdicts, final)
      else let (verdicts, final) := gate balance committed rest in
           (false :: verdicts, final)
  end.

(** ** Per-purse independence *)

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   5, round 3; Plan agent A, F3 (4)): each paying wallet covers its
   multiplicity times the need. It was:
Theorem covers_iff_each_purse : forall balance committed e,
  covers balance committed e = true <->
  (forall w, In w (payers e) -> committed w + need e <= balance w).
Proof.
  intros balance committed e. unfold covers. rewrite forallb_forall. split.
  - intros each w inside. specialize (each w inside). apply Z.leb_le in each. lia.
  - intros each w inside. specialize (each w inside). apply Z.leb_le. lia.
Qed.
*)

Theorem covers_iff_each_purse : forall balance committed e,
  covers balance committed e = true <->
  (forall w, In w (payers e) ->
     committed w + Z.of_nat (count_occ Nat.eq_dec (payers e) w) * need e <= balance w).
Proof.
  intros balance committed e. unfold covers. rewrite forallb_forall. split.
  - intros each w inside.
    specialize (each w (proj2 (nodup_In Nat.eq_dec (payers e) w) inside)).
    apply Z.leb_le in each. lia.
  - intros each w inside.
    specialize (each w (proj1 (nodup_In Nat.eq_dec (payers e) w) inside)).
    apply Z.leb_le. lia.
Qed.

(** ** No overdraft *)

Definition within (balance committed : table) : Prop :=
  forall w, 0 <= committed w <= balance w.

Lemma add_on_within : forall balance committed e,
  within balance committed -> 0 <= need e ->
  covers balance committed e = true ->
  within balance (add_on committed (payers e) (need e)).
(* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   5, round 3; Plan agent A, F3 (4)): the statement is the same; the proof
   follows add_on, which now counts the multiplicity. It was:
Proof.
  intros balance committed e inside nonneg covered w.
  pose proof (proj1 (covers_iff_each_purse balance committed e) covered) as each.
  unfold add_on. destruct (member w (payers e)) eqn:is_payer.
  - apply member_true_iff in is_payer. specialize (each w is_payer).
    specialize (inside w). lia.
  - exact (inside w).
Qed.
*)
Proof.
  intros balance committed e inside nonneg covered w.
  pose proof (proj1 (covers_iff_each_purse balance committed e) covered) as each.
  specialize (inside w). unfold add_on.
  destruct (in_dec Nat.eq_dec w (payers e)) as [is_payer|not_payer].
  - specialize (each w is_payer).
    assert (0 <= Z.of_nat (count_occ Nat.eq_dec (payers e) w) * need e) as nonneg_share
      by (apply Z.mul_nonneg_nonneg; lia).
    lia.
  - rewrite (proj1 (count_occ_not_In Nat.eq_dec (payers e) w) not_payer). simpl. lia.
Qed.

Theorem gate_no_overdraft : forall es balance committed,
  within balance committed ->
  (forall e, In e es -> 0 <= need e) ->
  within balance (snd (gate balance committed es)).
Proof.
  induction es as [|e rest IH]; intros balance committed inside nonneg; simpl.
  - exact inside.
  - destruct (covers balance committed e) eqn:covered.
    + destruct (gate balance (add_on committed (payers e) (need e)) rest) as [verdicts final]
        eqn:later.
      simpl.
      replace final with (snd (gate balance (add_on committed (payers e) (need e)) rest))
        by (rewrite later; reflexivity).
      apply IH.
      * apply add_on_within; [exact inside | apply nonneg; left; reflexivity | exact covered].
      * intros e' inside'. apply nonneg. right. exact inside'.
    + destruct (gate balance committed rest) as [verdicts final] eqn:later.
      simpl.
      replace final with (snd (gate balance committed rest))
        by (rewrite later; reflexivity).
      apply IH; [exact inside |].
      intros e' inside'. apply nonneg. right. exact inside'.
Qed.

(** ** Compound and joint wallets *)

Inductive signature :=
  | Single (w : wallet)
  | Compound (a b joint : wallet).

(** [paying_owners] after [resolve_joint_wallets], which reads the joint
    wallet in the pre-state. *)
Definition paying (balance : table) (s : signature) : list wallet :=
  match s with
  | Single w => [w]
  | Compound a b joint => if 0 <? balance joint then [joint] else [a; b]
  end.

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   5, round 3; Plan agent A, F3 (4)): the statement held with a single
   amount on a when a = b, which is the dedup defect. The restated theorem
   charges each distinct component its multiplicity: the amount on each of
   a and b when a <> b, and twice the amount on a when a = b. It was:
Theorem compound_unfunded_charges_each_component : forall balance committed a b joint amount,
  balance joint <= 0 ->
  let after := add_on committed (paying balance (Compound a b joint)) amount in
  after a = committed a + amount /\ after b = committed b + amount.
Proof.
  intros balance committed a b joint amount unfunded after. subst after.
  unfold paying. destruct (Z.ltb_spec 0 (balance joint)) as [funded|_]; [lia|].
  unfold add_on, member. simpl. rewrite Nat.eqb_refl. simpl.
  split; [reflexivity|].
  destruct (Nat.eqb b a); simpl; [reflexivity|].
  rewrite Nat.eqb_refl. reflexivity.
Qed.
*)

Theorem compound_unfunded_charges_each_component : forall balance committed a b joint amount,
  balance joint <= 0 ->
  let after := add_on committed (paying balance (Compound a b joint)) amount in
  (a <> b -> after a = committed a + amount /\ after b = committed b + amount) /\
  (a = b -> after a = committed a + 2 * amount).
Proof.
  intros balance committed a b joint amount unfunded after. subst after.
  unfold paying. destruct (Z.ltb_spec 0 (balance joint)) as [funded|_]; [lia|].
  unfold add_on. cbn [count_occ]. split.
  - intros different.
    destruct (Nat.eq_dec a a) as [_|absurd]; [|contradiction].
    destruct (Nat.eq_dec b a) as [same|_]; [symmetry in same; contradiction|].
    destruct (Nat.eq_dec a b) as [same|_]; [contradiction|].
    destruct (Nat.eq_dec b b) as [_|absurd]; [|contradiction].
    lia.
  - intros same. subst b.
    destruct (Nat.eq_dec a a) as [_|absurd]; [|contradiction].
    lia.
Qed.

Theorem compound_funded_charges_the_joint_wallet_once : forall balance committed a b joint amount,
  0 < balance joint -> a <> joint -> b <> joint ->
  let after := add_on committed (paying balance (Compound a b joint)) amount in
  after joint = committed joint + amount /\ after a = committed a /\ after b = committed b.
(* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
   5, round 3; Plan agent A, F3 (4)): the statement is the same; the proof
   follows add_on, which now counts the multiplicity. It was:
Proof.
  intros balance committed a b joint amount funded a_other b_other after. subst after.
  unfold paying. destruct (Z.ltb_spec 0 (balance joint)) as [_|unfunded]; [|lia].
  unfold add_on, member. simpl.
  rewrite Nat.eqb_refl.
  apply Nat.eqb_neq in a_other. apply Nat.eqb_neq in b_other.
  rewrite a_other, b_other. simpl.
  repeat split; reflexivity.
Qed.
*)
Proof.
  intros balance committed a b joint amount funded a_other b_other after. subst after.
  unfold paying. destruct (Z.ltb_spec 0 (balance joint)) as [_|unfunded]; [|lia].
  unfold add_on. cbn [count_occ].
  destruct (Nat.eq_dec joint joint) as [_|absurd]; [|contradiction].
  destruct (Nat.eq_dec joint a) as [same|_]; [symmetry in same; contradiction|].
  destruct (Nat.eq_dec joint b) as [same|_]; [symmetry in same; contradiction|].
  repeat split; lia.
Qed.

(** ** Replay agreement *)

Lemma forallb_pointwise : forall (A : Type) (f g : A -> bool) (l : list A),
  (forall x, f x = g x) -> forallb f l = forallb g l.
Proof.
  intros A f g l same. induction l as [|x rest IH]; simpl; [reflexivity|].
  rewrite same, IH. reflexivity.
Qed.


(** The gate reads the pre-state balance and the commitments of the block,
    and nothing that a run changes. So two gates over the same pre-state and
    the same envelopes decide alike: replay, which gates the whole block
    before any run, agrees with play. *)
Theorem gate_reads_only_the_pre_state : forall es balance balance' committed,
  (forall w, balance w = balance' w) ->
  gate balance committed es = gate balance' committed es.
Proof.
  induction es as [|e rest IH]; intros balance balance' committed same; simpl; [reflexivity|].
  assert (covers balance committed e = covers balance' committed e) as same_test.
  { unfold covers. apply forallb_pointwise. intros w. rewrite (same w). reflexivity. }
  rewrite same_test.
  destruct (covers balance' committed e).
  - rewrite (IH balance balance' (add_on committed (payers e) (need e)) same). reflexivity.
  - rewrite (IH balance balance' committed same). reflexivity.
Qed.

(** ** The client charge stays within the share

    Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
    5, round 3; Plan agent A, F3 (1) and F3 (4)). One wallet w and the lanes
    s of one envelope. [mult s] is mult_w(s), the multiplicity of w in
    lane_payers(s), or 0. [units s] is u_s, the number of Ground, Name and
    Quote leaves of s, which the meter counts. [layer s] is the per-layer
    estimate of s, and [usage s] is the usage of s in the run. *)
Record lane := { mult : Z; units : Z; layer : Z; usage : Z }.

(** The client usage of w: the sum of mult_w(s) times usage_s. A run
    charges w this usage times the price. *)
Fixpoint client_usage (lanes : list lane) : Z :=
  match lanes with
  | [] => 0
  | s :: rest => mult s * usage s + client_usage rest
  end.

(** The sum of mult_w(s) times the layer estimate of s. *)
Fixpoint layer_share (lanes : list lane) : Z :=
  match lanes with
  | [] => 0
  | s :: rest => mult s * layer s + layer_share rest
  end.

(** The share of w that the gate commits for a complete estimate:
    min (layer_share, delta), where delta is the reservation. For an
    incomplete estimate the share is delta. The commitment is the share
    times the price. *)
Definition committed_share (lanes : list lane) (delta : Z) : Z :=
  Z.min (layer_share lanes) delta.

(** kappa: the client work that the meter records, the sum of u_s times
    usage_s. Changed by the ca-canary merge of 2026-11-30 (R-17,
    arbitration verdict): the run bound counts each region once ([once]),
    so kappa can exceed delta for a lane with several leaves. *)
Fixpoint kappa (lanes : list lane) : Z :=
  match lanes with
  | [] => 0
  | s :: rest => units s * usage s + kappa rest
  end.

(** once: the client work that the run bound counts, each region once,
    the sum of usage_s (F:329, F:334, F:343; r28:643, :651). The
    reservation bound of a charged run is once <= delta. *)
Fixpoint once (lanes : list lane) : Z :=
  match lanes with
  | [] => 0
  | s :: rest => usage s + once rest
  end.

Lemma client_usage_nonneg : forall lanes,
  (forall s, In s lanes -> 0 <= usage s /\ 0 <= mult s) ->
  0 <= client_usage lanes.
Proof.
  induction lanes as [|s rest IH]; intros bounds; simpl; [lia|].
  destruct (bounds s (or_introl eq_refl)) as [usage_nonneg mult_nonneg].
  assert (0 <= mult s * usage s) by (apply Z.mul_nonneg_nonneg; lia).
  assert (0 <= client_usage rest).
  { apply IH. intros s' inside. apply bounds. right. exact inside. }
  lia.
Qed.

(** The per-lane check: usage_s <= layer_s on every lane. *)
Lemma client_usage_within_layer_share : forall lanes,
  (forall s, In s lanes -> 0 <= usage s <= layer s /\ 0 <= mult s) ->
  client_usage lanes <= layer_share lanes.
Proof.
  induction lanes as [|s rest IH]; intros bounds; simpl; [lia|].
  destruct (bounds s (or_introl eq_refl)) as [[usage_nonneg within_layer] mult_nonneg].
  assert (mult s * usage s <= mult s * layer s)
    by (apply Z.mul_le_mono_nonneg_l; lia).
  assert (client_usage rest <= layer_share rest).
  { apply IH. intros s' inside. apply bounds. right. exact inside. }
  lia.
Qed.

(** The lemma of the proof of F3 (1): mult_w(s) <= u_s gives
    usage_w <= kappa. *)
Lemma client_usage_within_kappa : forall lanes,
  (forall s, In s lanes -> 0 <= usage s /\ 0 <= mult s <= units s) ->
  client_usage lanes <= kappa lanes.
Proof.
  induction lanes as [|s rest IH]; intros bounds; simpl; [lia|].
  destruct (bounds s (or_introl eq_refl)) as [usage_nonneg [mult_nonneg mult_within_units]].
  assert (mult s * usage s <= units s * usage s)
    by (apply Z.mul_le_mono_nonneg_r; lia).
  assert (client_usage rest <= kappa rest).
  { apply IH. intros s' inside. apply bounds. right. exact inside. }
  lia.
Qed.

(** The gate removes repeated signers of an envelope (gate.rs:217-218), and
    settlement charges each payer of a region once (region.rs:108), so
    mult_w(s) <= 1 and usage_w <= once. *)
Lemma client_usage_within_once : forall lanes,
  (forall s, In s lanes -> 0 <= usage s /\ 0 <= mult s <= 1) ->
  client_usage lanes <= once lanes.
Proof.
  induction lanes as [|s rest IH]; intros bounds; simpl; [lia|].
  destruct (bounds s (or_introl eq_refl)) as [usage_nonneg [mult_nonneg mult_within_one]].
  assert (mult s * usage s <= 1 * usage s)
    by (apply Z.mul_le_mono_nonneg_r; lia).
  assert (client_usage rest <= once rest).
  { apply IH. intros s' inside. apply bounds. right. exact inside. }
  lia.
Qed.

(** A charged run (Completed or Conflicted) with a complete estimate: the
    per-lane check holds and once <= delta. The client usage of w is then
    at most the share that the gate committed on w. Changed by R-17: the
    premise kappa <= delta counted a lane once per leaf. *)
Theorem client_charge_within_share : forall lanes delta,
  (forall s, In s lanes -> 0 <= usage s <= layer s /\ 0 <= mult s <= 1) ->
  once lanes <= delta ->
  client_usage lanes <= committed_share lanes delta.
Proof.
  intros lanes delta bounds reserved. unfold committed_share.
  apply Z.min_glb.
  - apply client_usage_within_layer_share.
    intros s inside. specialize (bounds s inside). lia.
  - assert (client_usage lanes <= once lanes).
    { apply client_usage_within_once. intros s inside. specialize (bounds s inside). lia. }
    lia.
Qed.

(** A charged run with an incomplete estimate: the share of w is the
    reservation delta, and the client usage of w is at most delta. Changed
    by R-17 as above. *)
Theorem client_charge_within_reservation : forall lanes delta,
  (forall s, In s lanes -> 0 <= usage s /\ 0 <= mult s <= 1) ->
  once lanes <= delta ->
  client_usage lanes <= delta.
Proof.
  intros lanes delta bounds reserved.
  pose proof (client_usage_within_once lanes bounds). lia.
Qed.

(** ** Negative controls *)

Definition wallet_b : wallet := 1%nat.
Definition two_on_b : table := fun w => if Nat.eqb w wallet_b then 2 else 0.
Definition none_committed : table := fun _ => 0.
Definition two_from_b : envelope := {| payers := [wallet_b]; need := 2 |}.
Definition one_from_b : envelope := {| payers := [wallet_b]; need := 1 |}.

(** The gate that forgets the commitments of the block: each envelope sees
    the full pre-state balance. *)
Fixpoint gate_forgetful (balance committed : table) (es : list envelope) : list bool * table :=
  match es with
  | [] => ([], committed)
  | e :: rest =>
      if covers balance none_committed e
      then let (verdicts, final) :=
             gate_forgetful balance (add_on committed (payers e) (need e)) rest in
           (true :: verdicts, final)
      else let (verdicts, final) := gate_forgetful balance committed rest in
           (false :: verdicts, final)
  end.

(** N1: forgotten commitments overdraw. Two envelopes each need 2 from a
    wallet of 2. Each passes alone, both are admitted, and the commitments
    sum to 4. The first-come gate admits the first and refuses the second. *)
Theorem nc_forgotten_commitments_overdraw :
  fst (gate_forgetful two_on_b none_committed [two_from_b; two_from_b]) = [true; true] /\
  snd (gate_forgetful two_on_b none_committed [two_from_b; two_from_b]) wallet_b = 4 /\
  two_on_b wallet_b < 4 /\
  fst (gate two_on_b none_committed [two_from_b; two_from_b]) = [true; false].
Proof. vm_compute. repeat split; reflexivity. Qed.

(** The gate that pools the free amounts of the paying wallets. *)
Definition covers_pooled (balance committed : table) (e : envelope) : bool :=
  need e * Z.of_nat (length (payers e)) <=?
  fold_right Z.add 0 (map (fun w => balance w - committed w) (payers e)).

Definition wallet_a : wallet := 0%nat.
Definition rich_b_poor_a : table := fun w => if Nat.eqb w wallet_b then 4 else 0.
Definition compound_need_two : envelope := {| payers := [wallet_a; wallet_b]; need := 2 |}.

(** N2: pooled purses admit a compound whose component a holds nothing. The
    per-purse test refuses it. *)
Theorem nc_pooled_purses_admit_an_unfunded_component :
  covers_pooled rich_b_poor_a none_committed compound_need_two = true /\
  covers rich_b_poor_a none_committed compound_need_two = false.
Proof. vm_compute. split; reflexivity. Qed.

(** N3: a split compound charges each component half the need, not the
    full need. *)
Theorem nc_split_compound_charges_half :
  let after := add_on none_committed [wallet_a; wallet_b] (need compound_need_two / 2) in
  after wallet_a = 1 /\ after wallet_a < need compound_need_two.
Proof. vm_compute. split; reflexivity. Qed.

(** N4: a joint wallet that pays once without REV leaves component b
    uncharged. *)
Definition paying_once (balance : table) (s : signature) : list wallet :=
  match s with
  | Single w => [w]
  | Compound a _ joint => if 0 <? balance joint then [joint] else [a]
  end.

Theorem nc_unfunded_joint_wallet_leaves_a_component_uncharged :
  let joint := 2%nat in
  let after := add_on none_committed (paying_once none_committed (Compound wallet_a wallet_b joint)) 2 in
  after wallet_b = 0 /\
  add_on none_committed (paying none_committed (Compound wallet_a wallet_b joint)) 2 wallet_b = 2.
Proof. vm_compute. split; reflexivity. Qed.

(** N5: a gate that reads the live balance disagrees with replay. Wallet b
    holds 2. The first envelope commits 1, runs and debits 1, so the live
    balance is 1 while the commitment of 1 still counts. The live gate
    refuses the second envelope, which the replay from the pre-state
    admits. *)
Definition live_after_first_run : table := fun w => if Nat.eqb w wallet_b then 1 else 0.

Theorem nc_live_balance_disagrees_with_replay :
  fst (gate two_on_b none_committed [one_from_b; one_from_b]) = [true; true] /\
  covers live_after_first_run (add_on none_committed [wallet_b] 1) one_from_b = false.
Proof. vm_compute. split; reflexivity. Qed.

(** Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
    5, round 3; Plan agent A, F3 (4)). The membership rule of add_on before
    round 3, kept for the control N6: a wallet that occurs in [ws] gets the
    amount once, however many times it occurs (region.rs paying_owners
    dedups the components). *)
Definition add_on_dedup (committed : table) (ws : list wallet) (amount : Z) : table :=
  fun w => if member w ws then committed w + amount else committed w.

(** The unfunded lane a (x) a, seen from wallet a: a pays it twice, the
    meter counts two leaves, the layer estimate is 1 and the run uses 1. *)
Definition lane_a_tensor_a : lane := {| mult := 2; units := 2; layer := 1; usage := 1 |}.

(** The dedup gate counts a paying wallet once on a lane. *)
Definition dedup_lane (s : lane) : lane :=
  {| mult := Z.min 1 (mult s); units := units s; layer := layer s; usage := usage s |}.

(** N6: dedup payers. With the reservation 2 (kappa is 2), the dedup gate
    commits 1 on a, and the run charges a twice the usage, 2: the charge
    exceeds the commitment. The multiplicity rule commits 2, and add_on
    commits the need 1 twice on a, where add_on_dedup commits it once.
    Note of the ca-canary merge of 2026-11-30 (R-17): the code counts a once
    in the gate and in the charge (mult_w(s) <= 1), so it charges 1; N6
    shows that the gate and the charge must count a payer alike. *)
Theorem nc_dedup_payers_charge_exceeds_the_commitment :
  kappa [lane_a_tensor_a] = 2 /\
  committed_share (map dedup_lane [lane_a_tensor_a]) 2 = 1 /\
  client_usage [lane_a_tensor_a] = 2 /\
  committed_share (map dedup_lane [lane_a_tensor_a]) 2 < client_usage [lane_a_tensor_a] /\
  committed_share [lane_a_tensor_a] 2 = 2 /\
  add_on_dedup none_committed [wallet_a; wallet_a] 1 wallet_a = 1 /\
  add_on none_committed [wallet_a; wallet_a] 1 wallet_a = 2.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict).
    N7: the per-leaf count refuses a run within every wallet's commitment.
    A wallet's lane with two leaves uses 2,685 at delta 2,685. The region
    count is 2,685 and the charge is within the share, but the per-leaf
    count kappa is 5,370, above delta. *)
Definition two_leaf_lane : lane := {| mult := 1; units := 2; layer := 2685; usage := 2685 |}.

Theorem nc_per_leaf_count_refuses_a_run_within_every_wallet_commitment :
  once [two_leaf_lane] = 2685 /\
  client_usage [two_leaf_lane] = 2685 /\
  committed_share [two_leaf_lane] 2685 = 2685 /\
  kappa [two_leaf_lane] = 5370 /\
  2685 < kappa [two_leaf_lane].
Proof. vm_compute. repeat split; reflexivity. Qed.

(** N8: the bound once <= delta needs mult_w(s) <= 1. For the lane a (x) a
    of N6 (mult 2) with a commitment counted once, once is 1 at delta 1,
    and the charge 2 exceeds the commitment 1. *)
Theorem nc_repeated_payer_charge_exceeds_a_once_commitment :
  once [lane_a_tensor_a] = 1 /\
  committed_share (map dedup_lane [lane_a_tensor_a]) 1 = 1 /\
  client_usage [lane_a_tensor_a] = 2 /\
  committed_share (map dedup_lane [lane_a_tensor_a]) 1 < client_usage [lane_a_tensor_a].
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** Step 7: the funding-intent guards

    Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step
    7; note 30673, Q6 and Q12). The signed funding intent of an
    envelope lists its sources (models/src/rust/phlo_source.rs,
    PhloSourcePolicyV1): each source has a custody wallet, a hold cap and a
    debit cap. B1 (exact) admits the envelope only when the custodies are
    exactly its paying wallets, compared as sets of wallets, and the share
    of the custody of each source is at most the hold cap and at most the
    debit cap of that source. [plain] is the verdict of the guards that read
    only the envelope's own signed data: fee_permitted false and no resources
    (B1), no grant use (B2), the conversion NoConversion (B3), and a term that
    parses (Q12). The results hold for every value of [plain]. Every refusal
    charges zero, and B1 reuses Refusal::InvalidTerms. *)
Record source := { custody : wallet; hold_cap : Z; debit_cap : Z }.

Definition custodies (sources : list source) : list wallet := map custody sources.

(** The share of wallet [w] in envelope [e]: its multiplicity times the
    need. *)
Definition share (e : envelope) (w : wallet) : Z :=
  Z.of_nat (count_occ Nat.eq_dec (payers e) w) * need e.

(** The gate commits the share of each wallet. *)
Lemma add_on_adds_the_share : forall committed e w,
  add_on committed (payers e) (need e) w = committed w + share e w.
Proof. intros committed e w. reflexivity. Qed.

(** B1, the source set: each custody is a paying wallet, and each paying
    wallet is a custody. *)
Definition sources_match (e : envelope) (sources : list source) : bool :=
  forallb (fun w => member w (payers e)) (custodies sources)
  && forallb (fun w => member w (custodies sources)) (payers e).

Lemma sources_match_iff : forall e sources,
  sources_match e sources = true <->
  (forall w, In w (custodies sources) <-> In w (payers e)).
Proof.
  intros e sources. unfold sources_match. rewrite andb_true_iff, !forallb_forall. split.
  - intros [into from] w. split.
    + intros inside. apply (proj1 (member_true_iff w (payers e))). exact (into w inside).
    + intros inside. apply (proj1 (member_true_iff w (custodies sources))).
      exact (from w inside).
  - intros same. split.
    + intros w inside. apply (proj2 (member_true_iff w (payers e))).
      exact (proj1 (same w) inside).
    + intros w inside. apply (proj2 (member_true_iff w (custodies sources))).
      exact (proj2 (same w) inside).
Qed.

(** B1, the caps: the share of the custody of each source is at most both
    of its caps. *)
Definition caps_cover (e : envelope) (sources : list source) : bool :=
  forallb (fun s => (share e (custody s) <=? hold_cap s) && (share e (custody s) <=? debit_cap s))
          sources.

Lemma caps_cover_iff : forall e sources,
  caps_cover e sources = true <->
  (forall s, In s sources ->
     share e (custody s) <= hold_cap s /\ share e (custody s) <= debit_cap s).
Proof.
  intros e sources. unfold caps_cover. rewrite forallb_forall. split.
  - intros each s inside. specialize (each s inside).
    apply andb_true_iff in each. destruct each as [held debited].
    apply Z.leb_le in held. apply Z.leb_le in debited. split; [exact held | exact debited].
  - intros each s inside. specialize (each s inside). destruct each as [held debited].
    apply andb_true_iff. split; apply Z.leb_le; [exact held | exact debited].
Qed.

Definition intent_holds (e : envelope) (sources : list source) : bool :=
  sources_match e sources && caps_cover e sources.

(** A signed envelope: the envelope after the joint-wallet resolution, its
    signed sources, and the verdict of its other guards. *)
Record signed_envelope := { body : envelope; signed_sources : list source; plain : bool }.

(** The test of [decide] with the guards of step 7. *)
Definition admits (balance committed : table) (x : signed_envelope) : bool :=
  plain x && intent_holds (body x) (signed_sources x) && covers balance committed (body x).

(** [gate_block] with the guards of step 7: the verdicts in block order and
    the final commitments. A refused envelope commits nothing. *)
Fixpoint gate_signed (balance committed : table) (xs : list signed_envelope)
  : list bool * table :=
  match xs with
  | [] => ([], committed)
  | x :: rest =>
      if admits balance committed x
      then let after := gate_signed balance (add_on committed (payers (body x)) (need (body x))) rest in
           (true :: fst after, snd after)
      else let after := gate_signed balance committed rest in
           (false :: fst after, snd after)
  end.

Lemma admits_true : forall balance committed x,
  admits balance committed x = true ->
  plain x = true /\ sources_match (body x) (signed_sources x) = true /\
  caps_cover (body x) (signed_sources x) = true /\ covers balance committed (body x) = true.
Proof.
  intros balance committed x admitted. unfold admits, intent_holds in admitted.
  apply andb_true_iff in admitted. destruct admitted as [guards covered].
  apply andb_true_iff in guards. destruct guards as [is_plain intent].
  apply andb_true_iff in intent. destruct intent as [matched capped].
  repeat split; assumption.
Qed.

(** The gate of a block is the gate of its prefix, then the gate of the
    rest from the commitments that the prefix leaves. *)
Lemma gate_signed_app : forall balance prefix suffix committed,
  gate_signed balance committed (prefix ++ suffix) =
  (fst (gate_signed balance committed prefix)
     ++ fst (gate_signed balance (snd (gate_signed balance committed prefix)) suffix),
   snd (gate_signed balance (snd (gate_signed balance committed prefix)) suffix)).
Proof.
  intros balance prefix. induction prefix as [|x rest IH]; intros suffix committed; simpl.
  - destruct (gate_signed balance committed suffix) as [verdicts final]. reflexivity.
  - destruct (admits balance committed x); simpl; rewrite IH; reflexivity.
Qed.

(** SourcesArePayers: the custodies of an admitted envelope are its paying
    wallets. *)
Theorem sources_are_payers : forall balance xs committed,
  Forall2 (fun admitted x => admitted = true ->
             forall w, In w (custodies (signed_sources x)) <-> In w (payers (body x)))
          (fst (gate_signed balance committed xs)) xs.
Proof.
  intros balance xs. induction xs as [|x rest IH]; intros committed; simpl; [constructor|].
  destruct (admits balance committed x) eqn:admitted; simpl; constructor.
  - intros _. destruct (admits_true balance committed x admitted) as [_ [matched _]].
    exact (proj1 (sources_match_iff (body x) (signed_sources x)) matched).
  - apply IH.
  - intros refused. discriminate refused.
  - apply IH.
Qed.

(** NeedWithinSignedCaps: the share of the custody of each source of an
    admitted envelope is at most both caps of that source. *)
Theorem need_within_signed_caps : forall balance xs committed,
  Forall2 (fun admitted x => admitted = true ->
             forall s, In s (signed_sources x) ->
               share (body x) (custody s) <= hold_cap s /\
               share (body x) (custody s) <= debit_cap s)
          (fst (gate_signed balance committed xs)) xs.
Proof.
  intros balance xs. induction xs as [|x rest IH]; intros committed; simpl; [constructor|].
  destruct (admits balance committed x) eqn:admitted; simpl; constructor.
  - intros _. destruct (admits_true balance committed x admitted) as [_ [_ [capped _]]].
    exact (proj1 (caps_cover_iff (body x) (signed_sources x)) capped).
  - apply IH.
  - intros refused. discriminate refused.
  - apply IH.
Qed.

(** RefusalChargesNothing: an envelope that the gate refuses at its turn,
    whatever the cause, commits nothing and changes no later verdict. The
    block decides as the block without it, with false at its place. *)
Theorem refusal_charges_nothing : forall balance committed prefix x rest,
  admits balance (snd (gate_signed balance committed prefix)) x = false ->
  let before := gate_signed balance committed prefix in
  let after := gate_signed balance (snd before) rest in
  gate_signed balance committed (prefix ++ x :: rest) = (fst before ++ false :: fst after, snd after) /\
  gate_signed balance committed (prefix ++ rest) = (fst before ++ fst after, snd after).
Proof.
  intros balance committed prefix x rest refused before after.
  subst before after. rewrite !gate_signed_app. simpl. rewrite refused. split; reflexivity.
Qed.

(** PerPurseIndependence with the guards: an envelope is admitted exactly
    when its guards pass and each of its paying wallets covers its share
    alone. *)
Theorem admits_iff_each_purse : forall balance committed x,
  admits balance committed x = true <->
  plain x = true /\ intent_holds (body x) (signed_sources x) = true /\
  (forall w, In w (payers (body x)) -> committed w + share (body x) w <= balance w).
Proof.
  intros balance committed x. unfold admits. rewrite !andb_true_iff.
  rewrite covers_iff_each_purse. unfold share. tauto.
Qed.

(** NoOverdraft with the guards. *)
Theorem signed_gate_no_overdraft : forall xs balance committed,
  within balance committed ->
  (forall x, In x xs -> 0 <= need (body x)) ->
  within balance (snd (gate_signed balance committed xs)).
Proof.
  induction xs as [|x rest IH]; intros balance committed inside nonneg; simpl; [exact inside|].
  destruct (admits balance committed x) eqn:admitted; simpl.
  - apply IH.
    + destruct (admits_true balance committed x admitted) as [_ [_ [_ covered]]].
      apply add_on_within; [exact inside | apply nonneg; left; reflexivity | exact covered].
    + intros x' inside'. apply nonneg. right. exact inside'.
  - apply IH; [exact inside |].
    intros x' inside'. apply nonneg. right. exact inside'.
Qed.

(** ReplayAgreement with the guards: the guards read only signed data, so
    two gates over the same pre-state decide alike. *)
Theorem signed_gate_reads_only_the_pre_state : forall xs balance balance' committed,
  (forall w, balance w = balance' w) ->
  gate_signed balance committed xs = gate_signed balance' committed xs.
Proof.
  induction xs as [|x rest IH]; intros balance balance' committed same; simpl; [reflexivity|].
  assert (admits balance committed x = admits balance' committed x) as same_test.
  { unfold admits, covers. f_equal. apply forallb_pointwise. intros w. rewrite (same w).
    reflexivity. }
  rewrite same_test.
  destruct (admits balance' committed x).
  - rewrite (IH balance balance' (add_on committed (payers (body x)) (need (body x))) same).
    reflexivity.
  - rewrite (IH balance balance' committed same). reflexivity.
Qed.

(** When every intent holds and every other guard passes, the guarded gate
    is the gate of rounds 1 to 3, so its results carry over. *)
Theorem signed_gate_with_holding_intents_is_the_gate : forall balance xs committed,
  (forall x, In x xs -> plain x = true /\ intent_holds (body x) (signed_sources x) = true) ->
  gate_signed balance committed xs = gate balance committed (map body xs).
Proof.
  intros balance xs. induction xs as [|x rest IH]; intros committed holding; simpl;
    [reflexivity|].
  assert (forall x', In x' rest -> plain x' = true /\ intent_holds (body x') (signed_sources x') = true)
    as holding_rest by (intros x' inside'; apply holding; right; exact inside').
  destruct (holding x (or_introl eq_refl)) as [is_plain holds].
  unfold admits. rewrite is_plain, holds. simpl.
  destruct (covers balance committed (body x)).
  - rewrite (IH (add_on committed (payers (body x)) (need (body x))) holding_rest).
    destruct (gate balance (add_on committed (payers (body x)) (need (body x))) (map body rest))
      as [verdicts final].
    reflexivity.
  - rewrite (IH committed holding_rest).
    destruct (gate balance committed (map body rest)) as [verdicts final].
    reflexivity.
Qed.

(** *** Negative controls of step 7 *)

Definition joint_ab : wallet := 2%nat.
Definition both_hold_two : table :=
  fun w => if Nat.eqb w wallet_a then 2 else if Nat.eqb w wallet_b then 2 else 0.

(** The gate without the source check. *)
Definition admits_without_sources (balance committed : table) (x : signed_envelope) : bool :=
  plain x && caps_cover (body x) (signed_sources x) && covers balance committed (body x).

(** An unfunded a (x) b, paid by a and by b, that signs the joint wallet as
    its only source. *)
Definition signs_the_joint_wallet : signed_envelope :=
  {| body := compound_need_two;
     signed_sources := [{| custody := joint_ab; hold_cap := 2; debit_cap := 2 |}];
     plain := true |}.

(** N7: without the source check, the gate admits an envelope whose only
    source is a wallet that does not pay; the source check refuses it. *)
Theorem nc_ignore_sources_admits_a_foreign_source :
  admits_without_sources both_hold_two none_committed signs_the_joint_wallet = true /\
  member joint_ab (payers (body signs_the_joint_wallet)) = false /\
  admits both_hold_two none_committed signs_the_joint_wallet = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** The gate without the cap check. *)
Definition admits_without_caps (balance committed : table) (x : signed_envelope) : bool :=
  plain x && sources_match (body x) (signed_sources x) && covers balance committed (body x).

(** The unfunded a (x) a with need 1: a pays it twice, so its share on a is
    2. One signs a hold cap of 1, the other a debit cap of 1. *)
Definition a_twice_hold_cap_one : signed_envelope :=
  {| body := {| payers := [wallet_a; wallet_a]; need := 1 |};
     signed_sources := [{| custody := wallet_a; hold_cap := 1; debit_cap := 2 |}];
     plain := true |}.
Definition a_twice_debit_cap_one : signed_envelope :=
  {| body := {| payers := [wallet_a; wallet_a]; need := 1 |};
     signed_sources := [{| custody := wallet_a; hold_cap := 2; debit_cap := 1 |}];
     plain := true |}.

(** N8: without the cap check, the gate admits both envelopes and commits 2
    on a, above the signed cap of 1; the cap check refuses both. *)
Theorem nc_ignore_caps_commits_above_a_cap :
  admits_without_caps both_hold_two none_committed a_twice_hold_cap_one = true /\
  admits_without_caps both_hold_two none_committed a_twice_debit_cap_one = true /\
  add_on none_committed (payers (body a_twice_hold_cap_one)) 1 wallet_a = 2 /\
  admits both_hold_two none_committed a_twice_hold_cap_one = false /\
  admits both_hold_two none_committed a_twice_debit_cap_one = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A gate that charges a refused envelope: it commits the share of the
    refused envelope on its paying wallets. *)
Fixpoint gate_charging_refusals (balance committed : table) (xs : list signed_envelope)
  : list bool * table :=
  match xs with
  | [] => ([], committed)
  | x :: rest =>
      let charged := add_on committed (payers (body x)) (need (body x)) in
      if admits balance committed x
      then let after := gate_charging_refusals balance charged rest in
           (true :: fst after, snd after)
      else let after := gate_charging_refusals balance charged rest in
           (false :: fst after, snd after)
  end.

(** Two envelopes that each need 2 from wallet b, which holds 2. The first
    signs no source, and the second signs b. *)
Definition two_from_b_unsigned : signed_envelope :=
  {| body := two_from_b; signed_sources := []; plain := true |}.
Definition two_from_b_signed : signed_envelope :=
  {| body := two_from_b;
     signed_sources := [{| custody := wallet_b; hold_cap := 2; debit_cap := 2 |}];
     plain := true |}.

(** N9: the gate refuses the first envelope and admits the second. A gate
    that charges the refused first envelope leaves b nothing, so it also
    refuses the second: the refusal changed the state. *)
Theorem nc_charge_on_refusal_refuses_a_later_envelope :
  fst (gate_signed two_on_b none_committed [two_from_b_unsigned; two_from_b_signed])
    = [false; true] /\
  fst (gate_charging_refusals two_on_b none_committed [two_from_b_unsigned; two_from_b_signed])
    = [false; false].
Proof. vm_compute. split; reflexivity. Qed.
