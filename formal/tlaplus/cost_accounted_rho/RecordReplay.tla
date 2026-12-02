---------------------------- MODULE RecordReplay ----------------------------
(***************************************************************************)
(* Model M3 of the ca-canary merge of 2026-11-25 (DR-139): the record and *)
(* the replay of one protocol-6 block.                                    *)
(*                                                                         *)
(* One validator plays the block and writes its record. For each envelope *)
(* the record holds the gate verdict, the COMM and stored-byte charge, and *)
(* the journal of REV moves (f1r3lang-cost-accounting.tex, "The record"). *)
(* Play may run the admitted envelopes in any order (Decision 89). Every  *)
(* other validator replays the block in block order from the same         *)
(* pre-state. It accepts the record only when it recomputes every         *)
(* recorded part (D6; "Replay recomputes each firing's cost and rejects a *)
(* record that differs").                                                  *)
(*                                                                         *)
(* The record is keyed by the identity of the envelope. The identity of a *)
(* v6.1 envelope is its 32-byte DeployIdV6, and its legacy signature      *)
(* field is empty (deploy-envelope-v6-1.md).                               *)
(*                                                                         *)
(* The gate is the first-come rule of ca-canary: an envelope is admitted  *)
(* when its commitment fits the pre-state balance of its payer less what  *)
(* earlier admitted envelopes of the block committed on that wallet.      *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   RecordedEqualsRecomputed  an accepted record equals the replay.      *)
(*   OrderIndependentCharge    each charge is the same in play and in     *)
(*                             replay, whatever the play order.           *)
(*   HonestRecordAccepted      replay accepts the record of an honest     *)
(*                             play.                                       *)
(*                                                                         *)
(* Failing configurations (constant Defect), one for each invariant:      *)
(*   ReplayReadsLiveSizes  the byte charge reads the live store, so it    *)
(*                         depends on the run order. It refutes           *)
(*                         OrderIndependentCharge (the example of the     *)
(*                         stall-loop design, revision 2).                 *)
(*   DropJournal           replay does not compare the journal. It        *)
(*                         refutes RecordedEqualsRecomputed.               *)
(*   KeyByLegacySig        the record is keyed by the legacy signature,   *)
(*                         which is empty for every v6.1 envelope. It     *)
(*                         refutes HonestRecordAccepted.                   *)
(*                                                                         *)
(* Bound to: casper/src/rust/v6/executor.rs (replay_held), gate.rs        *)
(* (decide, check_recorded), block_record.rs and the test                  *)
(* a_two_envelope_record_keys_each_entry_by_deploy_id_and_replays          *)
(* (casper/tests/v6/block_executor_spec.rs).                               *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    N,          \* the number of envelopes in the block, in block order 1..N
    Wallets,    \* a set of model values
    Channels,   \* a set of model values
    MaxBalance, \* each pre-state balance ranges over 0..MaxBalance
    MaxNeed,    \* each commitment ranges over 1..MaxNeed
    MaxBytes,   \* each count of stored bytes ranges over 1..MaxBytes
    Defect      \* "None", "ReplayReadsLiveSizes", "DropJournal" or "KeyByLegacySig"

ASSUME /\ N \in Nat \ {0}
       /\ MaxBalance \in Nat
       /\ MaxNeed \in Nat \ {0}
       /\ MaxBytes \in Nat \ {0}
       /\ Defect \in {"None", "ReplayReadsLiveSizes", "DropJournal", "KeyByLegacySig"}

Envelopes == 1..N
EmptyLegacySig == "empty-legacy-sig"
Forgeries == {"None", "Charge", "Journal"}

VARIABLES
    balance0,   \* the pre-state balance of each wallet
    payer,      \* the paying wallet of each envelope
    need,       \* the commitment of each envelope (delta times price)
    chan,       \* the channel on which each run stores its data
    bytes,      \* the stored bytes of each run
    forgery,    \* the part of the record that the proposer changes
    pc,         \* "play", "replay" or "done"
    playOrder,  \* the order in which play ran the admitted envelopes
    liveStore,  \* the channels written so far in play
    playCharge, \* the charge that play measured for each envelope
    record,     \* the record: a function from keys to entries
    accepted    \* whether replay accepted the record

scenario == <<balance0, payer, need, chan, bytes>>
vars == <<scenario, forgery, pc, playOrder, liveStore, playCharge, record, accepted>>

Range(s) == {s[k] : k \in DOMAIN s}

RECURSIVE SumOver(_, _)
SumOver(f, S) ==
    IF S = {} THEN 0
    ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumOver(f, S \ {x})

(* The first-come gate (gate.rs decide): the verdicts of envelopes 1..i.  *)
RECURSIVE Verdicts(_)
Verdicts(i) ==
    IF i = 0 THEN <<>>
    ELSE LET prev == Verdicts(i - 1)
             earlier == 1..(i - 1)
             committed == SumOver([j \in earlier |->
                              IF prev[j] /\ payer[j] = payer[i] THEN need[j] ELSE 0],
                              earlier)
         IN Append(prev, committed + need[i] <= balance0[payer[i]])

Gate == Verdicts(N)
Admitted == {i \in Envelopes : Gate[i]}

(* The charge of a run: one COMM and its stored bytes. With the defect     *)
(* ReplayReadsLiveSizes, a run that stores on a channel that the store     *)
(* already holds pays no bytes.                                            *)
Charge(i, store) ==
    1 + (IF Defect = "ReplayReadsLiveSizes" /\ store[chan[i]] # {}
         THEN 0 ELSE bytes[i])

(* The journal of a run: the REV that it moves. The model gives each      *)
(* admitted envelope a distinct journal.                                   *)
Journal(i) == IF Gate[i] THEN i ELSE 0

(* Replay in block order: the store and the charges after envelopes 1..i. *)
RECURSIVE ReplayRun(_)
ReplayRun(i) ==
    IF i = 0 THEN [store |-> [c \in Channels |-> {}], charges |-> <<>>]
    ELSE LET p == ReplayRun(i - 1)
         IN IF Gate[i]
            THEN [store |-> [p.store EXCEPT ![chan[i]] = @ \cup {i}],
                  charges |-> Append(p.charges, Charge(i, p.store))]
            ELSE [store |-> p.store, charges |-> Append(p.charges, 0)]

Recomputed(i) ==
    [verdict |-> Gate[i], charge |-> ReplayRun(N).charges[i], journal |-> Journal(i)]

Key(i) == IF Defect = "KeyByLegacySig" THEN EmptyLegacySig ELSE i
Keys == {Key(i) : i \in Envelopes}

PlayedEntry(i) == [verdict |-> Gate[i], charge |-> playCharge[i], journal |-> Journal(i)]

(* The proposer may change the entry of envelope 1.                        *)
Written(i) ==
    LET e == PlayedEntry(i)
    IN IF i = 1 /\ forgery = "Charge" THEN [e EXCEPT !.charge = @ + 1]
       ELSE IF i = 1 /\ forgery = "Journal" THEN [e EXCEPT !.journal = @ + 1]
       ELSE e

(* Entries are written in block order, so a later entry with the same key *)
(* replaces an earlier one.                                                *)
LastWith(k) == CHOOSE i \in Envelopes :
                   /\ Key(i) = k
                   /\ \A j \in Envelopes : Key(j) = k => j <= i

RecordMap == [k \in Keys |-> Written(LastWith(k))]

Matches(i) ==
    LET e == record[Key(i)]
        r == Recomputed(i)
    IN /\ e.verdict = r.verdict
       /\ e.charge = r.charge
       /\ (Defect = "DropJournal" \/ e.journal = r.journal)

Init ==
    /\ balance0 \in [Wallets -> 0..MaxBalance]
    /\ payer \in [Envelopes -> Wallets]
    /\ need \in [Envelopes -> 1..MaxNeed]
    /\ chan \in [Envelopes -> Channels]
    /\ bytes \in [Envelopes -> 1..MaxBytes]
    /\ forgery \in Forgeries
    /\ pc = "play"
    /\ playOrder = <<>>
    /\ liveStore = [c \in Channels |-> {}]
    /\ playCharge = [i \in Envelopes |-> 0]
    /\ record = [k \in {} |-> 0]
    /\ accepted = FALSE

PlayRun ==
    /\ pc = "play"
    /\ \E i \in Admitted \ Range(playOrder) :
          /\ playOrder' = Append(playOrder, i)
          /\ playCharge' = [playCharge EXCEPT ![i] = Charge(i, liveStore)]
          /\ liveStore' = [liveStore EXCEPT ![chan[i]] = @ \cup {i}]
    /\ UNCHANGED <<scenario, forgery, pc, record, accepted>>

WriteRecord ==
    /\ pc = "play"
    /\ Range(playOrder) = Admitted
    /\ record' = RecordMap
    /\ pc' = "replay"
    /\ UNCHANGED <<scenario, forgery, playOrder, liveStore, playCharge, accepted>>

Replay ==
    /\ pc = "replay"
    /\ accepted' = \A i \in Envelopes : Matches(i)
    /\ pc' = "done"
    /\ UNCHANGED <<scenario, forgery, playOrder, liveStore, playCharge, record>>

Next == PlayRun \/ WriteRecord \/ Replay

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ pc \in {"play", "replay", "done"}
    /\ accepted \in BOOLEAN
    /\ forgery \in Forgeries
    /\ playCharge \in [Envelopes -> Nat]
    /\ Range(playOrder) \subseteq Admitted

RecordedEqualsRecomputed ==
    (pc = "done" /\ accepted) => \A i \in Envelopes : record[Key(i)] = Recomputed(i)

OrderIndependentCharge ==
    pc \in {"replay", "done"} => \A i \in Admitted : playCharge[i] = Recomputed(i).charge

HonestRecordAccepted ==
    (pc = "done" /\ forgery = "None") => accepted

=============================================================================
