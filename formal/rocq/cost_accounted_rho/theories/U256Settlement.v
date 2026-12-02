(** * U256Settlement: dev's uint256 token range for the cost settlement

    DR-138 item 22. The user ruled on 2026-11-23: "widen the settlement to
    align with `dev`! This is not a cost-accounting decision, we must align
    with `dev`!" dev's rule (docs/designs/u256-token-amounts.md): every token
    amount lies in [0, 2^256 - 1], and a deploy is rejected if its price or
    maximum charge exceeds 2^256 - 1.

    Model first: this part states the counterexamples against the settlement
    before the widening, each with a Rust test that fails before the fix
    (casper/tests/util/rholang/uint256_settlement_test.rs).
    - CE-1: the supply read ([read_purse] of
      casper/src/rust/util/rholang/costacc/supply_reader.rs) refuses a
      SystemVault balance of 2^63, which dev holds. The snapshot form uses
      [checked_native_capture] of NativeFundingSnapshot.v. Added by the
      ca-canary merge of 2026-11-29 (DR-139): the combined deletion of
      DR-139 item 29 removes supply_reader.rs and the Rust test of CE-1
      (the_supply_read_accepts_a_vault_balance_of_2_pow_63), because the
      REV stacks retire the vault settlement. After that deletion, CE-1 and
      [ce1_widened_read_accepts_the_dev_balance] describe code that no
      longer exists. The protocol-6 wallets keep dev's token range: their
      amounts have the shared U256 type ([RevAmount] of
      rholang/src/rust/interpreter/accounting/rev_stack/mod.rs).
      Restore the Rust test of CE-1:
      git show 14b867d52:casper/tests/util/rholang/uint256_settlement_test.rs | sed -n '47,75p'.
    - CE-2: the admission of the signed phlo controls ([admit_phlo_controls]
      of SignedPhloControls.v, which the code instantiates with
      machine_max = i64::MAX) refuses every limit and price whose charge
      ceiling exceeds the machine maximum, and dev's amount check accepts many
      of them. Two instances: limit 1 with price machine_max, and the dry run
      of the Rust test.
    - CE-3: the genesis read of the minimum phlo price refuses the minimum
      2^65, which dev's own test configuration uses.

    Part B states the widened settlement: the reads at the token maximum, the
    offered decode bound (R1 of the item 22 decisions) and its exact gap to
    dev's amount check, the checked operations of the shared U256 type without
    narrowing, the settlement and fee credits, the owner share, the unit
    amount division and the one named subtraction that stops at zero. The
    Rust type U256 (shared/src/rust/u256.rs) implements [checked_add_token],
    [checked_sub_token], [mul_u64_token], [sum_at_least_from] and
    [monus_token].

    The last part states one step of the searches of the funding families:
    when the step computes the hold total of a node (design section 7,
    behavior change 3). The user selected the alternative of that change on
    2026-11-24, because the behavior is not in dev. The step that computes the
    checked hold total before the padded check fails on a full-width conflict,
    where exact arithmetic rejects the node. The step that computes it after
    the check equals the exact decision. *)

From Stdlib Require Import ZArith Lia Bool.Bool Lists.List.
From CostAccountedRho Require Import SignedPhloControls NativeFundingSnapshot BoundedLedger.
Import ListNotations.

Open Scope Z_scope.

(** dev's token range (shared/src/rust/token_amount.rs, 32-byte wire form). *)
Definition token_max : Z := 2 ^ 256 - 1.

Definition token_amount_valid (amount : Z) : bool :=
  (0 <=? amount) && (amount <=? token_max).

(** The supply read with its settlement bound as a parameter. [read_purse]
    refuses a negative balance ("SystemVault balance is negative") and a
    balance above the bound ("SystemVault balance exceeds the cost settlement
    range"). *)
Definition supply_read (bound balance : Z) : option Z :=
  if balance <? 0 then None
  else if bound <? balance then None
  else Some balance.

(** The bound before the widening: [read_purse] converts the balance with
    [i64::try_from]. *)
Definition current_settlement_bound : Z := 2 ^ 63 - 1.

(** Control: the current read accepts the largest [i64]. *)
Theorem current_read_accepts_i64_max :
  supply_read current_settlement_bound (2 ^ 63 - 1) = Some (2 ^ 63 - 1).
Proof. vm_compute. reflexivity. Qed.

(** CE-1: the current read refuses a balance that dev holds. *)
Theorem ce1_current_read_refuses_a_dev_balance :
  token_amount_valid (2 ^ 63) = true /\
  supply_read current_settlement_bound (2 ^ 63) = None.
Proof. split; vm_compute; reflexivity. Qed.

(** CE-1 for the funding snapshot: a cohort member that holds 2^63 makes the
    capture at the current bound fail. The proof compares the two bounds in
    [Z], so no unary numeral is built. *)
Theorem ce1_nat_capture_refuses_at_i64_bound : forall store root cohort custody,
  In custody cohort ->
  native_wallet_at store root custody = Z.to_nat (2 ^ 63) ->
  checked_native_capture (Z.to_nat (2 ^ 63 - 1)) store root cohort = None.
Proof.
  intros store root cohort custody included balance.
  apply checked_native_capture_refuses_exactly. exists custody.
  split; [exact included|]. rewrite balance.
  apply (proj1 (Z2Nat.inj_lt (2 ^ 63 - 1) (2 ^ 63)
    ltac:(apply Z.leb_le; vm_compute; reflexivity)
    ltac:(apply Z.leb_le; vm_compute; reflexivity))).
  apply Z.ltb_lt. vm_compute. reflexivity.
Qed.

(** dev's amount check of a deploy ([DeployData::validate_amounts],
    models/src/rust/casper/protocol/casper_message.rs): the price and the
    maximum charge [limit * price] are token amounts. The price is a token
    amount by its wire type. *)
Definition dev_validate_amounts (limit price : Z) : bool :=
  token_amount_valid price && token_amount_valid (limit * price).

(** CE-2, general form: the admission refuses every signed limit and price
    whose charge ceiling exceeds the machine maximum, and dev's amount check
    accepts the same limit and price whenever the price and the maximum charge
    are token amounts. *)
Theorem ce2_admission_refuses_every_dev_offer_above_machine_max :
  forall environment machine_max terms schedule bound,
    (machine_max < signed_charge_ceiling terms)%nat ->
    Z.of_nat (signed_phlo_price terms) <= token_max ->
    Z.of_nat (signed_phlo_limit terms) * Z.of_nat (signed_phlo_price terms) <= token_max ->
    dev_validate_amounts (Z.of_nat (signed_phlo_limit terms))
      (Z.of_nat (signed_phlo_price terms)) = true /\
    admit_phlo_controls environment machine_max terms schedule bound = false.
Proof.
  intros environment machine_max terms schedule bound above price_valid charge_valid.
  split.
  - unfold dev_validate_amounts, token_amount_valid.
    rewrite !andb_true_iff, !Z.leb_le. repeat split; try assumption; nia.
  - destruct (admit_phlo_controls environment machine_max terms schedule bound)
      eqn:admitted; [|reflexivity].
    apply admitted_phlo_controls_exact in admitted.
    destruct admitted as (_ & _ & _ & _ & _ & _ & _ & _ & _ & _ & _ & fits).
    exfalso. lia.
Qed.

Lemma signed_charge_ceiling_at_limit_one : forall terms,
  signed_phlo_limit terms = 1%nat ->
  signed_charge_ceiling terms = (signed_phlo_price terms + 1)%nat.
Proof. intros terms one. unfold signed_charge_ceiling. rewrite one. lia. Qed.

(** CE-2, for every machine maximum [machine_max]: an offer with limit 1 and
    price [machine_max] is refused, and dev accepts the same amounts whenever
    [machine_max] is a token amount. *)
Theorem ce2_admission_refuses_a_dev_offer :
  forall environment machine_max terms schedule bound,
    signed_phlo_limit terms = 1%nat ->
    signed_phlo_price terms = machine_max ->
    Z.of_nat machine_max <= token_max ->
    dev_validate_amounts 1 (Z.of_nat machine_max) = true /\
    admit_phlo_controls environment machine_max terms schedule bound = false.
Proof.
  intros environment machine_max terms schedule bound one price within.
  split.
  - unfold dev_validate_amounts, token_amount_valid. rewrite Z.mul_1_l.
    repeat rewrite andb_true_iff. rewrite !Z.leb_le. repeat split; lia.
  - destruct (admit_phlo_controls environment machine_max terms schedule bound)
      eqn:admitted; [|reflexivity].
    apply admitted_phlo_controls_exact in admitted.
    destruct admitted as (_ & _ & _ & _ & _ & _ & _ & _ & _ & _ & _ & fits).
    rewrite signed_charge_ceiling_at_limit_one in fits by exact one.
    rewrite price in fits. exfalso. lia.
Qed.

(** The machine maximum that the code passes before the widening:
    [i64::MAX as u64] at six sites of
    casper/src/rust/util/rholang/costacc/direct_wallet_funding/:
    [evaluate_native_offered] (execution.rs), [dry_run_config]
    (execution/dry_run.rs), [with_estimated_obligations] (execution/gate.rs),
    [produce_native_offered_candidate_inner] (execution/producer.rs), and
    [settle_replayed_candidate] and [replay_native_offered_witness]
    (execution/replay.rs). approve_block_protocol.rs and
    block_approver_protocol.rs pass [i64::MAX as u64] as a genesis supply, as
    dev does, and stay unchanged. *)
Definition current_machine_max : nat := Z.to_nat (2 ^ 63 - 1).

(** CE-2 at the current instance. *)
Theorem ce2_at_the_current_machine_max :
  forall environment terms schedule bound,
    signed_phlo_limit terms = 1%nat ->
    signed_phlo_price terms = current_machine_max ->
    dev_validate_amounts 1 (Z.of_nat current_machine_max) = true /\
    admit_phlo_controls environment current_machine_max terms schedule bound = false.
Proof.
  intros environment terms schedule bound one price.
  apply ce2_admission_refuses_a_dev_offer; try assumption.
  unfold current_machine_max. rewrite Z2Nat.id.
  - apply Z.leb_le. vm_compute. reflexivity.
  - apply Z.leb_le. vm_compute. reflexivity.
Qed.

(** CE-2 at the dry run of the Rust test
    [a_dry_run_admits_a_charge_ceiling_above_i64_max]. The test runtime
    manager runs a dry run with the phlo limit 5,000,000
    ([ExploratoryDeployConfig::for_tests], runtime_manager.rs), and
    [dry_run_config] signs the genesis minimum price as the price ceiling. At
    the minimum price 2^41 the charge ceiling is 5,000,000 * 2^41 + 1, above
    the current machine maximum. The hypotheses state the limit and the price
    through [Z.of_nat], so no unary numeral is built. *)
Theorem ce2_at_the_dry_run_of_the_test :
  forall environment terms schedule bound,
    Z.of_nat (signed_phlo_limit terms) = 5000000 ->
    Z.of_nat (signed_phlo_price terms) = 2 ^ 41 ->
    dev_validate_amounts (Z.of_nat (signed_phlo_limit terms))
      (Z.of_nat (signed_phlo_price terms)) = true /\
    admit_phlo_controls environment current_machine_max terms schedule bound = false.
Proof.
  intros environment terms schedule bound limit price.
  apply ce2_admission_refuses_every_dev_offer_above_machine_max.
  - apply (proj2 (Nat2Z.inj_lt _ _)). unfold signed_charge_ceiling, current_machine_max.
    rewrite Nat2Z.inj_add, Nat2Z.inj_mul, limit, price, Z2Nat.id.
    + apply Z.ltb_lt. vm_compute. reflexivity.
    + apply Z.leb_le. vm_compute. reflexivity.
  - rewrite price. apply Z.leb_le. vm_compute. reflexivity.
  - rewrite limit, price. apply Z.leb_le. vm_compute. reflexivity.
Qed.

(** The genesis read of the minimum phlo price before the widening
    ([GenesisResourcePolicy::load_at],
    casper/src/rust/util/rholang/costacc/genesis_resource_policy.rs): the
    minimum price of dev's consensus parameters must convert to an offered
    phlo price, a nonnegative [i64]. *)
Definition current_genesis_minimum_read (minimum : Z) : option Z :=
  if (0 <=? minimum) && (minimum <=? 2 ^ 63 - 1) then Some minimum else None.

(** CE-3: the current read refuses a shard minimum of [2^65], which dev's own
    peer-replay test configures (casper/tests/batch1/
    multi_parent_casper_deploy_spec.rs at dev 0380cbbd4) and dev accepts as a
    token amount. *)
Theorem ce3_current_genesis_minimum_refuses_a_dev_minimum :
  token_amount_valid (2 ^ 65) = true /\ current_genesis_minimum_read (2 ^ 65) = None.
Proof. split; vm_compute; reflexivity. Qed.

(** ** Part B: the widened settlement *)

(** A settlement amount is in dev's token range: the bounded ledger of
    BoundedLedger.v at the bound [token_max]. *)
Definition in_token (amount : Z) : Prop := in_bound token_max amount.

(** The fixed fee of an offered deploy, one atomic REV ([FIXED_FEE_REV],
    casper/src/rust/util/rholang/acceptance.rs). *)
Definition fixed_fee : Z := 1.

(** [U256::checked_add]: the bounded checked credit at the token maximum. *)
Definition checked_add_token : Z -> Z -> option Z := checked_add_bounded token_max.

(** [U256::checked_sub]: the checked debit, refused below zero. *)
Definition checked_sub_token (a b : Z) : option Z := if b <=? a then Some (a - b) else None.

(** [U256::mul_u64]: an amount times a 64-bit factor, refused above the token
    maximum. *)
Definition mul_u64_token (amount factor : Z) : option Z :=
  if amount * factor <=? token_max then Some (amount * factor) else None.

(** [U256::monus]: the subtraction that stops at zero, kept only where the
    code subtracts with saturation today (R2 of the item 22 decisions). *)
Definition monus_token (minuend subtrahend : Z) : Z := Z.max 0 (minuend - subtrahend).

(** The genesis read of the minimum phlo price after the widening: every token
    amount. *)
Definition widened_genesis_minimum_read (minimum : Z) : option Z :=
  if token_amount_valid minimum then Some minimum else None.

(** The decode of an offered deploy after the widening (R1): the limit is
    nonnegative, the price and the signed price ceiling are token amounts, the
    price is at most the ceiling, and the maximum charge of the ceiling,
    [limit * ceiling + fixed_fee], is a token amount. Execution checks the
    same bound with the machine maximum [token_max]
    ([decode_bound_is_execution_bound]). *)
Definition offered_decode (limit price ceiling : Z) : bool :=
  (0 <=? limit) && token_amount_valid price && token_amount_valid ceiling &&
  (price <=? ceiling) && (limit * ceiling + fixed_fee <=? token_max).

(** [U256::sum_at_least]: whether the exact sum of [acc] and [values] reaches
    [target]. The walk stops with [true] as soon as the running sum reaches
    the target or a checked addition overflows, because an overflowing sum
    exceeds every token amount. *)
Fixpoint sum_at_least_from (acc : Z) (values : list Z) (target : Z) : bool :=
  if target <=? acc then true
  else
    match values with
    | [] => false
    | value :: rest =>
        match checked_add_token acc value with
        | Some next => sum_at_least_from next rest target
        | None => true
        end
    end.

(** *** The reads at the token maximum *)

Theorem widened_read_accepts_every_dev_balance : forall balance,
  token_amount_valid balance = true -> supply_read token_max balance = Some balance.
Proof.
  intros balance valid. unfold token_amount_valid in valid.
  apply andb_true_iff in valid. destruct valid as [low high].
  apply Z.leb_le in low. apply Z.leb_le in high. unfold supply_read.
  destruct (Z.ltb_spec balance 0) as [negative|nonneg]; [exfalso; lia|].
  destruct (Z.ltb_spec token_max balance) as [above|within]; [exfalso; lia|].
  reflexivity.
Qed.

Theorem widened_read_refuses_exactly_out_of_range : forall balance,
  supply_read token_max balance = None <-> token_amount_valid balance = false.
Proof.
  intros balance. unfold supply_read, token_amount_valid.
  destruct (Z.ltb_spec balance 0) as [negative|nonneg].
  - destruct (Z.leb_spec 0 balance) as [low|low]; [exfalso; lia|].
    rewrite andb_false_l. split; reflexivity.
  - destruct (Z.leb_spec 0 balance) as [low|low]; [|exfalso; lia].
    rewrite andb_true_l.
    destruct (Z.ltb_spec token_max balance) as [above|within].
    + destruct (Z.leb_spec balance token_max) as [high|high]; [exfalso; lia|].
      split; reflexivity.
    + destruct (Z.leb_spec balance token_max) as [high|high]; [|exfalso; lia].
      split; discriminate.
Qed.

(** CE-1 after the widening: the read accepts the balance that it refused. *)
Theorem ce1_widened_read_accepts_the_dev_balance :
  supply_read token_max (2 ^ 63) = Some (2 ^ 63).
Proof. vm_compute. reflexivity. Qed.

(** The snapshot capture at the token maximum fails exactly when a cohort
    member holds more than the token maximum. The proof stays symbolic, so
    the unary form of [token_max] is never built. *)
Theorem widened_capture_refuses_exactly_out_of_range : forall store root cohort,
  checked_native_capture (Z.to_nat token_max) store root cohort = None <->
  exists custody, In custody cohort /\
    token_max < Z.of_nat (native_wallet_at store root custody).
Proof.
  intros store root cohort. rewrite checked_native_capture_refuses_exactly.
  assert (token_max_nonneg : 0 <= token_max) by (apply Z.leb_le; vm_compute; reflexivity).
  split; intros [custody [included above]]; exists custody; split; try exact included.
  - apply Nat2Z.inj_lt in above. rewrite Z2Nat.id in above by exact token_max_nonneg.
    exact above.
  - apply (proj2 (Nat2Z.inj_lt _ _)). rewrite Z2Nat.id by exact token_max_nonneg.
    exact above.
Qed.

Theorem widened_genesis_minimum_accepts_every_token_amount : forall minimum,
  token_amount_valid minimum = true -> widened_genesis_minimum_read minimum = Some minimum.
Proof.
  intros minimum valid. unfold widened_genesis_minimum_read. rewrite valid. reflexivity.
Qed.

(** CE-3 after the widening: the read accepts dev's minimum. *)
Theorem ce3_widened_read_accepts_the_dev_minimum :
  widened_genesis_minimum_read (2 ^ 65) = Some (2 ^ 65).
Proof. vm_compute. reflexivity. Qed.

(** *** The admission bound (R1) *)

Theorem offered_decode_max_charge : forall limit price ceiling,
  offered_decode limit price ceiling = true -> limit * price + fixed_fee <= token_max.
Proof.
  intros limit price ceiling decoded. unfold offered_decode, token_amount_valid in decoded.
  rewrite !andb_true_iff, !Z.leb_le in decoded. decompose [and] decoded. nia.
Qed.

(** Every offered deploy that the decode admits passes dev's amount check.
    This is why validate.rs keeps [Offered(_) => true] for the amount check of
    dev. *)
Theorem offered_admission_within_dev : forall limit price ceiling,
  offered_decode limit price ceiling = true -> dev_validate_amounts limit price = true.
Proof.
  intros limit price ceiling decoded.
  pose proof (offered_decode_max_charge _ _ _ decoded) as fits.
  unfold offered_decode, token_amount_valid in decoded.
  rewrite !andb_true_iff, !Z.leb_le in decoded. decompose [and] decoded.
  unfold dev_validate_amounts, token_amount_valid, fixed_fee in *.
  rewrite !andb_true_iff, !Z.leb_le. repeat split; nia.
Qed.

(** The exact difference from dev: for a nonnegative limit and a price at
    most a ceiling of the token range, dev accepts and the decode refuses
    exactly when the maximum charge of the price is a token amount and the
    maximum charge of the ceiling with the fixed fee is not. The ceiling and
    the separate fee are cost-accounting constructs. *)
Theorem offered_gap_exact : forall limit price ceiling,
  0 <= limit -> 0 <= price -> price <= ceiling -> ceiling <= token_max ->
  (dev_validate_amounts limit price = true /\ offered_decode limit price ceiling = false) <->
  (limit * price <= token_max /\ token_max < limit * ceiling + fixed_fee).
Proof.
  intros limit price ceiling nonneg_limit nonneg_price below_ceiling ceiling_valid.
  unfold dev_validate_amounts, offered_decode, token_amount_valid.
  destruct (Z.leb_spec 0 limit); [|exfalso; lia].
  destruct (Z.leb_spec 0 price); [|exfalso; lia].
  destruct (Z.leb_spec price token_max); [|exfalso; lia].
  destruct (Z.leb_spec 0 ceiling); [|exfalso; lia].
  destruct (Z.leb_spec ceiling token_max); [|exfalso; lia].
  destruct (Z.leb_spec price ceiling); [|exfalso; lia].
  destruct (Z.leb_spec 0 (limit * price)); [|exfalso; nia].
  destruct (Z.leb_spec (limit * price) token_max) as [charge|charge];
    destruct (Z.leb_spec (limit * ceiling + fixed_fee) token_max) as [decoded|decoded];
    cbn [andb].
  - split; [intros [_ refused]; discriminate | intros [_ above]; exfalso; lia].
  - split; [intros _; split; [exact charge | exact decoded] | intros _; split; reflexivity].
  - split; [intros [refused _]; discriminate | intros [below _]; exfalso; lia].
  - split; [intros [refused _]; discriminate | intros [below _]; exfalso; lia].
Qed.

(** The decode bound is the execution bound: the charge ceiling of the signed
    controls fits the machine maximum [token_max] exactly when the decode
    bound holds. *)
Theorem decode_bound_is_execution_bound : forall terms,
  (Z.of_nat (signed_phlo_limit terms) * Z.of_nat (signed_phlo_price terms) + fixed_fee
     <=? token_max) = true <->
  Z.of_nat (signed_charge_ceiling terms) <= token_max.
Proof.
  intros terms. unfold signed_charge_ceiling, fixed_fee.
  rewrite Nat2Z.inj_add, Nat2Z.inj_mul. change (Z.of_nat 1) with 1. apply Z.leb_le.
Qed.

(** CE-2 after the widening: the charge ceiling of the dry run of the Rust
    test fits the machine maximum [token_max]. *)
Theorem ce2_widened_machine_max_admits_the_dry_run_charge : forall terms,
  Z.of_nat (signed_phlo_limit terms) = 5000000 ->
  Z.of_nat (signed_phlo_price terms) = 2 ^ 41 ->
  (signed_charge_ceiling terms <= Z.to_nat token_max)%nat.
Proof.
  intros terms limit price.
  apply (proj2 (Nat2Z.inj_le _ _)).
  rewrite Z2Nat.id by (apply Z.leb_le; vm_compute; reflexivity).
  unfold signed_charge_ceiling. rewrite Nat2Z.inj_add, Nat2Z.inj_mul, limit, price.
  apply Z.leb_le. vm_compute. reflexivity.
Qed.

(** *** No narrowing: each checked operation fails exactly outside the range *)

Theorem checked_add_token_none_iff_out_of_range : forall a b,
  checked_add_token a b = None <-> token_max < a + b.
Proof.
  intros a b. unfold checked_add_token.
  rewrite checked_add_bounded_none_iff_overflow. split; intro; lia.
Qed.

Theorem checked_add_token_some_exact : forall a b sum,
  0 <= a -> 0 <= b ->
  checked_add_token a b = Some sum -> sum = a + b /\ in_token sum.
Proof.
  intros a b sum nonneg_a nonneg_b added. split.
  - exact (checked_add_bounded_never_wraps _ _ _ _ added).
  - exact (checked_add_bounded_some_in_range _ _ _ _ nonneg_a nonneg_b added).
Qed.

Theorem checked_sub_token_none_iff_negative : forall a b,
  checked_sub_token a b = None <-> a < b.
Proof.
  intros a b. unfold checked_sub_token.
  destruct (Z.leb_spec b a) as [fits|short].
  - split; [discriminate | intros below; exfalso; lia].
  - split; [intros _; exact short | intros _; reflexivity].
Qed.

Theorem mul_u64_token_none_iff_out_of_range : forall amount factor,
  mul_u64_token amount factor = None <-> token_max < amount * factor.
Proof.
  intros amount factor. unfold mul_u64_token.
  destruct (Z.leb_spec (amount * factor) token_max) as [fits|above].
  - split; [discriminate | intros above; exfalso; lia].
  - split; [intros _; exact above | intros _; reflexivity].
Qed.

Theorem mul_u64_token_some_exact : forall amount factor product,
  0 <= amount -> 0 <= factor ->
  mul_u64_token amount factor = Some product -> product = amount * factor /\ in_token product.
Proof.
  intros amount factor product nonneg_amount nonneg_factor multiplied.
  unfold mul_u64_token in multiplied.
  destruct (Z.leb_spec (amount * factor) token_max) as [fits|above]; [|discriminate].
  injection multiplied as same. subst product.
  unfold in_token, in_bound. repeat split; nia.
Qed.

(** A comparison of a checked sum with a token amount equals the comparison
    of the exact sum: an overflowing sum exceeds every token amount. *)
Theorem checked_sum_comparison_matches_bigint : forall a b bound,
  bound <= token_max ->
  match checked_add_token a b with
  | Some sum => sum <=? bound
  | None => false
  end = (a + b <=? bound).
Proof.
  intros a b bound within. unfold checked_add_token, checked_add_bounded.
  destruct (Z.leb_spec (a + b) token_max) as [fits|above].
  - reflexivity.
  - symmetry. apply Z.leb_gt. lia.
Qed.

Lemma zsum_nonneg : forall values,
  Forall (fun value => 0 <= value) values -> 0 <= zsum values.
Proof.
  induction values as [|value rest IH]; intros nonneg; cbn [zsum]; [lia|].
  pose proof (Forall_inv nonneg) as value_nonneg. cbv beta in value_nonneg.
  pose proof (IH (Forall_inv_tail nonneg)). lia.
Qed.

Theorem sum_at_least_exact : forall values acc target,
  Forall in_token values -> in_token acc -> in_token target ->
  sum_at_least_from acc values target = (target <=? acc + zsum values).
Proof.
  induction values as [|value rest IH];
    intros acc target values_valid acc_valid target_valid; cbn [sum_at_least_from zsum].
  - rewrite Z.add_0_r. destruct (target <=? acc); reflexivity.
  - pose proof (Forall_inv values_valid) as value_valid.
    pose proof (Forall_inv_tail values_valid) as rest_valid.
    cbv beta in value_valid.
    assert (rest_nonneg : 0 <= zsum rest).
    { apply zsum_nonneg. eapply Forall_impl; [|exact rest_valid].
      intros amount [low _]. exact low. }
    destruct value_valid as [value_low value_high].
    destruct acc_valid as [acc_low acc_high].
    destruct target_valid as [target_low target_high].
    destruct (Z.leb_spec target acc) as [reached|short]; cbv beta iota.
    + symmetry. apply Z.leb_le. lia.
    + unfold checked_add_token, checked_add_bounded.
      destruct (Z.leb_spec (acc + value) token_max) as [fits|above]; cbv beta iota.
      * rewrite IH; [rewrite Z.add_assoc; reflexivity | exact rest_valid
        | unfold in_token, in_bound; lia | unfold in_token, in_bound; lia].
      * symmetry. apply Z.leb_le. lia.
Qed.

(** *** Settlement and fee credits *)

Lemma apply_credits_within_token_max : forall values old,
  0 <= old -> Forall (fun value => 0 <= value) values ->
  old + zsum values <= token_max ->
  apply_credits token_max old values = Some (old + zsum values).
Proof.
  induction values as [|value rest IH];
    intros old old_nonneg nonneg within; cbn [apply_credits zsum].
  - f_equal. lia.
  - pose proof (Forall_inv nonneg) as value_nonneg. cbv beta in value_nonneg.
    pose proof (Forall_inv_tail nonneg) as rest_nonneg.
    pose proof (zsum_nonneg rest rest_nonneg) as rest_sum_nonneg.
    cbn [zsum] in within. unfold checked_add_bounded.
    destruct (Z.leb_spec (old + value) token_max) as [fits|above]; [|exfalso; lia].
    cbv beta iota.
    rewrite IH; [f_equal; lia | lia | exact rest_nonneg | lia].
Qed.

(** The checked sum of the balances of distinct custodies never fails. Its
    hypothesis, that the balances sum to at most the token maximum, is the
    supply invariant: genesis allocates at most the supply, which is a token
    amount, and no path mints. *)
Theorem checked_sum_distinct_custodies_never_fails : forall values,
  Forall (fun value => 0 <= value) values -> zsum values <= token_max ->
  apply_credits token_max 0 values = Some (zsum values).
Proof.
  intros values nonneg within.
  rewrite apply_credits_within_token_max; [reflexivity | lia | exact nonneg | lia].
Qed.

(** The proposer credit of a fee that a payer covers never overflows when the
    payer and the proposer together hold a token amount. *)
Theorem fee_credit_never_overflows : forall payer proposer fee,
  0 <= proposer -> 0 <= fee -> fee <= payer -> payer + proposer <= token_max ->
  checked_add_token proposer fee = Some (proposer + fee).
Proof.
  intros payer proposer fee proposer_nonneg fee_nonneg covered within.
  unfold checked_add_token, checked_add_bounded.
  destruct (Z.leb_spec (proposer + fee) token_max) as [fits|above];
    [reflexivity | exfalso; lia].
Qed.

(** A settlement of a reservation into burn, fee and refund conserves the
    reservation, and the refund is a token amount. *)
Theorem token_settlement_conserves : forall reserved burn fee,
  in_token reserved -> 0 <= burn -> 0 <= fee -> burn + fee <= reserved ->
  exists refund, checked_sub_token reserved (burn + fee) = Some refund /\
    refund + burn + fee = reserved /\ in_token refund.
Proof.
  intros reserved burn fee [low high] burn_nonneg fee_nonneg within.
  exists (reserved - (burn + fee)). unfold checked_sub_token.
  destruct (Z.leb_spec (burn + fee) reserved) as [fits|short]; [|exfalso; lia].
  split; [reflexivity|]. unfold in_token, in_bound. repeat split; lia.
Qed.

(** *** Owner shares, unit amounts and the subtraction that stops at zero *)

(** The share of an owner, its price times the usage, is refused exactly when
    it exceeds the token maximum (owner_funding.rs, the owner shortfall). *)
Theorem owner_share_none_iff_above_token_max : forall price usage,
  mul_u64_token price usage = None <-> token_max < usage * price.
Proof.
  intros price usage. rewrite mul_u64_token_none_iff_out_of_range, Z.mul_comm. reflexivity.
Qed.

(** An amount that a unit divides splits into a token amount of units with no
    remainder (family_policy.rs, the unit amounts). *)
Theorem unit_amount_division_exact : forall amount quotient,
  in_token amount -> 0 < quotient -> amount mod quotient = 0 ->
  in_token (amount / quotient) /\ amount / quotient * quotient = amount.
Proof.
  intros amount quotient [low high] positive divides.
  pose proof (Z_div_exact_2 amount quotient ltac:(lia) divides) as exact.
  assert (quotient_nonneg : 0 <= amount / quotient) by (apply Z.div_pos; lia).
  assert (quotient_le : amount / quotient <= amount).
  { apply Z.div_le_upper_bound; [lia | nia]. }
  unfold in_token, in_bound. split; [split; lia | nia].
Qed.

Theorem monus_spec : forall a b,
  in_token a -> in_token b ->
  monus_token a b = Z.max 0 (a - b) /\
  in_token (monus_token a b) /\
  (b <= a -> monus_token a b = a - b) /\
  (a < b -> monus_token a b = 0).
Proof.
  intros a b [a_low a_high] [b_low b_high]. unfold monus_token, in_token, in_bound.
  split; [reflexivity|]. repeat split; intros; lia.
Qed.

(** *** The hold total of a node of the family searches

    The feasibility search ([solve_funding_family_feasibility],
    funding_family.rs) and the optimizer ([search_funding_family],
    funding_family_optimizer.rs) take one node of their branch and bound at a
    time. A node has the lower bounds [lowers] of its box and the holds
    [holds] of its relaxed solution: [relaxed_witness] gives them in the
    feasibility search, and [relaxed_optimum] in the optimizer. The padded sum
    of the node adds, for each source, the larger of the lower bound and the
    hold. The search accepts the node when its padded sum is at most the
    exposure limit, and otherwise splits the box. The optimizer first compares
    the node with its incumbent and prunes the node when the node is not
    better; [pruned] is the result of that comparison, and it is [false] in
    the feasibility search, which has no incumbent.

    Before the ruling of 2026-11-24, [relaxed_witness] and [relaxed_optimum]
    computed the checked hold total of the node before the caller compared
    and checked the node. A node whose holds sum above the token maximum then
    failed the whole search with Overflow. After the ruling, the caller
    computes the checked hold total only for a node that the padded check
    accepts. *)

Definition padded_holds (lowers holds : list Z) : list Z :=
  map (fun pair => Z.max (fst pair) (snd pair)) (combine lowers holds).

Inductive node_step : Type :=
| node_pruned
| node_split
| node_accepted (total : Z)
| node_failed.

(** The step before the ruling: the checked hold total comes first. *)
Definition node_step_hold_total_first (pruned : bool) (lowers holds : list Z)
    (limit : Z) : node_step :=
  match apply_credits token_max 0 holds with
  | None => node_failed
  | Some total =>
      if pruned then node_pruned
      else
        match apply_credits token_max 0 (padded_holds lowers holds) with
        | Some padded => if padded <=? limit then node_accepted total else node_split
        | None => node_split
        end
  end.

(** The step after the ruling: the checked hold total comes only after the
    padded check accepts the node. *)
Definition node_step_hold_total_after_check (pruned : bool) (lowers holds : list Z)
    (limit : Z) : node_step :=
  if pruned then node_pruned
  else
    match apply_credits token_max 0 (padded_holds lowers holds) with
    | Some padded =>
        if padded <=? limit then
          match apply_credits token_max 0 holds with
          | Some total => node_accepted total
          | None => node_failed
          end
        else node_split
    | None => node_split
    end.

(** The exact decision of the node, with sums that cannot overflow. *)
Definition node_step_exact (pruned : bool) (lowers holds : list Z) (limit : Z) : node_step :=
  if pruned then node_pruned
  else if zsum (padded_holds lowers holds) <=? limit then node_accepted (zsum holds)
  else node_split.

(** Counterexample against the step before the ruling: the root of the
    full-width conflict of
    [family_full_width_conflict_requires_range_search_not_token_iteration]
    (funding_family_tests.rs). The first outcome can draw only from source 0
    and the second only from source 1, each the token maximum, so the relaxed
    holds are the token maximum at both sources. The lower bounds of the root
    are zero, and the exposure limit is the token maximum. The step fails,
    where exact arithmetic splits the box, or prunes the node when an
    incumbent is better. *)
Theorem ce_hold_total_first_fails_where_exact_arithmetic_rejects_the_node :
  node_step_hold_total_first false [0; 0] [token_max; token_max] token_max = node_failed /\
  node_step_exact false [0; 0] [token_max; token_max] token_max = node_split /\
  node_step_hold_total_first true [0; 0] [token_max; token_max] token_max = node_failed /\
  node_step_exact true [0; 0] [token_max; token_max] token_max = node_pruned.
Proof. vm_compute. repeat split. Qed.

Lemma padded_holds_cons : forall lower lowers hold holds,
  padded_holds (lower :: lowers) (hold :: holds) = Z.max lower hold :: padded_holds lowers holds.
Proof. reflexivity. Qed.

Lemma padded_holds_nonneg : forall lowers holds,
  Forall (fun value => 0 <= value) holds ->
  Forall (fun value => 0 <= value) (padded_holds lowers holds).
Proof.
  induction lowers as [|lower lowers IH]; intros holds nonneg;
    destruct holds as [|hold holds]; [cbn; constructor | cbn; constructor | cbn; constructor |].
  rewrite padded_holds_cons. constructor.
  - pose proof (Forall_inv nonneg) as hold_nonneg. cbv beta in hold_nonneg. lia.
  - apply IH. exact (Forall_inv_tail nonneg).
Qed.

(** Each padded term is at least its hold, so the padded sum is at least the
    hold total. *)
Lemma zsum_holds_le_padded : forall lowers holds,
  length lowers = length holds -> zsum holds <= zsum (padded_holds lowers holds).
Proof.
  induction lowers as [|lower lowers IH]; intros holds same_length;
    destruct holds as [|hold holds]; cbn [length] in same_length.
  - cbn [padded_holds combine map zsum]. lia.
  - discriminate.
  - discriminate.
  - rewrite padded_holds_cons. cbn [zsum].
    pose proof (IH holds ltac:(lia)) as rest_le.
    pose proof (Z.le_max_r lower hold) as hold_le. lia.
Qed.

(** A checked sum that succeeds is the exact sum, and it is at most the token
    maximum. *)
Lemma apply_credits_some_within_token_max : forall values old total,
  0 <= old -> old <= token_max -> Forall (fun value => 0 <= value) values ->
  apply_credits token_max old values = Some total ->
  total = old + zsum values /\ total <= token_max.
Proof.
  induction values as [|value rest IH];
    intros old total old_nonneg old_within nonneg credited;
    cbn [apply_credits zsum] in credited |- *.
  - injection credited as same. subst total. split; lia.
  - pose proof (Forall_inv nonneg) as value_nonneg. cbv beta in value_nonneg.
    pose proof (Forall_inv_tail nonneg) as rest_nonneg.
    unfold checked_add_bounded in credited.
    destruct (Z.leb_spec (old + value) token_max) as [fits|above]; [|discriminate].
    cbv beta iota in credited.
    destruct (IH (old + value) total ltac:(lia) fits rest_nonneg credited) as [same within].
    split; lia.
Qed.

(** A checked sum that fails exceeds the token maximum. *)
Lemma apply_credits_none_above_token_max : forall values old,
  0 <= old -> Forall (fun value => 0 <= value) values ->
  apply_credits token_max old values = None -> token_max < old + zsum values.
Proof.
  intros values old old_nonneg nonneg refused.
  destruct (Z.le_gt_cases (old + zsum values) token_max) as [within|above]; [|lia].
  rewrite (apply_credits_within_token_max values old old_nonneg nonneg within) in refused.
  discriminate.
Qed.

(** The step after the ruling equals the exact decision. When the padded check
    accepts the node, the hold total is at most the padded sum, which is at
    most the limit, so the checked hold total is the exact total. When the
    checked padded sum fails, the padded sum exceeds the token maximum, which
    is at least the limit, so exact arithmetic splits the box too. *)
Theorem hold_total_after_check_matches_exact : forall pruned lowers holds limit,
  length lowers = length holds ->
  Forall (fun value => 0 <= value) holds ->
  limit <= token_max ->
  node_step_hold_total_after_check pruned lowers holds limit =
  node_step_exact pruned lowers holds limit.
Proof.
  intros pruned lowers holds limit same_length nonneg within.
  destruct pruned; [reflexivity|].
  unfold node_step_hold_total_after_check, node_step_exact.
  assert (token_nonneg : 0 <= token_max) by (apply Z.leb_le; vm_compute; reflexivity).
  pose proof (padded_holds_nonneg lowers holds nonneg) as padded_nonneg.
  pose proof (zsum_holds_le_padded lowers holds same_length) as holds_le.
  destruct (apply_credits token_max 0 (padded_holds lowers holds)) as [padded|] eqn:padded_sum.
  - destruct (apply_credits_some_within_token_max _ 0 padded ltac:(lia) token_nonneg
      padded_nonneg padded_sum) as [same padded_within].
    rewrite Z.add_0_l in same. subst padded.
    destruct (Z.leb_spec (zsum (padded_holds lowers holds)) limit) as [fits|over].
    + rewrite (checked_sum_distinct_custodies_never_fails holds nonneg ltac:(lia)).
      reflexivity.
    + reflexivity.
  - pose proof (apply_credits_none_above_token_max _ 0 ltac:(lia) padded_nonneg padded_sum)
      as above.
    destruct (Z.leb_spec (zsum (padded_holds lowers holds)) limit) as [fits|over];
      [lia | reflexivity].
Qed.

(** After the ruling, no node fails the search. *)
Corollary hold_total_after_check_never_fails : forall pruned lowers holds limit,
  length lowers = length holds ->
  Forall (fun value => 0 <= value) holds ->
  limit <= token_max ->
  node_step_hold_total_after_check pruned lowers holds limit <> node_failed.
Proof.
  intros pruned lowers holds limit same_length nonneg within.
  rewrite (hold_total_after_check_matches_exact pruned lowers holds limit same_length
    nonneg within).
  unfold node_step_exact. destruct pruned; [discriminate|].
  destruct (zsum (padded_holds lowers holds) <=? limit); discriminate.
Qed.

(** Control: when the holds sum to at most the token maximum, the step before
    the ruling equals the exact decision as well. So the ruling changes the
    decision only for a node whose holds sum above the token maximum. *)
Theorem hold_total_first_matches_exact_within_token_max : forall pruned lowers holds limit,
  length lowers = length holds ->
  Forall (fun value => 0 <= value) holds ->
  limit <= token_max ->
  zsum holds <= token_max ->
  node_step_hold_total_first pruned lowers holds limit =
  node_step_exact pruned lowers holds limit.
Proof.
  intros pruned lowers holds limit same_length nonneg within holds_within.
  rewrite <- (hold_total_after_check_matches_exact pruned lowers holds limit same_length
    nonneg within).
  unfold node_step_hold_total_first, node_step_hold_total_after_check.
  rewrite (checked_sum_distinct_custodies_never_fails holds nonneg holds_within).
  reflexivity.
Qed.

Print Assumptions current_read_accepts_i64_max.
Print Assumptions ce1_current_read_refuses_a_dev_balance.
Print Assumptions ce1_nat_capture_refuses_at_i64_bound.
Print Assumptions ce2_admission_refuses_every_dev_offer_above_machine_max.
Print Assumptions signed_charge_ceiling_at_limit_one.
Print Assumptions ce2_admission_refuses_a_dev_offer.
Print Assumptions ce2_at_the_current_machine_max.
Print Assumptions ce2_at_the_dry_run_of_the_test.
Print Assumptions ce3_current_genesis_minimum_refuses_a_dev_minimum.
Print Assumptions widened_read_accepts_every_dev_balance.
Print Assumptions widened_read_refuses_exactly_out_of_range.
Print Assumptions ce1_widened_read_accepts_the_dev_balance.
Print Assumptions widened_capture_refuses_exactly_out_of_range.
Print Assumptions widened_genesis_minimum_accepts_every_token_amount.
Print Assumptions ce3_widened_read_accepts_the_dev_minimum.
Print Assumptions offered_decode_max_charge.
Print Assumptions offered_admission_within_dev.
Print Assumptions offered_gap_exact.
Print Assumptions decode_bound_is_execution_bound.
Print Assumptions ce2_widened_machine_max_admits_the_dry_run_charge.
Print Assumptions checked_add_token_none_iff_out_of_range.
Print Assumptions checked_add_token_some_exact.
Print Assumptions checked_sub_token_none_iff_negative.
Print Assumptions mul_u64_token_none_iff_out_of_range.
Print Assumptions mul_u64_token_some_exact.
Print Assumptions checked_sum_comparison_matches_bigint.
Print Assumptions zsum_nonneg.
Print Assumptions sum_at_least_exact.
Print Assumptions apply_credits_within_token_max.
Print Assumptions checked_sum_distinct_custodies_never_fails.
Print Assumptions fee_credit_never_overflows.
Print Assumptions token_settlement_conserves.
Print Assumptions owner_share_none_iff_above_token_max.
Print Assumptions unit_amount_division_exact.
Print Assumptions monus_spec.
Print Assumptions ce_hold_total_first_fails_where_exact_arithmetic_rejects_the_node.
Print Assumptions padded_holds_cons.
Print Assumptions padded_holds_nonneg.
Print Assumptions zsum_holds_le_padded.
Print Assumptions apply_credits_some_within_token_max.
Print Assumptions apply_credits_none_above_token_max.
Print Assumptions hold_total_after_check_matches_exact.
Print Assumptions hold_total_after_check_never_fails.
Print Assumptions hold_total_first_matches_exact_within_token_max.
