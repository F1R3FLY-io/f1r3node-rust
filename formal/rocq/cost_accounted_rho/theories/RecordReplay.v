(** * RecordReplay: the record and the replay of one protocol-6 block

    Model M3 of the ca-canary merge of 2026-11-25 (DR-139). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/RecordReplay.tla.

    One validator plays the block and writes its record. For each envelope
    the record holds the gate verdict, the COMM and stored-byte charge, and
    the journal of REV moves (f1r3lang-cost-accounting.tex, "The record").
    Play may run the admitted envelopes in any order (Decision 89). Every
    other validator replays the block in block order from the same
    pre-state. It accepts the record only when it recomputes every recorded
    part ("Replay recomputes each firing's cost and rejects a record that
    differs").

    The record is keyed by the identity of the envelope. The identity of a
    v6.1 envelope is its 32-byte DeployIdV6, and its legacy signature field
    is empty (deploy-envelope-v6-1.md). Entries are written in block order,
    so a later entry with the same key replaces an earlier one.

    The gate is the first-come rule of ca-canary: an envelope is admitted
    when its commitment fits the pre-state balance of its payer less what
    earlier admitted envelopes of the block committed on that wallet
    (casper/src/rust/v6/gate.rs, [decide]).

    Envelopes are numbered 0 .. n-1 in block order. The journal of an
    admitted envelope i is [S i], so the journals of two admitted envelopes
    differ; an envelope that is not admitted moves nothing.

    The module proves, with no axiom, one theorem for each invariant of the
    TLA+ model:
    - [recorded_equals_recomputed] (RecordedEqualsRecomputed): when replay
      accepts a record, the record's entry of every envelope equals the
      entry that replay recomputes;
    - [order_independent_charge] (OrderIndependentCharge): in every play
      order of the admitted envelopes, each charge equals the charge that
      replay computes in block order;
    - [honest_record_accepted] (HonestRecordAccepted): replay accepts the
      record of an honest play in any order.
    Three proved negative controls refute three wrong rules, one for each
    failing configuration of the TLA+ model: a byte charge that reads the
    live store (ReplayReadsLiveSizes), a replay that does not compare the
    journal (DropJournal), and a record keyed by the empty legacy signature
    (KeyByLegacySig).

    The code binding of the model is the Rust test
    a_two_envelope_record_keys_each_entry_by_deploy_id_and_replays in
    casper/tests/v6/block_executor_spec.rs. *)

From Stdlib Require Import Arith Lia Bool Lists.List.
Import ListNotations.

Definition wallet := nat.
Definition channel := nat.
Definition key := nat.

(** An envelope of the block: its paying wallet, its commitment (delta
    times price), the channel on which its run stores data, and the bytes
    that its run stores. *)
Record envelope := { payer : wallet; need : nat; chan : channel; bytes : nat }.

Definition no_envelope : envelope := {| payer := 0; need := 0; chan := 0; bytes := 0 |}.

Definition update (f : nat -> nat) (i v : nat) : nat -> nat :=
  fun x => if Nat.eqb x i then v else f x.

Definition member (x : nat) (xs : list nat) : bool := existsb (Nat.eqb x) xs.

Lemma member_true_iff : forall x xs, member x xs = true <-> In x xs.
Proof.
  intros x xs. unfold member. rewrite existsb_exists. split.
  - intros [y [inside same]]. apply Nat.eqb_eq in same. subst y. exact inside.
  - intros inside. exists x. split; [exact inside | apply Nat.eqb_refl].
Qed.

(** ** The first-come gate *)

(** [decide] in block order: an envelope is admitted when the commitments
    on its payer plus its need fit the payer's pre-state balance. *)
Fixpoint verdicts_from (balance committed : wallet -> nat) (es : list envelope) : list bool :=
  match es with
  | [] => []
  | e :: rest =>
      if committed (payer e) + need e <=? balance (payer e)
      then true :: verdicts_from balance (update committed (payer e)
                                            (committed (payer e) + need e)) rest
      else false :: verdicts_from balance committed rest
  end.

Definition verdicts (balance : wallet -> nat) (es : list envelope) : list bool :=
  verdicts_from balance (fun _ => 0) es.

Definition admitted_at (balance : wallet -> nat) (es : list envelope) (i : nat) : bool :=
  nth i (verdicts balance es) false.

(** The admitted envelopes, in block order. *)
Definition admitted (balance : wallet -> nat) (es : list envelope) : list nat :=
  filter (admitted_at balance es) (seq 0 (length es)).

(** ** Charges, play and replay *)

(** A charge rule reads the store that the run sees and the envelope. *)
Definition charge_rule := list channel -> envelope -> nat.

(** The rule of the branch meter: one COMM and the bytes that the run
    stores. The stored bytes come from the run, not from the store. *)
Definition sized_charge : charge_rule := fun _ e => 1 + bytes e.

(** The runs of the envelopes [ord], in that order: each run reads the
    store, pays its charge and stores on its channel. The result maps each
    envelope to its charge. *)
Fixpoint run_in_order (rule : charge_rule) (es : list envelope) (store : list channel)
    (charges : nat -> nat) (ord : list nat) : nat -> nat :=
  match ord with
  | [] => charges
  | i :: rest =>
      run_in_order rule es (chan (nth i es no_envelope) :: store)
        (update charges i (rule store (nth i es no_envelope))) rest
  end.

(** Play runs the admitted envelopes in any order [ord]. An envelope that
    does not run is charged 0. *)
Definition play (rule : charge_rule) (es : list envelope) (ord : list nat) : nat -> nat :=
  run_in_order rule es [] (fun _ => 0) ord.

(** Replay runs the admitted envelopes in block order. *)
Definition replay_charges (rule : charge_rule) (balance : wallet -> nat) (es : list envelope)
    : nat -> nat :=
  play rule es (admitted balance es).

Definition journal_of (balance : wallet -> nat) (es : list envelope) (i : nat) : nat :=
  if admitted_at balance es i then S i else 0.

(** ** Entries and the record *)

Record entry := { verdict : bool; charge : nat; journal : nat }.

(** The entry that replay recomputes. *)
Definition recomputed (rule : charge_rule) (balance : wallet -> nat) (es : list envelope)
    (i : nat) : entry :=
  {| verdict := admitted_at balance es i;
     charge := replay_charges rule balance es i;
     journal := journal_of balance es i |}.

(** The entry that play measures. *)
Definition played (rule : charge_rule) (balance : wallet -> nat) (es : list envelope)
    (ord : list nat) (i : nat) : entry :=
  {| verdict := admitted_at balance es i;
     charge := play rule es ord i;
     journal := journal_of balance es i |}.

(** The proposer may change the entry of envelope 0. *)
Inductive forgery := Honest | ForgeCharge | ForgeJournal.

Definition written (forged : forgery) (e : entry) (i : nat) : entry :=
  match forged, i with
  | ForgeCharge, 0 => {| verdict := verdict e; charge := S (charge e); journal := journal e |}
  | ForgeJournal, 0 => {| verdict := verdict e; charge := charge e; journal := S (journal e) |}
  | _, _ => e
  end.

(** The key of an envelope: its DeployIdV6, which differs for every
    envelope, or the empty legacy signature, which is the same for every
    v6.1 envelope. *)
Definition deploy_id (i : nat) : key := S i.

Definition legacy_sig (_ : nat) : key := 0.

Lemma deploy_id_injective : forall a b, deploy_id a = deploy_id b -> a = b.
Proof. unfold deploy_id. intros a b same. lia. Qed.

(** The record: the entries of envelopes 0 .. n-1 under their keys, in
    block order. *)
Definition record_of (keyf : nat -> key) (entries : nat -> entry) (n : nat)
    : list (key * entry) :=
  map (fun i => (keyf i, entries i)) (seq 0 n).

(** The entry under a key: a later entry with the same key replaces an
    earlier one. *)
Fixpoint lookup (k : key) (r : list (key * entry)) : option entry :=
  match r with
  | [] => None
  | (k', e) :: rest =>
      match lookup k rest with
      | Some later => Some later
      | None => if Nat.eqb k k' then Some e else None
      end
  end.

(** Replay compares the verdict, the charge and, unless [compare_journal]
    is false, the journal. *)
Definition entry_matches (compare_journal : bool) (e r : entry) : bool :=
  Bool.eqb (verdict e) (verdict r) && Nat.eqb (charge e) (charge r) &&
  (negb compare_journal || Nat.eqb (journal e) (journal r)).

(** Replay accepts a record when the entry under the key of every envelope
    matches the expected entry. *)
Definition accepts (compare_journal : bool) (keyf : nat -> key) (r : list (key * entry))
    (expected : nat -> entry) (n : nat) : bool :=
  forallb (fun i => match lookup (keyf i) r with
                    | Some e => entry_matches compare_journal e (expected i)
                    | None => false
                    end) (seq 0 n).

(** ** RecordedEqualsRecomputed *)

Lemma entry_matches_true : forall e r, entry_matches true e r = true -> e = r.
Proof.
  intros [v c j] [v' c' j'] matched. unfold entry_matches in matched. simpl in matched.
  apply andb_prop in matched as [verdict_charge journals].
  apply andb_prop in verdict_charge as [verdicts' charges].
  apply Bool.eqb_prop in verdicts'. apply Nat.eqb_eq in charges.
  apply Nat.eqb_eq in journals. subst. reflexivity.
Qed.

Lemma accepted_entries_equal : forall keyf r expected n,
  accepts true keyf r expected n = true ->
  forall i, i < n -> lookup (keyf i) r = Some (expected i).
Proof.
  intros keyf r expected n accepted i below.
  unfold accepts in accepted. rewrite forallb_forall in accepted.
  assert (In i (seq 0 n)) as inside by (apply in_seq; lia).
  specialize (accepted i inside). revert accepted. cbv beta.
  destruct (lookup (keyf i) r) as [e|]; intros accepted; [|discriminate accepted].
  apply entry_matches_true in accepted. subst e. reflexivity.
Qed.

Theorem recorded_equals_recomputed : forall rule balance es keyf r,
  accepts true keyf r (recomputed rule balance es) (length es) = true ->
  forall i, i < length es -> lookup (keyf i) r = Some (recomputed rule balance es i).
Proof.
  intros rule balance es keyf r accepted.
  exact (accepted_entries_equal keyf r (recomputed rule balance es) (length es) accepted).
Qed.

(** ** OrderIndependentCharge *)

(** A rule that does not read the store charges each run the same in every
    order. *)
Lemma run_in_order_store_blind : forall (rule : charge_rule) (g : envelope -> nat),
  (forall store e, rule store e = g e) ->
  forall es ord store charges i,
    run_in_order rule es store charges ord i =
    if member i ord then g (nth i es no_envelope) else charges i.
Proof.
  intros rule g blind es ord.
  induction ord as [|j rest IH]; intros store charges i; simpl; [reflexivity|].
  rewrite IH. unfold member, update. simpl.
  destruct (existsb (Nat.eqb i) rest) eqn:later.
  - rewrite orb_true_r. reflexivity.
  - rewrite orb_false_r, blind.
    destruct (Nat.eqb i j) eqn:same; [|reflexivity].
    apply Nat.eqb_eq in same. subst. reflexivity.
Qed.

Theorem order_independent_charge : forall balance es ord,
  (forall i, In i ord <-> In i (admitted balance es)) ->
  forall i, play sized_charge es ord i = replay_charges sized_charge balance es i.
Proof.
  intros balance es ord same i.
  unfold replay_charges, play.
  rewrite !(run_in_order_store_blind sized_charge (fun e => 1 + bytes e)
              (fun _ _ => eq_refl)).
  destruct (member i ord) eqn:in_order;
    destruct (member i (admitted balance es)) eqn:in_block; try reflexivity.
  - apply member_true_iff in in_order. apply same in in_order.
    apply member_true_iff in in_order. congruence.
  - apply member_true_iff in in_block. apply same in in_block.
    apply member_true_iff in in_block. congruence.
Qed.

(** ** HonestRecordAccepted *)

Lemma lookup_absent : forall k r,
  (forall kv, In kv r -> fst kv <> k) -> lookup k r = None.
Proof.
  intros k r. induction r as [|[k' e] rest IH]; intros absent; simpl; [reflexivity|].
  rewrite IH by (intros kv inside; apply absent; right; exact inside).
  destruct (Nat.eqb k k') eqn:same; [|reflexivity].
  apply Nat.eqb_eq in same. exfalso.
  apply (absent (k', e) (or_introl eq_refl)). simpl. symmetry. exact same.
Qed.

Lemma lookup_record_from : forall (keyf : nat -> key) (entries : nat -> entry),
  (forall a b, keyf a = keyf b -> a = b) ->
  forall n s i, s <= i < s + n ->
  lookup (keyf i) (map (fun j => (keyf j, entries j)) (seq s n)) = Some (entries i).
Proof.
  intros keyf entries injective n.
  induction n as [|n IH]; intros s i range; [lia|].
  simpl. destruct (Nat.eq_dec i s) as [same|other].
  - subst i. rewrite lookup_absent.
    + rewrite Nat.eqb_refl. reflexivity.
    + intros kv inside. apply in_map_iff in inside.
      destruct inside as [j [pair_is j_inside]]. subst kv. simpl.
      apply in_seq in j_inside. intros keys_same.
      apply injective in keys_same. lia.
  - rewrite (IH (S s) i) by lia. reflexivity.
Qed.

Lemma lookup_record_of : forall keyf entries n i,
  (forall a b, keyf a = keyf b -> a = b) -> i < n ->
  lookup (keyf i) (record_of keyf entries n) = Some (entries i).
Proof.
  intros keyf entries n i injective below. unfold record_of.
  apply (lookup_record_from keyf entries injective n 0 i). lia.
Qed.

Lemma entry_matches_refl : forall e, entry_matches true e e = true.
Proof.
  intros [v c j]. unfold entry_matches. simpl.
  rewrite !Nat.eqb_refl. destruct v; reflexivity.
Qed.

Theorem honest_record_accepted : forall balance es ord,
  (forall i, In i ord <-> In i (admitted balance es)) ->
  accepts true deploy_id
    (record_of deploy_id
       (fun i => written Honest (played sized_charge balance es ord i) i) (length es))
    (recomputed sized_charge balance es) (length es) = true.
Proof.
  intros balance es ord same.
  unfold accepts. apply forallb_forall. intros i inside. cbv beta.
  apply in_seq in inside.
  rewrite (lookup_record_of deploy_id _ (length es) i deploy_id_injective) by lia.
  unfold written, played, recomputed. cbv beta iota.
  rewrite (order_independent_charge balance es ord same i).
  apply entry_matches_refl.
Qed.

(** ** Negative controls *)

(** Wallets 0 and 1 hold 2 each. Two envelopes from different wallets
    each store 2 bytes on channel 0. The gate admits both. *)
Definition two_each : wallet -> nat := fun _ => 2.

Definition same_channel_pair : list envelope :=
  [{| payer := 0; need := 1; chan := 0; bytes := 2 |};
   {| payer := 1; need := 1; chan := 0; bytes := 2 |}].

(** ReplayReadsLiveSizes: a run that stores on a channel that the store
    already holds pays no bytes. *)
Definition live_sized_charge : charge_rule :=
  fun store e => 1 + (if member (chan e) store then 0 else bytes e).

(** N1 (refutes OrderIndependentCharge): play runs envelope 1 first, so
    envelope 0 finds channel 0 stored and pays 1. Replay runs envelope 0
    first and charges it 3. The sized charge is 3 in both orders. *)
Theorem nc_replay_reads_live_sizes_changes_the_charge :
  admitted two_each same_channel_pair = [0; 1] /\
  play live_sized_charge same_channel_pair [1; 0] 0 = 1 /\
  replay_charges live_sized_charge two_each same_channel_pair 0 = 3 /\
  play sized_charge same_channel_pair [1; 0] 0 = 3 /\
  replay_charges sized_charge two_each same_channel_pair 0 = 3.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** N2 (refutes RecordedEqualsRecomputed): the proposer adds 1 to the
    journal of envelope 0. A replay that does not compare the journal
    accepts the record, whose entry then differs from the recomputed one.
    A replay that compares the journal rejects it. *)
Definition forged_journal_record : list (key * entry) :=
  record_of deploy_id
    (fun i => written ForgeJournal (played sized_charge two_each same_channel_pair [0; 1] i) i)
    2.

Theorem nc_drop_journal_accepts_a_forged_journal :
  accepts false deploy_id forged_journal_record
    (recomputed sized_charge two_each same_channel_pair) 2 = true /\
  option_map journal (lookup (deploy_id 0) forged_journal_record) = Some 2 /\
  journal (recomputed sized_charge two_each same_channel_pair 0) = 1 /\
  accepts true deploy_id forged_journal_record
    (recomputed sized_charge two_each same_channel_pair) 2 = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** N3 (refutes HonestRecordAccepted): keyed by the empty legacy signature,
    the record keeps only the entry of envelope 1, so replay finds the
    journal 2 for envelope 0 and rejects the honest record. Keyed by
    DeployIdV6, the same record is accepted. *)
Definition honest_entries (i : nat) : entry :=
  written Honest (played sized_charge two_each same_channel_pair [0; 1] i) i.

Theorem nc_key_by_legacy_sig_rejects_an_honest_record :
  accepts true legacy_sig (record_of legacy_sig honest_entries 2)
    (recomputed sized_charge two_each same_channel_pair) 2 = false /\
  option_map journal (lookup (legacy_sig 0) (record_of legacy_sig honest_entries 2)) = Some 2 /\
  accepts true deploy_id (record_of deploy_id honest_entries 2)
    (recomputed sized_charge two_each same_channel_pair) 2 = true.
Proof. vm_compute. repeat split; reflexivity. Qed.
