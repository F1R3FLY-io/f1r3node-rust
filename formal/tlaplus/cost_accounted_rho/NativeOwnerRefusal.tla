-------------------------- MODULE NativeOwnerRefusal --------------------------
(***************************************************************************)
(* G3 (DR-135, design v2 rules R3, R5 and R7, and section 4): owner        *)
(* refusals in native play and native replay under racing evaluation       *)
(* (DR-132).                                                               *)
(*                                                                         *)
(* Relation to NativeCandidateOrder.tla. That model covers one pattern for *)
(* each step, and its scope note leaves joins and commit vetoes to Rust    *)
(* tests. The owner checks of G3 need a two-pattern join, two racing       *)
(* operations, an owner ledger and a record of refusals. These parts need  *)
(* new constants and new variables. In NativeCandidateOrder.tla they would *)
(* change all six of its configs, and they would multiply its store        *)
(* enumeration by the owner state. So this module is a sibling with its    *)
(* own configs. It also has Apalache types, which NativeCandidateOrder.tla *)
(* does not have.                                                          *)
(*                                                                         *)
(* Terms.                                                                  *)
(*   A row is one entry of the native operation journal (one locked RSpace *)
(*   operation). Rows are in start order (DR-132 decision 2).              *)
(*   An owner region is a region of a stored process whose signature is    *)
(*   not Unit and whose lane is not a client lane (v2 section 3).          *)
(*   The owner table T lists at most room purses with their budgets. An    *)
(*   unlisted purse has budget 0 in play (v2 R3).                          *)
(*   The snapshot S_r of row r is the owner ledger at budget_start of r.   *)
(*   Play captures it in the critical section of start_operation.          *)
(*                                                                         *)
(* Scenario. Two produces race on disjoint channels. They share only the   *)
(* owner ledger.                                                           *)
(*   Row "A" produces the datum a on channel x. The stored continuation K  *)
(*   is the two-pattern join  for (u <- x & v <- y). The stored data y1    *)
(*   and y2 wait on channel y.                                             *)
(*   Row "B" produces the datum b on channel z. The stored continuations   *)
(*   L1 and L2 each have one pattern on z.                                 *)
(* The data a and b belong to the running deployments (client lanes), so   *)
(* they have no owner share. K, L1, L2, y1 and y2 are stored processes.    *)
(* The purses p and q own them. K belongs to p, or K is Unit genesis code  *)
(* (design C+, the paragraph Shares). The other owners are free, up to the *)
(* symmetry of L1 with L2 and of y1 with y2.                               *)
(*                                                                         *)
(* Shares. Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+ *)
(* of the attribution ruling of 2026-11-28, with the coordinator's         *)
(* decisions on its red-team). A COMM with n data measures one cell for    *)
(* each region (Cell = 1, the Compute quantity of a COMM row) and the byte *)
(* measures Bytes(n) = 1 + growth * (n - 1) >= 1 (introduction, transfer   *)
(* and trace; the transfer grows with the data). The region of the         *)
(* continuation k is side C. The region of each datum is side D: the       *)
(* client region of the incoming datum and, for the join, the region of    *)
(* the stored datum. Each stored process has its own region, and two       *)
(* regions can draw on one purse; CommRowAttribution.tla models when two   *)
(* seals are one region. The guard holds when the region of k has units >  *)
(* 0, that is, when k is not Unit genesis code. Under the guard, side C    *)
(* pays Cell + Bytes(n), and each region of side D pays only its cell      *)
(* (F:264, F:265). When the guard fails, every region pays the whole       *)
(* measurement, as before (F:267): the Unit region of k pays nothing, and  *)
(* each region of side D pays Cell + Bytes(n). An item test of datum d     *)
(* measures a COMM of k with d alone (n = 1), with the same split          *)
(* (ItemTest::owner_charge takes the mask). So an item test is exact for   *)
(* one pattern and a lower bound for a join (v2 R5). The constant Growths  *)
(* gives the values of growth.                                             *)
(*                                                                         *)
(* Before design C+, each owner region paid the whole measurement m(n) = 1 *)
(* + growth * (n - 1) (regions.rs), and an item test charged 1 to each     *)
(* owner region.                                                           *)
(*                                                                         *)
(* The ghost variable paid counts, for the COMM of each row, the regions   *)
(* that pay a cell and the regions that pay the byte measures, the         *)
(* client's region included. No action reads it, so SpecUnpaid (Spec       *)
(* without the ghost step) has the same behaviors of the other variables;  *)
(* the five controls that the Apalache gate checks use it. With a Unit     *)
(* continuation the guard fails, so the two data regions of the join both  *)
(* pay the byte measures (residual (a) of the ruling), and the Unit region *)
(* pays no cell, so a client's send that meets genesis code pays one cell  *)
(* where decision 85 counts two (residual (b)). Residuals (c) to (f)       *)
(* concern prices, region identity and restorations;                       *)
(* CommRowAttribution.tla models region identity.                          *)
(*                                                                         *)
(* Play of one row r (v2 section 4.1), in literate form:                   *)
(*   <start> = append the row; budget_start := |attempts|; S_r := ledger.  *)
(*             One critical section.                                       *)
(*   <intro> = append the introduction attempt (client lane, no owner      *)
(*             share).                                                     *)
(*   for each continuation k of r, in the random order of play:            *)
(*     <greedy match> = for each pattern, test the candidates in a random  *)
(*             order with the item test at S_r, and take the first that    *)
(*             passes. The incoming datum fills its own pattern (R6).      *)
(*     if no tuple: try the next continuation (a pattern miss).            *)
(*     <tuple test> = in the critical section of the charge:               *)
(*       if every share fits the ledger: append the COMM attempt, deduct   *)
(*         the shares, and stop (Matched);                                 *)
(*       else: no charge, record (k, tuple, position = |attempts|), and    *)
(*         try the next continuation.                                      *)
(*   <finish> = Stored when no continuation fired.                         *)
(* Every purse that a test reads is consulted. A run that consulted an     *)
(* unlisted purse while T is not full does not ship. The producer then     *)
(* adds the purse and plays again (discovery, v2 R3). The model starts     *)
(* from the final table, so only the shipped run is explored.              *)
(*                                                                         *)
(* Replay of a record (v2 section 4.3), in literate form:                  *)
(*   <journal> = start positions do not decrease in journal order; every   *)
(*             attempt lies inside the interval of its row                 *)
(*             (checked_operations.rs check_link); every refusal position  *)
(*             lies inside the interval of its row and before its COMM     *)
(*             attempt.                                                    *)
(*   <fold>    = every granted COMM fits the fold of the attempts before   *)
(*             it, with the listed budgets and 0 for an unlisted purse.    *)
(*   <reads>   = |T| <= room, and every listed budget equals the balance   *)
(*             of the purse at R_{i-1}.                                    *)
(*   for each row r:                                                       *)
(*     for each named refusal (k, tuple, pos):                             *)
(*       the items of the tuple pass the item test at S_r (see F1-a);      *)
(*       some share of the tuple exceeds the fold at pos (the shortfall).  *)
(*     if r is Stored, for each continuation k with no named refusal:      *)
(*       no tuple of k passes the item tests at S_r. An unlisted purse     *)
(*       passes when |T| < room and has budget 0 when T is full. A full    *)
(*       tuple is a mismatch.                                              *)
(* Replay reads no live ledger. Each check reads the record and the live   *)
(* items of the row's own channels. So every replay schedule reaches the   *)
(* same verdict, and the model computes the verdict in one step.           *)
(*                                                                         *)
(* Finding F1-a (an addition to v2 section 4.3). v2 checks a named refusal *)
(* by its shortfall only. A producer can then name a refusal for a tuple   *)
(* whose item fails the item test at S_r. That tuple always shows a        *)
(* shortfall, because a full share is at least a partial share and the     *)
(* fold only falls. The Stored rule then skips the continuation and hides  *)
(* a fundable tuple of the same continuation. Honest play never refuses    *)
(* such a tuple, because its greedy match takes only item-passing data.    *)
(* So replay must also item-test the items of each refused tuple at S_r.   *)
(* The control "UnpickableRefusal" removes this test and violates          *)
(* StoredClaimIsHonest.                                                    *)
(*                                                                         *)
(* The adversary. With Adversary = TRUE the producer can also:             *)
(*   - list wrong budgets in T (Init);                                     *)
(*   - claim a pattern miss for any continuation (AdvSkip);                *)
(*   - name any refusal, for any tuple and any position (AdvRefuse);       *)
(*   - record a later budget_start and snapshot for a row (AdvRestart);    *)
(*   - ship a run that consulted an unlisted purse while T is not full.    *)
(* Each of these is one deviation. The counter deviations bounds them by   *)
(* MaxDeviations, and a record is honest when it has no deviation. With    *)
(* MaxDeviations = 1 the soundness invariants range over every record      *)
(* with one deviation, which each control needs. A first run with no bound *)
(* passed 181 million distinct states at depth 9 after 26 minutes, so the  *)
(* bound keeps the gate practical.                                         *)
(*                                                                         *)
(* Invariants.                                                             *)
(*   LedgerIsFold          the play ledger is the fold of the recorded     *)
(*                         attempts (v2 section 4.4 item 1).               *)
(*   HonestStoredReplays   replay accepts every Stored row of an honest    *)
(*                         record (completeness, section 4.4 item 5).      *)
(*   PlayReplayAgree       replay accepts an honest record, its fold at    *)
(*                         each budget_start is the snapshot of play, and  *)
(*                         its final fold is the play ledger (items 2, 3). *)
(*   StoredClaimIsHonest   every Stored row of an accepted record is       *)
(*                         justified at some start that an honest          *)
(*                         interleaving reaches: each continuation either  *)
(*                         has a true refusal or has no tuple that passes  *)
(*                         the item tests at the true snapshot (item 6).   *)
(*   RefusalNeedsShortfall every refusal of an accepted record has a true  *)
(*                         shortfall at its position.                      *)
(* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+):         *)
(*   EachMeasurePaidOnce   under the guard, each region of a granted COMM  *)
(*                         pays one cell, and one region pays the byte     *)
(*                         measures (F:265, F:288).                        *)
(*   BytesNeverVanish      the byte measures of every granted COMM are     *)
(*                         paid at least once (F:267).                     *)
(*   DataOwnerPaysCell     under the guard, at the view that play's item   *)
(*                         test reads, a stored datum whose owner covers   *)
(*                         its cell passes the item test when the owner of *)
(*                         the continuation covers its own share: an owner *)
(*                         that covers its cell is admissible (F:265).     *)
(* "True" means the balances at R_{i-1}, with budget 0 for an unlisted     *)
(* purse when T is full (the producer's discretion past the room, v2       *)
(* section 10). A start v of row r is honest when every attempt before v   *)
(* belongs to an earlier row and v is not after the first attempt of r.    *)
(*                                                                         *)
(* Defect selects one negative control. Each control must violate the      *)
(* named invariant in its *Unsafe.cfg:                                     *)
(*   "UnrecordedRefusal"    play refuses and records nothing               *)
(*                          -> HonestStoredReplays                         *)
(*   "LiveLedgerItemTest"   play item-tests the live ledger, not S_r       *)
(*                          -> PlayReplayAgree                             *)
(*   "UnverifiedRefusal"    replay accepts a refusal with no shortfall     *)
(*                          check -> RefusalNeedsShortfall                 *)
(*   "PessimisticUnlisted"  replay gives an unlisted purse budget 0 also   *)
(*                          when T is not full -> StoredClaimIsHonest      *)
(*   "LateBudgetStart"      replay does not bound budget_start by the      *)
(*                          first attempt of the row -> StoredClaimIsHonest*)
(*   "UnpickableRefusal"    replay does not item-test a refused tuple      *)
(*                          (finding F1-a) -> StoredClaimIsHonest          *)
(* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+):         *)
(*   "EveryRegion"          every region pays the whole measurement, in    *)
(*                          the COMM charge and in the item test (today's  *)
(*                          rule: defects D1 and D4 of the ruling) ->      *)
(*                          EachMeasurePaidOnce. It also violates          *)
(*                          DataOwnerPaysCell, because today's rule has    *)
(*                          defect D4 too.                                 *)
(*   "NoGuard"              the data regions pay only their cells also     *)
(*                          when the continuation is Unit ->               *)
(*                          BytesNeverVanish                               *)
(*   "RowItemTest"          the COMM charge splits by side, but the item   *)
(*                          test charges every region the whole row        *)
(*                          (defect D4 alone) -> DataOwnerPaysCell         *)
(*                                                                         *)
(* Rust correspondence (v2 sections 3 and 4; G3 code does not exist yet):  *)
(*   start, snapshot        native_runtime/operations.rs start_operation   *)
(*   item test              rspace++ space_matcher.rs (R5 item handle)     *)
(*   tuple test, refusal    observer admit_comm, native_runtime            *)
(*                          recording.rs (R5, R7)                          *)
(*   owner table T          budget recording section, wire.rs (R3)         *)
(*   journal checks         native_runtime/checked_operations.rs           *)
(*                          check_operation_journal, check_link            *)
(*   fold                   execution/budget_trace.rs check_budget_evidence*)
(*   Stored rule, refusals  replay_rspace/native_candidate/selection.rs    *)
(*   reads                  execution.rs, after the replayed run (R3)      *)
(* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+):         *)
(*   sides, guard, mask     observation_construction.rs comm_authority     *)
(*                          (design C+)                                    *)
(*   data-only filter       native_phlo_rules/measurements/regions.rs,     *)
(*                          occurrences and indexed_occurrences (one       *)
(*                          helper)                                        *)
(*   item test with mask    owner_funding.rs ItemTest::owner_charge        *)
(*   units of the guard     native_phlo_rules/execution.rs                 *)
(*                          signature_leaf_units                           *)
(*                                                                         *)
(* Tests. Added by the ca-canary merge of 2026-11-28 (DR-139; design C+):  *)
(* the tests of section 8.3 of the ruling, as the coordinator's decisions  *)
(* amend it, which are written after the code of design C+                 *)
(* (CommRowAttribution.tla lists the others):                              *)
(* - EachMeasurePaidOnce, EveryRegion:                                     *)
(*   casper/tests/v6/gated_executor_spec.rs                                *)
(*   an_expired_grant_returns_its_funders_shares_in_play_and_replay        *)
(*   (:2027; the sponsor draws U256::ONE, not 861); the two tests of       *)
(*   section 6 of the ruling that region_spec.rs restores; the rholang     *)
(*   shapes of R-a; a new test of a join of two owners with a client's     *)
(*   send (each region of D pays its cell).                                *)
(* - BytesNeverVanish, NoGuard: a new test of a Unit continuation (no      *)
(*   mask, and today's numbers).                                           *)
(* - DataOwnerPaysCell, RowItemTest: a new test that the item test admits  *)
(*   an owner that covers only its cell.                                   *)
(*                                                                         *)
(* Scope. Both rows are produces. A consume behaves like a produce with    *)
(* one candidate continuation, its own. Commit vetoes (E3-a of DR-129),    *)
(* repeated channels (E1), introductions on owner lanes (R8) and peek      *)
(* restorations (R9) are outside this model. The introduction attempts are *)
(* client-paid and always granted.                                         *)
(*                                                                         *)
(* Repeated channels, a residual of option G. Added by the ca-canary merge *)
(* of 2026-11-28 (DR-139; the coordinator's ruling of 2026-11-28 on the    *)
(* independent review of rule RC). R-c holds, except through a refusal or  *)
(* a named limit event on a join that names one channel more than once.    *)
(* There a producer can record the refusal of a tuple that E1's greedy     *)
(* walk would not pick: the check of a recorded refusal (s2) keeps only    *)
(* the named data and walks nothing else (selection.rs:867-868, :909-910). *)
(* The traces, for (x <- c & y <- c) with item shares 1 and room 1:        *)
(*                                                                         *)
(*   T-R   c holds d1 (owner X, not in T), d2 and d3 (owner Y, budget 1).  *)
(*         Play's pass tests d1 at budget 0 (a note of X), takes (d2, d3), *)
(*         and Y owes 2, so the COMM is refused and recorded. The producer *)
(*         ships this pass. Replay keeps only d2 and d3 and accepts. With  *)
(*         X listed, play takes (d1, d2), which fits and fires.            *)
(*                                                                         *)
(*   T-R'  T lists X and Y, each with budget 1, and the producer records   *)
(*         the same refusal of (d2, d3). Replay accepts, while honest play *)
(*         fires (d1, d2): F1-a on a repeated channel.                     *)
(*                                                                         *)
(*   T-R6  The join waits. c holds d1 (owner X, not in T) and d2 (owner Y, *)
(*         budget 1), and a produce of i (owner Y) arrives. Play takes i   *)
(*         and d2, Y owes 2, and the COMM is refused. With X listed, play  *)
(*         takes i and d1, which fits and fires. Replay keeps only i and   *)
(*         d2 and accepts.                                                 *)
(*                                                                         *)
(* Premise: no deploy reaches such a join. The normalizer rejects a join   *)
(* with equal channels (rholang p_input_normalizer.rs:471-486,             *)
(* ReceiveOnSameChannelsError), and eval_receive issues no consume when    *)
(* two channels resolve to one name (reduce.rs:2988-2993). dev's test      *)
(* a_join_with_two_channels_on_one_name_never_fires                        *)
(* (rholang/tests/interpreter_spec.rs:259) binds the premise.              *)
(*                                                                         *)
(* On a channel that the join names once, the restricted collector of      *)
(* option G is sound because play's order there is random and replay       *)
(* accepts any pick whose items pass (F1-a above). The reason is not that  *)
(* the channels are independent: the guard and the tuple test read the     *)
(* picks of every channel.                                                 *)
(*                                                                         *)
(* G3 step S11 (DR-135 item 13): the signed limit and the hold of a caller *)
(* cover only the work that the caller pays. This model agrees and needs   *)
(* no change. It has no client bound: the introduction attempts are the    *)
(* only client work, and they are always granted. The owner shares come    *)
(* only from the owner ledger. Every share of this model is at least 1, so *)
(* every owner here has a price of 1 or more. A share at price 0 is 0, so  *)
(* it always fits an owner budget and never causes a refusal. Its work     *)
(* counts against the limit of the caller (S11 decision 2).                *)
(*                                                                         *)
(* The model has no recursion. The fold unrolls over the four attempt      *)
(* slots, which is the largest record of the scenario.                     *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANTS
  \* @type: Str;
  Defect,
  \* @type: Int;
  MaxBalance,
  \* @type: Bool;
  Adversary,
  \* @type: Set(Int);
  Rooms,
  \* @type: Set(Int);
  Growths,
  \* @type: Int;
  MaxDeviations,
  \* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design).
  \* @type: Str;
  Verdict

ASSUME Defect \in {
  "None",
  "UnrecordedRefusal",
  "UnverifiedRefusal",
  "LiveLedgerItemTest",
  "PessimisticUnlisted",
  "LateBudgetStart",
  "UnpickableRefusal",
  \* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
  \* the controls of option G.
  "NoEndCheck",
  "WalkOrderDependentS4",
  "NamedEventCollects",
  "RepeatedChannelCollects",
  "UnverifiedReadEntry",
  "UnloggedDraw",
  "LenientInReplay",
  "ReplayableNotesOnly",
  \* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
  \* the controls of rule RC.
  "RestrictedCollector",
  "WalkPastPick",
  "CallerOrder",
  \* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+ of the attribution ruling of 2026-11-28): the
  \* controls of the role split.
  "EveryRegion",
  "NoGuard",
  "RowItemTest"
}

\* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
\* the option. "none" is G; "C" and "TC" are the rejected options A and A'.
ASSUME Verdict \in {"none", "C", "TC"}

ASSUME /\ MaxBalance \in 0..4
       /\ Adversary \in BOOLEAN
       /\ Rooms \subseteq 1..2
       /\ Rooms # {}
       /\ Growths \subseteq 0..1
       /\ Growths # {}
       /\ MaxDeviations \in 0..2

Rows == {"A", "B"}

Purses == {"p", "q"}

Conts == {"K", "L1", "L2"}

NoName == "none"

Client == "c"

IntroName == "intro"

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): the owner of Unit genesis code. Its region has no
\* units, so it pays nothing, and the guard fails.
UnitCode == "unit"

OwnerDomain == {"K", "L1", "L2", "y1", "y2", NoName, IntroName}

\* The unordered owner pairs of (L1, L2) and of (y1, y2).
\* @type: Set(<<Str, Str>>);
OwnerPairs == {<<"p", "p">>, <<"p", "q">>, <<"q", "q">>}

\* The largest record: two introductions and two COMM attempts.
MaxAtt == 4

Slots == 1..MaxAtt

Positions == 0..MaxAtt

Phases == {"Play", "Done"}

RowPhases == {"Idle", "Started", "Introduced", "Matched", "Done"}

\* @type: Str => Set(Str);
ContsOf(r) == IF r = "A" THEN {"K"} ELSE {"L1", "L2"}

\* @type: Str => Str;
RowOf(k) == IF k = "K" THEN "A" ELSE "B"

\* The stored datum that a tuple of k takes; NoName for one pattern.
\* @type: Str => Set(Str);
PicksOf(k) == IF k = "K" THEN {"y1", "y2"} ELSE {NoName}

\* @type: Str => Str;
OtherPick(y) == IF y = "y1" THEN "y2" ELSE "y1"

\* @type: Str => Str;
OtherRow(r) == IF r = "A" THEN "B" ELSE "A"

\* The number of data of a full COMM of k: the incoming datum and, for the
\* join, one stored datum.
\* @type: Str => Int;
NData(k) == IF k = "K" THEN 2 ELSE 1

\* @type: {row: Str, cont: Str, pick: Str};
EmptyAttempt == [row |-> NoName, cont |-> NoName, pick |-> NoName]

\* @type: {named: Bool, pick: Str, pos: Int};
NoRefusal == [named |-> FALSE, pick |-> NoName, pos |-> 0]

\* @type: Str -> Int;
Zero == [x \in Purses |-> 0]

VARIABLES
  \* The owner of each stored process (constant after Init).
  \* @type: Str -> Str;
  owner,
  \* The per-region growth of a COMM with an extra datum (constant).
  \* @type: Int;
  growth,
  \* The balances of the purses at R_{i-1} (constant).
  \* @type: Str -> Int;
  balance,
  \* The room of the owner table (constant).
  \* @type: Int;
  room,
  \* The purses of the owner table T (constant).
  \* @type: Set(Str);
  listed,
  \* The budgets that T lists (constant; 0 for an unlisted purse).
  \* @type: Str -> Int;
  tval,
  \* The number of adversary steps.
  \* @type: Int;
  deviations,
  \* @type: Str -> Str;
  pc,
  \* The row that started first (the first row of the journal).
  \* @type: Str;
  firstRow,
  \* @type: Str -> Int;
  budgetStart,
  \* @type: Str -> Int;
  budgetEnd,
  \* The attempt index of the introduction of each row.
  \* @type: Str -> Int;
  introIdx,
  \* The snapshot S_r of each row.
  \* @type: Str -> (Str -> Int);
  snap,
  \* The live owner ledger of play.
  \* @type: Str -> Int;
  live,
  \* The recorded attempts, in append order.
  \* @type: Int -> {row: Str, cont: Str, pick: Str};
  att,
  \* @type: Int;
  nAtt,
  \* The attempt index of the COMM of each row; 0 for none.
  \* @type: Str -> Int;
  commIdx,
  \* The continuations that a row tried without a grant.
  \* @type: Str -> Set(Str);
  tried,
  \* The refusal record of each continuation.
  \* @type: Str -> {named: Bool, pick: Str, pos: Int};
  refusal,
  \* The purses that play consulted.
  \* @type: Set(Str);
  consulted,
  \* @type: Str -> Bool;
  restarted,
  \* @type: Str;
  phase,
  \* The verdict of replay on the shipped record.
  \* @type: Bool;
  verdict,
  \* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): the ghost counters of the COMM of each row: the
  \* cells and the byte measures that its regions pay. No action reads them.
  \* @type: Str -> {cells: Int, bytes: Int};
  paid,
  \* Option G (DR-139; section 6.2 of revision 2 of the recording-format
  \* design). The section "Option G" at the end of this module explains them.
  \* The kind of the scenario: "Join", "Repeat" or "Branch".
  \* @type: Str;
  gKind,
  \* The owner of each item: a purse, GFree (a client item) or GNoMatch.
  \* @type: Str -> Str;
  gOwn,
  \* Whether pattern j of the repeated join matches datum di (key "dipj").
  \* @type: Str -> Bool;
  gMatch,
  \* The balances at R (the truth).
  \* @type: Str -> Int;
  gBal,
  \* The room of the owner table.
  \* @type: Int;
  gRoom,
  \* The CommSource of the COMM of the Join exceeds its limit (event e).
  \* @type: Bool;
  gLimited,
  \* A hold or an A5 transferee of the COMM of the Join.
  \* @type: Str;
  gExtra,
  \* The first datum of the repeated channel in the order of E1.
  \* @type: Str;
  gE1First,
  \* The listed purses of the owner table T.
  \* @type: Set(Str);
  gT,
  \* The budgets of the entries; 0 for an unlisted purse.
  \* @type: Str -> Int;
  gBud,
  \* The funded byte of the entry of the vault V.
  \* @type: Bool;
  gVFund,
  \* The number of the current pass.
  \* @type: Int;
  gPass,
  \* The number of adversary steps.
  \* @type: Int;
  gDev,
  \* "Idle" (in Spec), "Ready", "Ran" or "Done".
  \* @type: Str;
  gPhase,
  \* The order of play's walk in the current pass: "fwd" or "rev".
  \* @type: Str;
  gOrd,
  \* The shipped record is a stop (only when Verdict # "none").
  \* @type: Bool;
  gStop

world == <<owner, growth, balance, room, listed, tval>>

\* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): the tuple covers the ghost counters. It was:
\* vars == <<owner, growth, balance, room, listed, tval, deviations, pc, firstRow,
\*           budgetStart, budgetEnd, introIdx, snap, live, att, nAtt, commIdx,
\*           tried, refusal, consulted, restarted, phase, verdict>>
vars == <<owner, growth, balance, room, listed, tval, deviations, pc, firstRow,
          budgetStart, budgetEnd, introIdx, snap, live, att, nAtt, commIdx,
          tried, refusal, consulted, restarted, phase, verdict, paid>>

\* A record is honest when the producer took no adversary step.
honest == deviations = 0

\* The adversary can take one more step.
CanDeviate == Adversary /\ deviations < MaxDeviations

-----------------------------------------------------------------------------
(* Shares and item tests.                                                  *)

\* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+ of the attribution ruling of 2026-11-28, section
\* 8.1): a charge is Cell + Bytes(n), split by side (the paragraph Shares of the header). PerRegion is renamed Bytes:
\* the byte measures of a COMM with n data (introduction, transfer and trace; the transfer grows with the data). Its
\* type annotation is the one below. It was:
\* \* The charge of one owner region in a COMM with n data.
\* PerRegion(n) == 1 + growth * (n - 1)
\* @type: Int => Int;
Bytes(n) == 1 + growth * (n - 1)

\* The COMM cell of one region: the Compute quantity 1 of a COMM row.
\* @type: Int;
Cell == 1

\* The guard: the region of the continuation k has units > 0 (signature_leaf_units). Unit genesis code has none.
\* @type: Str => Bool;
Guard(k) == owner[k] # UnitCode

\* The data regions of the COMM charge pay only their cells. Control "EveryRegion" never splits; control "NoGuard"
\* also splits when the guard fails.
\* @type: Str => Bool;
ChargeMasked(k) ==
  CASE Defect = "EveryRegion" -> FALSE
    [] Defect = "NoGuard" -> TRUE
    [] OTHER -> Guard(k)

\* The data regions of the item test (ItemTest::owner_charge) pay only their cells. Control "RowItemTest" charges every
\* region of the item test the whole row.
\* @type: Str => Bool;
ItemMasked(k) == IF Defect = "RowItemTest" THEN FALSE ELSE ChargeMasked(k)

\* The measures that the region of k (side C) pays in a COMM with n data: every measure, or none for a Unit region.
\* @type: (Str, Int) => {cell: Int, bytes: Int};
CPays(k, n) ==
  IF Guard(k) THEN [cell |-> Cell, bytes |-> Bytes(n)] ELSE [cell |-> 0, bytes |-> 0]

\* The measures that one data region (side D) pays in a COMM with n data.
\* @type: (Bool, Int) => {cell: Int, bytes: Int};
DPays(masked, n) ==
  IF masked THEN [cell |-> Cell, bytes |-> 0] ELSE [cell |-> Cell, bytes |-> Bytes(n)]

\* @type: {cell: Int, bytes: Int} => Int;
Amount(m) == m.cell + m.bytes

\* The owner shares of the full COMM of k with its tuple.
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): the region of k is side C, and the region of the
\* stored datum is side D. It was:
\* FullShare(k, pick) ==
\*   [x \in Purses |->
\*      (IF owner[k] = x THEN PerRegion(NData(k)) ELSE 0)
\*        + (IF k = "K" /\ owner[pick] = x THEN PerRegion(NData(k)) ELSE 0)]
\* @type: (Str, Str) => (Str -> Int);
FullShare(k, pick) ==
  [x \in Purses |->
     (IF owner[k] = x THEN Amount(CPays(k, NData(k))) ELSE 0)
       + (IF k = "K" /\ owner[pick] = x THEN Amount(DPays(ChargeMasked(k), NData(k))) ELSE 0)]

\* The item test of the incoming datum: a COMM of k with that datum alone.
\* The datum is on a client lane, so only the region of k is an owner region.
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): the region of k pays every measure of that COMM.
\* It was:
\* IncomingShare(k) == [x \in Purses |-> IF owner[k] = x THEN 1 ELSE 0]
\* @type: Str => (Str -> Int);
IncomingShare(k) == [x \in Purses |-> IF owner[k] = x THEN Amount(CPays(k, 1)) ELSE 0]

\* The item test of a stored datum y: a COMM of k with y alone.
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): the region of k is side C, and the region of y
\* is side D. It was:
\* StoredShare(k, y) ==
\*   [x \in Purses |->
\*      (IF owner[k] = x THEN 1 ELSE 0) + (IF owner[y] = x THEN 1 ELSE 0)]
\* @type: (Str, Str) => (Str -> Int);
StoredShare(k, y) ==
  [x \in Purses |->
     (IF owner[k] = x THEN Amount(CPays(k, 1)) ELSE 0)
       + (IF owner[y] = x THEN Amount(DPays(ItemMasked(k), 1)) ELSE 0)]

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): the shares that F:265 admits for the item test of
\* a stored datum y under the guard: the region of k pays its whole share, and the owner of y covers its cell.
\* DataOwnerPaysCell compares the item test with them.
\* @type: (Str, Str) => (Str -> Int);
CellShare(k, y) ==
  [x \in Purses |->
     (IF owner[k] = x THEN Amount(CPays(k, 1)) ELSE 0) + (IF owner[y] = x THEN Cell ELSE 0)]

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): the cells and the byte measures that the COMM of k
\* pays over its regions: the region of k (side C) and NData(k) data regions (side D), which are the client region of
\* the incoming datum and, for the join, the region of the stored datum. Each stored process has its own region, and
\* two regions can draw on one purse. A region that pays a measure counts 1.
\* @type: Str => {cells: Int, bytes: Int};
RowPayments(k) ==
  LET c == CPays(k, NData(k))
      d == DPays(ChargeMasked(k), NData(k))
  IN [cells |-> (IF c.cell > 0 THEN 1 ELSE 0) + (IF d.cell > 0 THEN NData(k) ELSE 0),
      bytes |-> (IF c.bytes > 0 THEN 1 ELSE 0) + (IF d.bytes > 0 THEN NData(k) ELSE 0)]

\* @type: {cells: Int, bytes: Int};
NoPayments == [cells |-> 0, bytes |-> 0]

\* A share fits a budget. A purse in free passes (the unlisted rule).
\* @type: (Str -> Int, Str -> Int, Set(Str)) => Bool;
FitsIn(share, budget, free) ==
  \A x \in Purses : x \in free \/ share[x] <= budget[x]

\* @type: (Str -> Int) => Set(Str);
PursesOf(share) == {x \in Purses : share[x] > 0}

\* The greedy match of play for continuation k. The stored candidates are
\* tested in a random order, first then the other one, and the first that
\* passes is taken. The result names the consulted purses.
\* @type: (Str, Str, Str -> Int) => {found: Bool, pick: Str, seen: Set(Str)};
GreedyMatch(k, first, view) ==
  LET inc == IncomingShare(k)
      second == OtherPick(first)
      sf == StoredShare(k, first)
      ss == StoredShare(k, second)
  IN IF ~FitsIn(inc, view, {})
     THEN [found |-> FALSE, pick |-> NoName, seen |-> PursesOf(inc)]
     ELSE IF k # "K"
     THEN [found |-> TRUE, pick |-> NoName, seen |-> PursesOf(inc)]
     ELSE IF FitsIn(sf, view, {})
     THEN [found |-> TRUE, pick |-> first,
           seen |-> PursesOf(inc) \cup PursesOf(sf)]
     ELSE IF FitsIn(ss, view, {})
     THEN [found |-> TRUE, pick |-> second,
           seen |-> PursesOf(inc) \cup PursesOf(sf) \cup PursesOf(ss)]
     ELSE [found |-> FALSE, pick |-> NoName,
           seen |-> PursesOf(inc) \cup PursesOf(sf) \cup PursesOf(ss)]

\* Some tuple of k has every item passing the item test (the existence form
\* of the greedy match that replay runs in its Stored rule).
\* @type: (Str, Str -> Int, Set(Str)) => Bool;
ItemFundable(k, view, free) ==
  /\ FitsIn(IncomingShare(k), view, free)
  /\ (k = "K" => \E y \in {"y1", "y2"} : FitsIn(StoredShare(k, y), view, free))

\* Every item of the given tuple of k passes the item test.
\* @type: (Str, Str, Str -> Int, Set(Str)) => Bool;
TupleItemsPass(k, pick, view, free) ==
  /\ FitsIn(IncomingShare(k), view, free)
  /\ (k = "K" => FitsIn(StoredShare(k, pick), view, free))

-----------------------------------------------------------------------------
(* The fold of the recorded attempts.                                      *)

\* The share of purse x that attempt slot j draws, when j is among the
\* first n attempts and is a COMM.
\* @type: (Int, Int, Str) => Int;
AttemptDraw(j, n, x) ==
  IF j <= n /\ att[j].cont \in Conts
  THEN FullShare(att[j].cont, att[j].pick)[x]
  ELSE 0

\* @type: (Int, Str) => Int;
Drawn(n, x) ==
  AttemptDraw(1, n, x) + AttemptDraw(2, n, x)
    + AttemptDraw(3, n, x) + AttemptDraw(4, n, x)

\* @type: (Str -> Int, Int) => (Str -> Int);
FoldFrom(base, n) == [x \in Purses |-> base[x] - Drawn(n, x)]

\* The budgets of play and of replay: the listed budget, or 0.
\* @type: Str -> Int;
ListedBudget == [x \in Purses |-> IF x \in listed THEN tval[x] ELSE 0]

\* @type: Int => (Str -> Int);
ListedFold(n) == FoldFrom(ListedBudget, n)

-----------------------------------------------------------------------------
(* Replay.                                                                 *)

\* @type: Str;
SecondRow == OtherRow(firstRow)

\* checked_operations.rs check_link: an attempt of row r lies inside the
\* interval [budget_start, budget_end) of r. Control "LateBudgetStart"
\* drops the lower bound.
\* @type: Int => Bool;
AttemptInInterval(j) ==
  LET r == att[j].row
  IN /\ (Defect # "LateBudgetStart" => budgetStart[r] <= j - 1)
     /\ j <= budgetEnd[r]

\* @type: Str => Bool;
RefusalInInterval(k) ==
  LET r == RowOf(k)
  IN /\ budgetStart[r] <= refusal[k].pos
     /\ refusal[k].pos <= budgetEnd[r]
     /\ (commIdx[r] > 0 => refusal[k].pos <= commIdx[r] - 1)

JournalOk ==
  /\ budgetStart[firstRow] <= budgetStart[SecondRow]
  /\ \A r \in Rows : budgetStart[r] <= budgetEnd[r] /\ budgetEnd[r] <= nAtt
  /\ \A j \in Slots : j <= nAtt => AttemptInInterval(j)
  /\ \A k \in Conts : refusal[k].named => RefusalInInterval(k)

FoldOk ==
  \A j \in Slots :
    (j <= nAtt /\ att[j].cont \in Conts) =>
      FitsIn(FullShare(att[j].cont, att[j].pick), ListedFold(j - 1), {})

ReadsOk ==
  /\ Cardinality(listed) <= room
  /\ \A x \in listed : tval[x] = balance[x]

\* A named refusal: a valid tuple whose items pass the item test at S_r
\* (finding F1-a) and that shows a shortfall at its position.
\* @type: Str => Bool;
RefusalOk(k) ==
  LET r == RowOf(k)
      pick == refusal[k].pick
  IN /\ pick \in PicksOf(k)
     /\ (Defect # "UnpickableRefusal" =>
           TupleItemsPass(k, pick, ListedFold(budgetStart[r]), {}))
     /\ (Defect # "UnverifiedRefusal" =>
           \E x \in Purses : FullShare(k, pick)[x] > ListedFold(refusal[k].pos)[x])

\* The unlisted rule of the Stored rule: an unlisted purse passes when T is
\* not full. Control "PessimisticUnlisted" never lets it pass.
\* @type: Set(Str);
UnlistedPasses ==
  IF Defect = "PessimisticUnlisted" \/ Cardinality(listed) >= room
  THEN {}
  ELSE Purses \ listed

\* The Stored rule: a continuation with no named refusal has no tuple that
\* passes the item tests at S_r.
\* @type: Str => Bool;
StoredRuleOk(r) ==
  \A k \in ContsOf(r) :
    ~refusal[k].named =>
      ~ItemFundable(k, ListedFold(budgetStart[r]), UnlistedPasses)

\* @type: Str => Bool;
RowOk(r) ==
  /\ \A k \in ContsOf(r) : refusal[k].named => RefusalOk(k)
  /\ (commIdx[r] = 0 => StoredRuleOk(r))

\* Renamed by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
\* the constant Verdict of option G takes the old name. It was:
\* Verdict ==
ReplayVerdict ==
  /\ JournalOk
  /\ FoldOk
  /\ ReadsOk
  /\ \A r \in Rows : RowOk(r)

-----------------------------------------------------------------------------
(* The semantic side of the invariants.                                    *)

\* The true budgets: the balance at R_{i-1}, or 0 for an unlisted purse
\* when T is full.
\* @type: Str -> Int;
EffectiveBudget ==
  [x \in Purses |->
     IF x \notin listed /\ Cardinality(listed) >= room THEN 0 ELSE balance[x]]

\* @type: Int => (Str -> Int);
TrueFold(n) == FoldFrom(EffectiveBudget, n)

\* A start v of row r that an honest interleaving reaches.
\* @type: (Str, Int) => Bool;
HonestStart(r, v) ==
  /\ v <= introIdx[r] - 1
  /\ \A j \in Slots : j <= v => (r # firstRow /\ att[j].row = firstRow)

\* @type: Str => Int;
LastPosition(r) == IF commIdx[r] > 0 THEN commIdx[r] - 1 ELSE nAtt

\* A refusal that honest play makes when row r starts at v: its tuple passes
\* the item tests at the true snapshot, and the tuple test fails at its
\* position.
\* @type: (Str, Int) => Bool;
TrulyRefused(k, v) ==
  LET r == RowOf(k)
      pick == refusal[k].pick
  IN /\ refusal[k].named
     /\ pick \in PicksOf(k)
     /\ v <= refusal[k].pos
     /\ refusal[k].pos <= LastPosition(r)
     /\ TupleItemsPass(k, pick, TrueFold(v), {})
     /\ \E x \in Purses : FullShare(k, pick)[x] > TrueFold(refusal[k].pos)[x]

\* @type: Str => Bool;
Justified(r) ==
  \E v \in Positions :
    /\ HonestStart(r, v)
    /\ \A k \in ContsOf(r) :
         TrulyRefused(k, v) \/ ~ItemFundable(k, TrueFold(v), {})

-----------------------------------------------------------------------------
(* Play.                                                                   *)

\* The item tests read S_r. Control "LiveLedgerItemTest" reads the ledger.
\* @type: Str => (Str -> Int);
ItemView(r) == IF Defect = "LiveLedgerItemTest" THEN live ELSE snap[r]

\* @type: (Str, Str, Str) => {found: Bool, pick: Str, seen: Set(Str)};
MatchOf(r, k, first) == GreedyMatch(k, first, ItemView(r))

-----------------------------------------------------------------------------
(* Option G (DR-139; section 6.2 of revision 2 of the recording-format     *)
(* design; the ca-canary merge of 2026-11-25): names and idle values. The  *)
(* section "Option G" at the end of this module explains them.             *)

GPurses == {"X", "Y", "V", "A", "J"}

GFree == "free"

GNoMatch == "nomatch"

GItems == {"a1", "a2", "b1", "d1", "d2", "B1", "B2"}

GMatchKeys == {"d1p1", "d1p2", "d2p1", "d2p2"}

gvars == <<gKind, gOwn, gMatch, gBal, gRoom, gLimited, gExtra, gE1First, gT,
           gBud, gVFund, gPass, gDev, gPhase, gOrd, gStop>>

allvars == <<vars, gvars>>

\* The variables of option G stay fixed in the specification Spec.
IdleG ==
  /\ gKind = "Join"
  /\ gOwn = [i \in GItems |-> GFree]
  /\ gMatch = [m \in GMatchKeys |-> TRUE]
  /\ gBal = [p \in GPurses |-> 0]
  /\ gRoom = 1
  /\ gLimited = FALSE
  /\ gExtra = "none"
  /\ gE1First = "d1"
  /\ gT = {}
  /\ gBud = [p \in GPurses |-> 0]
  /\ gVFund = FALSE
  /\ gPass = 1
  /\ gDev = 0
  /\ gPhase = "Idle"
  /\ gOrd = "fwd"
  /\ gStop = FALSE

Init ==
  \* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): K belongs to p or is Unit genesis code. It was:
  \* /\ \E lp \in OwnerPairs, yp \in OwnerPairs :
  \*      owner = [i \in OwnerDomain |->
  \*                 IF i = "K" THEN "p"
  \*                 ELSE IF i = "L1" THEN lp[1]
  \*                 ELSE IF i = "L2" THEN lp[2]
  \*                 ELSE IF i = "y1" THEN yp[1]
  \*                 ELSE IF i = "y2" THEN yp[2]
  \*                 ELSE Client]
  /\ \E kp \in {"p", UnitCode}, lp \in OwnerPairs, yp \in OwnerPairs :
       owner = [i \in OwnerDomain |->
                  IF i = "K" THEN kp
                  ELSE IF i = "L1" THEN lp[1]
                  ELSE IF i = "L2" THEN lp[2]
                  ELSE IF i = "y1" THEN yp[1]
                  ELSE IF i = "y2" THEN yp[2]
                  ELSE Client]
  /\ growth \in Growths
  /\ balance \in [Purses -> 0..MaxBalance]
  /\ room \in Rooms
  /\ listed \in SUBSET Purses
  /\ Cardinality(listed) <= room
  /\ \/ /\ Adversary
        /\ tval \in [Purses -> 0..MaxBalance]
        /\ \A x \in Purses : x \notin listed => tval[x] = 0
     \/ /\ ~Adversary
        /\ tval = [x \in Purses |-> IF x \in listed THEN balance[x] ELSE 0]
  /\ deviations = IF \A x \in listed : tval[x] = balance[x] THEN 0 ELSE 1
  /\ deviations <= MaxDeviations
  /\ pc = [r \in Rows |-> "Idle"]
  /\ firstRow = NoName
  /\ budgetStart = [r \in Rows |-> 0]
  /\ budgetEnd = [r \in Rows |-> 0]
  /\ introIdx = [r \in Rows |-> 0]
  /\ snap = [r \in Rows |-> Zero]
  /\ live = [x \in Purses |-> IF x \in listed THEN tval[x] ELSE 0]
  /\ att = [j \in Slots |-> EmptyAttempt]
  /\ nAtt = 0
  /\ commIdx = [r \in Rows |-> 0]
  /\ tried = [r \in Rows |-> {}]
  /\ refusal = [k \in Conts |-> NoRefusal]
  /\ consulted = {}
  /\ restarted = [r \in Rows |-> FALSE]
  /\ phase = "Play"
  /\ verdict = FALSE
  \* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+).
  /\ paid = [r \in Rows |-> NoPayments]
  \* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
  \* the variables of option G stay fixed.
  /\ IdleG

\* @type: Str => Bool;
Start(r) ==
  /\ phase = "Play"
  /\ pc[r] = "Idle"
  /\ pc' = [pc EXCEPT ![r] = "Started"]
  /\ budgetStart' = [budgetStart EXCEPT ![r] = nAtt]
  /\ snap' = [snap EXCEPT ![r] = live]
  /\ firstRow' = IF firstRow = NoName THEN r ELSE firstRow
  /\ UNCHANGED <<world, deviations, budgetEnd, introIdx, live, att, nAtt, commIdx,
                 tried, refusal, consulted, restarted, phase, verdict>>

\* @type: Str => Bool;
Intro(r) ==
  /\ phase = "Play"
  /\ pc[r] = "Started"
  /\ att' = [att EXCEPT ![nAtt + 1] = [row |-> r, cont |-> IntroName, pick |-> NoName]]
  /\ nAtt' = nAtt + 1
  /\ introIdx' = [introIdx EXCEPT ![r] = nAtt + 1]
  /\ pc' = [pc EXCEPT ![r] = "Introduced"]
  /\ UNCHANGED <<world, deviations, firstRow, budgetStart, budgetEnd, snap, live,
                 commIdx, tried, refusal, consulted, restarted, phase, verdict>>

\* @type: (Str, Str, Str) => Bool;
TryGuard(r, k, first) ==
  /\ phase = "Play"
  /\ pc[r] = "Introduced"
  /\ k \in ContsOf(r)
  /\ k \notin tried[r]
  /\ first \in PicksOf(k)

\* No tuple passes the item tests: a pattern miss.
\* @type: (Str, Str, Str) => Bool;
TryMiss(r, k, first) ==
  LET m == MatchOf(r, k, first)
  IN /\ TryGuard(r, k, first)
     /\ ~m.found
     /\ consulted' = consulted \cup m.seen
     /\ tried' = [tried EXCEPT ![r] = @ \cup {k}]
     /\ UNCHANGED <<world, deviations, pc, firstRow, budgetStart, budgetEnd,
                    introIdx, snap, live, att, nAtt, commIdx, refusal,
                    restarted, phase, verdict>>

\* The tuple test passes: the COMM attempt and its deduction, in one
\* critical section.
\* @type: (Str, Str, Str) => Bool;
TryGrant(r, k, first) ==
  LET m == MatchOf(r, k, first)
      f == FullShare(k, m.pick)
  IN /\ TryGuard(r, k, first)
     /\ m.found
     /\ FitsIn(f, live, {})
     /\ consulted' = consulted \cup m.seen \cup PursesOf(f)
     /\ att' = [att EXCEPT ![nAtt + 1] = [row |-> r, cont |-> k, pick |-> m.pick]]
     /\ nAtt' = nAtt + 1
     /\ live' = [x \in Purses |-> live[x] - f[x]]
     /\ commIdx' = [commIdx EXCEPT ![r] = nAtt + 1]
     /\ pc' = [pc EXCEPT ![r] = "Matched"]
     /\ UNCHANGED <<world, deviations, firstRow, budgetStart, budgetEnd, introIdx,
                    snap, tried, refusal, restarted, phase, verdict>>

\* The tuple test fails: no charge, and a refusal record at position
\* |attempts| (R7). Control "UnrecordedRefusal" records nothing.
\* @type: (Str, Str, Str) => Bool;
TryRefuse(r, k, first) ==
  LET m == MatchOf(r, k, first)
      f == FullShare(k, m.pick)
  IN /\ TryGuard(r, k, first)
     /\ m.found
     /\ ~FitsIn(f, live, {})
     /\ consulted' = consulted \cup m.seen \cup PursesOf(f)
     /\ refusal' =
          IF Defect = "UnrecordedRefusal"
          THEN refusal
          ELSE [refusal EXCEPT ![k] = [named |-> TRUE, pick |-> m.pick, pos |-> nAtt]]
     /\ tried' = [tried EXCEPT ![r] = @ \cup {k}]
     /\ UNCHANGED <<world, deviations, pc, firstRow, budgetStart, budgetEnd,
                    introIdx, snap, live, att, nAtt, commIdx, restarted,
                    phase, verdict>>

\* The adversary claims a pattern miss.
\* @type: (Str, Str) => Bool;
AdvSkip(r, k) ==
  /\ CanDeviate
  /\ TryGuard(r, k, IF k = "K" THEN "y1" ELSE NoName)
  /\ tried' = [tried EXCEPT ![r] = @ \cup {k}]
  /\ deviations' = deviations + 1
  /\ UNCHANGED <<world, pc, firstRow, budgetStart, budgetEnd, introIdx, snap,
                 live, att, nAtt, commIdx, refusal, consulted, restarted,
                 phase, verdict>>

\* The adversary names any refusal, for any tuple and any position.
\* @type: (Str, Str, Str, Int) => Bool;
AdvRefuse(r, k, pick, pos) ==
  /\ CanDeviate
  /\ TryGuard(r, k, pick)
  /\ refusal' = [refusal EXCEPT ![k] = [named |-> TRUE, pick |-> pick, pos |-> pos]]
  /\ tried' = [tried EXCEPT ![r] = @ \cup {k}]
  /\ deviations' = deviations + 1
  /\ UNCHANGED <<world, pc, firstRow, budgetStart, budgetEnd, introIdx, snap,
                 live, att, nAtt, commIdx, consulted, restarted, phase,
                 verdict>>

\* The adversary records a later budget_start and its snapshot.
\* @type: Str => Bool;
AdvRestart(r) ==
  /\ CanDeviate
  /\ phase = "Play"
  /\ pc[r] \in {"Started", "Introduced"}
  /\ ~restarted[r]
  /\ budgetStart' = [budgetStart EXCEPT ![r] = nAtt]
  /\ snap' = [snap EXCEPT ![r] = live]
  /\ restarted' = [restarted EXCEPT ![r] = TRUE]
  /\ deviations' = deviations + 1
  /\ UNCHANGED <<world, pc, firstRow, budgetEnd, introIdx, live, att, nAtt,
                 commIdx, tried, refusal, consulted, phase, verdict>>

\* @type: Str => Bool;
Finish(r) ==
  /\ phase = "Play"
  /\ \/ pc[r] = "Matched"
     \/ pc[r] = "Introduced" /\ tried[r] = ContsOf(r)
  /\ pc' = [pc EXCEPT ![r] = "Done"]
  /\ budgetEnd' = [budgetEnd EXCEPT ![r] = nAtt]
  /\ UNCHANGED <<world, deviations, firstRow, budgetStart, introIdx, snap, live,
                 att, nAtt, commIdx, tried, refusal, consulted, restarted,
                 phase, verdict>>

\* Discovery (v2 R3): the shipped run consulted only listed purses, or T is
\* full.
Discovered == consulted \subseteq listed \/ Cardinality(listed) >= room

\* The producer ships the record, and replay computes its verdict.
Ship ==
  /\ phase = "Play"
  /\ \A r \in Rows : pc[r] = "Done"
  /\ \/ /\ Discovered
        /\ deviations' = deviations
     \/ /\ CanDeviate
        /\ ~Discovered
        /\ deviations' = deviations + 1
  /\ phase' = "Done"
  \* Changed by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
  \* the operator is renamed. It was:
  \* /\ verdict' = Verdict
  /\ verdict' = ReplayVerdict
  /\ UNCHANGED <<world, pc, firstRow, budgetStart, budgetEnd, introIdx, snap,
                 live, att, nAtt, commIdx, tried, refusal, consulted,
                 restarted>>

\* Renamed by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
\* Next keeps the variables of option G fixed. It was:
\* Next ==
NextG3 ==
  \/ \E r \in Rows : Start(r)
  \/ \E r \in Rows : Intro(r)
  \/ \E r \in Rows, k \in Conts, y \in {"y1", "y2", NoName} :
       \/ TryMiss(r, k, y)
       \/ TryGrant(r, k, y)
       \/ TryRefuse(r, k, y)
  \/ \E r \in Rows, k \in Conts : AdvSkip(r, k)
  \/ \E r \in Rows, k \in Conts, y \in {"y1", "y2", NoName}, n \in Positions :
       AdvRefuse(r, k, y, n)
  \/ \E r \in Rows : AdvRestart(r)
  \/ \E r \in Rows : Finish(r)
  \/ Ship

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): the ghost counters record the payments of a COMM
\* attempt when it is appended.
GhostStep ==
  paid' = [r \in Rows |->
             IF commIdx[r] = 0 /\ commIdx'[r] > 0
             THEN RowPayments(att'[commIdx'[r]].cont)
             ELSE paid[r]]

\* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design).
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): the step updates the ghost counters. It was:
\* Next == NextG3 /\ UNCHANGED gvars
Next == NextG3 /\ GhostStep /\ UNCHANGED gvars

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, section 6.2 of revision 2 of the recording-format design):
\* the subscript covers the variables of option G. It was:
\* Spec == Init /\ [][Next]_vars
Spec == Init /\ [][Next]_allvars

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): Spec without the ghost step. Every step can satisfy
\* GhostStep (paid' = e), and no other part of Init or Next reads paid. So a behavior satisfies SpecUnpaid exactly when
\* it is a behavior of Spec with paid set to NoPayments in every state. An invariant that does not read paid holds
\* under one specification exactly when it holds under the other, and its counterexamples have the same length under
\* both. The five controls that the Apalache gate checks use SpecUnpaid: their targets do not read paid, and the ghost
\* step enlarges their Apalache encoding. With the ghost step, native-owner-refusal-unverified-unsafe exceeded the gate
\* timeout of 1200 s; without it, the check refuted its target at state 9 in 432 s. Check the invariants that read paid
\* (EachMeasurePaidOnce and BytesNeverVanish) under Spec only, because paid stays NoPayments under SpecUnpaid.
NextUnpaid == NextG3 /\ UNCHANGED paid /\ UNCHANGED gvars

SpecUnpaid == Init /\ [][NextUnpaid]_allvars

-----------------------------------------------------------------------------
(* Invariants.                                                             *)

TypeOK ==
  \* Changed by the ca-canary merge of 2026-11-28 (DR-139; design C+): K can be Unit genesis code. It was:
  \* /\ owner \in [OwnerDomain -> Purses \cup {Client}]
  /\ owner \in [OwnerDomain -> Purses \cup {Client, UnitCode}]
  /\ paid \in [Rows -> [cells : 0..3, bytes : 0..3]]
  /\ growth \in Growths
  /\ balance \in [Purses -> 0..MaxBalance]
  /\ room \in Rooms
  /\ listed \subseteq Purses
  /\ tval \in [Purses -> 0..MaxBalance]
  /\ deviations \in 0..MaxDeviations
  /\ pc \in [Rows -> RowPhases]
  /\ firstRow \in Rows \cup {NoName}
  /\ budgetStart \in [Rows -> Positions]
  /\ budgetEnd \in [Rows -> Positions]
  /\ introIdx \in [Rows -> Positions]
  /\ nAtt \in Positions
  /\ commIdx \in [Rows -> Positions]
  /\ \A r \in Rows : tried[r] \subseteq ContsOf(r)
  /\ \A k \in Conts : refusal[k].pos \in Positions
  /\ consulted \subseteq Purses
  /\ restarted \in [Rows -> BOOLEAN]
  /\ phase \in Phases
  /\ verdict \in BOOLEAN

\* v2 section 4.4 item 1: the critical section appends and deducts at once,
\* so the ledger is the fold of the recorded attempts.
LedgerIsFold == live = ListedFold(nAtt)

\* Completeness: replay accepts every Stored row of an honest record.
HonestStoredReplays ==
  (phase = "Done" /\ honest) =>
    \A r \in Rows : commIdx[r] = 0 => RowOk(r)

\* Replay accepts an honest record. Its fold at each budget_start is the
\* snapshot of play, and its final fold is the ledger of play.
PlayReplayAgree ==
  (phase = "Done" /\ honest) =>
    /\ verdict
    /\ \A r \in Rows : snap[r] = ListedFold(budgetStart[r])
    /\ ListedFold(nAtt) = live

\* Soundness: every Stored row of an accepted record is justified at a start
\* that an honest interleaving reaches.
StoredClaimIsHonest ==
  (phase = "Done" /\ verdict) =>
    \A r \in Rows : commIdx[r] = 0 => Justified(r)

\* Soundness: every refusal of an accepted record has a true shortfall.
RefusalNeedsShortfall ==
  (phase = "Done" /\ verdict) =>
    \A k \in Conts :
      refusal[k].named =>
        /\ refusal[k].pick \in PicksOf(k)
        /\ \E x \in Purses :
             FullShare(k, refusal[k].pick)[x] > TrueFold(refusal[k].pos)[x]

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): under the guard, each region of a granted COMM
\* pays one cell, and one region pays the byte measures (F:265, F:288). Control "EveryRegion" violates it.
EachMeasurePaidOnce ==
  \A r \in Rows :
    (commIdx[r] > 0 /\ Guard(att[commIdx[r]].cont)) =>
      paid[r] = [cells |-> 1 + NData(att[commIdx[r]].cont), bytes |-> 1]

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): the byte measures of every granted COMM are paid
\* at least once (F:267). Control "NoGuard" violates it.
BytesNeverVanish ==
  \A r \in Rows : commIdx[r] > 0 => paid[r].bytes >= 1

\* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+): under the guard, at the view that play's item test
\* reads, a stored datum passes the item test when its owner covers its cell and the owner of the continuation covers
\* its own share: an owner that covers its cell is admissible (F:265). Control "RowItemTest" violates it.
\* Control "EveryRegion" violates it too, because today's rule also has defect D4.
DataOwnerPaysCell ==
  (pc["A"] = "Introduced" /\ Guard("K")) =>
    \A y \in {"y1", "y2"} :
      FitsIn(CellShare("K", y), ItemView("A"), {}) => FitsIn(StoredShare("K", y), ItemView("A"), {})

-----------------------------------------------------------------------------
(***************************************************************************)
(* Option G (DR-139; section 6.2 of revision 2 of the recording-format     *)
(* design, with the changes R3-2, R3-3, R3-5 and R3-6 of its third review  *)
(* and the repair RC of the model's refutation; the ca-canary merge of     *)
(* 2026-11-25).                                                            *)
(*                                                                         *)
(* This section has its own specification SpecG. Spec fixes the variables *)
(* of this section (IdleG), and SpecG fixes the variables of G3 (IdleG3).  *)
(*                                                                         *)
(* Play. The owner table T lists entries (custody, budget, funded) with no *)
(* signature. Discovery runs passes. In a pass, play gives an unlisted     *)
(* purse budget 0 and notes it while T has room (UnlistedRule::Play), at   *)
(* every item test and owner charge. After a pass with notes and room,     *)
(* play relists: T grows by the first room - |T| noted purses in custody   *)
(* order, with their budgets and funded bits at R (monotone relisting). A  *)
(* pass with no notes or with a full T is final, and play ships it.        *)
(*                                                                         *)
(* Replay binds T from the record. At the replayable sites it gives an     *)
(* unlisted purse 0 (Play-0) and collects it into C_U while T has room:    *)
(*   s1  the owner charge of a recorded COMM attempt (the fold's decided); *)
(*   s2  a recorded refusal: (a) the item tests of its tuple, (b) its COMM *)
(*       charge with the hold and the A5 transferee test;                  *)
(*   s3  the item tests of the recorded tuple of a Matched row;            *)
(*   s4  the item tests of the Stored check. On a channel that the join    *)
(*       names once, the consultations of a pattern position are kept when *)
(*       no datum passes there, and a position where a datum passes        *)
(*       discards them (the restricted collector, T1). On a channel that   *)
(*       the join names more than once, every consultation of each of its  *)
(*       patterns up to and including that pattern's pick is kept (rule    *)
(*       RC). Replay walks a repeated channel in E1's order and stops at   *)
(*       the first datum that passes, as play does (match_data,            *)
(*       sel:390-487; channel_data, sel:296-380).                          *)
(* The checks of the named event e log their reads and collect nothing.    *)
(* The A5 transferee test of a Matched row (check_transferee) logs its     *)
(* read, gives an unlisted transferee 0 and has no collector (R3-6 (b)).   *)
(* After the drain, replay requires C_U = {} or a full T (the end check).  *)
(* Every read of a listed entry is logged: the budget reads through both   *)
(* tables that replay holds (R3-3) and the funded reads through            *)
(* OwnerTable::is_funded (R3-6 (a)). The post-drain verification checks    *)
(* each logged entry against R.                                            *)
(*                                                                         *)
(* Signatures. A read log entry is a custody. purse_owner(custody, sig)    *)
(* requires the custody of the owner of sig to be the custody, so the      *)
(* signatures that resolve under one custody give one owner (inference:    *)
(* custody is a collision-resistant hash). The smallest-signature rule of  *)
(* the log and of OwnerTotals.signatures (R3-6 (c)) selects that owner.    *)
(*                                                                         *)
(* The compound vault V has the atom A. An item of V charges V when V is   *)
(* funded, and A otherwise. A listed V gives the funded byte of its entry. *)
(* An unlisted V gives the read of R in both roles (S3-U; R3-2).           *)
(*                                                                         *)
(* Scenarios, each one row:                                                *)
(*   "Join"    the consume of for (x <- c1 & y <- c2). The channel c1      *)
(*             holds a1 and a2; c2 holds b1, or no datum that matches      *)
(*             (GNoMatch). Play walks c1 in a shuffled order (gOrd), and   *)
(*             replay walks a1 then a2. The COMM can have a hold or an A5  *)
(*             transferee (gExtra). Its CommSource can exceed a limit      *)
(*             (gLimited): then the run ends at the named event e.         *)
(*   "Repeat"  the consume of for (x <- c & y <- c). The channel c holds   *)
(*             d1 and d2, and gMatch tells which pattern matches which     *)
(*             datum. Both roles walk c in the order of E1 (gE1First). The *)
(*             owner of an item does not depend on the pattern.            *)
(*   "Branch"  ch!(1) | ch!(2) | for (v <- ch) { match v { 1 => B1,       *)
(*             2 => B2 } } (T2 of the second review). The client data      *)
(*             pass. Play's shuffled order picks the branch, and the row   *)
(*             of the branch consults the owner of B1 or of B2.            *)
(* Each item share is 1. A COMM charges each purse the number of the tuple *)
(* items that it owns, plus the hold. The role split of design C+ (the     *)
(* paragraph Shares of the header; the ca-canary merge of 2026-11-28)      *)
(* changes the shares of Spec only; this section keeps its item shares of  *)
(* 1.                                                                      *)
(*                                                                         *)
(* The adversary (Adversary, MaxDeviations) can choose any table before    *)
(* the first pass (GTamper: omissions, junk entries, wrong budgets, a      *)
(* wrong funded byte), ship a pass with notes and room (GShipEarly) and,   *)
(* under the rejected options, ship a stop (GShipStop).                    *)
(*                                                                         *)
(* The constant Verdict selects the option. "none" is G. "C" (option A, a  *)
(* verdict on the table of C, with pruning) and "TC" (option A', a verdict *)
(* on T and C_U) are kept for the witnesses against them. Their tables     *)
(* have bytes: 2 for each purse, 1 for the atom A, and a capacity of 3.    *)
(*                                                                         *)
(* "Today" is the replay of the tree: Lenient at s2 (b), s3 and s4, Strict *)
(* at s1 and s2 (a), every listed entry checked, no end check and no       *)
(* collection.                                                             *)
(*                                                                         *)
(* Defect values of this section:                                          *)
(*   "NoEndCheck"              no end check -> OmittedPurseRejected        *)
(*   "WalkOrderDependentS4"    s4 collects at every visit                  *)
(*                             -> FixpointReplaysAsToday and               *)
(*                                HonestFinalPassAccepted                  *)
(*   "NamedEventCollects"      the checks of e collect                     *)
(*                             -> HonestFinalPassAccepted                  *)
(*   "RepeatedChannelCollects" play walks the repeated channel in its      *)
(*                             shuffled order, not in E1's order           *)
(*                             -> HonestFinalPassAccepted                  *)
(*   "UnverifiedReadEntry"     no post-drain verification                  *)
(*                             -> ForgedEntryRejected                      *)
(*   "UnloggedDraw"            the log takes only the reads of the         *)
(*                             binding's accessors, the funded reads       *)
(*                             -> DrawOwnersVerified                       *)
(*   "LenientInReplay"         Lenient at s2 (b), s3 and s4                *)
(*                             -> SameUnlistedRule                         *)
(*   "ReplayableNotesOnly"     the notes rule of the rejected option CC    *)
(* Controls of rule RC:                                                    *)
(*   "RestrictedCollector"     the restricted collector also on a repeated *)
(*                             channel (revision 2)                        *)
(*                             -> OmittedPurseRejected                     *)
(*   "WalkPastPick"            replay's walk on a repeated channel goes on *)
(*                             past the pick -> HonestFinalPassAccepted    *)
(*   "CallerOrder"             replay walks a repeated channel in the      *)
(*                             caller's order d1, d2, not in E1's order    *)
(***************************************************************************)

GKinds == {"Join", "Repeat", "Branch"}

GOrders == {"fwd", "rev"}

GExtras == {"none", "HoldX", "HoldY", "TransX", "TransY"}

GJoinOwners == {"X", "Y", "V", GFree}

\* U256::MAX of the Lenient rule: above every budget and charge of the model.
GBig == 9

\* The custody order of OwnerBudgets::table.
\* @type: Str => Int;
GRank(p) ==
  CASE p = "X" -> 1
    [] p = "Y" -> 2
    [] p = "V" -> 3
    [] p = "A" -> 4
    [] OTHER -> 5

\* The first k purses of S in custody order.
\* @type: (Set(Str), Int) => Set(Str);
FirstK(S, k) == {p \in S : Cardinality({q \in S : GRank(q) < GRank(p)}) < k}

\* The rejected options: a table fits when its bytes are at most 3.
\* @type: Set(Str) => Bool;
GFits(S) == 2 * Cardinality(S \ {"A"}) + (IF "A" \in S THEN 1 ELSE 0) <= 3

GRoomLeft == Cardinality(gT) < gRoom

GTrueFund == gBal["V"] > 0

GFundedV == IF "V" \in gT THEN gVFund ELSE GTrueFund

\* The purse that an item test or an owner charge of an item of owner o reads.
\* @type: Str => Str;
GPurseOf(o) == IF o = "V" THEN (IF GFundedV THEN "V" ELSE "A") ELSE o

\* @type: Str => Set(Str);
GCons(o) == IF o \in {GFree, GNoMatch} THEN {} ELSE {GPurseOf(o)}

\* The funded read of a listed vault (OwnerTable::is_funded).
\* @type: Str => Set(Str);
GFRead(o) == IF o = "V" /\ "V" \in gT THEN {"V"} ELSE {}

\* The item test of an item of owner o with the budgets bf.
\* @type: (Str, Str -> Int) => Bool;
GPasses(o, bf) == o # GNoMatch /\ (o = GFree \/ bf[GPurseOf(o)] >= 1)

GHold == CASE gExtra = "HoldX" -> "X" [] gExtra = "HoldY" -> "Y" [] OTHER -> "none"

GTrans == CASE gExtra = "TransX" -> "X" [] gExtra = "TransY" -> "Y" [] OTHER -> "none"

GTransSet == IF GTrans = "none" THEN {} ELSE {GTrans}

\* The owner charge of a COMM whose tuple items have the owners o1 and o2.
\* @type: (Str, Str) => (Str -> Int);
GCharge(o1, o2) ==
  [p \in GPurses |->
     (IF o1 \notin {GFree, GNoMatch} /\ GPurseOf(o1) = p THEN 1 ELSE 0)
       + (IF o2 \notin {GFree, GNoMatch} /\ GPurseOf(o2) = p THEN 1 ELSE 0)
       + (IF GHold = p THEN 1 ELSE 0)]

\* @type: (Str, Str) => Set(Str);
GCharged(o1, o2) == {p \in GPurses : GCharge(o1, o2)[p] > 0}

\* The tuple test: each charge fits, and the A5 transferee has a nonzero
\* remaining.
\* @type: (Str, Str, Str -> Int) => Bool;
GFitsWith(o1, o2, bf) ==
  /\ \A p \in GPurses : GCharge(o1, o2)[p] <= bf[p]
  /\ GTrans \in GPurses => bf[GTrans] >= 1

\* A walk over two items in the order o1, o2: the first item that passes is
\* taken (play's find_map, sm:92-106; replay's loop, sel:426-483). An item of
\* owner GNoMatch does not match the pattern and is not visited.
\* @type: (Str, Str, Str -> Int) => {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)};
GWalk2(o1, o2, bf) ==
  IF GPasses(o1, bf)
  THEN [found |-> TRUE, idx |-> 1, seen |-> GCons(o1), fr |-> GFRead(o1)]
  ELSE IF GPasses(o2, bf)
  THEN [found |-> TRUE, idx |-> 2, seen |-> GCons(o1) \cup GCons(o2),
        fr |-> GFRead(o1) \cup GFRead(o2)]
  ELSE [found |-> FALSE, idx |-> 0, seen |-> GCons(o1) \cup GCons(o2),
        fr |-> GFRead(o1) \cup GFRead(o2)]

\* @type: (Str, Str -> Int) => {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)};
GWalk1(o, bf) == GWalk2(o, GNoMatch, bf)

\* The budgets of play (UnlistedRule::Play): the listed budget, or 0.
GPlayBF == [p \in GPurses |-> IF p \in gT THEN gBud[p] ELSE 0]

\* The true budgets: the listed budget, the balance at R of an unlisted purse
\* while T has room, or 0 past the room.
GTT == [p \in GPurses |-> IF p \in gT THEN gBud[p] ELSE IF GRoomLeft THEN gBal[p] ELSE 0]

\* @type: (Str, Int) => Str;
GMatchKey(d, i) ==
  CASE d = "d1" /\ i = 1 -> "d1p1"
    [] d = "d1" /\ i = 2 -> "d1p2"
    [] d = "d2" /\ i = 1 -> "d2p1"
    [] OTHER -> "d2p2"

\* @type: (Str, Int) => Str;
GPatOwner(d, i) == IF gMatch[GMatchKey(d, i)] THEN gOwn[d] ELSE GNoMatch

\* @type: Str => Str;
GOtherD(d) == IF d = "d1" THEN "d2" ELSE "d1"

\* The walk of for (x <- c & y <- c) in the order f, GOtherD(f). Pattern 1
\* takes the first datum that passes. Pattern 2 walks the datum that pattern 1
\* did not take (sm:182-188; sel `chosen` :427-429).
\* @type: (Str, Str -> Int) => {w1: {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)}, w2: {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)}, c1: Str, c2: Str};
GRepWalk(f, bf) ==
  LET s == GOtherD(f)
      w1 == GWalk2(GPatOwner(f, 1), GPatOwner(s, 1), bf)
      c1 == IF w1.idx = 1 THEN f ELSE IF w1.idx = 2 THEN s ELSE "none"
      w2 == IF c1 = f THEN GWalk1(GPatOwner(s, 2), bf)
            ELSE IF c1 = s THEN GWalk1(GPatOwner(f, 2), bf)
            ELSE GWalk2(GPatOwner(f, 2), GPatOwner(s, 2), bf)
      c2 == IF ~w2.found THEN "none"
            ELSE IF c1 = f THEN s
            ELSE IF c1 = s THEN f
            ELSE IF w2.idx = 1 THEN f ELSE s
  IN [w1 |-> w1, w2 |-> w2, c1 |-> c1, c2 |-> c2]

-----------------------------------------------------------------------------
(* Play of one pass. The result names the outcome, the recorded tuple, the  *)
(* purses that play read (seen) and those that it read at s1-s4 (rseen).    *)

GJoinPlay ==
  LET i1 == IF gOrd = "fwd" THEN "a1" ELSE "a2"
      i2 == IF gOrd = "fwd" THEN "a2" ELSE "a1"
      ob == gOwn["b1"]
      w1 == GWalk2(gOwn[i1], gOwn[i2], GPlayBF)
      w2 == GWalk1(ob, GPlayBF)
      pick == IF w1.idx = 1 THEN i1 ELSE IF w1.idx = 2 THEN i2 ELSE "none"
      op == IF pick = "none" THEN GFree ELSE gOwn[pick]
      walked == w1.seen \cup w2.seen
      s4 == (IF w1.found THEN {} ELSE w1.seen) \cup (IF w2.found THEN {} ELSE w2.seen)
      tup == GCons(op) \cup GCons(ob) \cup GCharged(op, ob) \cup GTransSet
  IN IF ~(w1.found /\ w2.found)
     THEN [res |-> "Stored", p1 |-> "none", p2 |-> "none", seen |-> walked, rseen |-> s4]
     ELSE IF gLimited
     THEN [res |-> "Stopped", p1 |-> pick, p2 |-> "b1", seen |-> walked, rseen |-> {}]
     ELSE [res |-> IF GFitsWith(op, ob, GPlayBF) THEN "Matched" ELSE "Refused",
           p1 |-> pick, p2 |-> "b1", seen |-> walked \cup tup, rseen |-> tup]

\* Play's first datum on the repeated channel: E1's, or play's own shuffled
\* order under control "RepeatedChannelCollects".
GRepPlayFirst ==
  IF Defect = "RepeatedChannelCollects"
  THEN (IF gOrd = "fwd" THEN "d1" ELSE "d2")
  ELSE gE1First

GRepPlay ==
  LET r == GRepWalk(GRepPlayFirst, GPlayBF)
      o1 == IF r.c1 = "none" THEN GFree ELSE GPatOwner(r.c1, 1)
      o2 == IF r.c2 = "none" THEN GFree ELSE GPatOwner(r.c2, 2)
      walked == r.w1.seen \cup r.w2.seen
      s4 == (IF r.w1.found THEN {} ELSE r.w1.seen) \cup (IF r.w2.found THEN {} ELSE r.w2.seen)
      tup == GCons(o1) \cup GCons(o2) \cup GCharged(o1, o2)
  IN IF ~(r.w1.found /\ r.w2.found)
     THEN [res |-> "Stored", p1 |-> "none", p2 |-> "none", seen |-> walked, rseen |-> s4]
     ELSE [res |-> IF GFitsWith(o1, o2, GPlayBF) THEN "Matched" ELSE "Refused",
           p1 |-> r.c1, p2 |-> r.c2, seen |-> walked \cup tup, rseen |-> tup]

GBranchPlay ==
  LET item == IF gOrd = "fwd" THEN "B1" ELSE "B2"
      o == gOwn[item]
  IN [res |-> IF GPasses(o, GPlayBF) THEN "Matched" ELSE "Stored",
      p1 |-> item, p2 |-> "none", seen |-> GCons(o), rseen |-> GCons(o)]

GPlay ==
  CASE gKind = "Join" -> GJoinPlay
    [] gKind = "Repeat" -> GRepPlay
    [] OTHER -> GBranchPlay

\* @type: {res: Str, p1: Str, p2: Str, seen: Set(Str), rseen: Set(Str)} => Str;
GOwner1(out) ==
  CASE out.p1 = "none" -> GFree
    [] gKind = "Repeat" -> GPatOwner(out.p1, 1)
    [] OTHER -> gOwn[out.p1]

\* @type: {res: Str, p1: Str, p2: Str, seen: Set(Str), rseen: Set(Str)} => Str;
GOwner2(out) ==
  CASE out.p2 = "none" -> GFree
    [] gKind = "Repeat" -> GPatOwner(out.p2, 2)
    [] OTHER -> gOwn[out.p2]

\* Play's notes. Defect "ReplayableNotesOnly" notes only at s1-s4 (CC).
GNotes ==
  IF ~GRoomLeft THEN {}
  ELSE IF Defect = "ReplayableNotesOnly" THEN GPlay.rseen \ gT
  ELSE GPlay.seen \ gT

\* The consulted set C of the rejected options A and CC.
GPlayC ==
  IF Defect = "ReplayableNotesOnly"
  THEN (gT \cap GPlay.seen) \cup (GPlay.rseen \ gT)
  ELSE GPlay.seen

\* The stop verdict of play: V_A on the table of C, or V_A' on T and C_U.
GPlayVerdict ==
  IF Verdict = "C"
  THEN ~GFits(FirstK(GPlayC, gRoom))
  ELSE ~GFits(gT \cup FirstK(GNotes, gRoom - Cardinality(gT)))

-----------------------------------------------------------------------------
(* Replay. The mode "G" is the configured replay, "Play0" the same with     *)
(* Play-0 at every site, and "Today" the replay of the tree.                *)

GLenientAt(mode, site) ==
  /\ site \in {"s2b", "s3", "s4"}
  /\ GRoomLeft
  /\ \/ mode = "Today"
     \/ mode = "G" /\ Defect = "LenientInReplay"

GRBF(mode, site) ==
  [p \in GPurses |->
     IF p \in gT THEN gBud[p] ELSE IF GLenientAt(mode, site) THEN GBig ELSE 0]

GCollects(mode, site) ==
  /\ mode # "Today"
  /\ GRoomLeft
  /\ ~GLenientAt(mode, site)
  /\ \/ site \in {"s1", "s2a", "s2b", "s3", "s4"}
     \/ site = "e" /\ Defect = "NamedEventCollects"

GCollected(mode, site, S) == IF GCollects(mode, site) THEN S \ gT ELSE {}

\* The consultations of a pattern position at s4: kept when no datum passes.
\* @type: {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)} => Set(Str);
GReplayable(w) == IF w.found THEN {} ELSE w.seen

\* The consultations that the collector keeps; control "WalkOrderDependentS4"
\* keeps every visit.
\* @type: (Str, {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)}) => Set(Str);
GKept(mode, w) ==
  IF mode # "Today" /\ Defect = "WalkOrderDependentS4" THEN w.seen ELSE GReplayable(w)

\* The budget reads that the read log records. Control "UnloggedDraw" logs only
\* through the binding's accessors, which give only funded reads (R3-3).
GLogB(S) == IF Defect = "UnloggedDraw" THEN {} ELSE S \cap gT

GTupleReplay(mode, res, o1, o2) ==
  LET items == GCons(o1) \cup GCons(o2)
      chg == GCharged(o1, o2)
      reads == items \cup chg \cup GTransSet
      fr == GFRead(o1) \cup GFRead(o2)
      b3 == GRBF(mode, "s3")
      b1 == GRBF(mode, "s1")
      b2a == GRBF(mode, "s2a")
      b2b == GRBF(mode, "s2b")
      transOk == GTrans \in GPurses => (GTrans \in gT /\ gBud[GTrans] >= 1)
      okMatched == /\ GPasses(o1, b3)
                   /\ GPasses(o2, b3)
                   /\ \A p \in GPurses : GCharge(o1, o2)[p] <= b1[p]
                   /\ transOk
      okRefused == /\ GPasses(o1, b2a)
                   /\ GPasses(o2, b2a)
                   /\ ~GFitsWith(o1, o2, b2b)
  IN IF res = "Matched"
     THEN [ok |-> okMatched,
           cu |-> GCollected(mode, "s3", items) \cup GCollected(mode, "s1", chg),
           log |-> GLogB(reads) \cup fr, drawn |-> chg, rcons |-> reads]
     ELSE [ok |-> okRefused,
           cu |-> GCollected(mode, "s2a", items) \cup GCollected(mode, "s2b", chg \cup GTransSet),
           log |-> GLogB(reads) \cup fr, drawn |-> {}, rcons |-> reads]

GJoinStored(mode) ==
  LET b4 == GRBF(mode, "s4")
      w1 == GWalk2(gOwn["a1"], gOwn["a2"], b4)
      w2 == GWalk1(gOwn["b1"], b4)
  IN [ok |-> ~(w1.found /\ w2.found),
      cu |-> GCollected(mode, "s4", GKept(mode, w1) \cup GKept(mode, w2)),
      log |-> GLogB(w1.seen \cup w2.seen) \cup w1.fr \cup w2.fr,
      drawn |-> {}, rcons |-> GReplayable(w1) \cup GReplayable(w2)]

\* A walk over two items that also tests the item after the pick (control
\* "WalkPastPick"). The pick stays the first item that passes.
\* @type: (Str, Str, Str -> Int) => {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)};
GWalk2Past(o1, o2, bf) ==
  LET w == GWalk2(o1, o2, bf)
  IN [found |-> w.found, idx |-> w.idx,
      seen |-> GCons(o1) \cup GCons(o2), fr |-> GFRead(o1) \cup GFRead(o2)]

\* The walk of the repeated join with walks that go on past the pick.
\* @type: (Str, Str -> Int) => {w1: {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)}, w2: {found: Bool, idx: Int, seen: Set(Str), fr: Set(Str)}, c1: Str, c2: Str};
GRepWalkPast(f, bf) ==
  LET s == GOtherD(f)
      w1 == GWalk2Past(GPatOwner(f, 1), GPatOwner(s, 1), bf)
      c1 == IF w1.idx = 1 THEN f ELSE IF w1.idx = 2 THEN s ELSE "none"
      w2 == IF c1 = f THEN GWalk1(GPatOwner(s, 2), bf)
            ELSE IF c1 = s THEN GWalk1(GPatOwner(f, 2), bf)
            ELSE GWalk2Past(GPatOwner(f, 2), GPatOwner(s, 2), bf)
      c2 == IF ~w2.found THEN "none"
            ELSE IF c1 = f THEN s
            ELSE IF c1 = s THEN f
            ELSE IF w2.idx = 1 THEN f ELSE s
  IN [w1 |-> w1, w2 |-> w2, c1 |-> c1, c2 |-> c2]

\* Replay's first datum on the repeated channel: the first datum of E1's
\* order (the incoming datum first, then the source hash; channel_data,
\* sel:296-380; candidate_order.rs:122-126). Control "CallerOrder" walks the
\* data in the caller's order d1, d2.
\* @type: Str => Str;
GRepReplayFirst(mode) ==
  IF mode # "Today" /\ Defect = "CallerOrder" THEN "d1" ELSE gE1First

\* Rule RC: the Stored check keeps every consultation of each pattern of the
\* repeated channel, up to and including the pattern's pick. Control
\* "RestrictedCollector" keeps the restricted collector of revision 2.
GRepStored(mode) ==
  LET b4 == GRBF(mode, "s4")
      first == GRepReplayFirst(mode)
      r == IF mode # "Today" /\ Defect = "WalkPastPick"
           THEN GRepWalkPast(first, b4)
           ELSE GRepWalk(first, b4)
      kept == IF Defect = "RestrictedCollector"
              THEN GKept(mode, r.w1) \cup GKept(mode, r.w2)
              ELSE r.w1.seen \cup r.w2.seen
  IN [ok |-> ~(r.w1.found /\ r.w2.found),
      cu |-> GCollected(mode, "s4", kept),
      log |-> GLogB(r.w1.seen \cup r.w2.seen) \cup r.w1.fr \cup r.w2.fr,
      drawn |-> {}, rcons |-> GReplayable(r.w1) \cup GReplayable(r.w2)]

GBranchStored(mode, o) ==
  LET w == GWalk1(o, GRBF(mode, "s4"))
  IN [ok |-> ~w.found,
      cu |-> GCollected(mode, "s4", GKept(mode, w)),
      log |-> GLogB(w.seen) \cup w.fr,
      drawn |-> {}, rcons |-> GReplayable(w)]

\* The checks of the named event e: the forced pick passes at Play-0, and the
\* admissible-candidate search visits every datum. They log and do not collect.
GJoinStopped(mode, op) ==
  LET visits == GCons(gOwn["a1"]) \cup GCons(gOwn["a2"]) \cup GCons(gOwn["b1"])
  IN [ok |-> GPasses(op, GPlayBF) /\ GPasses(gOwn["b1"], GPlayBF),
      cu |-> GCollected(mode, "e", visits),
      log |-> GLogB(visits) \cup GFRead(gOwn["a1"]) \cup GFRead(gOwn["a2"])
                \cup GFRead(gOwn["b1"]),
      drawn |-> {}, rcons |-> {}]

GReplay(mode) ==
  LET out == GPlay
      o1 == GOwner1(out)
      o2 == GOwner2(out)
  IN CASE out.res \in {"Matched", "Refused"} -> GTupleReplay(mode, out.res, o1, o2)
       [] out.res = "Stopped" -> GJoinStopped(mode, o1)
       [] gKind = "Join" -> GJoinStored(mode)
       [] gKind = "Repeat" -> GRepStored(mode)
       [] OTHER -> GBranchStored(mode, o1)

\* The post-drain verification of the logged entries against R.
GVerified(log) == \A p \in log : gBud[p] = gBal[p] /\ (p = "V" => gVFund = GTrueFund)

\* @type: {ok: Bool, cu: Set(Str), log: Set(Str), drawn: Set(Str), rcons: Set(Str)} => Bool;
GStopVerdict(r) ==
  IF Verdict = "C"
  THEN ~GFits(FirstK(r.rcons, gRoom))
  ELSE ~GFits(gT \cup FirstK(r.cu, gRoom - Cardinality(gT)))

GAccept(mode) ==
  LET r == GReplay(mode)
  IN /\ r.ok
     /\ Defect = "UnverifiedReadEntry" \/ GVerified(r.log)
     /\ IF gStop
        THEN r.cu # {} /\ GRoomLeft /\ GStopVerdict(r)
        ELSE Defect = "NoEndCheck" \/ r.cu = {} \/ ~GRoomLeft

GTodayAccept ==
  /\ GReplay("Today").ok
  /\ \A p \in gT : gBud[p] = gBal[p]
  /\ "V" \in gT => gVFund = GTrueFund

\* The outcome of the shipped pass holds with the true budgets: an omitted
\* purse gets its balance at R while T has room. A Stored row of the repeated
\* join uses the walk of E1.
GJustified ==
  LET out == GPlay
      o1 == GOwner1(out)
      o2 == GOwner2(out)
      rw == GRepWalk(gE1First, GTT)
  IN CASE out.res = "Matched" ->
            GPasses(o1, GTT) /\ GPasses(o2, GTT) /\ GFitsWith(o1, o2, GTT)
       [] out.res = "Refused" ->
            GPasses(o1, GTT) /\ GPasses(o2, GTT) /\ ~GFitsWith(o1, o2, GTT)
       [] out.res = "Stopped" -> GPasses(o1, GTT) /\ GPasses(o2, GTT)
       [] gKind = "Join" ->
            ~((GPasses(gOwn["a1"], GTT) \/ GPasses(gOwn["a2"], GTT))
                /\ GPasses(gOwn["b1"], GTT))
       [] gKind = "Repeat" -> ~(rw.w1.found /\ rw.w2.found)
       [] OTHER -> ~GPasses(o1, GTT)

-----------------------------------------------------------------------------
(* Actions of SpecG.                                                       *)

\* The variables of G3 stay fixed in SpecG.
IdleG3 ==
  /\ owner = [i \in OwnerDomain |-> Client]
  /\ growth = 0
  /\ balance = Zero
  /\ room = 1
  /\ listed = {}
  /\ tval = Zero
  /\ deviations = 0
  /\ pc = [r \in Rows |-> "Idle"]
  /\ firstRow = NoName
  /\ budgetStart = [r \in Rows |-> 0]
  /\ budgetEnd = [r \in Rows |-> 0]
  /\ introIdx = [r \in Rows |-> 0]
  /\ snap = [r \in Rows |-> Zero]
  /\ live = Zero
  /\ att = [j \in Slots |-> EmptyAttempt]
  /\ nAtt = 0
  /\ commIdx = [r \in Rows |-> 0]
  /\ tried = [r \in Rows |-> {}]
  /\ refusal = [k \in Conts |-> NoRefusal]
  /\ consulted = {}
  /\ restarted = [r \in Rows |-> FALSE]
  /\ phase = "Done"
  /\ verdict = FALSE
  \* Added by the ca-canary merge of 2026-11-28 (DR-139; design C+).
  /\ paid = [r \in Rows |-> NoPayments]

GInitJoin ==
  /\ gKind = "Join"
  /\ \E o1 \in GJoinOwners, o2 \in GJoinOwners, ob \in GJoinOwners \cup {GNoMatch} :
       gOwn = [i \in GItems |->
                 IF i = "a1" THEN o1 ELSE IF i = "a2" THEN o2 ELSE IF i = "b1" THEN ob ELSE GFree]
  /\ gMatch = [m \in GMatchKeys |-> TRUE]
  /\ gBal \in [GPurses -> 0..MaxBalance]
  /\ gBal["J"] = 0
  /\ gE1First = "d1"
  /\ \/ /\ gLimited = FALSE
        /\ gExtra \in GExtras
        /\ gExtra # "none" => gOwn["b1"] # GNoMatch
     \/ /\ gLimited = TRUE
        /\ gExtra = "none"
        /\ gOwn["b1"] # GNoMatch

GInitRepeat ==
  /\ gKind = "Repeat"
  /\ \E o1 \in {"X", "Y", GFree}, o2 \in {"X", "Y", GFree} :
       gOwn = [i \in GItems |-> IF i = "d1" THEN o1 ELSE IF i = "d2" THEN o2 ELSE GFree]
  /\ gMatch \in [GMatchKeys -> BOOLEAN]
  /\ gBal \in [GPurses -> 0..MaxBalance]
  /\ gBal["V"] = 0
  /\ gBal["A"] = 0
  /\ gBal["J"] = 0
  /\ gE1First \in {"d1", "d2"}
  /\ gLimited = FALSE
  /\ gExtra = "none"

GInitBranch ==
  /\ gKind = "Branch"
  /\ \E o1 \in {"X", "Y"}, o2 \in {"X", "Y"} :
       gOwn = [i \in GItems |-> IF i = "B1" THEN o1 ELSE IF i = "B2" THEN o2 ELSE GFree]
  /\ gMatch = [m \in GMatchKeys |-> TRUE]
  /\ gBal \in [GPurses -> 0..MaxBalance]
  /\ gBal["V"] = 0
  /\ gBal["A"] = 0
  /\ gBal["J"] = 0
  /\ gE1First = "d1"
  /\ gLimited = FALSE
  /\ gExtra = "none"

GInit ==
  /\ IdleG3
  /\ gRoom \in Rooms
  /\ gT = {}
  /\ gBud = [p \in GPurses |-> 0]
  /\ gVFund = FALSE
  /\ gPass = 1
  /\ gDev = 0
  /\ gPhase = "Ready"
  /\ gOrd = "fwd"
  /\ gStop = FALSE
  /\ \/ GInitJoin
     \/ GInitRepeat
     \/ GInitBranch

gworld == <<gKind, gOwn, gMatch, gBal, gRoom, gLimited, gExtra, gE1First>>

\* Play runs a pass with a shuffled order.
GRun(o) ==
  /\ gPhase = "Ready"
  /\ gOrd' = o
  /\ gPhase' = "Ran"
  /\ UNCHANGED <<gworld, gT, gBud, gVFund, gPass, gDev, gStop>>

\* The next pass runs with newT. A new entry gets its budget and funded bit at
\* R. The pass counter stops at room + 2.
GRelistTo(newT) ==
  /\ gT' = newT
  /\ gBud' = [p \in GPurses |->
                IF p \notin newT THEN 0 ELSE IF p \in gT THEN gBud[p] ELSE gBal[p]]
  /\ gVFund' = IF "V" \notin newT THEN FALSE ELSE IF "V" \in gT THEN gVFund ELSE GTrueFund
  /\ gPass' = IF gPass > gRoom THEN gRoom + 2 ELSE gPass + 1
  /\ gPhase' = "Ready"
  /\ UNCHANGED <<gworld, gDev, gOrd, gStop>>

GShipWith(stop, dev) ==
  /\ gPhase' = "Done"
  /\ gStop' = stop
  /\ gDev' = dev
  /\ UNCHANGED <<gworld, gT, gBud, gVFund, gPass, gOrd>>

\* The honest step after a pass (meter.rs:868-904 under G; revision 1's loop
\* under the rejected options).
GStep ==
  /\ gPhase = "Ran"
  /\ LET n == GNotes
         grown == gT \cup FirstK(n, gRoom - Cardinality(gT))
     IN IF n = {} THEN GShipWith(FALSE, gDev)
        ELSE IF Verdict = "none" THEN GRelistTo(grown)
        ELSE IF GPlayVerdict THEN GShipWith(TRUE, gDev)
        ELSE IF GFits(grown) THEN GRelistTo(grown)
        ELSE GRelistTo(FirstK(GPlayC, gRoom))

GTamper ==
  /\ Adversary
  /\ gDev < MaxDeviations
  /\ gPhase = "Ready"
  /\ gPass = 1
  /\ gT = {}
  /\ \E newT \in SUBSET GPurses :
       /\ newT # {}
       /\ Cardinality(newT) <= gRoom
       /\ \E b \in [newT -> 0..MaxBalance], vf \in BOOLEAN :
            /\ vf => "V" \in newT
            /\ gT' = newT
            /\ gBud' = [p \in GPurses |-> IF p \in newT THEN b[p] ELSE 0]
            /\ gVFund' = vf
  /\ gDev' = gDev + 1
  /\ UNCHANGED <<gworld, gPass, gPhase, gOrd, gStop>>

GShipEarly ==
  /\ Adversary
  /\ gDev < MaxDeviations
  /\ gPhase = "Ran"
  /\ GNotes # {}
  /\ GShipWith(FALSE, gDev + 1)

GShipStop ==
  /\ Adversary
  /\ gDev < MaxDeviations
  /\ Verdict # "none"
  /\ gPhase = "Ran"
  /\ GShipWith(TRUE, gDev + 1)

NextG ==
  /\ \/ \E o \in GOrders : GRun(o)
     \/ GStep
     \/ GTamper
     \/ GShipEarly
     \/ GShipStop
  /\ UNCHANGED vars

SpecG == GInit /\ [][NextG]_allvars

-----------------------------------------------------------------------------
(* Invariants of option G (section 6.2 of revision 2).                     *)

GDone == gPhase = "Done"

GHonest == gDev = 0

TypeOKG ==
  /\ gKind \in GKinds
  /\ gT \subseteq GPurses
  /\ Cardinality(gT) <= gRoom
  /\ gBud \in [GPurses -> 0..MaxBalance]
  /\ gPass \in 1..(gRoom + 2)
  /\ gDev \in 0..MaxDeviations
  /\ gPhase \in {"Ready", "Ran", "Done"}
  /\ gOrd \in GOrders
  /\ gStop \in BOOLEAN

\* An accepted record has the outcome that the true budgets give.
OmittedPurseRejected == (GDone /\ GAccept("G")) => GJustified

\* At most room + 1 passes.
DiscoveryTerminates == gPass <= gRoom + 1

\* On an honest final record with no named event, G and the tree agree.
FixpointReplaysAsToday ==
  (GDone /\ GHonest /\ ~gStop /\ GPlay.res # "Stopped")
    => (GAccept("G") <=> GTodayAccept)

HonestFinalPassAccepted == (GDone /\ GHonest /\ ~gStop) => GAccept("G")

\* Every logged entry of an accepted record equals R.
ForgedEntryRejected == (GDone /\ GAccept("G")) => GVerified(GReplay("G").log)

\* Every purse that the settlement draws is in the read log.
DrawOwnersVerified ==
  (GDone /\ GAccept("G")) => GReplay("G").drawn \subseteq GReplay("G").log

\* The unlisted rule of replay gives the verdict of Play's rule.
SameUnlistedRule == GDone => (GAccept("G") <=> GAccept("Play0"))

\* The rejected options: an accepted stop holds on the consulted purses alone.
InflationCannotForceStop ==
  (GDone /\ gStop /\ GAccept("G")) => ~GFits(FirstK(GReplay("G").rcons, gRoom))

\* An honest final pass with room read only listed purses.
NoStarvation == (GDone /\ GHonest /\ ~gStop /\ GRoomLeft) => GPlay.seen \subseteq gT

\* Reachability probes of rule RC. Each one is the negation of a state that
\* the safe model must reach, so TLC refutes it.
\*   An honest final pass of the repeated join, after a relisting.
NoHonestRepeatFinal ==
  ~(GDone /\ GHonest /\ ~gStop /\ gKind = "Repeat" /\ gPass > 1 /\ GAccept("G"))

\*   A shipped pass of the repeated join whose outcome the true budgets do not
\*   give, and that replay rejects.
NoRejectedForgedRepeat ==
  ~(GDone /\ ~GHonest /\ gKind = "Repeat" /\ ~GJustified /\ ~GAccept("G"))

\*   A join on the repeated channel that fires, and that replay accepts.
NoRepeatJoinFires ==
  ~(GDone /\ gKind = "Repeat" /\ GPlay.res = "Matched" /\ GAccept("G"))

=============================================================================
