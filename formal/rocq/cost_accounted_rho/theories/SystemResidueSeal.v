(* DR-101 (bug 10056): the seal of residue that a system body leaves behind.

   A continuation sealed by system authority alone (genesis, system deploys
   and earlier residue) runs its body for the deployment that fires it. That
   deployment pays the body's work through its payer region. Before DR-101
   the body also stored that payer region as the permanent seal of the data
   and continuations it left in shared state, so a later deployment that
   touched the state (a registry lookup, for example) was charged to the
   lane of whichever deployment wrote the state last.

   DR-101 stores a residue region instead: a system (Unit) region bound to
   the paying deployment and to the payer region it stands for. Charging a
   stored seal resolves it: inside the deployment that created it, the
   residue region becomes the payer region again; in every other deployment
   it stays a Unit region, which has no demand. A process held in a variable
   that a system body runs is received data, so it runs under the membrane
   of the system body, in residue mode, and its residue is residue too.
   Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305; the
   ARB3 verdict of 2026-12-01, Q1 (d), which withdraws DR-101 item 5). The
   last sentence was: A process held in a variable keeps its sender's
   provenance (P1 rem:signed-subst), so the reducer runs it outside system
   mode and its residue keeps the payer region.

   Hashes are modelled as free constructors of [region_id]: constructor
   injectivity is collision resistance, and distinct constructors are
   domain separation. No axiom, parameter or admission is used.

   Results:
   - unit_payer_keeps_its_region: genesis and system deploys store the same
     seal as before.
   - in_deploy_resolution_returns_the_payer_region and
     in_deploy_charge_refines_inheritance: inside the creating deployment
     the charge equals the charge of the old rule.
   - in_deploy_residue_has_units (added by the ca-canary merge of
     2026-11-28, DR-139, design C+): the resolved residue has units > 0,
     so it satisfies the guard of design C+.
   - cross_deploy_residue_has_no_demand, another_payer_never_resolves and
     other_entropy_never_resolves: residue never resolves for another
     deployment, another payer, or a merged (re-derived) entropy.
   - signed_regions_never_resolve and user_term_still_charged: a user seal
     keeps its writer's lane (the DR-68/D5 boundary).
   - no_foreign_lane, system_residue_charges_only_the_current_payer and
     comm_charges_only_payer_or_user_signers: a charge goes to the current
     payer or to a region's own non-Unit signer, never to an earlier payer
     of system residue.
   - demand_is_writer_independent: the demand of system residue does not
     depend on who wrote it.
   - held_process_residue_is_residue (added by the ca-canary merge of
     2026-12-01, lane K5, part 2): a process held in a variable that a
     system body runs stays in residue mode, so the items it leaves are
     residue. Inside its deployment they resolve to the payer region, and
     they have no demand for a later deployment. It replaces the retired
     held_process_residue_keeps_its_senders_lane, which stated that a
     process held in a variable runs outside system mode and that its
     residue keeps the payer's lane in every later deployment.
   - Negative controls: last_writer_seal_charges_a_foreign_payer (the old
     rule), never_resolving_loses_in_deploy_charges (no resolution) and
     nc_held_process_outside_residue_charges_a_later_deployment (added by
     the ca-canary merge of 2026-12-01, lane K5, part 2: the
     held_process_reducer that lane F305 removed, DR-146, which left residue
     mode).

   Rust correspondence:
   rholang/src/rust/interpreter/accounting/authority/residue.rs
   (system_residue_region, resolve_system_residue), reduce.rs (eval_send,
   eval_receive, produce_peeks, without_residue_seal, the EVarBody and
   EMethodBody exits), dispatch.rs (system_body),
   observation_construction.rs (comm_with_identity). Changed by the
   ca-canary merge of 2026-12-01 (lane K5, part 2): held_process_reducer is
   added. Change 2 of the ARB3 verdict makes it return the reducer itself,
   so that the process stays in residue mode. Changed by the ca-canary merge
   of 2026-12-01 (lane F305, DR-146): change 2 is in the tree. The EVarBody
   and EMethodBody exits (reduce.rs:2755-2817) run the process in the body's
   own reducer, so it stays in residue mode, and held_process_reducer is
   removed (reduce.rs@14b867d52:679-712). *)

From Stdlib Require Import Lists.List Arith.PeanoNat.
Import ListNotations.

Inductive sig := Unit | Ground (key : nat).

Inductive region_id :=
| PayerId (s : sig) (entropy : nat)
| ResidueId (deploy : nat) (payer : region_id).

Record region := { rid : region_id; rsig : sig }.

Definition sig_eq_dec (a b : sig) : {a = b} + {a <> b}.
Proof. decide equality; apply Nat.eq_dec. Qed.

Definition region_id_eq_dec (a b : region_id) : {a = b} + {a <> b}.
Proof. decide equality; try apply Nat.eq_dec; apply sig_eq_dec. Qed.

(* cost_region: the region a payer opens for an item of entropy [e]. *)
Definition payer_region (p : sig) (e : nat) : region :=
  {| rid := PayerId p e; rsig := p |}.

(* system_residue_region: the stored seal of residue that [r] pays for in
   deployment [d]. *)
Definition residue_region (d : nat) (r : region) : region :=
  match rsig r with
  | Unit => r
  | Ground _ => {| rid := ResidueId d (rid r); rsig := Unit |}
  end.

(* resolve_system_residue: the region that a stored region charges in the
   deployment of payer [p] and identity [d], for an item of entropy [e]. *)
Definition resolve (p : sig) (d e : nat) (r : region) : region :=
  match p, rsig r with
  | Ground _, Unit =>
      if region_id_eq_dec (rid r) (ResidueId d (PayerId p e))
      then payer_region p e
      else r
  | _, _ => r
  end.

(* The lane that a region charges. A Unit region has no demand. *)
Definition lane (r : region) : option sig :=
  match rsig r with
  | Unit => None
  | Ground _ => Some (rsig r)
  end.

Theorem unit_payer_keeps_its_region :
  forall d e, residue_region d (payer_region Unit e) = payer_region Unit e.
Proof. reflexivity. Qed.

Theorem in_deploy_resolution_returns_the_payer_region :
  forall k d e,
    resolve (Ground k) d e (residue_region d (payer_region (Ground k) e))
    = payer_region (Ground k) e.
Proof.
  intros k d e. unfold resolve, residue_region, payer_region; simpl.
  destruct (region_id_eq_dec (ResidueId d (PayerId (Ground k) e))
                             (ResidueId d (PayerId (Ground k) e))) as [_ | Hne].
  - reflexivity.
  - exfalso; apply Hne; reflexivity.
Qed.

Theorem in_deploy_charge_refines_inheritance :
  forall k d e,
    lane (resolve (Ground k) d e (residue_region d (payer_region (Ground k) e)))
    = lane (payer_region (Ground k) e).
Proof.
  intros k d e. rewrite in_deploy_resolution_returns_the_payer_region. reflexivity.
Qed.

(* Added by the ca-canary merge of 2026-11-28 (DR-139; the guard of design
   C+ of the attribution ruling of 2026-11-28). signature_leaf_units counts
   the Ground, Name and Quote leaves of a signature, and a Unit leaf adds no
   units (native_phlo_rules/execution.rs). Inside its deployment, the
   residue of a payer resolves to the payer region (resolve_system_residue
   in authority/residue.rs), which has units > 0. So a continuation that a
   system body stored for the running deployment satisfies the guard of
   design C+ ("some region of the continuation's seal has units > 0"), and
   CommRowAttribution.v applies to its rows. *)
Definition units (s : sig) : nat :=
  match s with
  | Unit => 0
  | Ground _ => 1
  end.

Theorem in_deploy_residue_has_units :
  forall k d e,
    0 < units (rsig (resolve (Ground k) d e
                       (residue_region d (payer_region (Ground k) e)))).
Proof.
  intros k d e. rewrite in_deploy_resolution_returns_the_payer_region.
  exact (le_n 1).
Qed.

Lemma unresolved_residue_has_no_demand :
  forall p d e k d0 e0,
    resolve p d e (residue_region d0 (payer_region (Ground k) e0))
    = residue_region d0 (payer_region (Ground k) e0) ->
    lane (resolve p d e (residue_region d0 (payer_region (Ground k) e0))) = None.
Proof. intros p d e k d0 e0 Hsame. rewrite Hsame. reflexivity. Qed.

(* Residue resolves only for the payer, deployment and entropy that derived
   it; otherwise it stays as stored. *)
Lemma resolve_residue_cases :
  forall p d e k d0 e0,
    resolve p d e (residue_region d0 (payer_region (Ground k) e0))
    = residue_region d0 (payer_region (Ground k) e0)
    \/ (p = Ground k /\ d = d0 /\ e = e0).
Proof.
  intros p d e k d0 e0.
  destruct p as [| k'].
  - left. reflexivity.
  - unfold resolve, residue_region, payer_region; simpl.
    destruct (region_id_eq_dec (ResidueId d0 (PayerId (Ground k) e0))
                               (ResidueId d (PayerId (Ground k') e))) as [Heq | Hne].
    + right. injection Heq as Hd Hk He. subst. auto.
    + left. reflexivity.
Qed.

Theorem cross_deploy_residue_has_no_demand :
  forall p d e k d0 e0, d <> d0 ->
    lane (resolve p d e (residue_region d0 (payer_region (Ground k) e0))) = None.
Proof.
  intros p d e k d0 e0 Hd.
  destruct (resolve_residue_cases p d e k d0 e0) as [Hsame | [_ [Hdd _]]].
  - apply unresolved_residue_has_no_demand; exact Hsame.
  - contradiction.
Qed.

Theorem another_payer_never_resolves :
  forall p d e k d0 e0, p <> Ground k ->
    lane (resolve p d e (residue_region d0 (payer_region (Ground k) e0))) = None.
Proof.
  intros p d e k d0 e0 Hp.
  destruct (resolve_residue_cases p d e k d0 e0) as [Hsame | [Hpk _]].
  - apply unresolved_residue_has_no_demand; exact Hsame.
  - contradiction.
Qed.

(* A merge re-derives the entropy of a merged item, so merged residue never
   resolves and stays system residue. *)
Theorem other_entropy_never_resolves :
  forall p d e k d0 e0, e <> e0 ->
    lane (resolve p d e (residue_region d0 (payer_region (Ground k) e0))) = None.
Proof.
  intros p d e k d0 e0 He.
  destruct (resolve_residue_cases p d e k d0 e0) as [Hsame | [_ [_ Hee]]].
  - apply unresolved_residue_has_no_demand; exact Hsame.
  - contradiction.
Qed.

Theorem signed_regions_never_resolve :
  forall p d e r, rsig r <> Unit -> resolve p d e r = r.
Proof.
  intros p d e [rid0 [| k]] Hs; simpl in *.
  - contradiction.
  - destruct p; reflexivity.
Qed.

Theorem user_term_still_charged :
  forall p d e k e0, lane (resolve p d e (payer_region (Ground k) e0)) = Some (Ground k).
Proof.
  intros p d e k e0. rewrite signed_regions_never_resolve; [reflexivity | discriminate].
Qed.

Theorem no_foreign_lane :
  forall p d e r s,
    lane (resolve p d e r) = Some s -> s = p \/ (rsig r = s /\ rsig r <> Unit).
Proof.
  intros p d e [rid0 rsig0] s Hlane.
  unfold resolve, lane, payer_region in *; simpl in *.
  destruct p as [| k]; destruct rsig0 as [| k0]; simpl in *.
  - discriminate.
  - injection Hlane as Hs. right. split; [exact Hs | discriminate].
  - destruct (region_id_eq_dec rid0 (ResidueId d (PayerId (Ground k) e))); simpl in *.
    + injection Hlane as Hs. left. symmetry. exact Hs.
    + discriminate.
  - injection Hlane as Hs. right. split; [exact Hs | discriminate].
Qed.

Theorem system_residue_charges_only_the_current_payer :
  forall p d e r s, rsig r = Unit -> lane (resolve p d e r) = Some s -> s = p.
Proof.
  intros p d e r s Hunit Hlane.
  destruct (no_foreign_lane p d e r s Hlane) as [Hp | [Hs Hne]].
  - exact Hp.
  - contradiction.
Qed.

(* comm_with_identity: the lanes of a COMM are the lanes of its participants'
   resolved seals, each with the participant's own entropy. *)
Definition comm_lanes (p : sig) (d : nat) (participants : list (nat * region)) :
    list (option sig) :=
  map (fun participant => lane (resolve p d (fst participant) (snd participant)))
      participants.

Theorem comm_charges_only_payer_or_user_signers :
  forall p d participants s,
    In (Some s) (comm_lanes p d participants) ->
    s = p \/ exists participant, In participant participants
                                 /\ rsig (snd participant) = s
                                 /\ rsig (snd participant) <> Unit.
Proof.
  intros p d participants s Hin.
  unfold comm_lanes in Hin. apply in_map_iff in Hin.
  destruct Hin as [participant [Hlane Hmember]].
  destruct (no_foreign_lane p d (fst participant) (snd participant) s Hlane)
    as [Hp | [Hs Hne]].
  - left; exact Hp.
  - right. exists participant. auto.
Qed.

Theorem demand_is_writer_independent :
  forall p d e k1 d1 e1 k2 d2 e2, d1 <> d -> d2 <> d ->
    lane (resolve p d e (residue_region d1 (payer_region (Ground k1) e1)))
    = lane (resolve p d e (residue_region d2 (payer_region (Ground k2) e2))).
Proof.
  intros p d e k1 d1 e1 k2 d2 e2 H1 H2.
  rewrite (cross_deploy_residue_has_no_demand p d e k1 d1 e1) by congruence.
  rewrite (cross_deploy_residue_has_no_demand p d e k2 d2 e2) by congruence.
  reflexivity.
Qed.

(* eval_send and eval_receive: the seal that a body stores in a mode. A
   system body stores residue, and so does a process held in a variable
   that a system body runs. Any other body stores the payer region.
   Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305;
   the ARB3 verdict of 2026-12-01, Q1 (d) and change 2). It was: A system
   body stores residue; any other body, including a process held in a
   variable that a system body runs (without_residue_seal), stores the
   payer region. *)
Inductive mode := SystemBody | UserCode.

Definition stored_seal (m : mode) (p : sig) (d e : nat) : region :=
  match m with
  | SystemBody => residue_region d (payer_region p e)
  | UserCode => payer_region p e
  end.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305; the
   ARB3 verdict of 2026-12-01, Q1 (d) and change 2): the mode in which a body
   runs a process held in a variable. Received data runs under the membrane
   of the body that runs it, so the process runs in the body's mode, and a
   system body runs it in residue mode (change 2: the EVarBody and
   EMethodBody exits, reduce.rs:2755-2817, run it in the body's own reducer;
   the ca-canary merge of 2026-12-01, lane F305, DR-146). *)
Definition held_process_mode (body : mode) : mode := body.

(* The code before the change of lane F305 (DR-146; DR-101 item 5):
   held_process_reducer left residue mode, so the process ran as user code
   and stored the payer region. *)
Definition held_process_mode_outside_residue (body : mode) : mode := UserCode.

(* Retired (lane K5, part 2, 2026-12-01): a process held in a variable that
   a system body runs stays in residue mode (F:305; the ARB3 verdict of
   2026-12-01, Q1 (d), which withdraws DR-101 item 5), so its residue does
   not keep the payer's lane. held_process_residue_is_residue, below,
   states the residue-mode reading. It was:
Theorem held_process_residue_keeps_its_senders_lane :
  forall k d e p' d' e',
    lane (resolve p' d' e' (stored_seal UserCode (Ground k) d e)) = Some (Ground k).
Proof. intros. apply user_term_still_charged. Qed.
*)

(* The items that a process held in a variable leaves in a system body are
   residue: inside the deployment that ran it they resolve to the payer
   region, and they have no demand for any later deployment, so a later
   deployment that fires one pays for that firing itself (F:267). *)
Theorem held_process_residue_is_residue :
  forall k d e,
    stored_seal (held_process_mode SystemBody) (Ground k) d e
      = residue_region d (payer_region (Ground k) e) /\
    lane (resolve (Ground k) d e (stored_seal (held_process_mode SystemBody) (Ground k) d e))
      = Some (Ground k) /\
    (forall p' d' e', d' <> d ->
       lane (resolve p' d' e' (stored_seal (held_process_mode SystemBody) (Ground k) d e))
       = None).
Proof.
  intros k d e.
  change (stored_seal (held_process_mode SystemBody) (Ground k) d e)
    with (residue_region d (payer_region (Ground k) e)).
  split; [reflexivity |].
  split.
  - rewrite in_deploy_resolution_returns_the_payer_region. reflexivity.
  - intros p' d' e' other_deploy.
    exact (cross_deploy_residue_has_no_demand p' d' e' k d e other_deploy).
Qed.

(* Negative control: the old rule stored the payer region itself, so a later
   deployment of another payer is charged the writer's lane. *)
Definition last_writer_seal (d : nat) (r : region) : region := r.

Theorem last_writer_seal_charges_a_foreign_payer :
  exists k k' d d' e e',
    k <> k' /\
    lane (resolve (Ground k') d' e' (last_writer_seal d (payer_region (Ground k) e)))
    = Some (Ground k).
Proof.
  exists 1, 2, 0, 1, 0, 0. split; [discriminate | reflexivity].
Qed.

(* Negative control: a seal that never resolves loses the charges inside the
   creating deployment. *)
Theorem never_resolving_loses_in_deploy_charges :
  exists k d e,
    lane (residue_region d (payer_region (Ground k) e))
    <> lane (payer_region (Ground k) e).
Proof.
  exists 1, 0, 0. simpl. discriminate.
Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2). Negative
   control (the code before the change of lane F305, DR-146; DR-101 item 5):
   a process held in a variable that leaves residue mode stores the payer
   region, so a later deployment of another payer is charged the payer's
   lane. In residue mode the item has no demand there. *)
Theorem nc_held_process_outside_residue_charges_a_later_deployment :
  exists k d e p' d' e',
    d' <> d /\ p' <> Ground k /\
    lane (resolve p' d' e'
            (stored_seal (held_process_mode_outside_residue SystemBody) (Ground k) d e))
      = Some (Ground k) /\
    lane (resolve p' d' e' (stored_seal (held_process_mode SystemBody) (Ground k) d e))
      = None.
Proof.
  exists 1, 0, 0, (Ground 2), 1, 0.
  split; [discriminate |].
  split; [discriminate |].
  split; [reflexivity |].
  change (stored_seal (held_process_mode SystemBody) (Ground 1) 0 0)
    with (residue_region 0 (payer_region (Ground 1) 0)).
  apply cross_deploy_residue_has_no_demand. discriminate.
Qed.

(* G3 step S3b (DR-135), Rule H: a held process runs for the sender of its
   value (design g3-s3b-rule-h.md, section 13.2, parts H1 to H4).

   Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:256,
   F:264, F:305, F:524; the ARB3 verdict of 2026-12-01, Q3 changes 1 and 3,
   and Q5; the RT3 verdict of 2026-12-01, Q4): Rule H is withdrawn.
   Received data runs under the membrane of the continuation that runs it
   (F:305), so a value that a COMM binds runs for the context that runs it,
   at the context's price, whatever its holder (run_value). A nested
   receive that a body stores keeps the substituted body, with no held term
   (unwrapped_subst), so every later firing of the stored body charges its
   stored seal at the price that the seal recorded (F:256, F:264;
   run_stored). No path runs a held term: change 3, as the RT3 verdict of
   2026-12-01, Q4, restates it, deletes the held-term branch of
   eval_cost_signed_term, "so that every `CostSignedTerm` is checked as a
   surface signed term", and run_stored charges the context in every
   firing. (Corrected by the ca-canary merge of 2026-12-01, lane K5, part
   3: the sentence described change 3 as the ARB3 verdict first wrote it.)
   A literal of a body is the context's own code, as before. The definitions
   of Rule H stay as run_value_rule_h and run_stored_rule_h, for the
   negative controls (the code before the change, which lane F305 removed,
   DR-146).

   Results, with no axiom:
   - received_value_runs_for_the_context: a received value charges the
     context that runs it, at the context's price, for every holder
     (HeldProvenance.tla: ReceivedRunsUnderContinuationMembrane).
   - unwrapped_subst_charges_the_body_owner: a stored use charges the
     stored context, at its price, in every later firing
     (HeldProvenance.tla: StoredUseChargesStoredSeal). It inverts the
     control nc_unwrapped_subst_charges_the_body_owner, which stated F:256
     as a defect.
   - literal_never_takes_a_holder: as before (HeldProvenance.tla:
     NoLaundering).
   - Negative controls: nc_rule_h_switch_charges_the_sender (H1 and H4, the
     code before the change: the held switch charges the sender at the
     sender's price), nc_held_term_charges_the_sender_later (H2 and H4, the
     code before the change: a stored held term charges the sender in a
     later firing) and nc_literal_laundering_charges_the_caller (restated:
     the literal path of the new rule, mutated, so that a literal runs for
     the sender of the matched value).
   - Retired with Rule H: held_wrap_charges_the_holder,
     held_price_is_independent_of_context and the control
     nc_unwrapped_subst_charges_the_body_owner. The formulation that the
     section rejected, a price for a held run taken from the context, is
     the price of F:524 for the context that runs the value.

   Rust correspondence: the code of changes 1 and 3 is in the tree (the
   ca-canary merge of 2026-12-01, lane F305, DR-146; change 3 as the RT3
   verdict of 2026-12-01, Q4, restates it: the held-term branch of
   eval_cost_signed_term is deleted, so each signed term is checked as a
   surface signed term). The EVarBody and EMethodBody exits
   (reduce.rs:2755-2817) run a received value in the body's own reducer, no
   held map or held term exists (eval_receive, eval_match), and
   eval_cost_signed_term (reduce.rs:3480-3604) checks a signed value as any
   signed term of its context. The controls are the code before the change:
   accounting/owner_funding.rs held_reducer, held_switch, wrap_held_uses and
   datum_holder (owner_funding.rs@14b867d52:1570-1587 and :2334-2546; the
   notes at owner_funding.rs:2769-2772 and :3124-3128 give the restore
   commands), which the exits of reduce.rs called.

   The section comment before the change follows.

   A value that a COMM binds keeps the provenance of its datum (P1
   rem:signed-subst: "There is no unwrapping"). Its holder is a signature
   with the price that the holder recorded. Running the value as a process
   charges the holder at that price when the holder differs from the body
   context (H1, H4). Otherwise the context pays at its own price. A nested
   receive that a body stores wraps each held use whose holder differs from
   the future context in a held term (H2). The future context of a system
   seal has the Unit signature, so a system seal wraps every held use of a
   party. A literal of a body is the context's own code, and a match on a
   literal gives its parts no holder (H3).

   Results, with no axiom:
   - held_wrap_charges_the_holder: a stored held use charges its holder,
     at the holder's price when the holder differs from the stored
     context, in every later firing of the stored body.
   - literal_never_takes_a_holder: a literal match target has no holder,
     so its parts run for the context at the context price.
   - held_price_is_independent_of_context: a held run charges the holder at
     the holder's recorded price in every context that differs from the
     holder, and a stored held term does so in every context.
   - Negative controls: nc_unwrapped_subst_charges_the_body_owner (a
     substitution with no held term charges the stored body's owner) and
     nc_literal_laundering_charges_the_caller (a literal that takes the
     caller's holder charges the caller for the owner's code).

   Formulations rejected before any proof attempt (reasoned):
   - A price for a held run taken from the context makes the holder's
     charge depend on who runs the value, which contradicts section 3 of
     the design. The holder record carries its price instead.
   - Computing with sig_eq_dec does not reduce, because the module closes
     its proof as opaque. The proofs destruct the decision instead.

   Rust correspondence: accounting/owner_funding.rs (held_reducer,
   wrap_held_uses, datum_holder) and reduce.rs (the EVarBody and EMethodBody
   exits, eval_receive, eval_match, eval_cost_signed_term). TLA+ companion:
   formal/tlaplus/cost_accounted_rho/HeldProvenance.tla. *)

(* A holder (RegionOwner): a signature and the price that it recorded. *)
Record holder := { holder_sig : sig; holder_price : nat }.

(* The context of a body: its signature and its price. *)
Record context := { context_sig : sig; context_price : nat }.

(* A charge: the signature that pays and the price of the charge. *)
Record charge := { charge_sig : sig; charge_price : nat }.

Definition context_charge (ctx : context) : charge :=
  {| charge_sig := context_sig ctx; charge_price := context_price ctx |}.

Definition holder_charge (h : holder) : charge :=
  {| charge_sig := holder_sig h; charge_price := holder_price h |}.

(* H1 and H4 of Rule H, the code before the change of lane F305 (DR-146): a
   value whose holder differs from the context runs in held_reducer(holder)
   at the holder's price. The negative controls use it. *)
Definition run_value_rule_h (ctx : context) (held : option holder) : charge :=
  match held with
  | Some h =>
      if sig_eq_dec (holder_sig h) (context_sig ctx)
      then context_charge ctx
      else holder_charge h
  | None => context_charge ctx
  end.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305,
   F:524; the ARB3 verdict of 2026-12-01, Q5: run_value returns
   context_charge): a received value runs for the context that runs it, at
   the context's price, whatever its holder. It was the definition of
   run_value_rule_h, above, with this comment: H1 and H4: a value whose
   holder differs from the context runs in held_reducer(holder) at the
   holder's price. *)
Definition run_value (ctx : context) (held : option holder) : charge :=
  context_charge ctx.

(* H2: the stored form of a held use. *)
Inductive stored_use := HeldTerm (h : holder) | Bare.

Definition wrap_use (future : sig) (held : option holder) : stored_use :=
  match held with
  | Some h => if sig_eq_dec (holder_sig h) future then Bare else HeldTerm h
  | None => Bare
  end.

(* H4 of Rule H, the code before the change of lane F305 (DR-146): a stored
   use when the stored body fires in the context ctx. A held term charges
   its holder. The negative controls use it. *)
Definition run_stored_rule_h (ctx : context) (use : stored_use) : charge :=
  match use with
  | HeldTerm h => holder_charge h
  | Bare => context_charge ctx
  end.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:256,
   F:264; the ARB3 verdict of 2026-12-01, Q3 change 3 and Q5: run_stored
   returns context_charge): a stored use charges the stored context when
   the stored body fires, at the context's price. No run writes a held term
   after the change, and no path runs one: the RT3 verdict of 2026-12-01,
   Q4, makes change 3 a deletion of the held-term branch (corrected by the
   ca-canary merge of 2026-12-01, lane K5, part 3). It was the definition of
   run_stored_rule_h, above, with this comment: H4: a stored use when the
   stored body fires in the context ctx. *)
Definition run_stored (ctx : context) (use : stored_use) : charge :=
  context_charge ctx.

(* H3: the holder that a match gives its parts. *)
Inductive match_target := BoundTarget (held : option holder) | LiteralTarget.

Definition target_holder (target : match_target) : option holder :=
  match target with
  | BoundTarget held => held
  | LiteralTarget => None
  end.

(* Retired (lane K5, part 2, 2026-12-01): Rule H is withdrawn (F:256, F:264,
   F:305; the ARB3 verdict of 2026-12-01, Q5: retire the Rule H theorems).
   A stored use charges the stored context
   (unwrapped_subst_charges_the_body_owner), and
   nc_held_term_charges_the_sender_later keeps H2 and H4 as a control. It
   was:
Theorem held_wrap_charges_the_holder :
  forall future h ctx,
    context_sig ctx = future ->
    charge_sig (run_stored ctx (wrap_use future (Some h))) = holder_sig h /\
    (holder_sig h <> future ->
       charge_price (run_stored ctx (wrap_use future (Some h))) = holder_price h).
Proof.
  intros future h ctx stored_context.
  unfold wrap_use; simpl.
  destruct (sig_eq_dec (holder_sig h) future) as [same | different].
  - split.
    + simpl. rewrite stored_context. symmetry. exact same.
    + intros different. contradiction.
  - split; intros; reflexivity.
Qed.
*)

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305,
   F:524; the ARB3 verdict of 2026-12-01, Q5): a value that a COMM binds
   runs under the membrane of the context that runs it, and the context
   pays at its own price, whatever the holder of the value. *)
Theorem received_value_runs_for_the_context :
  forall ctx held, run_value ctx held = context_charge ctx.
Proof. intros ctx held. reflexivity. Qed.

Theorem literal_never_takes_a_holder :
  forall ctx,
    target_holder LiteralTarget = None /\
    run_value ctx (target_holder LiteralTarget) = context_charge ctx.
Proof.
  intros ctx.
  split; reflexivity.
Qed.

(* Retired (lane K5, part 2, 2026-12-01): Rule H is withdrawn (F:305, F:524;
   the ARB3 verdict of 2026-12-01, Q5: retire the Rule H theorems).
   received_value_runs_for_the_context states the price of the context that
   runs the value, and nc_rule_h_switch_charges_the_sender keeps H1 and H4
   as a control. It was:
Theorem held_price_is_independent_of_context :
  forall h ctx ctx',
    holder_sig h <> context_sig ctx ->
    holder_sig h <> context_sig ctx' ->
    run_value ctx (Some h) = run_value ctx' (Some h) /\
    charge_price (run_value ctx (Some h)) = holder_price h /\
    run_stored ctx (HeldTerm h) = run_stored ctx' (HeldTerm h).
Proof.
  intros h ctx ctx' different different'.
  unfold run_value; simpl.
  destruct (sig_eq_dec (holder_sig h) (context_sig ctx)) as [same | _];
    [contradiction |].
  destruct (sig_eq_dec (holder_sig h) (context_sig ctx')) as [same' | _];
    [contradiction |].
  repeat split; reflexivity.
Qed.
*)

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:256,
   F:264; the ARB3 verdict of 2026-12-01, Q5): the stored form of a
   received value. A substitution merges the value into the stored body,
   with no held term, so a later firing runs the stored body as its own
   code. The comment was: Negative control: a substitution that merges the
   held value into the stored body (no held term) charges the stored body's
   owner. *)
Definition unwrapped_subst (future : sig) (held : option holder) : stored_use := Bare.

(* Retired (lane K5, part 2, 2026-12-01): the control stated F:256 as a
   defect, and the ARB3 verdict of 2026-12-01 (Q5) inverts it into the
   positive theorem unwrapped_subst_charges_the_body_owner, below. It was:
Theorem nc_unwrapped_subst_charges_the_body_owner :
  exists h ctx,
    holder_sig h <> context_sig ctx /\
    charge_sig (run_stored ctx (unwrapped_subst (context_sig ctx) (Some h)))
      = context_sig ctx /\
    charge_sig (run_stored ctx (wrap_use (context_sig ctx) (Some h)))
      = holder_sig h.
Proof.
  exists {| holder_sig := Ground 2; holder_price := 2 |},
         {| context_sig := Ground 1; context_price := 1 |}.
  split; [discriminate |].
  split; [reflexivity |].
  exact (proj1 (held_wrap_charges_the_holder _ _ _ eq_refl)).
Qed.
*)

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:256,
   F:264; the ARB3 verdict of 2026-12-01, Q5): the inverse of the retired
   control. A nested receive that a body stores keeps the substituted body,
   so every later firing of the stored body charges the stored context at
   its own price, whatever the holder of the received value. *)
Theorem unwrapped_subst_charges_the_body_owner :
  forall held ctx,
    run_stored ctx (unwrapped_subst (context_sig ctx) held) = context_charge ctx.
Proof. intros held ctx. reflexivity. Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q5). Negative control (H1 and H4, the code before
   the change of lane F305, DR-146): the held switch runs a value whose
   holder differs from the context in held_reducer(holder), so it charges
   the sender of the value at the sender's price. It refutes
   received_value_runs_for_the_context. *)
Theorem nc_rule_h_switch_charges_the_sender :
  exists h ctx,
    holder_sig h <> context_sig ctx /\
    charge_sig (run_value_rule_h ctx (Some h)) = holder_sig h /\
    charge_price (run_value_rule_h ctx (Some h)) = holder_price h /\
    run_value ctx (Some h) = context_charge ctx.
Proof.
  exists {| holder_sig := Ground 2; holder_price := 2 |},
         {| context_sig := Ground 1; context_price := 1 |}.
  unfold run_value_rule_h; simpl.
  destruct (sig_eq_dec (Ground 2) (Ground 1)) as [same | _];
    [discriminate same |].
  repeat split; try reflexivity; discriminate.
Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q5). Negative control (H2 and H4, the code before
   the change of lane F305, DR-146): a nested receive that a body stores
   wraps a received value of another holder in a held term, and a later
   firing of the stored body charges the sender of the value, not the stored
   context. It refutes unwrapped_subst_charges_the_body_owner. *)
Theorem nc_held_term_charges_the_sender_later :
  exists h ctx,
    holder_sig h <> context_sig ctx /\
    charge_sig (run_stored_rule_h ctx (wrap_use (context_sig ctx) (Some h)))
      = holder_sig h /\
    run_stored ctx (unwrapped_subst (context_sig ctx) (Some h)) = context_charge ctx.
Proof.
  exists {| holder_sig := Ground 2; holder_price := 2 |},
         {| context_sig := Ground 1; context_price := 1 |}.
  split; [discriminate |].
  split; [| reflexivity].
  unfold wrap_use; simpl.
  destruct (sig_eq_dec (Ground 2) (Ground 1)) as [same | _];
    [discriminate same | reflexivity].
Qed.

(* Negative control: a rule that gives a literal target the caller's holder
   charges the caller for the owner's literal. *)
Definition laundering_target_holder (caller : holder) (target : match_target)
    : option holder :=
  match target with
  | BoundTarget held => held
  | LiteralTarget => Some caller
  end.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the
   coordinator's message of 2026-12-01 on NoLaundering): the literal path of
   the new rule, mutated. A literal target takes the caller's holder, and
   the literal runs under the held switch of Rule H for that holder. Every
   bound target runs as the new rule runs it. *)
Definition laundering_run (caller : holder) (ctx : context) (target : match_target)
    : charge :=
  match target with
  | BoundTarget held => run_value ctx held
  | LiteralTarget => run_value_rule_h ctx (laundering_target_holder caller LiteralTarget)
  end.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): the
   control runs the literal through laundering_run, because the new
   run_value charges the context for every holder. It was:
Theorem nc_literal_laundering_charges_the_caller :
  exists caller ctx,
    holder_sig caller <> context_sig ctx /\
    charge_sig (run_value ctx (laundering_target_holder caller LiteralTarget))
      = holder_sig caller /\
    charge_sig (run_value ctx (target_holder LiteralTarget)) = context_sig ctx.
Proof.
  exists {| holder_sig := Ground 2; holder_price := 2 |},
         {| context_sig := Ground 1; context_price := 1 |}.
  split; [discriminate |].
  split.
  - unfold run_value, laundering_target_holder; simpl.
    destruct (sig_eq_dec (Ground 2) (Ground 1)) as [same | _];
      [discriminate | reflexivity].
  - reflexivity.
Qed.
*)
Theorem nc_literal_laundering_charges_the_caller :
  exists caller ctx,
    holder_sig caller <> context_sig ctx /\
    charge_sig (laundering_run caller ctx LiteralTarget) = holder_sig caller /\
    charge_sig (run_value ctx (target_holder LiteralTarget)) = context_sig ctx.
Proof.
  exists {| holder_sig := Ground 2; holder_price := 2 |},
         {| context_sig := Ground 1; context_price := 1 |}.
  split; [discriminate |].
  split.
  - unfold laundering_run, run_value_rule_h, laundering_target_holder; simpl.
    destruct (sig_eq_dec (Ground 2) (Ground 1)) as [same | _];
      [discriminate | reflexivity].
  - reflexivity.
Qed.

(* Added by the ca-canary merge of 2026-11-30 (R-19, the arbitration
   verdict of 2026-11-30, section 2): a sealed value from held data.

   Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305,
   F:306, F:307, F:524; the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3
   verdict of 2026-12-01, Q4): no value takes a held switch. So every value
   with a wallet seal, solely one signed term or a seal inside mixed data
   (D5), is checked against the membrane of the running context and pays at
   the price of the running context (run_held_value). A value without a
   wallet seal (no seal, or the seal of a kind only) runs for the context.
   - seal_checked_against_running_membrane, no_lift and
     seal_pays_at_owner_price are widened from a value that is solely one
     signed term to every value whose seal names a wallet, D5 included
     (HeldProvenance.tla widens SealClaimed the same way). The control
     nc_rule_h_refuses_d5 is rule (a') of R-19, which kept the held switch
     for mixed data, so it refuses D5.
   - value_without_wallet_seal_runs_for_the_context replaces
     value_without_wallet_seal_keeps_rule_h, with the control
     nc_rule_h_runs_an_unsealed_value_for_the_sender (rule (a') of R-19).
   - Retired: value_without_wallet_seal_keeps_rule_h,
     held_switch_charges_like_run_value and
     residual_mixed_seal_is_checked_against_the_holder.
   - The residuals of R-19: D5 is claimed now. No run writes a held term
     (path 2), and no path runs one: the RT3 verdict of 2026-12-01, Q4,
     makes change 3 a deletion of the held-term branch, so a signed value
     in a stored body is checked as a surface signed term of the context
     that runs it, where the widened claims cover it (corrected by the
     ca-canary merge of 2026-12-01, lane K5, part 3). A value that a system
     body runs (path 3) meets the owner check of a body without a seal
     record (seal_in_system_body_is_refused, in the last section). A stack
     that a kind alone signs runs for the context, as every value without a
     wallet seal does, and so do the stored bytes of its deposits (lane K5,
     part 3, at the end of the file).
   - The controls nc_held_switch_refuses_d1, nc_held_switch_lifts_d4,
     nc_held_reducer_price_d6 and
     nc_var_exit_only_refuses_d1_at_the_method_exit keep their statements:
     each refutes the widened claim at a value that is solely one signed
     term. Their definitions run a value without a wallet seal by
     run_value_rule_h, as the code before the change does.
   The code of changes 1 and 3 is in the tree (the ca-canary merge of
   2026-12-01, lane F305, DR-146), and run_held_value_r19 is the code before
   the change (the held_switch of R-19, which kept the switch for mixed
   data; lane F305 removed it).

   The section comment before the change follows.

   A value that a COMM binds can be solely one signed term whose seal names
   a wallet: the key of a signer, or an unforgeable name. F:306 (D130)
   checks such a seal against the membrane of the continuation that runs
   it, not against the deployment that wrote it. F:307 refuses a seal whose
   wallet is neither a signer of the running context nor held by it, and
   F:524 (D49) charges a sealed region to its owner at the owner's price.
   Rule (a') gives such a value no held switch, at either exit of the
   reducer, so the owner check runs in the running context. A value with no
   seal, or with a seal of a kind only (a stack whose signature names no
   wallet), keeps Rule H.

   The membrane of a running context is its signers (the owner's atoms in
   an owner body) and what it holds. A context that runs a seal naming an
   unforgeable name holds that name. The running context of this section is
   the body that runs a value of a fired datum (path 1).

   Results, with no axiom:
   - seal_checked_against_running_membrane: a solely signed value with a
     wallet seal is admitted exactly when its wallet is in the membrane of
     the running context, for every holder and at both exits (F:306).
   - no_lift: an admitted seal of such a value names a signer of the
     running context or a held wallet (F:307).
   - seal_pays_at_owner_price: an admitted sealed run charges the wallet of
     the seal at the price of the running context (F:524).
   - value_without_wallet_seal_keeps_rule_h: a value with no seal, or with
     the seal of a kind only, runs as run_value runs it.
   - held_switch_charges_like_run_value: the context that the held switch
     selects charges as run_value charges.
   - residual_mixed_seal_is_checked_against_the_holder: a seal inside
     mixed held data (D5) keeps the held switch, so it is checked against
     the holder. This is a stated residual, not a claim of F:306.
   - Negative controls, each refuting one result in the scenario that the
     verdict names (Alice is key 1 at price 1, Mallory is key 3 at price
     3): nc_held_switch_refuses_d1 and nc_held_switch_lifts_d4 (today's
     code, the held switch for every value), nc_held_reducer_price_d6 ((b')
     as posed: the price of the held reducer), and
     nc_var_exit_only_refuses_d1_at_the_method_exit ((a') without the
     method exit).

   Residuals, outside the claims (the verdict, required change 3): a seal
   inside mixed held data (D5); a held term whose body is a signed value
   (path 2), which runs in held_reducer(holder); a value that a system body
   runs for its caller in residue mode (path 3); and a stack in held data
   that is signed only by a kind, which keeps the held switch until the
   open question of Rule H against F:305 is decided.

   Formulations rejected before any proof attempt (reasoned):
   - A no_lift over every held value fails at the residuals: a mixed value
     with its holder's seal runs in held_reducer(holder), which admits the
     holder's seal in the body of another owner. The claims cover the
     values that are solely one signed term naming a wallet.
   - A check of the seal against the running membrane at the price of the
     held reducer ((b') as posed) charges the seal's wallet at the holder's
     price; nc_held_reducer_price_d6 records it.

   Rust correspondence (the code lane of R-19, the ca-canary merge of
   2026-12-01): run_held_value is held_switch
   (rholang/src/rust/interpreter/accounting/owner_funding.rs:3810-3825)
   with the exit that calls it. held_switch takes the value that the exit
   runs and makes no switch when the value is solely one signed term
   (SolelySigned; solely_signed) whose seal names a wallet (WalletSeal;
   seal_names_a_wallet, :3693-3709, where a stack whose signature has no
   element but a kind is KindOnlySeal, and a Unit seal is NoValueSeal).
   Every other value keeps the held switch (switched_context and
   run_value; held_reducer). The EVarBody and EMethodBody exits
   (run_exit) of rholang/src/rust/interpreter/reduce.rs (:2778 and :2806)
   pass it the evaluated value.
   TLA+ companion: formal/tlaplus/cost_accounted_rho/HeldProvenance.tla. *)

(* A wallet that a seal names: the key of a signer, or an unforgeable name. *)
Inductive seal_wallet := KeyWallet (key : nat) | NameWallet (name : nat).

(* The seal of a value: a wallet, a kind only, or none. *)
Inductive value_seal := WalletSeal (w : seal_wallet) | KindOnlySeal | NoValueSeal.

(* The shape of a value: solely one signed term, or mixed (a term that
   holds a signed term beside other code). *)
Inductive value_shape := SolelySigned | MixedShape.

Record held_value := { held_seal : value_seal; held_shape : value_shape }.

Definition solely_sealed (w : seal_wallet) : held_value :=
  {| held_seal := WalletSeal w; held_shape := SolelySigned |}.

(* The two exits that run a value as a process (the EVarBody and the
   EMethodBody exits). *)
Inductive run_exit := VarExit | MethodExit.

(* A computable equality of signatures. *)
Definition sig_eqb (a b : sig) : bool :=
  match a, b with
  | Unit, Unit => true
  | Ground x, Ground y => Nat.eqb x y
  | _, _ => false
  end.

(* A wallet that signs the context: the context's signature is its key. *)
Definition signer_of (ctx : context) (w : seal_wallet) : bool :=
  match w with
  | KeyWallet key => sig_eqb (Ground key) (context_sig ctx)
  | NameWallet _ => false
  end.

(* A wallet that the context holds: an unforgeable name. *)
Definition held_by_context (w : seal_wallet) : bool :=
  match w with
  | KeyWallet _ => false
  | NameWallet _ => true
  end.

(* The membrane of a running context: its signers and what it holds. *)
Definition in_membrane (ctx : context) (w : seal_wallet) : bool :=
  orb (signer_of ctx w) (held_by_context w).

(* The outcome of the owner check of a seal. *)
Inductive seal_outcome := SealAdmitted (payer : seal_wallet) (price : nat) | SealRefused.

(* The owner check: the seal is admitted when its wallet is in the membrane
   of the checking context, and its region charges the wallet at the price
   of the pricing context. *)
Definition check_seal (checking pricing : context) (w : seal_wallet) : seal_outcome :=
  if in_membrane checking w then SealAdmitted w (context_price pricing) else SealRefused.

(* The context of held_reducer(h). *)
Definition holder_context (h : holder) : context :=
  {| context_sig := holder_sig h; context_price := holder_price h |}.

(* H1 and H4: the context that the held switch selects for a value whose
   holder differs from the context. *)
Definition switched_context (ctx : context) (held : option holder) : context :=
  match held with
  | Some h => if sig_eq_dec (holder_sig h) (context_sig ctx) then ctx else holder_context h
  | None => ctx
  end.

(* A run of a held value: a charge of Rule H, or the outcome of the owner
   check of its seal. *)
Inductive held_run := ChargedRun (c : charge) | SealedRun (o : seal_outcome).

Definition admitted (r : held_run) : bool :=
  match r with
  | SealedRun (SealAdmitted _ _) => true
  | _ => false
  end.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305,
   F:306, F:524; the ARB3 verdict of 2026-12-01, Q4 and Q5): no value takes
   a held switch. A value with a wallet seal, solely signed or mixed (D5),
   is checked against the membrane of the running context and pays at its
   price, and a value without one runs for the context. The rule before,
   rule (a') of R-19, stays as run_held_value_r19, below. Its comment was:
   Rule (a'): a value that is solely one signed term naming a wallet takes
   no held switch, at either exit. A seal inside mixed data keeps the
   switch (D5, a residual), and a value without a wallet seal keeps Rule
   H. *)
Definition run_held_value (exit : run_exit) (ctx : context) (held : option holder)
    (v : held_value) : held_run :=
  match held_seal v with
  | WalletSeal w => SealedRun (check_seal ctx ctx w)
  | _ => ChargedRun (run_value ctx held)
  end.

(* Rule (a') of R-19 (2026-11-30), which the code before the change of lane
   F305 ran (DR-146): a value that is solely one signed term naming a wallet
   takes no held switch, a seal inside mixed data keeps the switch (D5), and
   a value without a wallet seal keeps Rule H. The negative controls use it.
   *)
Definition run_held_value_r19 (exit : run_exit) (ctx : context) (held : option holder)
    (v : held_value) : held_run :=
  match held_seal v, held_shape v with
  | WalletSeal w, SolelySigned => SealedRun (check_seal ctx ctx w)
  | WalletSeal w, MixedShape =>
      SealedRun (check_seal (switched_context ctx held) (switched_context ctx held) w)
  | _, _ => ChargedRun (run_value_rule_h ctx held)
  end.

(* A value whose wallet seal is inside mixed data (D5). *)
Definition mixed_sealed (w : seal_wallet) : held_value :=
  {| held_seal := WalletSeal w; held_shape := MixedShape |}.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4): the claim covers every value whose seal
   names a wallet, D5 included. It was:
Theorem seal_checked_against_running_membrane :
  forall exit ctx held w,
    admitted (run_held_value exit ctx held (solely_sealed w)) = in_membrane ctx w.
Proof.
  intros exit ctx held w.
  unfold run_held_value, solely_sealed, check_seal; simpl.
  destruct (in_membrane ctx w); reflexivity.
Qed.
*)
Theorem seal_checked_against_running_membrane :
  forall exit ctx held v w,
    held_seal v = WalletSeal w ->
    admitted (run_held_value exit ctx held v) = in_membrane ctx w.
Proof.
  intros exit ctx held [seal shape] w seal_of_v; simpl in seal_of_v; subst seal.
  unfold run_held_value, check_seal; simpl.
  destruct (in_membrane ctx w); reflexivity.
Qed.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4): the claim covers every value whose seal
   names a wallet, D5 included. It was:
Theorem no_lift :
  forall exit ctx held w payer price,
    run_held_value exit ctx held (solely_sealed w) = SealedRun (SealAdmitted payer price) ->
    signer_of ctx w = true \/ held_by_context w = true.
Proof.
  intros exit ctx held w payer price.
  unfold run_held_value, solely_sealed, check_seal, in_membrane; simpl.
  destruct (signer_of ctx w); [intros _; left; reflexivity |].
  destruct (held_by_context w); [intros _; right; reflexivity |].
  simpl. intros refused. discriminate refused.
Qed.
*)
Theorem no_lift :
  forall exit ctx held v w payer price,
    held_seal v = WalletSeal w ->
    run_held_value exit ctx held v = SealedRun (SealAdmitted payer price) ->
    signer_of ctx w = true \/ held_by_context w = true.
Proof.
  intros exit ctx held [seal shape] w payer price seal_of_v; simpl in seal_of_v; subst seal.
  unfold run_held_value, check_seal, in_membrane; simpl.
  destruct (signer_of ctx w); [intros _; left; reflexivity |].
  destruct (held_by_context w); [intros _; right; reflexivity |].
  simpl. intros refused. discriminate refused.
Qed.

(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4): the claim covers every value whose seal
   names a wallet, D5 included. It was:
Theorem seal_pays_at_owner_price :
  forall exit ctx held w payer price,
    run_held_value exit ctx held (solely_sealed w) = SealedRun (SealAdmitted payer price) ->
    payer = w /\ price = context_price ctx.
Proof.
  intros exit ctx held w payer price.
  unfold run_held_value, solely_sealed, check_seal; simpl.
  destruct (in_membrane ctx w); intros run; [| discriminate run].
  injection run as same_payer same_price.
  split; symmetry; assumption.
Qed.
*)
Theorem seal_pays_at_owner_price :
  forall exit ctx held v w payer price,
    held_seal v = WalletSeal w ->
    run_held_value exit ctx held v = SealedRun (SealAdmitted payer price) ->
    payer = w /\ price = context_price ctx.
Proof.
  intros exit ctx held [seal shape] w payer price seal_of_v; simpl in seal_of_v; subst seal.
  unfold run_held_value, check_seal; simpl.
  destruct (in_membrane ctx w); intros run; [| discriminate run].
  injection run as same_payer same_price.
  split; symmetry; assumption.
Qed.

(* Retired (lane K5, part 2, 2026-12-01): Rule H is withdrawn, so a value
   without a wallet seal runs for the context (F:305; the ARB3 verdict of
   2026-12-01, Q5). value_without_wallet_seal_runs_for_the_context, below,
   replaces it. It was:
Theorem value_without_wallet_seal_keeps_rule_h :
  forall exit ctx held v,
    (forall w, held_seal v <> WalletSeal w) ->
    run_held_value exit ctx held v = ChargedRun (run_value ctx held).
Proof.
  intros exit ctx held [seal shape] no_wallet_seal; simpl in no_wallet_seal.
  unfold run_held_value; simpl.
  destruct seal as [w | |].
  - exfalso. exact (no_wallet_seal w eq_refl).
  - reflexivity.
  - reflexivity.
Qed.
*)

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305,
   F:524): a value with no seal, or with the seal of a kind only (a stack
   whose signature names no wallet), runs for the context, at its price. *)
Theorem value_without_wallet_seal_runs_for_the_context :
  forall exit ctx held v,
    (forall w, held_seal v <> WalletSeal w) ->
    run_held_value exit ctx held v = ChargedRun (context_charge ctx).
Proof.
  intros exit ctx held [seal shape] no_wallet_seal; simpl in no_wallet_seal.
  unfold run_held_value; simpl.
  destruct seal as [w | |].
  - exfalso. exact (no_wallet_seal w eq_refl).
  - reflexivity.
  - reflexivity.
Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2). Negative
   control (rule (a') of R-19, the code before the change of lane F305,
   DR-146): a value without a wallet seal keeps Rule H, so a value of
   another holder runs in held_reducer(holder) and charges the sender. It
   refutes value_without_wallet_seal_runs_for_the_context. *)
Theorem nc_rule_h_runs_an_unsealed_value_for_the_sender :
  exists ctx h v,
    (forall w, held_seal v <> WalletSeal w) /\
    holder_sig h <> context_sig ctx /\
    (forall exit, run_held_value_r19 exit ctx (Some h) v = ChargedRun (holder_charge h)) /\
    (forall exit, run_held_value exit ctx (Some h) v = ChargedRun (context_charge ctx)).
Proof.
  exists {| context_sig := Ground 1; context_price := 1 |},
         {| holder_sig := Ground 2; holder_price := 2 |},
         {| held_seal := NoValueSeal; held_shape := MixedShape |}.
  split; [intros w same; discriminate same |].
  split; [discriminate |].
  split; [| intros exit; reflexivity].
  intros exit.
  unfold run_held_value_r19, run_value_rule_h; simpl.
  destruct (sig_eq_dec (Ground 2) (Ground 1)) as [same | _];
    [discriminate same | reflexivity].
Qed.

(* Retired (lane K5, part 2, 2026-12-01): no value takes a held switch
   (F:305; the ARB3 verdict of 2026-12-01, Q5), so the switch has no charge
   to compare. switched_context stays for the negative controls. With the
   new run_value the statement fails, because the switch charges the
   holder, as run_value_rule_h does. It was:
Theorem held_switch_charges_like_run_value :
  forall ctx held, context_charge (switched_context ctx held) = run_value ctx held.
Proof.
  intros ctx [h |]; simpl; [| reflexivity].
  destruct (sig_eq_dec (holder_sig h) (context_sig ctx)); reflexivity.
Qed.
*)

(* Retired (lane K5, part 2, 2026-12-01): D5 is claimed now (the ARB3
   verdict of 2026-12-01, Q4: D5 runs inline, admitted at the owner's
   price). seal_checked_against_running_membrane covers it, and
   nc_rule_h_refuses_d5, at the end of this section, keeps rule (a') of
   R-19 as a control. It was:
Theorem residual_mixed_seal_is_checked_against_the_holder :
  forall exit ctx h w,
    holder_sig h <> context_sig ctx ->
    admitted (run_held_value exit ctx (Some h)
                {| held_seal := WalletSeal w; held_shape := MixedShape |})
    = in_membrane (holder_context h) w.
Proof.
  intros exit ctx h w different.
  unfold run_held_value, switched_context, check_seal; simpl.
  destruct (sig_eq_dec (holder_sig h) (context_sig ctx)) as [same | _];
    [contradiction |].
  destruct (in_membrane (holder_context h) w); reflexivity.
Qed.
*)

(* The scenarios of the verdict. Alice (key 1, price 1) owns the contract
   in D1 and D6. Mallory (key 3, price 3) sends Alice's seal to it. In D4,
   Mallory runs Alice's sealed datum. *)
Definition alice_context : context := {| context_sig := Ground 1; context_price := 1 |}.
Definition mallory_context : context := {| context_sig := Ground 3; context_price := 3 |}.
Definition alice_holder : holder := {| holder_sig := Ground 1; holder_price := 1 |}.
Definition mallory_holder : holder := {| holder_sig := Ground 3; holder_price := 3 |}.
Definition alice_wallet : seal_wallet := KeyWallet 1.

(* Negative control (the held switch before the code lane of R-19): every
   value with a wallet seal takes the held switch, so its seal is checked
   against its holder. *)
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): a value
   without a wallet seal runs by run_value_rule_h, as the code before the
   change does, because run_value no longer switches. The name keeps the
   label of 2026-11-30: the code before the code lane of R-19. The last
   branch was:
  | _ => ChargedRun (run_value ctx held)
*)
Definition run_held_value_today (exit : run_exit) (ctx : context) (held : option holder)
    (v : held_value) : held_run :=
  match held_seal v with
  | WalletSeal w =>
      SealedRun (check_seal (switched_context ctx held) (switched_context ctx held) w)
  | _ => ChargedRun (run_value_rule_h ctx held)
  end.

(* D1: Mallory sends Alice's seal to Alice's contract. Today's code refuses
   it, although Alice is in the membrane of the running context, so the
   held switch refutes seal_checked_against_running_membrane. *)
Theorem nc_held_switch_refuses_d1 :
  in_membrane alice_context alice_wallet = true /\
  (forall exit,
     admitted (run_held_value_today exit alice_context (Some mallory_holder)
                 (solely_sealed alice_wallet)) = false) /\
  ~ (forall exit ctx held w,
       admitted (run_held_value_today exit ctx held (solely_sealed w)) = in_membrane ctx w).
Proof.
  assert (refused :
    forall exit,
      admitted (run_held_value_today exit alice_context (Some mallory_holder)
                  (solely_sealed alice_wallet)) = false).
  { intros exit.
    unfold run_held_value_today, switched_context, check_seal; simpl.
    destruct (sig_eq_dec (Ground 3) (Ground 1)) as [same | _];
      [discriminate same | reflexivity]. }
  split; [reflexivity |].
  split; [exact refused |].
  intros claim.
  specialize (claim VarExit alice_context (Some mallory_holder) alice_wallet).
  rewrite refused in claim. discriminate claim.
Qed.

(* D4: Mallory runs Alice's sealed datum. Today's code switches to Alice
   and admits her seal in Mallory's context, a lift, so the held switch
   refutes no_lift. Rule (a') refuses it. *)
Theorem nc_held_switch_lifts_d4 :
  (forall exit,
     run_held_value_today exit mallory_context (Some alice_holder)
       (solely_sealed alice_wallet) = SealedRun (SealAdmitted alice_wallet 1)) /\
  signer_of mallory_context alice_wallet = false /\
  held_by_context alice_wallet = false /\
  (forall exit,
     admitted (run_held_value exit mallory_context (Some alice_holder)
                 (solely_sealed alice_wallet)) = false) /\
  ~ (forall exit ctx held w payer price,
       run_held_value_today exit ctx held (solely_sealed w)
         = SealedRun (SealAdmitted payer price) ->
       signer_of ctx w = true \/ held_by_context w = true).
Proof.
  assert (lifted :
    forall exit,
      run_held_value_today exit mallory_context (Some alice_holder)
        (solely_sealed alice_wallet) = SealedRun (SealAdmitted alice_wallet 1)).
  { intros exit.
    unfold run_held_value_today, switched_context, check_seal; simpl.
    destruct (sig_eq_dec (Ground 1) (Ground 3)) as [same | _];
      [discriminate same | reflexivity]. }
  split; [exact lifted |].
  split; [reflexivity |].
  split; [reflexivity |].
  split; [intros exit; reflexivity |].
  intros claim.
  destruct (claim VarExit mallory_context (Some alice_holder) alice_wallet alice_wallet 1
              (lifted VarExit)) as [signer | held_wallet];
    discriminate.
Qed.

(* Negative control ((b') as posed): the seal is checked against the
   running membrane inside the held reducer, and its region takes the
   price of the held reducer. *)
(* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): a value
   without a wallet seal runs by run_value_rule_h, because run_value no
   longer switches. The last branch was:
  | _, _ => ChargedRun (run_value ctx held)
*)
Definition run_held_value_held_reducer_price (exit : run_exit) (ctx : context)
    (held : option holder) (v : held_value) : held_run :=
  match held_seal v, held_shape v with
  | WalletSeal w, SolelySigned => SealedRun (check_seal ctx (switched_context ctx held) w)
  | WalletSeal w, MixedShape =>
      SealedRun (check_seal (switched_context ctx held) (switched_context ctx held) w)
  | _, _ => ChargedRun (run_value_rule_h ctx held)
  end.

(* D6: D1 with Mallory's price 3. (b') charges Alice at price 3, not at her
   own price 1, so it refutes seal_pays_at_owner_price. Rule (a') charges
   her at price 1. *)
Theorem nc_held_reducer_price_d6 :
  (forall exit,
     run_held_value_held_reducer_price exit alice_context (Some mallory_holder)
       (solely_sealed alice_wallet) = SealedRun (SealAdmitted alice_wallet 3)) /\
  (forall exit,
     run_held_value exit alice_context (Some mallory_holder) (solely_sealed alice_wallet)
     = SealedRun (SealAdmitted alice_wallet 1)) /\
  context_price alice_context = 1 /\
  ~ (forall exit ctx held w payer price,
       run_held_value_held_reducer_price exit ctx held (solely_sealed w)
         = SealedRun (SealAdmitted payer price) ->
       payer = w /\ price = context_price ctx).
Proof.
  assert (held_price :
    forall exit,
      run_held_value_held_reducer_price exit alice_context (Some mallory_holder)
        (solely_sealed alice_wallet) = SealedRun (SealAdmitted alice_wallet 3)).
  { intros exit.
    unfold run_held_value_held_reducer_price, switched_context, check_seal; simpl.
    destruct (sig_eq_dec (Ground 3) (Ground 1)) as [same | _];
      [discriminate same | reflexivity]. }
  split; [exact held_price |].
  split; [intros exit; reflexivity |].
  split; [reflexivity |].
  intros claim.
  destruct (claim VarExit alice_context (Some mallory_holder) alice_wallet alice_wallet 3
              (held_price VarExit)) as [_ price].
  discriminate price.
Qed.

(* Negative control ((a') without the method exit): the method exit keeps
   the held switch. *)
Definition run_held_value_var_exit_only (exit : run_exit) (ctx : context)
    (held : option holder) (v : held_value) : held_run :=
  match exit with
  | VarExit => run_held_value exit ctx held v
  | MethodExit => run_held_value_today exit ctx held v
  end.

(* D1 at the method exit is refused, so the control refutes
   seal_checked_against_running_membrane. *)
Theorem nc_var_exit_only_refuses_d1_at_the_method_exit :
  in_membrane alice_context alice_wallet = true /\
  admitted (run_held_value_var_exit_only VarExit alice_context (Some mallory_holder)
              (solely_sealed alice_wallet)) = true /\
  admitted (run_held_value_var_exit_only MethodExit alice_context (Some mallory_holder)
              (solely_sealed alice_wallet)) = false /\
  ~ (forall exit ctx held w,
       admitted (run_held_value_var_exit_only exit ctx held (solely_sealed w))
       = in_membrane ctx w).
Proof.
  destruct nc_held_switch_refuses_d1 as [member [refused _]].
  assert (method_refused :
    admitted (run_held_value_var_exit_only MethodExit alice_context (Some mallory_holder)
                (solely_sealed alice_wallet)) = false).
  { exact (refused MethodExit). }
  split; [exact member |].
  split; [reflexivity |].
  split; [exact method_refused |].
  intros claim.
  specialize (claim MethodExit alice_context (Some mallory_holder) alice_wallet).
  rewrite method_refused, member in claim. discriminate claim.
Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3
   verdict of 2026-12-01, Q4: D5 runs inline, admitted at the owner's price;
   the coordinator's message of 2026-12-01 on SealClaimed). Negative control
   (rule (a') of R-19, the code before the change of lane F305, DR-146): a
   seal inside mixed data keeps the held switch. In D5, Mallory sends
   Alice's contract a mixed datum that carries Alice's seal. Rule (a')
   checks the seal against Mallory and refuses it, although Alice is in the
   membrane of the running context, so it refutes the widened
   seal_checked_against_running_membrane. The new rule admits the seal and
   charges Alice at her price. *)
Theorem nc_rule_h_refuses_d5 :
  in_membrane alice_context alice_wallet = true /\
  (forall exit,
     admitted (run_held_value_r19 exit alice_context (Some mallory_holder)
                 (mixed_sealed alice_wallet)) = false) /\
  (forall exit,
     run_held_value exit alice_context (Some mallory_holder) (mixed_sealed alice_wallet)
     = SealedRun (SealAdmitted alice_wallet 1)) /\
  ~ (forall exit ctx held v w,
       held_seal v = WalletSeal w ->
       admitted (run_held_value_r19 exit ctx held v) = in_membrane ctx w).
Proof.
  assert (refused :
    forall exit,
      admitted (run_held_value_r19 exit alice_context (Some mallory_holder)
                  (mixed_sealed alice_wallet)) = false).
  { intros exit.
    unfold run_held_value_r19, switched_context, check_seal; simpl.
    destruct (sig_eq_dec (Ground 3) (Ground 1)) as [same | _];
      [discriminate same | reflexivity]. }
  split; [reflexivity |].
  split; [exact refused |].
  split; [intros exit; reflexivity |].
  intros claim.
  specialize (claim VarExit alice_context (Some mallory_holder)
                (mixed_sealed alice_wallet) alice_wallet eq_refl).
  rewrite refused in claim. discriminate claim.
Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267,
   F:305, F:308, F:530 (D81); the ARB3 verdict of 2026-12-01, Q1 (c) and
   (d), Q3 changes 1, 2 and 4, and output 7; the RT3 verdict of 2026-12-01,
   Q1 (3), Q4 and Q5): a body without a seal record.

   A system body (genesis code, the code of a system deployment, and
   residue) has no seal record. It runs every value, its own and a
   received one, in residue mode, with no owner and no caller, for the
   deployment whose run fires it (the firer).
   - Its work, and the work of a process that it holds, is charged to the
     firer at the firer's price (F:267; F:530, D81: "A surface with no seal
     record is charged to the client whose run fired it").
   - The items that it leaves are residue, and a residue item records no
     caller (the ARB3 verdict, output 7: datums and residues carry no
     caller). A later deployment that fires one is the firer of that
     firing, so it pays for it.
   - It has no authority (F:308: "Code without a seal record has no
     authority"). The owner check refuses a seal that names the key of a
     wallet, and a stack outside every seal has no payer. The body acts
     only through the unforgeable names that it holds (F:308: "the
     proof-of-stake contract acts through unforgeable names and handles it
     alone holds"), and the owner check admits those, as held (change 4,
     as the RT3 verdict, Q4, restates it).

   Results, with no axiom:
   - system_body_work_is_charged_to_the_firer: a body without a seal
     record charges every value that it runs, its own or a received one,
     to the firer at the firer's price, whatever the holder of the value.
   - residue_item_has_no_caller and fired_residue_item_charges_its_firer:
     a residue item records no caller, and every later firing of it
     charges the deployment that fires it.
   - seal_in_system_body_is_refused: the owner check of a body without a
     seal record admits exactly the unforgeable names. It refuses every
     seal that names a key and every stack outside every seal.
   - Negative controls: nc_held_outside_residue_charges_the_caller (the
     held_process_reducer that lane F305 removed, DR-146, which left residue
     mode for the caller that the system body recorded),
     nc_system_caller_charges_the_caller (the H5 and H6 that lane F305
     removed: a residue item records the caller of the data that fired the
     system body, and its later firing runs for that caller),
     nc_running_deployment_authority_admits_the_firers_seal (changes 1 and 2
     without change 4, the route of the RT3 verdict, Q1 (3): the owner check
     of a system body takes the firer's authority, so a seal that names the
     firer passes and a bare stack draws on the firer's wallet),
     nc_stacks_unchecked_admit_a_bare_stack (change 4 for seals only) and
     nc_unforgeable_name_is_refused (the order of 3c5d4fe4c, which reads the
     signers of a region before held_or_signed, so that it refuses the names
     that the body holds).

   Rust correspondence (the code of changes 1, 2 and 4 is in the tree: the
   ca-canary merge of 2026-12-01, lane F305, DR-146): reduce.rs, the
   EVarBody and EMethodBody exits (:2755-2817; change 2: a held process runs
   in the body's own reducer, in residue mode), stack_writer (:3708-3737)
   and check_region_signature (:3739-3789; change 4: in residue mode with no
   owner, a stack outside every seal is refused, and the body has no
   signers, so held_or_signed, :10949-10955, passes only the unforgeable
   names); accounting/owner_funding.rs body_context and fired_body_context
   (:2502-2622; change 1: a system body has no caller), opened_region
   (:2775-2837; a send takes the region that its context opens, and no datum
   records a caller) and context_signature (:3103-3122). The controls are
   the code before the change: held_process_reducer
   (reduce.rs@14b867d52:679-712), system_body_caller
   (owner_funding.rs@14b867d52:1698-1727; H6), held_send_record (:2498-2535;
   H5) and residue_owner (:2363-2371), and the It-was lines of stack_writer
   (reduce.rs:3717) and check_region_signature (reduce.rs:3773), which read
   the signature of the running deployment in a system body. TLA+ companion:
   formal/tlaplus/cost_accounted_rho/HeldProvenance.tla
   (SystemWorkChargedToFirer, NoCallerRecorded and
   NoAuthorityWithoutSealRecord). *)

(* The seal record of a body: a body with one runs for its owner, and a
   body without one is a system body. *)
Inductive seal_record := Recorded (owner : context) | NoSealRecord.

(* The charge of a value that a body runs for the firer. A body with a seal
   record runs it for its owner (F:305), and a body without one runs it for
   the firer (F:267, D81). The holder of the value changes neither. *)
Definition body_charge (firer : context) (record : seal_record) (held : option holder)
    : charge :=
  match record with
  | Recorded owner => run_value owner held
  | NoSealRecord => run_value firer held
  end.

Theorem system_body_work_is_charged_to_the_firer :
  forall firer held, body_charge firer NoSealRecord held = context_charge firer.
Proof. intros firer held. reflexivity. Qed.

(* Today's code: held_process_reducer leaves residue mode, and a process
   that a system body holds runs for residue_owner(), the caller that the
   system body records, when there is one. *)
Definition body_charge_outside_residue (firer : context) (caller : option holder)
    (record : seal_record) (held : option holder) : charge :=
  match record, held, caller with
  | NoSealRecord, Some _, Some recorded_caller => holder_charge recorded_caller
  | _, _, _ => body_charge firer record held
  end.

(* Negative control: held_process_reducer, which lane F305 removed (DR-146),
   charges a process that a system body holds to the recorded caller, not to
   the firer. It refutes system_body_work_is_charged_to_the_firer. *)
Theorem nc_held_outside_residue_charges_the_caller :
  exists firer recorded_caller h,
    holder_sig recorded_caller <> context_sig firer /\
    charge_sig (body_charge_outside_residue firer (Some recorded_caller) NoSealRecord (Some h))
      = holder_sig recorded_caller /\
    body_charge firer NoSealRecord (Some h) = context_charge firer.
Proof.
  exists {| context_sig := Ground 3; context_price := 3 |},
         {| holder_sig := Ground 1; holder_price := 1 |},
         {| holder_sig := Ground 2; holder_price := 2 |}.
  split; [discriminate |].
  split; reflexivity.
Qed.

(* A residue item: the seal that a system body stores, and the caller that
   the item records. *)
Record residue_item := { item_seal : region; item_caller : option holder }.

(* The residue item that a system body leaves for payer p in deployment d,
   for an item of entropy e: its seal is the residue region, and it records
   no caller. *)
Definition leave_residue (p : sig) (d e : nat) : residue_item :=
  {| item_seal := stored_seal SystemBody p d e; item_caller := None |}.

(* Today's code (H5 and H6): the residue item records the caller of the
   data that fired the system body (held_send_record, system_body_caller). *)
Definition leave_residue_with_caller (caller : option holder) (p : sig) (d e : nat)
    : residue_item :=
  {| item_seal := stored_seal SystemBody p d e; item_caller := caller |}.

(* A later firing of a residue item is a system body. It runs for the
   caller that the item records (system_body_caller), else for its firer. *)
Definition fire_residue (firer : context) (item : residue_item) : charge :=
  match item_caller item with
  | Some recorded_caller => holder_charge recorded_caller
  | None => body_charge firer NoSealRecord None
  end.

Theorem residue_item_has_no_caller :
  forall p d e, item_caller (leave_residue p d e) = None.
Proof. intros p d e. reflexivity. Qed.

Theorem fired_residue_item_charges_its_firer :
  forall firer p d e, fire_residue firer (leave_residue p d e) = context_charge firer.
Proof. intros firer p d e. reflexivity. Qed.

(* Negative control: H5 and H6, which lane F305 removed (DR-146), record the
   caller on the residue item, so a later firing charges that caller and not
   the firer. It refutes residue_item_has_no_caller and
   fired_residue_item_charges_its_firer. *)
Theorem nc_system_caller_charges_the_caller :
  exists firer recorded_caller p d e,
    holder_sig recorded_caller <> context_sig firer /\
    item_caller (leave_residue_with_caller (Some recorded_caller) p d e)
      = Some recorded_caller /\
    charge_sig (fire_residue firer (leave_residue_with_caller (Some recorded_caller) p d e))
      = holder_sig recorded_caller /\
    fire_residue firer (leave_residue p d e) = context_charge firer.
Proof.
  exists {| context_sig := Ground 3; context_price := 3 |},
         {| holder_sig := Ground 1; holder_price := 1 |}, (Ground 2), 0, 0.
  split; [discriminate |].
  repeat split; reflexivity.
Qed.

(* What a seal or a stack names in a body: the wallet of a seal, or no
   wallet, for a stack outside every seal (the arm of stack_writer with no
   region). *)
Inductive authority_use := SealOf (w : seal_wallet) | BareStack.

(* The owner check of a body (check_region_signature, and stack_writer for
   a bare stack). A body with a seal record admits a seal in its owner's
   membrane and pays a bare stack from its owner. A body without one admits
   only the unforgeable names that it holds (F:308), so it refuses a seal
   that names a key, and a bare stack (change 4). *)
Definition body_admits (record : seal_record) (u : authority_use) : bool :=
  match record, u with
  | Recorded owner, SealOf w => in_membrane owner w
  | Recorded _, BareStack => true
  | NoSealRecord, SealOf w => held_by_context w
  | NoSealRecord, BareStack => false
  end.

Theorem seal_in_system_body_is_refused :
  forall u,
    body_admits NoSealRecord u = true <-> exists name, u = SealOf (NameWallet name).
Proof.
  intros [[key | name] |]; simpl; split.
  - intros refused. discriminate refused.
  - intros [name same]. discriminate same.
  - intros _. exists name. reflexivity.
  - intros _. reflexivity.
  - intros refused. discriminate refused.
  - intros [name same]. discriminate same.
Qed.

(* Changes 1 and 2 without change 4 (the RT3 verdict of 2026-12-01, Q1
   (3)): the owner check of a body without a seal record takes the
   authority of the firer, because context_signature falls back to the
   running deployment, so a seal that names the firer passes and a bare
   stack draws on the firer's wallet. *)
Definition body_admits_for_the_firer (firer : context) (record : seal_record)
    (u : authority_use) : bool :=
  match record, u with
  | NoSealRecord, SealOf w => in_membrane firer w
  | NoSealRecord, BareStack => true
  | _, _ => body_admits record u
  end.

(* Negative control: the route of the RT3 verdict, Q1 (3). A later
   deployment Z fires a residue receive that another deployment left, and
   the body draws on Z's wallet through a seal that names Z or through a
   bare stack. It refutes seal_in_system_body_is_refused. *)
Theorem nc_running_deployment_authority_admits_the_firers_seal :
  exists firer key,
    context_sig firer = Ground key /\
    body_admits_for_the_firer firer NoSealRecord (SealOf (KeyWallet key)) = true /\
    body_admits_for_the_firer firer NoSealRecord BareStack = true /\
    ~ (forall u, body_admits_for_the_firer firer NoSealRecord u = true
                 <-> exists name, u = SealOf (NameWallet name)).
Proof.
  exists {| context_sig := Ground 3; context_price := 3 |}, 3.
  split; [reflexivity |].
  split; [reflexivity |].
  split; [reflexivity |].
  intros claim.
  destruct (proj1 (claim BareStack) eq_refl) as [name same].
  discriminate same.
Qed.

(* Change 4 for seals only: the owner check of a body without a seal record
   refuses a seal that names a key, but a bare stack still draws on the
   firer's wallet. *)
Definition body_admits_seals_only (record : seal_record) (u : authority_use) : bool :=
  match record, u with
  | NoSealRecord, BareStack => true
  | _, _ => body_admits record u
  end.

(* Negative control: with change 4 for seals only, a body without a seal
   record admits a bare stack. It refutes seal_in_system_body_is_refused. *)
Theorem nc_stacks_unchecked_admit_a_bare_stack :
  body_admits_seals_only NoSealRecord BareStack = true /\
  body_admits NoSealRecord BareStack = false /\
  ~ (forall u, body_admits_seals_only NoSealRecord u = true
               <-> exists name, u = SealOf (NameWallet name)).
Proof.
  split; [reflexivity |].
  split; [reflexivity |].
  intros claim.
  destruct (proj1 (claim BareStack) eq_refl) as [name same].
  discriminate same.
Qed.

(* The order of 3c5d4fe4c: the owner check reads the signers of the region
   before held_or_signed, so a body without a seal record refuses an
   unforgeable name too, and the body cannot act through the names that it
   holds (F:308). *)
Definition body_admits_signers_first (record : seal_record) (u : authority_use) : bool :=
  match record, u with
  | NoSealRecord, SealOf _ => false
  | _, _ => body_admits record u
  end.

(* Negative control: the order of 3c5d4fe4c refuses an unforgeable name
   that a body without a seal record holds. It refutes
   seal_in_system_body_is_refused. *)
Theorem nc_unforgeable_name_is_refused :
  body_admits_signers_first NoSealRecord (SealOf (NameWallet 0)) = false /\
  body_admits NoSealRecord (SealOf (NameWallet 0)) = true /\
  ~ (forall u, body_admits_signers_first NoSealRecord u = true
               <-> exists name, u = SealOf (NameWallet name)).
Proof.
  split; [reflexivity |].
  split; [reflexivity |].
  intros claim.
  assert (named : exists name, SealOf (NameWallet 0) = SealOf (NameWallet name))
    by (exists 0; reflexivity).
  pose proof (proj2 (claim (SealOf (NameWallet 0))) named) as admitted_name.
  simpl in admitted_name. discriminate admitted_name.
Qed.

(* Added by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288,
   F:305; the ARB3 verdict of 2026-12-01, Q4; the coordinator's ruling of
   2026-12-01): the payer of the stored bytes of a stack that a kind alone
   signs.

   The mint or the payment of such a stack writes deposits, and the run
   that leaves them pays their stored bytes (F:288: "Whatever a run leaves
   in the tuplespace pays its storage as compute."). The stack names no
   wallet, so it runs for the context (F:305), and the ARB3 verdict (Q4)
   puts its bytes with it: "The stack runs for the owner, and its stored
   bytes go under the owner's region." A body with a seal record puts them
   under the region that it opens, as it puts the bytes of a send: its
   owner's, at the owner's price. A body without a seal record has no
   owner, so it charges them to the firer, at the firer's price, as it
   charges its work (F:267; system_body_work_is_charged_to_the_firer).

   Results, with no axiom:
   - stack_bytes_go_under_the_owner_region: in a body with a seal record,
     the stored bytes of the deposits are charged to the owner at the
     owner's price, whatever deployment fires the body.
   - stack_bytes_in_a_system_body_charge_the_firer: in a body without a
     seal record, they are charged to the firer at the firer's price.
   - Negative control: nc_stack_bytes_fallback_charges_the_firing_deployment
     (today's code: the store meter falls back to the region of the running
     deployment, at its price, in every body). In a body with a seal record
     that another deployment fires, it charges that deployment, so it
     refutes stack_bytes_go_under_the_owner_region; in a body without a
     seal record it agrees with the rule.

   Rust correspondence (the control is the code before lane F305's fix: the
   "It was:" lines, reduce.rs:4079-4084 and :3950-3955):
   eval_cost_signed_term (reduce.rs:3480-3604) passes the authority of the
   code that runs to mint_stacks and pay_stacks_from, whose store meters
   (SpaceStoreMeter, reduce.rs:4085-4090 and :3956-3961) register each
   deposit under store_meter_authority (reduce.rs:3745-3757) of it. In a
   fired owner body that authority has no region, and store_meter_authority
   adds the region that the body opens (opened_region,
   accounting/owner_funding.rs:2781), as a send does. A system body has no
   owner, so register_introduction (accounting/mod.rs:766-770) takes
   fallback_introduction_authority (:881-905): the running deployment, at
   the price of its budget. A payment of such a stack in a system body has
   no writer, so stack_writer (reduce.rs:3708-3737) refuses it and it leaves
   no deposit: the claim on a body without a seal record covers the mint.
   TLA+ companion: formal/tlaplus/cost_accounted_rho/HeldProvenance.tla
   (StackBytes; ReceivedRunsUnderContinuationMembrane and
   SystemWorkChargedToFirer; the control "stackBytesFallback"). *)

(* The charge of the stored bytes of the deposits of a stack that a kind
   alone signs, in a body that the deployment firer fires: the owner of a
   body with a seal record, else the firer. *)
Definition stack_bytes_charge (firer : context) (record : seal_record) : charge :=
  match record with
  | Recorded owner => context_charge owner
  | NoSealRecord => context_charge firer
  end.

Theorem stack_bytes_go_under_the_owner_region :
  forall firer owner, stack_bytes_charge firer (Recorded owner) = context_charge owner.
Proof. intros firer owner. reflexivity. Qed.

Theorem stack_bytes_in_a_system_body_charge_the_firer :
  forall firer, stack_bytes_charge firer NoSealRecord = context_charge firer.
Proof. intros firer. reflexivity. Qed.

(* Today's code: the store meter falls back to the region of the running
   deployment, the firer, at its price, in every body. *)
Definition stack_bytes_charge_fallback (firer : context) (record : seal_record) : charge :=
  context_charge firer.

(* Negative control: today's fallback charges the deployment that fires a
   body with a seal record, not its owner, for the stored bytes of the
   deposits (Alice owns the body, and Mallory fires it). It refutes
   stack_bytes_go_under_the_owner_region, and it agrees with the rule in a
   body without a seal record. *)
Theorem nc_stack_bytes_fallback_charges_the_firing_deployment :
  (exists firer owner,
     context_sig owner <> context_sig firer /\
     charge_sig (stack_bytes_charge_fallback firer (Recorded owner)) = context_sig firer /\
     stack_bytes_charge firer (Recorded owner) = context_charge owner) /\
  (forall firer,
     stack_bytes_charge_fallback firer NoSealRecord = stack_bytes_charge firer NoSealRecord) /\
  ~ (forall firer owner,
       stack_bytes_charge_fallback firer (Recorded owner) = context_charge owner).
Proof.
  split.
  - exists {| context_sig := Ground 3; context_price := 3 |},
           {| context_sig := Ground 1; context_price := 1 |}.
    split; [discriminate |].
    split; reflexivity.
  - split.
    + intros firer. reflexivity.
    + intros claim.
      specialize (claim {| context_sig := Ground 3; context_price := 3 |}
                        {| context_sig := Ground 1; context_price := 1 |}).
      unfold stack_bytes_charge_fallback, context_charge in claim; simpl in claim.
      discriminate claim.
Qed.
