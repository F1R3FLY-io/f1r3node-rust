(* ═══════════════════════════════════════════════════════════════════════════
   TokenConservation.v — Token Count Invariant
   ═══════════════════════════════════════════════════════════════════════════

   Proves that the total number of fuel tokens in a system never increases
   under cost-accounted reduction. This is the fundamental conservation law
   of the cost-accounted rho calculus: fuel is neither minted out of thin
   air nor smuggled in through PAR contexts; it can only be consumed by the
   five COMM rules.

   Each of the five rules strips at least one outermost gate from a token
   that authorises the redex, replacing it with the token's suffix. The
   structural rules ca_par_l and ca_par_r are contextual closures that
   propagate the per-rule decrease through parallel composition without
   ever introducing new tokens. Adding the reflexive-transitive closure
   on top of single steps gives the multi-step monotone-decrease theorem.

   ─────────────────────────────────────────────────────────────────────────
   Spec-to-Code Traceability
   ─────────────────────────────────────────────────────────────────────────
   Rocq Theorem                 │ Paper Property
   ─────────────────────────────┼────────────────────────────────────────────
   token_monotone_step          │ "Single step never creates fuel:
                                │   S ⤳ S' ⇒ ‖S'‖ ≤ ‖S‖"
   token_monotone_reachable     │ "Many steps never create fuel:
                                │   S ⤳* S' ⇒ ‖S'‖ ≤ ‖S‖"
   rule1_decreases_by_one       │ "Rule 1 consumes exactly one fuel unit"
   rule2_decreases_by_two       │ "Rule 2 consumes exactly two fuel units"
   rule3_decreases_by_one       │ "Rule 3 consumes exactly one fuel unit"
   rule4_decreases_by_one       │ "May Rule 5 consumes one fuel unit" (April Rule 4)
   rule5_decreases_by_two       │ "May Rule 4 consumes two fuel units" (April Rule 5)
   (Lemma suffixes track the ca_rule4/ca_rule5 constructors; the May-2026 spec
    Section 3.6 swaps the labels — see the canonical note in CostAccountedReduction.v.)
   ─────────────────────────────────────────────────────────────────────────

   Dependencies: Rocq 9.1.1 stdlib, CostAccountedSyntax,
                 CostAccountedReduction (this project)

   ─────────────────────────────────────────────────────────────────────────
   G3 (DR-135) additions: owners fund their stored processes
   ─────────────────────────────────────────────────────────────────────────
   Rocq Theorem                           │ Design property (design v2)
   ───────────────────────────────────────┼──────────────────────────────────
   owner_compound_share_exact             │ R4 and A3: Rule 3, else Rule 2,
                                          │   else no draw (P1 Rules 2, 3);
                                          │   restated for S3 by DR-139
   single_signature_lane_never_draws_     │ a lane of one atom cannot present
     compound_vault                       │   the compound vault's cell
   rule2_partial_atom_draw_is_no_cover    │ Rule 2 draws every atom purse
   nc_max_min_share_breaks_rule2          │ control: capped max-min moves a
                                          │   short atom's share
   owner_debit_is_usage_times_owner_price │ R4: usage times the owner's price
   owner_debit_independent_of_client_price│ S2 (F5): the caller's price does
                                          │   not change an owner's debit
   nc_client_price_scales_owner_debit     │ control: the caller's price on an
                                          │   owner region scales the debit
   The two G3 sections import AuthorityPresentation (for
   compound_cell_cannot_be_weakened) and RotatingMonetaryAllocation (for the
   capped max-min split of the control).

   ─────────────────────────────────────────────────────────────────────────
   ca-canary merge of 2026-11-25 (DR-139, step 5): K7, S3-U and A5
   ─────────────────────────────────────────────────────────────────────────
   Rocq Theorem                           │ Design property (step-5 design)
   ───────────────────────────────────────┼──────────────────────────────────
   owner_compound_share_exact (restated)  │ S3 (F:297): a funded vault pays
                                          │   one part, else a shortfall; an
                                          │   unfunded vault pays by Rule 2,
                                          │   else a shortfall
   share_part_is_per_atom                 │ one part is s.amount / s.units
   s3_rule_three_exactly_when_funded      │ Rule 3 only when funded at R,
                                          │   Rule 2 only when not funded
   owner_compound_s3_conserves            │ no pool overdrawn; post + drawn
                                          │   = pre; one part, the share or
                                          │   nothing is drawn
   nc_old_rule3_breaks_s3                 │ control: the rule before S3
   funded_never_rule_two                  │ S3-U: no Rule 2 for a funded
                                          │   vault, listed or unlisted
   s3u_share_meets_s3                     │ S3-U allocation meets S3
   nc_unlisted_falls_back_to_rule_two     │ control: marks of listed vaults
                                          │   only (the bit before S3-U)
   funded_transferee_needs_vault          │ A5 under S3-U: a funded vault
                                          │   must stay positive
   unfunded_transferee_keeps_the_or_test  │ A5 unchanged when not funded
   nc_funded_transferee_passes_by_atoms   │ control: A5 before S3-U
   replay_bit_from_r_matches_play         │ the bit from R alone: replay
                                          │   re-allocates as play did
   nc_replay_reads_live_bit               │ control: the bit from the
                                          │   evaluating store
   The TLA+ model CompoundOwnerAllocation.tla checks the same rules over
   the discovery passes of play and the replay.

   ─────────────────────────────────────────────────────────────────────────
   ca-canary merge of 2026-11-30 (R-18): how A5 picks its transferee
   ─────────────────────────────────────────────────────────────────────────
   Rocq Theorem                           │ Design property (R18-a)
   ───────────────────────────────────────┼──────────────────────────────────
   transferee_is_the_purse_of_the_        │ the transferee of A5 is the purse
     opened_region                        │   of the region the body opens
   kind_stack_has_no_transferee           │ a stack whose signature names a
                                          │   kind opens no region and has no
                                          │   transferee (F:502, D42)
   rev_stack_keeps_its_transferee         │ a REV stack keeps its transferee
   signed_body_keeps_its_transferee       │ a signed body that is not a stack
                                          │   keeps its transferee
   nc_kind_signature_refuses_every_       │ control: the kind signature as
     kind_stack                           │   the transferee (today): A5
                                          │   refuses every kind stack
   nc_every_stack_skipped_passes_an_      │ control: A5 skipped for every
     unfunded_rev_stack                   │   stack (own_seal): an unfunded
                                          │   REV stack passes
   Rust correspondence (the code lane of R-18, the ca-canary merge of
   2026-12-01): signature_names_a_kind is signature_names_a_kind of
   rholang/src/rust/interpreter/accounting/rev_stack/kind.rs (:95-106);
   split_kind_elements is split_kind (reduce.rs:451-484), whose partition
   takes that predicate (:464); opens_region is the kind branch of
   eval_cost_signed_term (reduce.rs:3481-3537), before the owner check and
   the signed region (:3538); transferee_of is comm_transferee
   (accounting/owner_funding.rs:4792-4858), whose test of a stack that
   names a kind follows the substitution and precedes the Unit and client
   test (:4847-4851); transferee_every_stack_skipped is the stack test of
   own_seal (accounting/firing.rs:399-437).

   Formulations rejected before any proof attempt (reasoned):
   - A Rule 2 share of charge / n with a remainder: the meter counts the
     share of a compound region in leaf units, one per atom, so the share is
     n * b for a per-atom share b, and the split has no remainder.
   - A control that reuses DefaultApportionment: it debits each component
     the whole remaining amount (resource_logic.rs), which no G3 rule uses.
     The control refutes the capped max-min split instead, the split that a
     reuse of the monetary allocation would bring.

   Formulations rejected before any proof attempt (DR-139, reasoned):
   - The discovery loop in Rocq. TLC checks it over complete behaviors in
     CompoundOwnerAllocation.tla. replay_bit_from_r_matches_play takes the
     condition of a final pass (a listed vault, or no room) as a premise.

   Formulations rejected before any proof attempt (R-18, reasoned):
   - A transferee for a stack whose signature names two kinds: the reducer
     refuses the body (split_kind), so it opens no region, and
     signature_names_a_kind gives it no transferee either.
   - The budgets of the purses as computed values: the control takes the
     budget of an unlisted purse in play (unlisted_budget PlayRule, SA8) as
     a premise for the purse of a private name and for the vault of a
     compound with such an atom. A listed purse of a private name is
     outside the control, which concerns the purses that no table lists.

   Proof steps that failed in this development (attempted):
   - Nat.leb_le, Nat.leb_gt and Nat.mul_add_distr_r are not in scope with
     Lia and Lists.List alone. The G3 section imports Arith.PeanoNat.
   - In owner_debit_is_usage_times_owner_price, destruct (owns owner region)
     eqn:owned also rewrites the hypothesis of the Forall to
     true = true -> ... . Applying it to owned then fails, and applying it
     to eq_refl succeeds.
   - DR-139: the notations && and || are not in scope in this module, so
     the S3-U definitions use andb and orb.
   ═══════════════════════════════════════════════════════════════════════════ *)

From Stdlib Require Import Lia Lists.List.
Import ListNotations.

From CostAccountedRho Require Import RhoSyntax.
From CostAccountedRho Require Import CostAccountedSyntax.
From CostAccountedRho Require Import CostAccountedReduction.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 1: Single-Step Conservation
   ═══════════════════════════════════════════════════════════════════════════

   The headline single-step lemma. By induction on the derivation of
   [ca_step S S'] each of the five COMM rules unfolds [system_token_count]
   on both sides into a closed arithmetic identity that [lia] discharges
   immediately. The PAR cases are dispatched the same way: the inductive
   hypothesis hands us the per-side inequality, and the additive shape of
   [system_token_count] on [SPar] turns it into a sum-respecting bound.
                                                                            *)

Theorem token_monotone_step : forall S S',
  ca_step S S' ->
  system_token_count S' <= system_token_count S.
Proof.
  intros S S' Hstep.
  induction Hstep; simpl.
  - (* ca_rule1: lhs = 0 + (1 + token_size t)
                 rhs = 0 + token_size t
       Net decrease: 1. *)
    lia.
  - (* ca_rule2: lhs = (0 + (1 + token_size t1)) + (1 + token_size t2)
                 rhs = (0 + token_size t1) + token_size t2
       Net decrease: 2. *)
    lia.
  - (* ca_rule3: same shape as ca_rule1 (decrease by 1). *)
    lia.
  - (* ca_rule4: lhs = ((0 + 0) + (1 + token_size t))
                 rhs = (0 + token_size t)
       Net decrease: 1. *)
    lia.
  - (* ca_rule5: same shape as ca_rule2 (decrease by 2). *)
    lia.
  - (* ca_par_l: contextual closure on the left subsystem.
                 IHHstep : count S1' <= count S1
       so       count (S1' ∥ S2) = count S1' + count S2
                                 <= count S1 + count S2
                                 = count (S1 ∥ S2). *)
    lia.
  - (* ca_par_r: symmetric to ca_par_l. *)
    lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 2: Multi-Step Conservation (Reachability)
   ═══════════════════════════════════════════════════════════════════════════

   Lifts [token_monotone_step] across the reflexive-transitive closure
   [ca_reachable]. The base case [car_refl] gives [count S <= count S]
   trivially; the inductive [car_step] case chains the per-step decrease
   from [token_monotone_step] with the inductive hypothesis on the
   remainder of the reduction sequence.                                     *)

Theorem token_monotone_reachable : forall S S',
  ca_reachable S S' ->
  system_token_count S' <= system_token_count S.
Proof.
  intros S S' Hreach.
  induction Hreach as [S0 | S1 S2 S3 Hstep Hreach' IH].
  - (* car_refl: empty sequence, count is unchanged. *)
    lia.
  - (* car_step: S1 ⤳ S2 and S2 ⤳* S3.
                 IH : count S3 <= count S2
       Hstep gives count S2 <= count S1 via token_monotone_step,
       so by transitivity count S3 <= count S1. *)
    apply token_monotone_step in Hstep.
    lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 3: Exact Per-Rule Decrease
   ═══════════════════════════════════════════════════════════════════════════

   The five lemmas below pin down the exact amount by which the token
   count drops on each individual rule. They are stronger than
   [token_monotone_step] in that they give an equality rather than an
   inequality, but each is dispatched by [simpl; lia] because the rule's
   source and target have closed-form token counts.                         *)

Lemma rule1_decreases_by_one : forall x P Q s t,
  system_token_count
    (SPar (SSigned (PPar (PInput x P) (POutput x Q)) s)
          (SToken (TGate s t)))
  = 1 + system_token_count
    (SPar (SSigned (subst_proc P 0 (Quote Q)) s)
          (SToken t)).
Proof.
  intros. simpl. lia.
Qed.

Lemma rule2_decreases_by_two : forall x P Q s1 s2 t1 t2,
  system_token_count
    (SPar (SPar (SSigned (PPar (PInput x P) (POutput x Q)) (SAnd s1 s2))
                (SToken (TGate s1 t1)))
          (SToken (TGate s2 t2)))
  = 2 + system_token_count
    (SPar (SPar (SSigned (subst_proc P 0 (Quote Q)) (SAnd s1 s2))
                (SToken t1))
          (SToken t2)).
Proof.
  intros. simpl. lia.
Qed.

Lemma rule3_decreases_by_one : forall x P Q s1 s2 t,
  system_token_count
    (SPar (SSigned (PPar (PInput x P) (POutput x Q)) (SAnd s1 s2))
          (SToken (TGate (SAnd s1 s2) t)))
  = 1 + system_token_count
    (SPar (SSigned (subst_proc P 0 (Quote Q)) (SAnd s1 s2))
          (SToken t)).
Proof.
  intros. simpl. lia.
Qed.

Lemma rule4_decreases_by_one : forall x P Q s1 s2 t,
  system_token_count
    (SPar (SPar (SSigned (PInput x P) s1)
                (SSigned (POutput x Q) s2))
          (SToken (TGate (SAnd s1 s2) t)))
  = 1 + system_token_count
    (SPar (SSigned (subst_proc P 0 (Quote Q)) (SAnd s1 s2))
          (SToken t)).
Proof.
  intros. simpl. lia.
Qed.

Lemma rule5_decreases_by_two : forall x P Q s1 s2 t1 t2,
  system_token_count
    (SPar (SPar (SPar (SSigned (PInput x P) s1)
                      (SSigned (POutput x Q) s2))
                (SToken (TGate s1 t1)))
          (SToken (TGate s2 t2)))
  = 2 + system_token_count
    (SPar (SPar (SSigned (subst_proc P 0 (Quote Q)) (SAnd s1 s2))
                (SToken t1))
          (SToken t2)).
Proof.
  intros. simpl. lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 4: Exact-Decrease Theorem (the conservation invariant)
   ═══════════════════════════════════════════════════════════════════════════

   The headline theorem: every cost-accounted reduction step consumes a
   STRICTLY POSITIVE amount of fuel. Combined with non-negativity of
   token counts, this gives a termination measure for cost-accounted
   reductions: no infinite reduction sequence is possible from a
   finite-fuel system.

   The proof case-splits on the rule and uses the per-rule decrease
   lemmas. For the contextual closure cases (ca_par_l, ca_par_r), the
   inductive hypothesis carries the existence of the consumed quantum
   through the parallel composition.                                       *)

Theorem token_consumed_per_step : forall S S',
  ca_step S S' ->
  exists k, k > 0 /\ system_token_count S = k + system_token_count S'.
Proof.
  intros S S' Hstep.
  induction Hstep.
  - (* ca_rule1: decreases by 1 *)
    exists 1. split; [lia |]. simpl. lia.
  - (* ca_rule2: decreases by 2 *)
    exists 2. split; [lia |]. simpl. lia.
  - (* ca_rule3: decreases by 1 *)
    exists 1. split; [lia |]. simpl. lia.
  - (* ca_rule4: decreases by 1 *)
    exists 1. split; [lia |]. simpl. lia.
  - (* ca_rule5: decreases by 2 *)
    exists 2. split; [lia |]. simpl. lia.
  - (* ca_par_l: lift the existential through the parallel context *)
    destruct IHHstep as [k [Hk Heq]].
    exists k. split; [exact Hk |]. simpl. lia.
  - (* ca_par_r: symmetric *)
    destruct IHHstep as [k [Hk Heq]].
    exists k. split; [exact Hk |]. simpl. lia.
Qed.

(* Corollary: cost-accounted reduction is strictly decreasing on the
   token count, hence well-founded (no infinite reductions). *)
Corollary token_strictly_decreases : forall S S',
  ca_step S S' ->
  system_token_count S' < system_token_count S.
Proof.
  intros S S' Hstep.
  apply token_consumed_per_step in Hstep.
  destruct Hstep as [k [Hk Heq]].
  lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 5: WD-D2 Acceptance-Settlement Conservation (C↔D bridge)
   ═══════════════════════════════════════════════════════════════════════════

   The block-assembly acceptance gate admits a per-signature group of
   deployments and then SETTLES the per-signature supply pool [Σ⟦s⟧] by
   subtracting the SUM of the admitted deployments' demands [ΣΔ_admitted]
   (cost-accounted-rho §7.7; supply-realization handoff Decision 4c). The
   realized form is an authenticated SystemVault reservation or located-stack
   consumption settled exactly once after admitted execution.

   Here we prove the conservation law for that settlement at the balance level:
   the post-settlement balance plus the debited amount equals the pre-settlement
   balance — no fuel is created or destroyed by the settlement; the tokens that
   leave the pool EXACTLY equal the admitted demand. This is the [TokenConservation]
   counterpart, at the supply-balance layer, of the [system_token_count]
   monotone-decrease theorem above (which conserves at the running-process layer):
   together they pin "consumed = Δ_s" (the per-step decrease) AND "post = pre − ΣΔ"
   (the settlement debit) as the two faces of one conserved quantity.            *)

(* The total admitted demand of a group: the sum of its per-deployment demands,
   in canonical order. (Demands are non-negative; modeled as [nat].) *)
Fixpoint admitted_demand_sum (ds : list nat) : nat :=
  match ds with
  | nil => 0
  | d :: ds' => d + admitted_demand_sum ds'
  end.

(* The post-settlement supply balance: pre-balance minus the total admitted
   demand. ([nat] truncated subtraction; the gate guarantees [ΣΔ ≤ pre], so under
   that hypothesis the subtraction is exact — see [settlement_conserves]). *)
Definition settle_balance (pre : nat) (ds : list nat) : nat :=
  pre - admitted_demand_sum ds.

(* [settlement_conserves]: under the gate's funding guarantee [ΣΔ_admitted ≤ pre]
   (which the acceptance gate enforces — it admits only a prefix whose cumulative
   demand fits the effective supply, and the underflow-guarded [checked_sub] would
   reject otherwise), the post-settlement balance plus the debited total EQUALS the
   pre-balance: [post + ΣΔ = pre], i.e. [post = pre − ΣΔ] with the subtraction
   exact. No fuel is created or destroyed by the acceptance settlement. *)
Theorem settlement_conserves :
  forall (pre : nat) (ds : list nat),
    admitted_demand_sum ds <= pre ->
    settle_balance pre ds + admitted_demand_sum ds = pre.
Proof.
  intros pre ds Hle. unfold settle_balance. lia.
Qed.

(* [accept_commit_conserves] (supply-realization handoff Decision 8,
   [TokenConservation.v] obligation "accept_commit_conserves"): the headline
   statement of the settlement law — the post-state supply balance is EXACTLY the
   pre-state balance minus the sum of the admitted deployments' demands, and that
   debited sum is EXACTLY the admitted demand total (which "= Σ reconcile.consumed"
   at the runtime, by the per-deployment "consumed = Δ_s" bridge that
   [replay_cost_mismatch] guards). Stated as the conjunction the C↔D bridge
   requires: [post = pre − ΣΔ_admitted] ∧ [ΣΔ_admitted = Σ of the admitted demands]. *)
Theorem accept_commit_conserves :
  forall (pre : nat) (ds : list nat),
    admitted_demand_sum ds <= pre ->
    settle_balance pre ds = pre - admitted_demand_sum ds
    /\ pre - settle_balance pre ds = admitted_demand_sum ds.
Proof.
  intros pre ds Hle. unfold settle_balance. split; lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 6: Native SystemVault fee transfer conserves canonical REV
   ═══════════════════════════════════════════════════════════════════════════

   The paper writes FeeExtract as a client-signature token sent toward the
   validator. F1R3node realizes both sides as balances owned by canonical
   SystemVault addresses. Settlement atomically debits the reserved client
   vault and credits the proposing validator's vault. There is no intermediate
   protocol fee ledger and no mandatory exchange step. The separately blessed
   Exchange contract remains an ordinary optional market operation. *)

Record fee_ledger : Type := {
  client_vault : nat;
  proposer_vault : nat
}.

Definition fee_transfer (l : fee_ledger) (f : nat) : fee_ledger :=
  {| client_vault := client_vault l - f;
     proposer_vault := proposer_vault l + f |}.

Definition fee_ledger_total (l : fee_ledger) : nat :=
  client_vault l + proposer_vault l.

Theorem fee_transfer_conserves : forall l f,
  f <= client_vault l ->
  fee_ledger_total (fee_transfer l f) = fee_ledger_total l.
Proof.
  intros l f Hf. unfold fee_ledger_total, fee_transfer. simpl. lia.
Qed.

Theorem fee_recipient_credit_eq_client_debit : forall l f,
  f <= client_vault l ->
  client_vault l - client_vault (fee_transfer l f)
    = proposer_vault (fee_transfer l f) - proposer_vault l.
Proof.
  intros l f Hf. unfold fee_transfer. simpl. lia.
Qed.

Theorem fee_transfer_zero_is_noop : forall l,
  fee_transfer l 0 = l.
Proof.
  intros [client proposer]. unfold fee_transfer. simpl. f_equal; lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 7: #12 — Compound (Split/Join) MULTI-POOL settlement conservation
   ═══════════════════════════════════════════════════════════════════════════

   The Section-5 settlement law [settlement_conserves] covers the SINGLE-pool
   debit ([post = pre − ΣΔ]) — the common single-signer shape. This section adds
   the conservation law for the COMPOUND ([Sig::And s₁ s₂]) debit, where one
   admitted compound group settles across THREE pools at once (spec §3.6 Rule 2 +
   Rule 4, tex 677-728: a compound-signed COMM consumes ONE token from each
   COMPONENT pool, OR one token from the combined pool; App. A Split/Join,
   tex 2020-2245). The realized form
   (casper/.../util/rholang/acceptance.rs::compute_settlement_debits) splits the
   group's cumulative admitted demand [k] COMBINED-POOL-FIRST:

     draw_compound = min(k, Σ⟦compound⟧)
     draw_pair     = k − draw_compound        (≤ min(Σ⟦s₁⟧, Σ⟦s₂⟧) by admission)
     Σ⟦compound⟧ −= draw_compound ; Σ⟦s₁⟧ −= draw_pair ; Σ⟦s₂⟧ −= draw_pair

   Two faces of the conserved quantity are proven here at the balance layer:
   (a) underflow-safety — each of the three post-balances stays [≥ 0]; and
   (b) conservation — the three post-balances plus the tokens drawn EXACTLY equal
   the three pre-balances. As with the [system_token_count] decrease theorems
   (Section 1), the BRIDGE is that the [draw_compound·1 + draw_pair·2] total tokens
   matches the two-token-per-compound-COMM semantics: drawing the matched
   COMPONENT pair costs two tokens (one per component, [rule2_decreases_by_two] /
   [rule5_decreases_by_two]), and drawing the COMBINED pool costs one
   ([rule4_decreases_by_one] / [rule3_decreases_by_one]).

   These are [Nat]/[lia]-provable; the only hypotheses are exactly the admission
   bounds the Rust gate enforces ([draw_compound ≤ Σ_comp] from
   [k.min(sigma_compound)], and [draw_pair ≤ min Σ₁ Σ₂] from the effective-supply
   admission [k ≤ Σ_compound + min(Σ₁,Σ₂)] combined with the combined-pool-first
   split). *)

(* The total tokens DRAWN by a compound settlement: one per combined-pool unit,
   TWO per component-pair unit (the matched pair debits BOTH [Σ⟦s₁⟧] and [Σ⟦s₂⟧]).
   This is the [draw_compound·1 + draw_pair·2] of the Rust debit and the
   Rule-4 (combined, 1 token) / Rule-2 (split pair, 2 tokens) bridge. *)
Definition compound_tokens_drawn (draw_compound draw_pair : nat) : nat :=
  draw_compound + 2 * draw_pair.

(* [compound_split_debit_conserves] (#12 core): under the admission bounds
   [draw_compound ≤ Σ_comp] and [draw_pair ≤ min Σ₁ Σ₂], the three-pool compound
   settlement is (a) UNDERFLOW-SAFE — every post-balance is [≥ 0] (trivially in
   [nat], so stated as the EXACT post-balance value, with the subtraction not
   truncating, which IS the [≥ 0]-with-exact-debit content the [checked_sub]
   backstop guarantees); and (b) CONSERVING — the three post-balances plus the
   tokens drawn equal the three pre-balances. No fuel is created or destroyed by
   the compound multi-pool debit. *)
Theorem compound_split_debit_conserves :
  forall (sigma_comp sigma1 sigma2 draw_compound draw_pair : nat),
    draw_compound <= sigma_comp ->
    draw_pair <= Nat.min sigma1 sigma2 ->
    (* (a) underflow-safety: each post-balance is the exact (non-truncating)
       difference, hence [≥ 0] and the debited amount is exactly the draw. *)
    (sigma_comp - draw_compound) + draw_compound = sigma_comp /\
    (sigma1 - draw_pair) + draw_pair = sigma1 /\
    (sigma2 - draw_pair) + draw_pair = sigma2 /\
    (* (b) conservation: post-balances + tokens-drawn = pre-balances. *)
    (sigma_comp - draw_compound) + (sigma1 - draw_pair) + (sigma2 - draw_pair)
      + compound_tokens_drawn draw_compound draw_pair
      = sigma_comp + sigma1 + sigma2.
Proof.
  intros sigma_comp sigma1 sigma2 draw_compound draw_pair Hc Hp.
  unfold compound_tokens_drawn.
  (* [draw_pair ≤ min σ₁ σ₂] gives [draw_pair ≤ σ₁] and [draw_pair ≤ σ₂]. *)
  assert (Hp1 : draw_pair <= sigma1) by lia.
  assert (Hp2 : draw_pair <= sigma2) by lia.
  repeat split; lia.
Qed.

(* The underflow-safety face stated directly as the three [≥ 0] inequalities the
   spec's funding obligation guarantees (every settled pool ends non-negative).
   In [nat] these hold unconditionally, but pairing them with the admission
   bounds documents that the EXACT (non-truncating) difference is what the Rust
   [checked_sub] computes — an over-draw would underflow and reject the block. *)
Corollary compound_split_debit_no_underflow :
  forall (sigma_comp sigma1 sigma2 draw_compound draw_pair : nat),
    draw_compound <= sigma_comp ->
    draw_pair <= Nat.min sigma1 sigma2 ->
    sigma_comp - draw_compound >= 0 /\
    sigma1 - draw_pair >= 0 /\
    sigma2 - draw_pair >= 0 /\
    (* and the exact debited amounts recover the pre-balances (no truncation): *)
    sigma_comp = (sigma_comp - draw_compound) + draw_compound /\
    sigma1 = (sigma1 - draw_pair) + draw_pair /\
    sigma2 = (sigma2 - draw_pair) + draw_pair.
Proof.
  intros sigma_comp sigma1 sigma2 draw_compound draw_pair Hc Hp.
  assert (Hp1 : draw_pair <= sigma1) by lia.
  assert (Hp2 : draw_pair <= sigma2) by lia.
  repeat split; lia.
Qed.

(* ─── Multi-pool generalization: a LIST of (pre, draw) settlements ────────────

   A block may settle MANY pools at once (every admitted group + every compound
   component). The cross-group residual ledger (acceptance.rs) keeps the SUMMED
   draw on each distinct pool [≤] its pre-state balance, so each pool's net
   (pre, draw) pair independently satisfies [draw ≤ pre]. Conservation then lifts
   to the whole block: the sum of post-balances plus the sum of draws equals the
   sum of pre-balances. The 3-pool [compound_split_debit_conserves] is the
   required core; this list form shows it composes across an arbitrary number of
   pools (the block-level settlement-conservation statement). *)

(* Sum of pre-state balances over a list of (pre, draw) pool settlements. *)
Fixpoint settlement_pre_sum (ps : list (nat * nat)) : nat :=
  match ps with
  | nil => 0
  | (pre, _) :: ps' => pre + settlement_pre_sum ps'
  end.

(* Sum of tokens drawn over the settlements. *)
Fixpoint settlement_draw_sum (ps : list (nat * nat)) : nat :=
  match ps with
  | nil => 0
  | (_, draw) :: ps' => draw + settlement_draw_sum ps'
  end.

(* Sum of post-state balances ([pre − draw] per pool). *)
Fixpoint settlement_post_sum (ps : list (nat * nat)) : nat :=
  match ps with
  | nil => 0
  | (pre, draw) :: ps' => (pre - draw) + settlement_post_sum ps'
  end.

(* The per-pool admission bound holds for EVERY pool in the list: each pool's
   drawn amount does not exceed its pre-state balance (the cross-group residual
   ledger's invariant). *)
Definition all_draws_within (ps : list (nat * nat)) : Prop :=
  Forall (fun p => snd p <= fst p) ps.

(* [multi_settlement_conserves]: under the per-pool admission bound, the
   block-level settlement is CONSERVING — [Σ post + Σ draws = Σ pre]. By list
   induction; each cons-cell discharges its own [pre − draw + draw = pre] via the
   head bound, and the tail by the inductive hypothesis. This is the list
   composition of [compound_split_debit_conserves] (whose three pools are three
   such (pre, draw) entries: [(Σ_comp, draw_compound)], [(Σ₁, draw_pair)],
   [(Σ₂, draw_pair)]). *)
Theorem multi_settlement_conserves :
  forall (ps : list (nat * nat)),
    all_draws_within ps ->
    settlement_post_sum ps + settlement_draw_sum ps = settlement_pre_sum ps.
Proof.
  intros ps Hwithin.
  induction ps as [| [pre draw] ps' IH]; cbn.
  - reflexivity.
  - (* head bound [draw ≤ pre] from the [Forall], tail by IH. *)
    inversion Hwithin as [| p ps'' Hhead Htail Heq]; subst.
    cbn in Hhead.
    specialize (IH Htail).
    lia.
Qed.

(* Bridge corollary: the 3-pool compound debit is an INSTANCE of the list-level
   block settlement conservation. Packaging the compound's three pools as the
   list [(Σ_comp, draw_compound); (Σ₁, draw_pair); (Σ₂, draw_pair)] and applying
   [multi_settlement_conserves] yields the same conserved identity (modulo the
   [2·draw_pair] regrouping, since the pair-draw appears in TWO list entries —
   one per component — which is exactly the [compound_tokens_drawn] two-token
   accounting). This ties the focused 3-pool core to the general block law. *)
Corollary compound_debit_is_block_settlement_instance :
  forall (sigma_comp sigma1 sigma2 draw_compound draw_pair : nat),
    draw_compound <= sigma_comp ->
    draw_pair <= Nat.min sigma1 sigma2 ->
    let ps := (sigma_comp, draw_compound)
                :: (sigma1, draw_pair)
                :: (sigma2, draw_pair) :: nil in
    settlement_post_sum ps + settlement_draw_sum ps = settlement_pre_sum ps /\
    settlement_draw_sum ps = compound_tokens_drawn draw_compound draw_pair.
Proof.
  intros sigma_comp sigma1 sigma2 draw_compound draw_pair Hc Hp ps.
  assert (Hwithin : all_draws_within ps).
  { unfold ps, all_draws_within.
    repeat constructor; cbn; lia. }
  split.
  - apply multi_settlement_conserves; exact Hwithin.
  - unfold ps, settlement_draw_sum, compound_tokens_drawn. cbn. lia.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 8: G3 (DR-135) — the owner share of a compound owner
   ═══════════════════════════════════════════════════════════════════════════

   Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7):
   design S3 of step 5 replaces Rule 3 (f1r3lang-cost-accounting.tex,
   F:297: "A wallet located at the compound signature itself pays once if
   it holds REV at the start of the block; otherwise each component pays").
   A compound owner s_1 ⊗ ... ⊗ s_n pays its share of a COMM in one of two
   ways, and never in part. The way depends only on its joint wallet at the
   pre-state R of the block:
     Rule 3: the joint wallet holds REV at R (it is funded). The vault pays
             one part, share / n, once, if it fits. Otherwise the share is
             a shortfall. A funded vault never falls back to Rule 2.
     Rule 2: the joint wallet holds no REV at R. Each atom purse pays
             share / n, if every atom purse fits. Otherwise the share is a
             shortfall.
   A shortfall draws nothing (Option 2 of G3). The meter counts the share
   of a compound region in leaf units, one per atom
   (native_phlo_rules/execution.rs), so the share is n * b for a per-atom
   share b, and one part is b (share_part_is_per_atom).

   Literate form of the draw under S3 (owner_compound_draw_s3):
     ⟨draw of a compound owner under S3⟩ ≡
       b ← share / n
       if the joint wallet holds REV at R:   -- Rule 3, once
         if b ≤ vault:
           draw b from the vault
         else:
           draw nothing                      -- a shortfall
       else if every atom purse holds b:     -- Rule 2, the split tokens
         draw b from each atom purse
       else:
         draw nothing                        -- a shortfall

   The text before S3 follows. It describes the rule that
   owner_compound_draw keeps for the controls. It was:

   Design v2 R4 and amendment A3 (P1 sec:rewrites, Rules 2 and 3): a
   compound owner s_1 ⊗ ... ⊗ s_n pays its share of a COMM in one of two
   ways, and never in part.
     Rule 3: the compound vault pays the whole share if it fits.
     Rule 2: else each atom purse pays share / n, if every atom purse fits.
     Else the charge does not fit, and nothing is drawn (Option 2 of G3).
   The meter counts the share of a compound region in leaf units, one per
   atom (native_phlo_rules/execution.rs), so the share is n * b for a
   per-atom share b, and Rule 2 draws exactly b from each atom purse.

   Literate form of the draw (owner_compound_draw):
     ⟨draw of a compound owner⟩ ≡
       charge ← n * b
       if charge ≤ vault:                    -- Rule 3, the combined token
         draw charge from the vault
       else if every atom purse holds b:     -- Rule 2, the split tokens
         draw b from each atom purse
       else:
         draw nothing                        -- the interaction does not fire

   The authority side reuses compound_cell_cannot_be_weakened
   (AuthorityPresentation): a lane of one atom cannot present the cell of a
   compound vault, and a Rule 2 draw from fewer atom purses than the
   compound has atoms is no exact cover of the compound. *)

(* Added by G3 (DR-135). *)
From Stdlib Require Import Arith.PeanoNat.
From CostAccountedRho Require Import AuthorityPresentation.
From CostAccountedRho Require Import RotatingMonetaryAllocation.

(* The share of a compound owner: one per-atom share for each atom. *)
Definition owner_charge (atoms : list nat) (per_atom : nat) : nat :=
  length atoms * per_atom.

Inductive owner_draw : Type :=
| VaultPays (vault_draw : nat)
| AtomsPay (atom_draws : list nat)
| DoesNotFit.

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): this
   is the rule before S3 (design v2 R4 and A3). The controls
   nc_max_min_share_breaks_rule2 and nc_old_rule3_breaks_s3 use it. *)
Definition owner_compound_draw
  (vault : nat) (atoms : list nat) (per_atom : nat) : owner_draw :=
  if Nat.leb (owner_charge atoms per_atom) vault
  then VaultPays (owner_charge atoms per_atom)
  else if forallb (fun balance => Nat.leb per_atom balance) atoms
       then AtomsPay (map (fun _ => per_atom) atoms)
       else DoesNotFit.

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): the
   funded predicate of S3. The joint wallet of a compound owner is funded when
   it holds REV at the pre-state R of the block. This is the gate's predicate,
   a nonzero balance (casper gate.rs, resolve_joint_wallets; v6/meter.rs,
   funded_marks). It depends on the balance at R alone. *)
Definition joint_wallet_funded (balance_at_r : nat) : bool :=
  negb (Nat.eqb balance_at_r 0).

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): the draw
   of a compound owner under S3 (the compound arm of Allocation::share,
   owner_funding.rs). [funded] is the funded bit, [vault] and [atoms] are the
   remaining budgets of the vault and of the atom purses, and [per_atom] is
   one part, s.amount / s.units (share_part_is_per_atom). *)
Definition owner_compound_draw_s3
  (funded : bool) (vault : nat) (atoms : list nat) (per_atom : nat)
  : owner_draw :=
  if funded
  then if Nat.leb per_atom vault then VaultPays per_atom else DoesNotFit
  else if forallb (fun balance => Nat.leb per_atom balance) atoms
       then AtomsPay (map (fun _ => per_atom) atoms)
       else DoesNotFit.

Lemma equal_shares_sum :
  forall (atoms : list nat) per_atom,
    admitted_demand_sum (map (fun _ => per_atom) atoms)
      = owner_charge atoms per_atom.
Proof.
  intros atoms per_atom.
  unfold owner_charge.
  induction atoms as [| atom rest IH]; simpl; [reflexivity |].
  rewrite IH.
  lia.
Qed.

Lemma forallb_le_iff :
  forall (atoms : list nat) per_atom,
    forallb (fun balance => Nat.leb per_atom balance) atoms = true <->
    Forall (fun balance => per_atom <= balance) atoms.
Proof.
  intros atoms per_atom.
  rewrite forallb_forall, Forall_forall.
  split; intros fits balance member; specialize (fits balance member).
  - now apply Nat.leb_le.
  - now apply Nat.leb_le.
Qed.

Lemma equal_shares_never_overdraw :
  forall (atoms : list nat) per_atom,
    Forall (fun balance => per_atom <= balance) atoms ->
    Forall2 Nat.le (map (fun _ => per_atom) atoms) atoms.
Proof.
  intros atoms per_atom fits.
  induction fits as [| atom rest fits_atom fits_rest IH]; simpl.
  - constructor.
  - constructor; assumption.
Qed.

(* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): the
   statement is restated for S3. S5-R's part 1 changed Allocation::share:
   Rule 3 takes one part, s.amount / s.units, once; it applies exactly when
   the joint wallet holds REV at R and never falls back to Rule 2; Rule 2
   applies only when the joint wallet holds no REV at R. The statement below
   describes the rule before S3: the vault pays the whole share, and a vault
   that cannot pay it falls back to Rule 2 (nc_old_rule3_breaks_s3). It was:
(* owner_compound_share_exact: the draw of a compound owner is Rule 3 when
   the vault holds the whole share. Otherwise it is Rule 2 when every atom
   purse holds its per-atom share: the atom draws are equal, sum to the
   share, and never overdraw. Otherwise nothing is drawn. *)
Theorem owner_compound_share_exact :
  forall vault atoms per_atom,
    (owner_charge atoms per_atom <= vault ->
       owner_compound_draw vault atoms per_atom
         = VaultPays (owner_charge atoms per_atom)) /\
    (vault < owner_charge atoms per_atom ->
       Forall (fun balance => per_atom <= balance) atoms ->
       owner_compound_draw vault atoms per_atom
         = AtomsPay (map (fun _ => per_atom) atoms) /\
       admitted_demand_sum (map (fun _ => per_atom) atoms)
         = owner_charge atoms per_atom /\
       Forall2 Nat.le (map (fun _ => per_atom) atoms) atoms) /\
    (vault < owner_charge atoms per_atom ->
       (exists balance, In balance atoms /\ balance < per_atom) ->
       owner_compound_draw vault atoms per_atom = DoesNotFit).
Proof.
  intros vault atoms per_atom.
  split; [| split].
  - intros fits.
    unfold owner_compound_draw.
    apply Nat.leb_le in fits.
    now rewrite fits.
  - intros short all_fit.
    unfold owner_compound_draw.
    assert (vault_check : Nat.leb (owner_charge atoms per_atom) vault = false)
      by (apply Nat.leb_gt; exact short).
    assert (atoms_check :
      forallb (fun balance => Nat.leb per_atom balance) atoms = true)
      by (apply forallb_le_iff; exact all_fit).
    rewrite vault_check, atoms_check.
    split; [reflexivity |].
    split; [apply equal_shares_sum |].
    apply equal_shares_never_overdraw.
    exact all_fit.
  - intros short [balance [member low]].
    unfold owner_compound_draw.
    assert (vault_check : Nat.leb (owner_charge atoms per_atom) vault = false)
      by (apply Nat.leb_gt; exact short).
    assert (atoms_check :
      forallb (fun balance => Nat.leb per_atom balance) atoms = false).
    { destruct (forallb (fun balance => Nat.leb per_atom balance) atoms)
        eqn:all_fit; [| reflexivity].
      apply forallb_le_iff in all_fit.
      rewrite Forall_forall in all_fit.
      specialize (all_fit balance member).
      lia. }
    rewrite vault_check, atoms_check.
    reflexivity.
Qed.
*)

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): one part
   of the share of a compound owner, s.amount / s.units, is the per-atom
   share. The meter counts the share in leaf units, one per atom, so the
   share is n * b and its units are n. *)
Lemma share_part_is_per_atom :
  forall (atoms : list nat) per_atom,
    atoms <> [] ->
    owner_charge atoms per_atom / length atoms = per_atom.
Proof.
  intros atoms per_atom nonempty.
  unfold owner_charge.
  rewrite Nat.mul_comm.
  apply Nat.div_mul.
  destruct atoms as [| atom rest]; [exfalso; exact (nonempty eq_refl) |].
  discriminate.
Qed.

(* owner_compound_share_exact (S3): when the joint wallet holds REV at R, the
   vault pays one part, or the share is a shortfall. When the joint wallet
   holds no REV at R, every atom purse pays one part: the atom draws are
   equal, sum to the share and never overdraw; or the share is a
   shortfall. *)
Theorem owner_compound_share_exact :
  forall balance_at_r vault atoms per_atom,
    (0 < balance_at_r ->
       (per_atom <= vault ->
          owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
            vault atoms per_atom = VaultPays per_atom) /\
       (vault < per_atom ->
          owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
            vault atoms per_atom = DoesNotFit)) /\
    (balance_at_r = 0 ->
       (Forall (fun balance => per_atom <= balance) atoms ->
          owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
            vault atoms per_atom = AtomsPay (map (fun _ => per_atom) atoms) /\
          admitted_demand_sum (map (fun _ => per_atom) atoms)
            = owner_charge atoms per_atom /\
          Forall2 Nat.le (map (fun _ => per_atom) atoms) atoms) /\
       ((exists balance, In balance atoms /\ balance < per_atom) ->
          owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
            vault atoms per_atom = DoesNotFit)).
Proof.
  intros balance_at_r vault atoms per_atom.
  split.
  - intros funded.
    assert (bit : joint_wallet_funded balance_at_r = true).
    { unfold joint_wallet_funded.
      destruct balance_at_r as [| balance]; [lia | reflexivity]. }
    unfold owner_compound_draw_s3. rewrite bit.
    split.
    + intros fits. apply Nat.leb_le in fits. now rewrite fits.
    + intros short. apply Nat.leb_gt in short. now rewrite short.
  - intros unfunded. subst balance_at_r.
    unfold owner_compound_draw_s3, joint_wallet_funded. cbn [Nat.eqb negb].
    split.
    + intros all_fit.
      assert (atoms_check :
        forallb (fun balance => Nat.leb per_atom balance) atoms = true)
        by (apply forallb_le_iff; exact all_fit).
      rewrite atoms_check.
      split; [reflexivity |].
      split; [apply equal_shares_sum |].
      apply equal_shares_never_overdraw.
      exact all_fit.
    + intros [balance [member low]].
      assert (atoms_check :
        forallb (fun balance => Nat.leb per_atom balance) atoms = false).
      { destruct (forallb (fun balance => Nat.leb per_atom balance) atoms)
          eqn:all_fit; [| reflexivity].
        apply forallb_le_iff in all_fit.
        rewrite Forall_forall in all_fit.
        specialize (all_fit balance member).
        lia. }
      rewrite atoms_check.
      reflexivity.
Qed.

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): Rule 3
   applies only when the joint wallet holds REV at R, and Rule 2 applies only
   when it holds none. A funded vault never falls back to Rule 2. *)
Theorem s3_rule_three_exactly_when_funded :
  forall balance_at_r vault atoms per_atom draw draws,
    (owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
       vault atoms per_atom = VaultPays draw -> 0 < balance_at_r) /\
    (owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
       vault atoms per_atom = AtomsPay draws -> balance_at_r = 0).
Proof.
  intros balance_at_r vault atoms per_atom draw draws.
  unfold owner_compound_draw_s3, joint_wallet_funded.
  destruct balance_at_r as [| balance]; cbn [Nat.eqb negb].
  - split.
    + destruct (forallb (fun balance => Nat.leb per_atom balance) atoms);
        intros contra; discriminate contra.
    + intros _. reflexivity.
  - split.
    + intros _. lia.
    + destruct (Nat.leb per_atom vault); intros contra; discriminate contra.
Qed.

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): the total
   that a draw takes, and the pools of one compound owner with their draws:
   the vault first, then each atom purse. *)
Definition owner_draw_total (draw : owner_draw) : nat :=
  match draw with
  | VaultPays vault_draw => vault_draw
  | AtomsPay atom_draws => admitted_demand_sum atom_draws
  | DoesNotFit => 0
  end.

Definition owner_pools (vault : nat) (atoms : list nat) (draw : owner_draw)
  : list (nat * nat) :=
  match draw with
  | VaultPays vault_draw =>
      (vault, vault_draw) :: map (fun balance => (balance, 0)) atoms
  | AtomsPay atom_draws => (vault, 0) :: combine atoms atom_draws
  | DoesNotFit => (vault, 0) :: map (fun balance => (balance, 0)) atoms
  end.

Lemma untouched_pools_sums :
  forall (atoms : list nat),
    settlement_pre_sum (map (fun balance => (balance, 0)) atoms)
      = admitted_demand_sum atoms /\
    settlement_draw_sum (map (fun balance => (balance, 0)) atoms) = 0 /\
    all_draws_within (map (fun balance => (balance, 0)) atoms).
Proof.
  intros atoms.
  induction atoms as [| atom rest IH]; cbn.
  - split; [reflexivity |]. split; [reflexivity |]. constructor.
  - destruct IH as [pre_sum [draw_sum within]].
    split; [lia |]. split; [lia |].
    constructor; [cbn; lia | exact within].
Qed.

Lemma rule2_pools_sums :
  forall (atoms : list nat) per_atom,
    Forall (fun balance => per_atom <= balance) atoms ->
    settlement_pre_sum (combine atoms (map (fun _ => per_atom) atoms))
      = admitted_demand_sum atoms /\
    settlement_draw_sum (combine atoms (map (fun _ => per_atom) atoms))
      = owner_charge atoms per_atom /\
    all_draws_within (combine atoms (map (fun _ => per_atom) atoms)).
Proof.
  intros atoms per_atom fits.
  unfold owner_charge.
  induction fits as [| atom rest fits_atom fits_rest IH]; cbn.
  - split; [reflexivity |]. split; [reflexivity |]. constructor.
  - destruct IH as [pre_sum [draw_sum within]].
    split; [lia |]. split; [lia |].
    constructor; [cbn; lia | exact within].
Qed.

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): the pools
   of an S3 draw. No pool is overdrawn, the pre-balances are the vault and
   the atom purses, and the draws sum to the total of the draw: one part
   under Rule 3, the share under Rule 2 and nothing on a shortfall. *)
Lemma owner_pools_shape :
  forall funded vault atoms per_atom,
    let draw := owner_compound_draw_s3 funded vault atoms per_atom in
    all_draws_within (owner_pools vault atoms draw) /\
    settlement_pre_sum (owner_pools vault atoms draw)
      = vault + admitted_demand_sum atoms /\
    settlement_draw_sum (owner_pools vault atoms draw)
      = owner_draw_total draw /\
    owner_draw_total draw
      = match draw with
        | VaultPays _ => per_atom
        | AtomsPay _ => owner_charge atoms per_atom
        | DoesNotFit => 0
        end.
Proof.
  intros funded vault atoms per_atom.
  cbv zeta.
  pose proof (untouched_pools_sums atoms) as [u_pre [u_draw u_within]].
  unfold owner_compound_draw_s3.
  destruct funded.
  - destruct (Nat.leb per_atom vault) eqn:fits.
    + apply Nat.leb_le in fits.
      cbn [owner_pools owner_draw_total settlement_pre_sum
           settlement_draw_sum].
      split; [constructor; [cbn; lia | exact u_within] |].
      split; [lia |]. split; lia.
    + cbn [owner_pools owner_draw_total settlement_pre_sum
           settlement_draw_sum].
      split; [constructor; [cbn; lia | exact u_within] |].
      split; [lia |]. split; lia.
  - destruct (forallb (fun balance => Nat.leb per_atom balance) atoms)
      eqn:all_fit.
    + apply forallb_le_iff in all_fit.
      pose proof (rule2_pools_sums atoms per_atom all_fit)
        as [r_pre [r_draw r_within]].
      cbn [owner_pools owner_draw_total settlement_pre_sum
           settlement_draw_sum].
      rewrite equal_shares_sum.
      split; [constructor; [cbn; lia | exact r_within] |].
      split; [lia |]. split; lia.
    + cbn [owner_pools owner_draw_total settlement_pre_sum
           settlement_draw_sum].
      split; [constructor; [cbn; lia | exact u_within] |].
      split; [lia |]. split; lia.
Qed.

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7):
   conservation and exactness of S3. With the bit of the joint wallet at R,
   the draw never overdraws a pool, the post-balances and the draws sum to
   the pre-balances (multi_settlement_conserves), and the draw takes exactly
   one part under Rule 3, exactly the share under Rule 2 and nothing on a
   shortfall. *)
Theorem owner_compound_s3_conserves :
  forall balance_at_r vault atoms per_atom,
    let draw := owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
                  vault atoms per_atom in
    let pools := owner_pools vault atoms draw in
    all_draws_within pools /\
    settlement_pre_sum pools = vault + admitted_demand_sum atoms /\
    settlement_post_sum pools + settlement_draw_sum pools
      = vault + admitted_demand_sum atoms /\
    settlement_draw_sum pools = owner_draw_total draw /\
    owner_draw_total draw
      = match draw with
        | VaultPays _ => per_atom
        | AtomsPay _ => owner_charge atoms per_atom
        | DoesNotFit => 0
        end.
Proof.
  intros balance_at_r vault atoms per_atom.
  cbv zeta.
  pose proof (owner_pools_shape (joint_wallet_funded balance_at_r)
                vault atoms per_atom) as shape.
  cbv zeta in shape.
  destruct shape as [within [pre_sum [draw_sum total]]].
  split; [exact within |].
  split; [exact pre_sum |].
  split.
  - rewrite <- pre_sum. apply multi_settlement_conserves. exact within.
  - split; [exact draw_sum | exact total].
Qed.

(* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, K7): the
   control. The rule before S3 (owner_compound_draw) breaks the new statement
   for a funded vault: the vault pays the whole share, 2 parts, where S3
   takes one part; and a funded vault that cannot pay the whole share falls
   back to Rule 2, where S3 makes the share a shortfall. *)
Theorem nc_old_rule3_breaks_s3 :
  let atoms := [1; 1] in
  joint_wallet_funded 1 = true /\
  owner_compound_draw 2 atoms 1 = VaultPays 2 /\
  owner_compound_draw_s3 (joint_wallet_funded 1) 2 atoms 1 = VaultPays 1 /\
  owner_compound_draw 0 atoms 1 = AtomsPay [1; 1] /\
  owner_compound_draw_s3 (joint_wallet_funded 1) 0 atoms 1 = DoesNotFit /\
  ~ (forall vault,
       owner_compound_draw vault atoms 1
         = owner_compound_draw_s3 (joint_wallet_funded 1) vault atoms 1).
Proof.
  cbv zeta.
  split; [reflexivity |].
  split; [reflexivity |].
  split; [reflexivity |].
  split; [reflexivity |].
  split; [reflexivity |].
  intros same.
  specialize (same 2).
  vm_compute in same.
  discriminate same.
Qed.

Lemma singleton_cells_atoms :
  forall {atom : Type} (signers : list atom),
    presentation_atoms (map (fun signer => [signer]) signers) = signers.
Proof.
  intros atom signers.
  unfold presentation_atoms.
  induction signers as [| signer rest IH]; simpl; [reflexivity |].
  now rewrite IH.
Qed.

(* A lane of one atom presents one atom. The cell of a compound vault needs
   all of its atoms, so the lane cannot present it
   (compound_cell_cannot_be_weakened). *)
Theorem single_signature_lane_never_draws_compound_vault :
  forall {atom : Type} (signers : list atom) (lane : atom),
    2 <= length signers ->
    ~ exact_cover signers [[lane]].
Proof.
  intros atom signers lane compound covered.
  apply (compound_cell_cannot_be_weakened signers [[lane]] covered).
  unfold presentation_atoms.
  simpl.
  lia.
Qed.

(* A Rule 2 draw from fewer atom purses than the compound has atoms is no
   exact cover of the compound (compound_cell_cannot_be_weakened), so Rule 2
   draws every atom purse or none. *)
Theorem rule2_partial_atom_draw_is_no_cover :
  forall {atom : Type} (signers drawing : list atom),
    length drawing < length signers ->
    ~ exact_cover signers (map (fun signer => [signer]) drawing).
Proof.
  intros atom signers drawing fewer covered.
  apply (compound_cell_cannot_be_weakened signers _ covered).
  rewrite singleton_cells_atoms.
  exact fewer.
Qed.

(* The control: the capped max-min split of RotatingMonetaryAllocation moves
   the share of a short atom to another atom. Two atom purses hold 0 and 10,
   the per-atom share is 2, and the vault is empty. Rule 2 does not fit,
   because the first atom purse cannot pay 2. The max-min split at water
   level 4 still funds the whole share 4 within the capacities
   (funded_residual_plan_pays_exact_obligation), and the second atom pays 4
   instead of 2. *)
Theorem nc_max_min_share_breaks_rule2 :
  let atoms := [0; 10] in
  let draws := residual_debits atoms 4 0 in
  owner_compound_draw 0 atoms 2 = DoesNotFit /\
  monetary_sum draws = owner_charge atoms 2 /\
  Forall2 Nat.le draws atoms /\
  draws = [0; 4] /\
  nth 1 draws 0 <> 2.
Proof.
  cbv zeta.
  pose proof (funded_residual_plan_pays_exact_obligation
                [0; 10] 4 0 4 (Nat.le_0_l _) eq_refl) as [pays within].
  split; [reflexivity |].
  split; [exact pays |].
  split; [exact within |].
  split; [reflexivity |].
  simpl.
  discriminate.
Qed.

(* ─── S3-U and A5: the funded bit of a listed or unlisted vault ─────────────

   Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, S3-U and A5).
   Allocation::share (owner_funding.rs:1778-1819) takes the funded bit of a
   share from the binding. Before S3-U the bit is a mark of the owner table,
   and only a listed purse has a mark (owner_funding.rs:602-612, :809-812).
   So when the table has no room, an unlisted vault whose joint wallet holds
   REV at R falls back to Rule 2 (owner_funding.rs:1206-1219). S3-U (S5-R's
   S3-U design, B1 and B2) gives every vault, listed or unlisted, the bit "the
   joint wallet holds REV at R", from R alone. The model of one compound
   share:
   - unlisted_budget: the budget of an unlisted purse (Allocation::budget,
     owner_funding.rs:997-1015; SA8): the unbounded budget under Lenient
     with room, else 0;
   - compound_share: the compound arm of Allocation::share, with the funded
     bit as a parameter;
   - vault_bit: the bit of S3-U. A listed vault has its mark, which casper
     computes from R (v6/meter.rs, funded_marks). An unlisted vault has the
     read of the source: at R (PreStateR), or, in the control, in the
     evaluating store, which holds the earlier writes of the block
     (EvaluatingStore);
   - transferee_test_or and transferee_test_s3u: A5 (transferee_funded,
     owner_funding.rs:1904-1918), today and under S3-U.
   The TLA+ model CompoundOwnerAllocation.tla checks the same rules over the
   discovery passes of play and the replay. *)

Inductive unlisted_rule : Type :=
| PlayRule
| StrictRule
| LenientRule.

(* The budget of an unlisted purse. Play also notes the purse when the table
   has room. *)
Definition unlisted_budget
  (rule : unlisted_rule) (room_free : bool) (unbounded : nat) : nat :=
  match rule, room_free with
  | LenientRule, true => unbounded
  | _, _ => 0
  end.

(* The remaining budget of the vault in one allocation: the budget of the
   table for a listed vault, else unlisted_budget. *)
Definition vault_budget (listed : bool) (table_budget : nat)
  (rule : unlisted_rule) (room_free : bool) (unbounded : nat) : nat :=
  if listed then table_budget else unlisted_budget rule room_free unbounded.

(* The compound arm of Allocation::share: a share with the funded bit takes
   one part from the vault or is a shortfall; otherwise an unlisted vault
   that can pay one part pays it; otherwise Rule 2. *)
Definition compound_share (bit listed : bool) (vault : nat)
  (atoms : list nat) (per_atom : nat) : owner_draw :=
  if bit
  then if Nat.leb per_atom vault then VaultPays per_atom else DoesNotFit
  else if andb (negb listed) (Nat.leb per_atom vault)
       then VaultPays per_atom
       else if forallb (fun balance => Nat.leb per_atom balance) atoms
            then AtomsPay (map (fun _ => per_atom) atoms)
            else DoesNotFit.

Inductive bit_source : Type :=
| PreStateR
| EvaluatingStore.

(* The funded bit of S3-U. *)
Definition vault_bit (source : bit_source) (listed : bool)
  (balance_at_r balance_live : nat) : bool :=
  if listed
  then joint_wallet_funded balance_at_r
  else match source with
       | PreStateR => joint_wallet_funded balance_at_r
       | EvaluatingStore => joint_wallet_funded balance_live
       end.

(* Today's bit: only a listed vault has the mark. *)
Definition marks_only_bit (listed : bool) (balance_at_r : nat) : bool :=
  andb listed (joint_wallet_funded balance_at_r).

(* With the source at R, the bit is a function of R alone. *)
Lemma vault_bit_from_r :
  forall listed balance_at_r balance_live,
    vault_bit PreStateR listed balance_at_r balance_live
      = joint_wallet_funded balance_at_r.
Proof.
  intros listed balance_at_r balance_live.
  unfold vault_bit.
  destruct listed; reflexivity.
Qed.

(* FundedNeverRuleTwo. With the bit of S3-U, the share of a vault whose joint
   wallet holds REV at R is never paid by its atoms: for a listed and an
   unlisted vault alike, under every rule and room. *)
Theorem funded_never_rule_two :
  forall listed balance_at_r balance_live vault atoms per_atom draws,
    0 < balance_at_r ->
    compound_share (vault_bit PreStateR listed balance_at_r balance_live)
      listed vault atoms per_atom <> AtomsPay draws.
Proof.
  intros listed balance_at_r balance_live vault atoms per_atom draws funded.
  rewrite vault_bit_from_r.
  assert (bit : joint_wallet_funded balance_at_r = true).
  { unfold joint_wallet_funded.
    destruct balance_at_r as [| balance]; [lia | reflexivity]. }
  rewrite bit.
  unfold compound_share.
  destruct (Nat.leb per_atom vault); intros contra; cbn in contra;
    discriminate contra.
Qed.

(* The allocation of S3-U is the rule S3 for a listed vault, and for an
   unlisted vault whose budget cannot pay one part: under Play and Strict,
   and under Lenient with no room, its budget is 0. *)
Theorem s3u_share_meets_s3 :
  forall listed balance_at_r balance_live vault atoms per_atom,
    (listed = true \/ vault < per_atom) ->
    compound_share (vault_bit PreStateR listed balance_at_r balance_live)
      listed vault atoms per_atom
    = owner_compound_draw_s3 (joint_wallet_funded balance_at_r)
        vault atoms per_atom.
Proof.
  intros listed balance_at_r balance_live vault atoms per_atom cases.
  rewrite vault_bit_from_r.
  unfold compound_share, owner_compound_draw_s3.
  destruct (joint_wallet_funded balance_at_r); [reflexivity |].
  destruct cases as [listed_true | short].
  - subst listed. reflexivity.
  - apply Nat.leb_gt in short. rewrite short.
    destruct listed; reflexivity.
Qed.

(* The control UnlistedFallsBackToRuleTwo. With today's bit, the share of an
   unlisted vault whose joint wallet holds REV at R is paid by its atoms
   under Play and Strict, and under Lenient with no room, where S3-U makes it
   a shortfall. *)
Theorem nc_unlisted_falls_back_to_rule_two :
  forall rule,
    (rule <> LenientRule ->
       unlisted_budget rule true 9 = 0) /\
    unlisted_budget rule false 9 = 0 /\
    compound_share (marks_only_bit false 1) false
      (unlisted_budget rule false 9) [1; 1] 1 = AtomsPay [1; 1] /\
    compound_share (vault_bit PreStateR false 1 0) false
      (unlisted_budget rule false 9) [1; 1] 1 = DoesNotFit.
Proof.
  intros rule.
  destruct rule; cbn.
  - split; [intros _; reflexivity |]. repeat split.
  - split; [intros _; reflexivity |]. repeat split.
  - split; [intros not_lenient; exfalso; apply not_lenient; reflexivity |].
    repeat split.
Qed.

(* A5 today (owner_funding.rs:1913-1916): the vault is positive, or the atoms
   are not empty and every atom is positive. *)
Definition transferee_test_or
  (vault_remaining : nat) (atom_remainings : list nat) : bool :=
  orb (negb (Nat.eqb vault_remaining 0))
      (andb (negb (match atom_remainings with [] => true | _ => false end))
            (forallb (fun remaining => negb (Nat.eqb remaining 0))
               atom_remainings)).

(* A5 under S3-U: with the funded bit, the vault must be positive; without
   it, today's test. *)
Definition transferee_test_s3u (bit : bool)
  (vault_remaining : nat) (atom_remainings : list nat) : bool :=
  if bit
  then negb (Nat.eqb vault_remaining 0)
  else transferee_test_or vault_remaining atom_remainings.

(* FundedTransfereeNeedsVault. When the joint wallet holds REV at R, a
   compound transferee passes A5 only with a positive remaining budget of
   the vault, listed or unlisted. *)
Theorem funded_transferee_needs_vault :
  forall listed balance_at_r balance_live vault_remaining atom_remainings,
    0 < balance_at_r ->
    transferee_test_s3u (vault_bit PreStateR listed balance_at_r balance_live)
      vault_remaining atom_remainings = true ->
    0 < vault_remaining.
Proof.
  intros listed balance_at_r balance_live vault_remaining atom_remainings
    funded passes.
  rewrite vault_bit_from_r in passes.
  assert (bit : joint_wallet_funded balance_at_r = true).
  { unfold joint_wallet_funded.
    destruct balance_at_r as [| balance]; [lia | reflexivity]. }
  rewrite bit in passes.
  unfold transferee_test_s3u in passes.
  destruct vault_remaining as [| remaining]; cbn in passes;
    [discriminate passes | lia].
Qed.

(* When the joint wallet holds no REV at R, A5 keeps today's test. *)
Theorem unfunded_transferee_keeps_the_or_test :
  forall listed balance_live vault_remaining atom_remainings,
    transferee_test_s3u (vault_bit PreStateR listed 0 balance_live)
      vault_remaining atom_remainings
    = transferee_test_or vault_remaining atom_remainings.
Proof.
  intros listed balance_live vault_remaining atom_remainings.
  rewrite vault_bit_from_r.
  reflexivity.
Qed.

(* The control FundedTransfereePassesByAtoms. Today's test accepts a
   compound transferee whose joint wallet holds REV at R, with a vault at 0
   and positive atoms. S3-U refuses it. *)
Theorem nc_funded_transferee_passes_by_atoms :
  joint_wallet_funded 1 = true /\
  transferee_test_or 0 [1; 1] = true /\
  transferee_test_s3u (vault_bit PreStateR true 1 0) 0 [1; 1] = false /\
  transferee_test_s3u (vault_bit PreStateR false 1 0) 0 [1; 1] = false.
Proof.
  repeat split.
Qed.

(* ReplayMatchesPlay with the bits of unlisted vaults. Replay re-allocates
   the final pass of play with the recorded table: a grant with Strict and a
   refusal with Lenient (budget_trace.rs:395-407, :536-548). In a final pass
   the vault is listed, or the table has no room: a pass with room that
   consults an unlisted vault notes it, so it is not final (v6/meter.rs,
   relist). Then, with the bit from R, the replay of the share and of A5
   gives the result of play, whatever the evaluating stores of play and of
   replay hold. *)
Theorem replay_bit_from_r_matches_play :
  forall listed balance_at_r live_play live_replay table_budget room_free
         unbounded replay_rule atoms per_atom vault_remaining
         atom_remainings,
    (listed = true \/ room_free = false) ->
    compound_share (vault_bit PreStateR listed balance_at_r live_replay)
      listed
      (vault_budget listed table_budget replay_rule room_free unbounded)
      atoms per_atom
    = compound_share (vault_bit PreStateR listed balance_at_r live_play)
        listed
        (vault_budget listed table_budget PlayRule room_free unbounded)
        atoms per_atom /\
    transferee_test_s3u (vault_bit PreStateR listed balance_at_r live_replay)
      vault_remaining atom_remainings
    = transferee_test_s3u (vault_bit PreStateR listed balance_at_r live_play)
        vault_remaining atom_remainings.
Proof.
  intros listed balance_at_r live_play live_replay table_budget room_free
    unbounded replay_rule atoms per_atom vault_remaining atom_remainings
    final.
  rewrite !vault_bit_from_r.
  split; [| reflexivity].
  unfold vault_budget.
  destruct final as [listed_true | no_room].
  - subst listed. reflexivity.
  - subst room_free.
    destruct listed; [reflexivity |].
    destruct replay_rule; reflexivity.
Qed.

(* The control ReplayReadsLiveBit. R gives the joint wallet no REV, and an
   earlier write of the block funds it. The vault is unlisted, the table has
   no room, and each atom can pay one part. Play reads R and pays by Rule 2.
   A replay that reads the evaluating store takes the vault as funded, and
   its Strict re-allocation of the grant is a shortfall. *)
Theorem nc_replay_reads_live_bit :
  compound_share (vault_bit PreStateR false 0 1) false
    (vault_budget false 0 PlayRule false 9) [1; 1] 1 = AtomsPay [1; 1] /\
  compound_share (vault_bit EvaluatingStore false 0 1) false
    (vault_budget false 0 StrictRule false 9) [1; 1] 1 = DoesNotFit.
Proof.
  split; reflexivity.
Qed.

(* ─── R-18: the transferee of A5 is the purse of the opened region ──────────

   Added by the ca-canary merge of 2026-11-30 (R-18, the arbitration verdict
   of 2026-11-30, section 1, R18-a). The models above check a given
   transferee. This part models how comm_transferee picks it.

   A COMM whose continuation is one signed term runs its body for the
   signer, and A5 asks the signer to keep a positive budget after the COMM
   (comm_transferee, owner_funding.rs:4792-4858). The reducer treats a stack
   body in another way (eval_cost_signed_term, reduce.rs:3481-3537). When
   the signature of a stack names a kind (stack_kind: a private name mints,
   and its read-only bundle transfers), the reducer opens no region and
   runs the mint or the transfer for the incoming authority. A signature
   with two kinds is refused (split_kind, reduce.rs:451-484), and opens no
   region either. Only a signature with no kind reaches the owner check and
   opens a signed region that draws on its seal. F:502 (D42) and r28:676 give
   the kind of a stack the authority to mint or the kind of a transfer; it
   names no wallet that pays. So under R18-a the transferee of a stack whose
   signature names a kind is None (no A5), and every other signed body keeps
   its transferee.

   The model takes the signature after its substitution, of a body that is
   one signed term whose signature is neither Unit nor a client lane (the
   other returns of comm_transferee with no transferee; the test of R18-a
   comes before the Unit and client test, and both give None):
   - signature_component: the key of a wallet (a deployer or principal id),
     a private name (GPrivate), or the read-only bundle of a private name
     (bundle0);
   - component_is_kind and signature_names_a_kind: stack_kind of an element,
     and S5-R's shared predicate (the verdict, required change 2;
     rev_stack/kind.rs:95-106);
   - split_kind_elements and opens_region: the reducer's split_kind and the
     region that the body opens;
   - component_owner and locate_purses: name_owner (rev_stack/region.rs:
     14-40; a bundle has no owner) and binding.locate (None for a forgeable
     signature, one purse, or a compound of atoms);
   - transferee_today, transferee_of and transferee_every_stack_skipped:
     today's rule, R18-a, and the wider rule of own_seal (firing.rs:399-437);
   - a5_passes: transferee_funded (owner_funding.rs:1904-1918): no
     transferee passes, a forgeable one fails, one purse needs a positive
     remaining budget, and a compound takes transferee_test_s3u. *)

Inductive signature_component : Type :=
| KeyComponent (key : nat)
| PrivateNameComponent (name : nat)
| PrivateBundleComponent (name : nat).

(* stack_kind: in a stack, a private name is the kind of a mint and its
   read-only bundle is the kind of a transfer. *)
Definition component_is_kind (component : signature_component) : bool :=
  match component with
  | KeyComponent _ => false
  | PrivateNameComponent _ => true
  | PrivateBundleComponent _ => true
  end.

Definition signature_names_a_kind (components : list signature_component)
  : bool :=
  existsb component_is_kind components.

Inductive kind_split : Type :=
| NoKind
| OneKind (kind : signature_component) (payers : list signature_component)
| TwoKinds.

(* split_kind: the kind elements and the payer elements of a signature. *)
Definition split_kind_elements (components : list signature_component)
  : kind_split :=
  match filter component_is_kind components with
  | [] => NoKind
  | [kind] =>
      OneKind kind (filter (fun component => negb (component_is_kind component))
                      components)
  | _ => TwoKinds
  end.

Inductive body_region : Type :=
| NoRegionOpened
| RegionOpened (components : list signature_component).

(* The region that a signed body opens (eval_cost_signed_term): a stack
   whose signature names one kind runs for the incoming authority, and one
   that names two kinds is refused. Every other signed body opens the region
   of its signature. *)
Definition opens_region (is_stack : bool)
  (components : list signature_component) : body_region :=
  if is_stack
  then match split_kind_elements components with
       | NoKind => RegionOpened components
       | OneKind _ _ => NoRegionOpened
       | TwoKinds => NoRegionOpened
       end
  else RegionOpened components.

Inductive purse_owner : Type :=
| KeyOwned (key : nat)
| NameOwned (name : nat).

(* name_owner: a key owns its wallet, a private name owns an unforgeable
   wallet, and a bundle has no owner. *)
Definition component_owner (component : signature_component)
  : option purse_owner :=
  match component with
  | KeyComponent key => Some (KeyOwned key)
  | PrivateNameComponent name => Some (NameOwned name)
  | PrivateBundleComponent _ => None
  end.

Fixpoint component_owners (components : list signature_component)
  : option (list purse_owner) :=
  match components with
  | [] => Some []
  | component :: rest =>
      match component_owner component, component_owners rest with
      | Some owner, Some owners => Some (owner :: owners)
      | _, _ => None
      end
  end.

Inductive transferee_purses : Type :=
| SinglePurse (owner : purse_owner)
| CompoundPurses (atoms : list purse_owner).

(* binding.locate: None for a forgeable signature, one purse for one
   component, else the vault of the atoms and the atoms. *)
Definition locate_purses (components : list signature_component)
  : option transferee_purses :=
  match component_owners components with
  | Some [owner] => Some (SinglePurse owner)
  | Some owners => Some (CompoundPurses owners)
  | None => None
  end.

(* Today's comm_transferee: the purses of the signature, for every signed
   body. *)
Definition transferee_today (is_stack : bool)
  (components : list signature_component)
  : option (option transferee_purses) :=
  Some (locate_purses components).

(* R18-a: no transferee for a stack whose signature names a kind. *)
Definition transferee_of (is_stack : bool)
  (components : list signature_component)
  : option (option transferee_purses) :=
  if andb is_stack (signature_names_a_kind components)
  then None
  else Some (locate_purses components).

(* The wider rule of own_seal: no transferee for every stack. *)
Definition transferee_every_stack_skipped (is_stack : bool)
  (components : list signature_component)
  : option (option transferee_purses) :=
  if is_stack then None else Some (locate_purses components).

(* The purses of the region that the body opens. *)
Definition region_transferee (region : body_region)
  : option (option transferee_purses) :=
  match region with
  | NoRegionOpened => None
  | RegionOpened components => Some (locate_purses components)
  end.

(* transferee_funded, with the funded bit of S3-U for a compound vault.
   remaining gives the remaining budget of a purse, and vault_remaining the
   remaining budget of the vault of the atoms. *)
Definition a5_passes (bit : bool) (remaining : purse_owner -> nat)
  (vault_remaining : list purse_owner -> nat)
  (transferee : option (option transferee_purses)) : bool :=
  match transferee with
  | None => true
  | Some None => false
  | Some (Some (SinglePurse owner)) => negb (Nat.eqb (remaining owner) 0)
  | Some (Some (CompoundPurses atoms)) =>
      transferee_test_s3u bit (vault_remaining atoms) (map remaining atoms)
  end.

Lemma kind_filter_empty :
  forall components,
    filter component_is_kind components = [] <->
    signature_names_a_kind components = false.
Proof.
  unfold signature_names_a_kind.
  induction components as [| component rest IH]; simpl.
  - split; intros _; reflexivity.
  - destruct (component_is_kind component); simpl.
    + split; intros contra; discriminate contra.
    + exact IH.
Qed.

(* TransfereeIsTheRegionPurse. The transferee of R18-a is the purse of the
   region that the body opens. *)
Theorem transferee_is_the_purse_of_the_opened_region :
  forall is_stack components,
    transferee_of is_stack components
    = region_transferee (opens_region is_stack components).
Proof.
  intros is_stack components.
  destruct is_stack; [| reflexivity].
  unfold transferee_of, opens_region, split_kind_elements.
  destruct (signature_names_a_kind components) eqn:named; simpl.
  - destruct (filter component_is_kind components) as [| kind [| other more]]
      eqn:kinds.
    + apply kind_filter_empty in kinds. rewrite kinds in named.
      discriminate named.
    + reflexivity.
    + reflexivity.
  - apply kind_filter_empty in named. rewrite named. reflexivity.
Qed.

(* A stack whose signature names a kind opens no region and has no
   transferee, so A5 does not apply to it. *)
Theorem kind_stack_has_no_transferee :
  forall components,
    signature_names_a_kind components = true ->
    opens_region true components = NoRegionOpened /\
    transferee_of true components = None.
Proof.
  intros components named.
  split.
  - unfold opens_region, split_kind_elements.
    destruct (filter component_is_kind components) as [| kind [| other more]]
      eqn:kinds.
    + apply kind_filter_empty in kinds. rewrite kinds in named.
      discriminate named.
    + reflexivity.
    + reflexivity.
  - unfold transferee_of. rewrite named. reflexivity.
Qed.

(* A REV stack (a stack whose signature names no kind) opens the region of
   its seal and keeps its transferee. *)
Theorem rev_stack_keeps_its_transferee :
  forall components,
    signature_names_a_kind components = false ->
    opens_region true components = RegionOpened components /\
    transferee_of true components = Some (locate_purses components).
Proof.
  intros components unnamed.
  split.
  - unfold opens_region, split_kind_elements.
    apply kind_filter_empty in unnamed. rewrite unnamed. reflexivity.
  - unfold transferee_of. rewrite unnamed. reflexivity.
Qed.

(* A signed body that is not a stack opens the region of its seal and keeps
   its transferee, whatever its signature names. *)
Theorem signed_body_keeps_its_transferee :
  forall components,
    opens_region false components = RegionOpened components /\
    transferee_of false components = Some (locate_purses components).
Proof.
  intros components. split; reflexivity.
Qed.

Lemma owners_of_a_kind_signature :
  forall components owners,
    signature_names_a_kind components = true ->
    component_owners components = Some owners ->
    exists name, In (NameOwned name) owners.
Proof.
  unfold signature_names_a_kind.
  induction components as [| component rest IH]; intros owners named located.
  - simpl in named. discriminate named.
  - simpl in named, located.
    destruct (component_owner component) as [owner |] eqn:owned;
      [| discriminate located].
    destruct (component_owners rest) as [rest_owners |] eqn:rest_located;
      [| discriminate located].
    injection located as same_owners. subst owners.
    destruct component as [key | name | name]; simpl in named, owned.
    + destruct (IH rest_owners named eq_refl) as [name in_rest].
      exists name. simpl. right. exact in_rest.
    + injection owned as same_owner. subst owner.
      exists name. simpl. left. reflexivity.
    + discriminate owned.
Qed.

Lemma forallb_false_of_in :
  forall (A : Type) (test : A -> bool) (items : list A) (item : A),
    In item items -> test item = false -> forallb test items = false.
Proof.
  intros A test items item.
  induction items as [| first rest IH]; simpl; intros in_items refused.
  - destruct in_items.
  - destruct in_items as [same | in_rest].
    + subst first. rewrite refused. reflexivity.
    + rewrite (IH in_rest refused). destruct (test first); reflexivity.
Qed.

(* A5 refuses a compound transferee whose vault has no remaining budget
   and one of whose atoms has none, with or without the funded bit. *)
Lemma s3u_refuses_an_empty_vault_with_an_empty_atom :
  forall bit atom_remainings,
    In 0 atom_remainings ->
    transferee_test_s3u bit 0 atom_remainings = false.
Proof.
  intros bit atom_remainings has_empty.
  unfold transferee_test_s3u, transferee_test_or.
  destruct bit; [reflexivity |].
  rewrite (forallb_false_of_in nat (fun remaining => negb (Nat.eqb remaining 0))
             atom_remainings 0 has_empty eq_refl).
  destruct atom_remainings; reflexivity.
Qed.

(* The control KindSignatureAsTransferee (today's rule): the kind signature
   is the transferee. Then the transferee is not the purse of the region
   that the body opens. A private name gives an unlisted purse, whose budget
   in play is 0 (SA8, unlisted_budget PlayRule), and its read-only bundle
   gives a forgeable transferee. So A5 refuses every kind mint and every
   kind transfer in a COMM body, and R18-a passes them. The premises give
   the purse of a private name, and the vault of a compound with such an
   atom, the budget of an unlisted purse in play. *)
Theorem nc_kind_signature_refuses_every_kind_stack :
  (~ forall is_stack components,
       transferee_today is_stack components
       = region_transferee (opens_region is_stack components)) /\
  (forall bit room_free unbounded remaining vault_remaining components,
     (forall name,
        remaining (NameOwned name)
        = unlisted_budget PlayRule room_free unbounded) ->
     (forall atoms name,
        In (NameOwned name) atoms ->
        vault_remaining atoms = unlisted_budget PlayRule room_free unbounded) ->
     signature_names_a_kind components = true ->
     a5_passes bit remaining vault_remaining (transferee_today true components)
       = false /\
     a5_passes bit remaining vault_remaining (transferee_of true components)
       = true).
Proof.
  split.
  - intros claim.
    specialize (claim true [PrivateNameComponent 7]).
    simpl in claim. discriminate claim.
  - intros bit room_free unbounded remaining vault_remaining components
      name_budget vault_budget_of named.
    split.
    + unfold transferee_today.
      destruct (locate_purses components) as [purses |] eqn:located;
        [| reflexivity].
      unfold locate_purses in located.
      destruct (component_owners components) as [owners |] eqn:owned;
        [| discriminate located].
      destruct (owners_of_a_kind_signature components owners named owned)
        as [name in_owners].
      destruct owners as [| owner [| other more]].
      * destruct in_owners.
      * injection located as same_purses. subst purses.
        destruct in_owners as [same | []]. subst owner.
        unfold a5_passes. rewrite name_budget. reflexivity.
      * injection located as same_purses. subst purses.
        unfold a5_passes.
        rewrite (vault_budget_of _ name in_owners).
        change (unlisted_budget PlayRule room_free unbounded) with 0.
        apply s3u_refuses_an_empty_vault_with_an_empty_atom.
        assert (empty : remaining (NameOwned name) = 0).
        { rewrite name_budget. reflexivity. }
        rewrite <- empty. apply in_map. exact in_owners.
    + unfold transferee_of. rewrite named. reflexivity.
Qed.

(* The control EveryStackSkipped (the wider rule of own_seal): A5 is
   skipped for every stack. A REV stack under the key of a seal whose purse
   has no remaining budget then passes A5, while its region draws on that
   seal. R18-a refuses it. *)
Theorem nc_every_stack_skipped_passes_an_unfunded_rev_stack :
  (~ forall is_stack components,
       transferee_every_stack_skipped is_stack components
       = region_transferee (opens_region is_stack components)) /\
  (forall bit remaining vault_remaining key,
     remaining (KeyOwned key) = 0 ->
     a5_passes bit remaining vault_remaining
       (transferee_every_stack_skipped true [KeyComponent key]) = true /\
     opens_region true [KeyComponent key] = RegionOpened [KeyComponent key] /\
     a5_passes bit remaining vault_remaining
       (transferee_of true [KeyComponent key]) = false).
Proof.
  split.
  - intros claim.
    specialize (claim true [KeyComponent 1]).
    simpl in claim. discriminate claim.
  - intros bit remaining vault_remaining key unfunded.
    split; [reflexivity |].
    split; [reflexivity |].
    unfold a5_passes, transferee_of. simpl.
    rewrite unfunded. reflexivity.
Qed.

(* ═══════════════════════════════════════════════════════════════════════════
   Section 9: G3 (DR-135) — owners pay at their own price
   ═══════════════════════════════════════════════════════════════════════════

   Design v2 R4 and step S2 (formal item F5), and the user's rule of
   2026-10-19: owners are charged at their own signed price. Each region of
   a COMM observation carries the price of the context that created it
   (CostRegion.price): the deploy's signed price for a client lane, the
   owner's price inside an owner body. The owner's share of the region is
   its usage times that price. So the debit of an owner is its usage times
   its own price, and the price of the caller cannot change it. A rule that
   prices an owner region at the caller's price would let the caller scale
   the owner's debit (nc_client_price_scales_owner_debit). *)

Record priced_region : Type := {
  (* the owner purse of an owner region; None for a client lane *)
  region_owner : option nat;
  (* the usage of the region, from the meter's per-region loop *)
  region_usage : nat;
  (* the price that the region carries from its creating context *)
  region_price : nat
}.

Definition region_share (region : priced_region) : nat :=
  region_usage region * region_price region.

Definition owns (owner : nat) (region : priced_region) : bool :=
  match region_owner region with
  | Some holder => Nat.eqb holder owner
  | None => false
  end.

Fixpoint owner_debit (owner : nat) (regions : list priced_region) : nat :=
  match regions with
  | [] => 0
  | region :: rest =>
      (if owns owner region then region_share region else 0)
        + owner_debit owner rest
  end.

Fixpoint owner_usage (owner : nat) (regions : list priced_region) : nat :=
  match regions with
  | [] => 0
  | region :: rest =>
      (if owns owner region then region_usage region else 0)
        + owner_usage owner rest
  end.

(* The caller sets the price of the client lanes only. *)
Definition reprice_client (client_price : nat) (regions : list priced_region)
  : list priced_region :=
  map (fun region =>
         match region_owner region with
         | None => {| region_owner := None;
                      region_usage := region_usage region;
                      region_price := client_price |}
         | Some _ => region
         end)
      regions.

Theorem owner_debit_is_usage_times_owner_price :
  forall owner owner_price regions,
    Forall (fun region => owns owner region = true ->
                          region_price region = owner_price) regions ->
    owner_debit owner regions = owner_usage owner regions * owner_price.
Proof.
  intros owner owner_price regions priced.
  induction priced as [| region rest region_priced rest_priced IH]; simpl.
  - reflexivity.
  - rewrite IH.
    destruct (owns owner region) eqn:owned.
    + unfold region_share.
      rewrite (region_priced eq_refl).
      rewrite Nat.mul_add_distr_r.
      reflexivity.
    + simpl.
      reflexivity.
Qed.

Theorem owner_debit_independent_of_client_price :
  forall owner regions client_price client_price',
    owner_debit owner (reprice_client client_price regions)
      = owner_debit owner (reprice_client client_price' regions).
Proof.
  intros owner regions client_price client_price'.
  unfold reprice_client.
  induction regions as [| region rest IH]; simpl; [reflexivity |].
  rewrite IH.
  destruct (region_owner region) as [holder |] eqn:held; simpl.
  - reflexivity.
  - unfold owns.
    simpl.
    reflexivity.
Qed.

(* The control: an owner region priced at the caller's price. *)
Definition ambient_owner_debit
  (client_price owner : nat) (regions : list priced_region) : nat :=
  owner_debit owner
    (map (fun region => {| region_owner := region_owner region;
                           region_usage := region_usage region;
                           region_price := client_price |})
         regions).

(* An owner region of usage 3 at the owner's price 5, and a client lane.
   Under the ambient rule the owner's debit is 3 at the caller's price 1 and
   6 at the caller's price 2, so the caller scales it. Under price
   provenance it is 15 at both caller prices. *)
Theorem nc_client_price_scales_owner_debit :
  let regions :=
    [ {| region_owner := Some 0; region_usage := 3; region_price := 5 |};
      {| region_owner := None; region_usage := 2; region_price := 1 |} ] in
  ambient_owner_debit 1 0 regions = 3 /\
  ambient_owner_debit 2 0 regions = 6 /\
  owner_debit 0 (reprice_client 1 regions) = 15 /\
  owner_debit 0 (reprice_client 2 regions) = 15.
Proof.
  cbv zeta.
  repeat split; reflexivity.
Qed.
