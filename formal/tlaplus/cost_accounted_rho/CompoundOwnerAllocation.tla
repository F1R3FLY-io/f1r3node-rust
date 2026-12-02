---------------------- MODULE CompoundOwnerAllocation -----------------------
(***************************************************************************)
(* The owner allocation of a compound share and of a compound transferee,  *)
(* over the discovery passes of play and over the replay. Added by the     *)
(* ca-canary merge of 2026-11-25 (DR-139, step 5, owner allocation: K7 and *)
(* S3-U). This is the model-first check of rule S3 of the step-5 design    *)
(* for listed and unlisted vaults alike (S3-U), of the A5 transferee test  *)
(* under S3-U, and of the funded bit as a function of the pre-state R      *)
(* alone (S5-R's S3-U design, B1 and B2). The paper: "A wallet located at  *)
(* the compound signature itself pays once if it holds REV at the start of *)
(* the block; otherwise each component pays"                               *)
(* (f1r3lang-cost-accounting.tex, F:297).                                  *)
(*                                                                         *)
(* Purses. A compound owner has the vault v and the atoms a1 and a2, in    *)
(* the leaf order of its signature (casper v6/meter.rs:602-627). budR      *)
(* gives the budget of each purse at R: the budget of its owner table      *)
(* entry, free(W)/n (meter.rs:656-658). bitR tells whether the joint       *)
(* wallet of v holds REV at R. For a listed vault, bitR is its funded mark *)
(* (meter.rs:688-697). A positive budget needs a positive balance, so      *)
(* budR[v] > 0 implies bitR. live is the bit that the evaluating store     *)
(* gives. That store holds the earlier writes of the block. Only the       *)
(* failing configuration ReplayReadsLiveBit reads live.                    *)
(*                                                                         *)
(* The charge. One COMM charges at most MaxShares shares, in order, and    *)
(* has an optional transferee. A share is the compound share c of v        *)
(* (amount 2 and units 2, so one part is 1), or the single share s1 or s2  *)
(* of 1 on a1 or on a2. The transferee t is the compound of v.             *)
(*                                                                         *)
(* One allocation (allocate_parts, rholang owner_funding.rs:1359-1439)     *)
(* visits the shares in order, then the transferee. The first shortfall    *)
(* ends the allocation, and the COMM draws nothing.                        *)
(* - The budget of a purse (Allocation::budget, :997-1015) is fixed at its *)
(*   first use in the allocation. A listed purse has the budget of the     *)
(*   table. An unlisted purse has 0 under Play, and Play notes it when the *)
(*   table has room. Under Lenient with room, an unlisted purse has the    *)
(*   unbounded budget. In every other case it has 0.                       *)
(* - A share of c (Allocation::share, :1180-1221). A share with the funded *)
(*   bit takes one part from v, or it is a shortfall. Otherwise an         *)
(*   unlisted v pays one part if it can. Otherwise Rule 2 applies: a1,     *)
(*   then a2, pays one part. The first atom that cannot pay makes a        *)
(*   shortfall.                                                            *)
(* - A5 (transferee_funded, :1279-1291). With the funded bit, the          *)
(*   remaining budget of v must be positive. Without it, v must be         *)
(*   positive or every atom must be positive. Both tests stop at their     *)
(*   first result, in order.                                               *)
(*                                                                         *)
(* Discovery (casper v6/meter.rs:868-905). The first pass has an empty     *)
(* table with room room. Each pass allocates with Play. A pass is final    *)
(* when it noted no purse or the table has no room (relist,                *)
(* meter.rs:714-722). So discovery ends in two ways today: at a fixpoint   *)
(* with room, and with no room. Otherwise the next table adds the noted    *)
(* purses in custody order (order), as many as its free room takes         *)
(* (OwnerBudgets::table, meter.rs:660-673). The OwnerTable stop of the     *)
(* revised recording-format design (U4) is outside the model.              *)
(*                                                                         *)
(* Replay re-allocates the COMM of the final pass with the recorded table  *)
(* (rholang native_phlo_rules/execution/budget_trace.rs:395-407 and        *)
(* :536-548; owner_funding.rs:1440-1478). A grant is re-allocated with     *)
(* Strict, which gives an unlisted purse 0, and must give the draws of     *)
(* play. A refusal is re-allocated with Lenient and must be a shortfall.   *)
(* Replay notes no purse.                                                  *)
(*                                                                         *)
(* The funded bit (S3-U). The bit of a share and the bit of the transferee *)
(* are bitR for a listed vault (its mark) and for an unlisted vault (the   *)
(* read of the source at R), in play and in replay.                        *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   TypeOK                      The variables have their types. The table *)
(*                               never exceeds its room, and discovery     *)
(*                               ends after at most room + 1 passes.       *)
(*   FundedNeverRuleTwo          When the joint wallet of v holds REV at   *)
(*                               R, a COMM that play grants pays no share  *)
(*                               of c by Rule 2 (S3: Rule 2 applies only   *)
(*                               when the balance at R is 0).              *)
(*   FundedTransfereeNeedsVault  When the joint wallet of v holds REV at   *)
(*                               R, play grants a COMM with the transferee *)
(*                               t only when the remaining budget of v is  *)
(*                               positive after the draws (A5 under S3-U). *)
(*   ReplayMatchesPlay           The replay of the final pass confirms     *)
(*                               play: a grant gives the same draws under  *)
(*                               Strict, and a refusal is a shortfall      *)
(*                               under Lenient.                            *)
(*                                                                         *)
(* Failing configurations (Defect), each for one target:                   *)
(*   UnlistedFallsBackToRuleTwo                                            *)
(*                         Today's bit of a share: only a listed vault has *)
(*                         the mark (owner_funding.rs:809-812), so an      *)
(*                         unlisted vault whose joint wallet holds REV at  *)
(*                         R falls back to Rule 2 (:1206-1219). A5 keeps   *)
(*                         the bit of S3-U. Refutes FundedNeverRuleTwo.    *)
(*   FundedTransfereePassesByAtoms                                         *)
(*                         Today's A5: v is positive or every atom is      *)
(*                         positive, for every compound (:1286-1288).      *)
(*                         Refutes FundedTransfereeNeedsVault.             *)
(*   ReplayReadsLiveBit    Replay reads the bit of an unlisted vault from  *)
(*                         the evaluating store, which holds the earlier   *)
(*                         writes of the block, and not from R. Refutes    *)
(*                         ReplayMatchesPlay.                              *)
(*                                                                         *)
(* Each failing configuration refutes only its target. FundedNeverRuleTwo  *)
(* and FundedTransfereeNeedsVault check the final pass of play, which      *)
(* reads R in every configuration. ReplayMatchesPlay compares the replay   *)
(* with play.                                                              *)
(*                                                                         *)
(* Outside the model: more than one COMM in a run; restorations; the COMM  *)
(* and byte totals of each part (add_part_totals); other amounts and       *)
(* units; overflow; a read error of the source (S3-U B3: Err in play,      *)
(* Fault in replay); the holds of a firing (hold_shares,                   *)
(* owner_funding.rs:834-855); and the OwnerTable stop (U4).                *)
(*                                                                         *)
(* Bound to: rholang owner_funding.rs (Allocation::budget, take, share and *)
(* transferee; transferee_funded; allocate_parts; stored_item_passes,      *)
(* refused_item_passes and refusal_shortfall);                             *)
(* native_runtime/recording.rs:436 (play allocates with Play and the       *)
(* notes); native_phlo_rules/execution/budget_trace.rs:395-407 and         *)
(* :536-548 (the replay of refusals and of grants); casper v6/meter.rs     *)
(* (v6_purse_of, OwnerBudgets::budget, table and funded_marks,             *)
(* owner_binding, relist and the discovery loop); the step-5 design, S3;   *)
(* S5-R's S3-U design, B1-B4; TokenConservation.v, Section 8 (the Rocq     *)
(* counterpart).                                                           *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS Defect, Rooms, Budgets, MaxShares

Defects == {"None", "UnlistedFallsBackToRuleTwo",
            "FundedTransfereePassesByAtoms", "ReplayReadsLiveBit"}

ASSUME Defect \in Defects
ASSUME Rooms \subseteq Nat /\ Rooms # {}
ASSUME Budgets \subseteq Nat /\ 0 \in Budgets
ASSUME MaxShares \in Nat

Purses == {"v", "a1", "a2"}

(* The atoms in the leaf order of the signature (meter.rs:610-618).        *)
Atoms == <<"a1", "a2">>

(* One part of the compound share c: amount 2 / units 2.                   *)
Part == 1

(* The unbounded budget of Lenient with room (U256::MAX): more than every  *)
(* draw of the scope.                                                      *)
Unbounded == 9

ShareKinds == {"c", "s1", "s2"}
SingleOf == [s1 |-> "a1", s2 |-> "a2"]
Programs == [shares : UNION {[1..n -> ShareKinds] : n \in 0..MaxShares},
             tr : {"none", "t"}]

(* The custody orders of the three purses (the order of take_notes and of  *)
(* the next table).                                                        *)
Orders == {o \in [1..3 -> Purses] : \A i, j \in 1..3 : i # j => o[i] # o[j]}

Modes == {"single", "vault", "atoms"}
Phases == {"play", "replay", "done"}

VARIABLES
  prog,     \* the charge of the COMM: [shares, tr]
  room,     \* the room of the owner table (gate.owner_room)
  budR,     \* the budget of each purse at R
  bitR,     \* the joint wallet of v holds REV at R
  live,     \* the bit that the evaluating store gives (the control only)
  order,    \* the custody order of the purses
  listed,   \* the purses of the table of the current pass
  phase,    \* "play", "replay" or "done"
  passes,   \* the passes of discovery so far
  play,     \* the allocation of the final pass of play
  replay    \* the allocation of the replay

vars == <<prog, room, budR, bitR, live, order, listed, phase, passes, play,
          replay>>

(* An allocation: the result, the draws, the budget of each consulted     *)
(* purse, the notes, the way each paid share paid, and the remaining      *)
(* budget of v at the transferee test.                                    *)
Start == [ok |-> TRUE,
          draws |-> [p \in Purses |-> 0],
          cache |-> [p \in Purses |-> 0],
          consulted |-> {},
          notes |-> {},
          modes |-> << >>,
          vaultRem |-> 0]

Allocations == [ok : BOOLEAN, draws : [Purses -> Nat],
                cache : [Purses -> Nat], consulted : SUBSET Purses,
                notes : SUBSET Purses, modes : Seq(Modes),
                vaultRem : Nat]

RoomFree(L) == Cardinality(L) < room

(* Allocation::budget (owner_funding.rs:997-1015), before the cache.       *)
BaseBudget(ctx, p) ==
  IF p \in ctx.L THEN budR[p]
  ELSE IF ctx.rule = "Lenient" /\ ctx.rf THEN Unbounded ELSE 0

(* The first use of a purse fixes its budget for the allocation. Play     *)
(* notes an unlisted purse when the table has room.                        *)
Consult(ctx, st, p) ==
  IF p \in st.consulted THEN st
  ELSE [st EXCEPT !.consulted = @ \cup {p},
                  !.cache[p] = BaseBudget(ctx, p),
                  !.notes = IF p \notin ctx.L /\ ctx.rule = "Play" /\ ctx.rf
                            THEN @ \cup {p} ELSE @]

(* Allocation::remaining (:1024-1026): the budget less the draws, at 0.    *)
Rem(st, p) ==
  IF st.cache[p] > st.draws[p] THEN st.cache[p] - st.draws[p] ELSE 0

(* Allocation::take (:1070-1084): a draw that fits the remaining budget.  *)
Try(ctx, st, p, amt) ==
  LET s1 == Consult(ctx, st, p)
  IN IF Rem(s1, p) >= amt
     THEN [st |-> [s1 EXCEPT !.draws[p] = @ + amt], got |-> TRUE]
     ELSE [st |-> s1, got |-> FALSE]

Fail(st) == [st EXCEPT !.ok = FALSE]
Paid(st, m) == [st EXCEPT !.modes = Append(@, m)]

(* Rule 2: each atom pays one part, in the leaf order. The first atom     *)
(* that cannot pay makes a shortfall (:1212-1218).                         *)
RuleTwo(ctx, st) ==
  LET t1 == Try(ctx, st, Atoms[1], Part)
      t2 == Try(ctx, t1.st, Atoms[2], Part)
  IN IF ~t1.got THEN Fail(t1.st)
     ELSE IF ~t2.got THEN Fail(t2.st)
     ELSE Paid(t2.st, "atoms")

(* The compound arm of Allocation::share (:1196-1219).                     *)
CompoundShare(ctx, st) ==
  LET tv == Try(ctx, st, "v", Part)
  IN IF ctx.shareBit
     THEN IF tv.got THEN Paid(tv.st, "vault") ELSE Fail(tv.st)
     ELSE IF "v" \notin ctx.L
          THEN IF tv.got THEN Paid(tv.st, "vault") ELSE RuleTwo(ctx, tv.st)
          ELSE RuleTwo(ctx, st)

SingleShare(ctx, st, p) ==
  LET t == Try(ctx, st, p, 1)
  IN IF t.got THEN Paid(t.st, "single") ELSE Fail(t.st)

ShareStep(ctx, st, k) ==
  IF ~st.ok THEN st
  ELSE IF k = "c" THEN CompoundShare(ctx, st)
  ELSE SingleShare(ctx, st, SingleOf[k])

RECURSIVE AllShares(_, _, _)
AllShares(ctx, st, ks) ==
  IF ks = << >> THEN st
  ELSE AllShares(ctx, ShareStep(ctx, st, Head(ks)), Tail(ks))

(* Today's A5 for a compound (:1286-1288): v is positive, or every atom   *)
(* is positive. Each test stops at its first result.                       *)
OrTest(ctx, st) ==
  LET s1 == Consult(ctx, st, "v")
      s2 == Consult(ctx, s1, Atoms[1])
      s3 == Consult(ctx, s2, Atoms[2])
  IN IF Rem(s1, "v") > 0 THEN [st |-> s1, pass |-> TRUE]
     ELSE IF Rem(s2, Atoms[1]) = 0 THEN [st |-> s2, pass |-> FALSE]
     ELSE [st |-> s3, pass |-> Rem(s3, Atoms[2]) > 0]

(* A5 under S3-U for a funded vault: v is positive.                        *)
VaultTest(ctx, st) ==
  LET s1 == Consult(ctx, st, "v")
  IN [st |-> s1, pass |-> Rem(s1, "v") > 0]

(* The transferee test runs after every share (:1422-1424).                *)
TransfereeStep(ctx, st) ==
  IF ~st.ok \/ prog.tr = "none" THEN st
  ELSE LET r == IF ctx.trBit /\ Defect # "FundedTransfereePassesByAtoms"
                THEN VaultTest(ctx, st) ELSE OrTest(ctx, st)
       IN [r.st EXCEPT !.ok = r.pass, !.vaultRem = Rem(r.st, "v")]

Alloc(ctx) == TransfereeStep(ctx, AllShares(ctx, Start, prog.shares))

(* The read of the source for an unlisted vault: R alone (S3-U). Under    *)
(* ReplayReadsLiveBit, replay reads the evaluating store.                  *)
SourceBit(ph) ==
  IF Defect = "ReplayReadsLiveBit" /\ ph = "replay" THEN live ELSE bitR

(* The funded bit of v: the mark of a listed vault, computed from R        *)
(* (meter.rs:688-697), or the read of the source for an unlisted vault.    *)
VaultBit(ph, L) == IF "v" \in L THEN bitR ELSE SourceBit(ph)

(* The bit of a share. Under UnlistedFallsBackToRuleTwo, only a listed     *)
(* vault has the mark (owner_funding.rs:809-812).                          *)
ShareBit(ph, L) ==
  IF Defect = "UnlistedFallsBackToRuleTwo" THEN "v" \in L /\ bitR
  ELSE VaultBit(ph, L)

Ctx(ph, rule, L) ==
  [rule |-> rule, L |-> L, rf |-> RoomFree(L),
   shareBit |-> ShareBit(ph, L), trBit |-> VaultBit(ph, L)]

Rank(p) == CHOOSE i \in 1..3 : order[i] = p

(* The noted purses that the next table takes: the first k in custody      *)
(* order (OwnerBudgets::table, meter.rs:660-673).                          *)
FirstFree(N, k) == {p \in N : Cardinality({q \in N : Rank(q) < Rank(p)}) < k}

Init ==
  /\ prog \in Programs
  /\ room \in Rooms
  /\ budR \in [Purses -> Budgets]
  /\ bitR \in BOOLEAN
  /\ budR["v"] > 0 => bitR
  /\ live \in BOOLEAN
  /\ order \in Orders
  /\ listed = {}
  /\ phase = "play"
  /\ passes = 0
  /\ play = Start
  /\ replay = Start

(* One pass of discovery (meter.rs:868-905). A pass is final when it      *)
(* noted no purse or the table has no room (relist, meter.rs:714-722).     *)
PlayPass ==
  /\ phase = "play"
  /\ LET res == Alloc(Ctx("play", "Play", listed))
     IN IF res.notes = {} \/ ~RoomFree(listed)
        THEN /\ play' = res
             /\ phase' = "replay"
             /\ UNCHANGED listed
        ELSE /\ listed' = listed \cup
                            FirstFree(res.notes, room - Cardinality(listed))
             /\ UNCHANGED <<phase, play>>
  /\ passes' = passes + 1
  /\ UNCHANGED <<prog, room, budR, bitR, live, order, replay>>

(* Replay of the final pass: a grant with Strict, a refusal with Lenient   *)
(* (budget_trace.rs:395-407, :536-548).                                    *)
Replay ==
  /\ phase = "replay"
  /\ replay' = Alloc(Ctx("replay", IF play.ok THEN "Strict" ELSE "Lenient",
                         listed))
  /\ phase' = "done"
  /\ UNCHANGED <<prog, room, budR, bitR, live, order, listed, passes, play>>

Next == PlayPass \/ Replay

Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ prog \in Programs
  /\ room \in Rooms
  /\ budR \in [Purses -> Budgets]
  /\ bitR \in BOOLEAN
  /\ live \in BOOLEAN
  /\ order \in Orders
  /\ listed \subseteq Purses
  /\ Cardinality(listed) <= room
  /\ phase \in Phases
  /\ passes \in 0..(room + 1)
  /\ play \in Allocations
  /\ replay \in Allocations

Granted == phase # "play" /\ play.ok

FundedNeverRuleTwo ==
  Granted /\ bitR => \A i \in DOMAIN play.modes : play.modes[i] # "atoms"

FundedTransfereeNeedsVault ==
  Granted /\ bitR /\ prog.tr = "t" => play.vaultRem > 0

ReplayMatchesPlay ==
  phase = "done" =>
    IF play.ok THEN replay.ok /\ replay.draws = play.draws ELSE ~replay.ok

=============================================================================
