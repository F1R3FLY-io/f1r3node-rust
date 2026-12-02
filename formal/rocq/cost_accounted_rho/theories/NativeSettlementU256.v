(** * NativeSettlementU256: native REV settlement with 256-bit amounts

    Model M5 of the ca-canary merge of 2026-11-25 (DR-139). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/NativeSettlementU256.tla.

    REV lives in native wallet cells (REV stacks). The gate of ca-canary
    computes the need of an envelope as its delta times its price, and it
    admits the envelope when the need fits the balance of its payer less the
    earlier commitments of the block (casper/src/rust/v6/gate.rs, [decide]).
    Settlement debits each payer, credits the proposer with the COMM phlo and
    credits the compute wallet with the stored-byte phlo, at the signed price
    (casper/src/rust/v6/settle.rs, [charges]). Nothing is burned. The merge
    widens every amount to the token range of dev, [0, 2^256 - 1] (user
    ruling of 2026-11-23; DR-138 item 22).

    Part A states the widened settlement:
    - the gate need is the exact product, or the gate refuses the envelope
      exactly when the product leaves the token range;
    - a settlement conserves the total of the payer, the proposer and the
      compute wallet;
    - inside a supply that is a token amount, a settlement that the payer
      covers never fails, and its result stays valid;
    - a block of settlements conserves the total;
    - a cell read accepts every token amount.

    Part B states three negative controls:
    - a cell that holds a signed 64-bit integer refuses a balance that dev
      holds;
    - a wrapping product gives a need of zero for an envelope whose product
      leaves the token range;
    - a settlement that drops the compute credit loses REV. *)

From Stdlib Require Import ZArith Lia Lists.List.
From CostAccountedRho Require Import BoundedLedger U256Settlement.
Import ListNotations.

Open Scope Z_scope.

(** ** Part A: the widened settlement *)

(** The gate need, [delta.checked_mul(price)] of [decide], widened to the
    token range: the price is a token amount and the delta a 64-bit count. *)
Definition gate_need (delta price : Z) : option Z := mul_u64_token price delta.

Theorem gate_need_exact : forall delta price need,
  0 <= delta -> 0 <= price ->
  gate_need delta price = Some need -> need = delta * price /\ in_token need.
Proof.
  intros delta price need nonneg_delta nonneg_price computed.
  unfold gate_need in computed.
  destruct (mul_u64_token_some_exact price delta need nonneg_price nonneg_delta computed)
    as [exact within].
  split; [rewrite exact; apply Z.mul_comm | exact within].
Qed.

Theorem gate_need_refuses_exactly_out_of_range : forall delta price,
  gate_need delta price = None <-> token_max < delta * price.
Proof.
  intros delta price. unfold gate_need.
  rewrite mul_u64_token_none_iff_out_of_range, Z.mul_comm.
  reflexivity.
Qed.

(** The accounts that one settlement changes: the payer's wallet cell, the
    proposer's credit and the compute wallet's credit. *)
Record accounts := {
  payer_balance : Z;
  proposer_credit : Z;
  compute_credit : Z
}.

Definition accounts_total (a : accounts) : Z :=
  payer_balance a + proposer_credit a + compute_credit a.

Definition accounts_valid (a : accounts) : Prop :=
  0 <= payer_balance a /\ 0 <= proposer_credit a /\ 0 <= compute_credit a /\
  accounts_total a <= token_max.

(** The settlement of one envelope: the payer pays [comm_rev + byte_rev]; the
    proposer receives [comm_rev] and the compute wallet [byte_rev]. Each
    operation is checked, as in [charges]. *)
Definition settle (a : accounts) (comm_rev byte_rev : Z) : option accounts :=
  match checked_add_token comm_rev byte_rev with
  | None => None
  | Some paid =>
      match checked_sub_token (payer_balance a) paid with
      | None => None
      | Some rest =>
          match checked_add_token (proposer_credit a) comm_rev with
          | None => None
          | Some proposer =>
              match checked_add_token (compute_credit a) byte_rev with
              | None => None
              | Some compute =>
                  Some {| payer_balance := rest;
                          proposer_credit := proposer;
                          compute_credit := compute |}
              end
          end
      end
  end.

Lemma checked_add_token_some_sum : forall x y sum,
  checked_add_token x y = Some sum -> sum = x + y.
Proof.
  intros x y sum added. unfold checked_add_token, checked_add_bounded in added.
  destruct (Z.leb_spec (x + y) token_max); [|discriminate].
  injection added as same. symmetry. exact same.
Qed.

Lemma checked_add_token_within : forall x y,
  x + y <= token_max -> checked_add_token x y = Some (x + y).
Proof.
  intros x y within. unfold checked_add_token, checked_add_bounded.
  destruct (Z.leb_spec (x + y) token_max); [reflexivity | lia].
Qed.

Lemma checked_sub_token_some_difference : forall x y difference,
  checked_sub_token x y = Some difference -> difference = x - y /\ y <= x.
Proof.
  intros x y difference subtracted. unfold checked_sub_token in subtracted.
  destruct (Z.leb_spec y x) as [covered|short]; [|discriminate].
  injection subtracted as same. split; [symmetry; exact same | exact covered].
Qed.

Lemma checked_sub_token_covered : forall x y,
  y <= x -> checked_sub_token x y = Some (x - y).
Proof.
  intros x y covered. unfold checked_sub_token.
  destruct (Z.leb_spec y x); [reflexivity | lia].
Qed.

Theorem settle_conserves : forall a comm_rev byte_rev a',
  settle a comm_rev byte_rev = Some a' -> accounts_total a' = accounts_total a.
Proof.
  intros a comm_rev byte_rev a' settled. unfold settle in settled.
  destruct (checked_add_token comm_rev byte_rev) as [paid|] eqn:paid_sum;
    [|discriminate].
  destruct (checked_sub_token (payer_balance a) paid) as [rest|] eqn:rest_difference;
    [|discriminate].
  destruct (checked_add_token (proposer_credit a) comm_rev) as [proposer|] eqn:proposer_sum;
    [|discriminate].
  destruct (checked_add_token (compute_credit a) byte_rev) as [compute|] eqn:compute_sum;
    [|discriminate].
  injection settled as same. subst a'.
  apply checked_add_token_some_sum in paid_sum.
  apply checked_add_token_some_sum in proposer_sum.
  apply checked_add_token_some_sum in compute_sum.
  apply checked_sub_token_some_difference in rest_difference.
  destruct rest_difference as [rest_value _].
  unfold accounts_total. simpl. lia.
Qed.

Theorem settle_refuses_an_uncovered_payment : forall a comm_rev byte_rev,
  payer_balance a < comm_rev + byte_rev -> settle a comm_rev byte_rev = None.
Proof.
  intros a comm_rev byte_rev uncovered. unfold settle.
  destruct (checked_add_token comm_rev byte_rev) as [paid|] eqn:paid_sum; [|reflexivity].
  apply checked_add_token_some_sum in paid_sum. subst paid.
  unfold checked_sub_token.
  destruct (Z.leb_spec (comm_rev + byte_rev) (payer_balance a)); [lia | reflexivity].
Qed.

Theorem settle_never_fails_within_supply : forall a comm_rev byte_rev,
  accounts_valid a -> 0 <= comm_rev -> 0 <= byte_rev ->
  comm_rev + byte_rev <= payer_balance a ->
  exists a', settle a comm_rev byte_rev = Some a' /\ accounts_valid a'.
Proof.
  intros a comm_rev byte_rev [payer_nonneg [proposer_nonneg [compute_nonneg total_within]]]
    comm_nonneg byte_nonneg covered.
  unfold accounts_total in total_within.
  exists {| payer_balance := payer_balance a - (comm_rev + byte_rev);
            proposer_credit := proposer_credit a + comm_rev;
            compute_credit := compute_credit a + byte_rev |}.
  split.
  - unfold settle.
    rewrite (checked_add_token_within comm_rev byte_rev) by lia.
    rewrite (checked_sub_token_covered (payer_balance a) (comm_rev + byte_rev)) by lia.
    rewrite (checked_add_token_within (proposer_credit a) comm_rev) by lia.
    rewrite (checked_add_token_within (compute_credit a) byte_rev) by lia.
    reflexivity.
  - unfold accounts_valid, accounts_total. simpl. lia.
Qed.

(** A block settles its envelopes in block order. *)
Fixpoint settle_block (a : accounts) (charges : list (Z * Z)) : option accounts :=
  match charges with
  | [] => Some a
  | (comm_rev, byte_rev) :: rest =>
      match settle a comm_rev byte_rev with
      | None => None
      | Some next => settle_block next rest
      end
  end.

Theorem settle_block_conserves : forall charges a a',
  settle_block a charges = Some a' -> accounts_total a' = accounts_total a.
Proof.
  induction charges as [|[comm_rev byte_rev] rest IH]; intros a a' settled; simpl in settled.
  - injection settled as same. subst a'. reflexivity.
  - destruct (settle a comm_rev byte_rev) as [next|] eqn:first; [|discriminate].
    rewrite (IH next a' settled).
    exact (settle_conserves a comm_rev byte_rev next first).
Qed.

(** A REV cell read after the merge: a cell holds a token amount. *)
Definition cell_read_u256 (stored : Z) : option Z :=
  if token_amount_valid stored then Some stored else None.

Theorem cell_read_u256_accepts_every_token_amount : forall stored,
  0 <= stored <= token_max -> cell_read_u256 stored = Some stored.
Proof.
  intros stored [nonneg within]. unfold cell_read_u256, token_amount_valid.
  destruct (Z.leb_spec 0 stored); [|lia].
  destruct (Z.leb_spec stored token_max); [reflexivity | lia].
Qed.

(** ** Part B: negative controls *)

(** A cell that holds a signed 64-bit integer: ca-canary's cell before the
    merge, which reads its balance as [i64]. *)
Definition cell_read_i64 (stored : Z) : option Z :=
  supply_read current_settlement_bound stored.

Theorem ce_i64_cell_refuses_a_dev_balance :
  token_amount_valid (2 ^ 63) = true /\
  cell_read_i64 (2 ^ 63) = None /\
  cell_read_u256 (2 ^ 63) = Some (2 ^ 63).
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A wrapping product, as an unchecked multiplication computes it. *)
Definition wrapping_need (delta price : Z) : Z := (delta * price) mod (token_max + 1).

Theorem ce_wrapping_need_is_zero_where_the_gate_refuses :
  token_amount_valid (2 ^ 255) = true /\
  wrapping_need 2 (2 ^ 255) = 0 /\
  gate_need 2 (2 ^ 255) = None.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A settlement that drops the compute credit. *)
Definition settle_burning (a : accounts) (comm_rev byte_rev : Z) : option accounts :=
  match settle a comm_rev byte_rev with
  | None => None
  | Some next =>
      Some {| payer_balance := payer_balance next;
              proposer_credit := proposer_credit next;
              compute_credit := compute_credit a |}
  end.

Theorem ce_burning_settlement_loses_rev :
  let before := {| payer_balance := 5; proposer_credit := 0; compute_credit := 0 |} in
  let after := {| payer_balance := 2; proposer_credit := 1; compute_credit := 0 |} in
  settle_burning before 1 2 = Some after /\
  accounts_total after < accounts_total before.
Proof. vm_compute. split; reflexivity. Qed.
