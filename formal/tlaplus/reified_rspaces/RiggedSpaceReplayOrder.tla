------------------------ MODULE RiggedSpaceReplayOrder ------------------------
\* The order rule under which the rigged replay of ca-canary replays the space
\* transactions of one Reified RSpace. The rule is the "Replay design" of the
\* plan for the base change: rules R0 to R7, the job steps of R.4, the base
\* edit E4 and the lemmas L1 to L10 of R.6. This module is the model of R.9.
\*
\* Play serializes the transactions of a space, because each transaction
\* locks the config channel C(sid). The rigged replay of ca-canary runs the
\* jobs of the space as concurrent tasks, and it fixes only the pairing of
\* COMMs. A space operation tests the state of the space. So a job that
\* commits in another state than the state of play stages other operations.
\* The rigged log holds the play order, because a transaction logs its events
\* inside its locked operation.
\*
\* The mechanism:
\*   - R0: a transaction stages its anchor first. The anchor is a consume of
\*     the persistent config record on C(sid) with the random state of the
\*     job. A plan that declared its own first operation O(J) skips the
\*     anchor when its first staged operation is O(J).
\*   - R1: replay locates a job at the earliest unused log position whose
\*     event is the anchor A(J) or the declared O(J). A job with no such
\*     position becomes a dormant ticket.
\*   - R2: a job commits only when every earlier log position that names a
\*     channel of its lock keys F(T) is used. Otherwise the job parks. Its
\*     ticket holds one wait entry for each missing channel, keyed by the
\*     count of positions that the channel needs.
\*   - R3: the staged rows follow the projection of the log on F(T) from the
\*     located position. A row is Matched only when the next projection
\*     position is a COMM whose trigger is that row. A counter take is
\*     fire-only, so its Stored row ends the record at its COMM row.
\*   - R5: replay fires only a recorded COMM.
\*   - R6, as decision 158 revises it: a job whose staging raises an error
\*     after CHECK-READY commits the operations that it staged before the
\*     error, as play staged them, and then it raises the error. A job that
\*     staged nothing logs its first event as stored with no COMM: its
\*     declared O(J), or else its anchor (`stage_first_stored`). Replay
\*     follows the rows (R5), reaches the same state, and raises the same
\*     error at the same place.
\*   - R7: under the v6 meter, the commit holds the needs of the staged
\*     COMMs, also after a staging error (R6). A refused hold excludes the
\*     last user fire, and the job stages again. With no user fire left, the
\*     job logs its anchor as stored with no COMM. Then it raises the error
\*     when its last staging failed. Otherwise its record ends normally
\*     there.
\*   - R.4: the first charge of a job comes before CHECK-READY. Each later
\*     operation charges its issue, logs its event, pays its search work
\*     (legacy play only) and charges its result, in that order.
\*   - Cut (step 7 of R.4): when a record ends at the COMM row of an
\*     operation, the cut uses the IO row of that operation. It applies no
\*     store and no fire, and it charges no result.
\*   - E4: check_replay_data reports each parked, dormant or cut ticket.
\*
\* Invariants:
\*   - NoStall: an honest log of a successful play leaves no parked job (L6).
\*   - NoFailClosed: an honest log of a successful play cuts no job (L6).
\*   - Agreement: on an honest log, each used position belongs to the job
\*     that used it (L3). After a successful play, replay reaches the final
\*     state of play (L5).
\*   - ExactRows: after a successful play, replay uses every log position.
\*   - CoverageHolds: at each commit, every earlier event on a channel that
\*     the staging read is used (L2).
\*   - InOrderUse: on an honest log, the used positions of each channel form
\*     a prefix of the positions of that channel (L4).
\*   - LinearWakes: a job stages at most twice, plus one time for each growth
\*     of its lock keys. The wait entries of a job fire at most once for each
\*     key of each park (L8 and the cost bound of R.6).
\*   - VerdictAgreement: on an honest log, replay fails exactly when play
\*     failed, and with the same cost (L7, L9). Replay does not reject the
\*     block, because the walk of legacy replay finds the notes of each IO
\*     event (C1.5).
\*   - RecordComplete: an honest successful play leaves no dormant ticket.
\*     Replay accepts a log only when every job used its whole record (L10).
\* Temporal property:
\*   - Termination: replay always reaches its final state (L8). TLC does not
\*     check it directly. Its check evaluates ENABLED of each fair action, and
\*     TLC caches no value inside ENABLED, so the nested definitions of
\*     Commit cost exponential time. Three checked facts give Termination
\*     with the fairness of Spec:
\*       1. Each state without a successor is Final. Next has the stutter
\*          step Terminated in Final states, and the design configurations
\*          set CHECK_DEADLOCK TRUE.
\*       2. Progress: each step that changes vars lowers Variant in the
\*          lexicographic order.
\*       3. The state space is finite.
\*     Assume that a fair behavior never reaches Final. By fact 1, each of its
\*     states enables Start, Try, Park or PriceLog, and each of these actions
\*     changes vars. So the fairness of Spec forbids a suffix that only
\*     stutters, and the behavior makes infinitely many steps that change
\*     vars. By fact 2, Variant then decreases forever, and fact 3 makes that
\*     impossible.
\*
\* Controls, each with one rule removed (its constant is FALSE):
\*   - NoDeclareUnsafe (Declare): a declared plan neither declares nor
\*     anchors. The job stages to find its first event, and it waits for any
\*     commit when the log has no such event. In "dup", a duplicate offer
\*     stages again after each commit: LinearWakes.
\*   - CounterOwnFirstUnsafe (CounterAnchor): a counter kind stages its
\*     counter take K(v) first. Its identity holds the counter value v, so the
\*     job stages again after each commit until v is right: LinearWakes.
\*   - NoPredecessorsUnsafe (Predecessors): a located job commits at once. A
\*     counter take then reads another counter value, its row does not match,
\*     and the job is cut: NoFailClosed.
\*   - NoRowCheckUnsafe (RowCheck): replay stages without the record. It
\*     fires a pair that play excluded under R7, or it picks another token:
\*     Agreement.
\*   - NoCoverageUnsafe (AnchorOnly): an anchor-only transaction commits
\*     nothing, so nothing orders its read. A duplicate offer of replay then
\*     drops the store of a fresh offer of play: Agreement.
\*   - NonAtomicParkUnsafe (AtomicPark): the park does not check its entries
\*     again. The last predecessor commits between the check and the park, and
\*     no commit wakes the job later: NoStall.
\*   - EarliestKeyUnsafe (ExactNeed): an entry waits for the next commit on
\*     its channel. The job wakes once for each predecessor: LinearWakes.
\*   - SingleKeyUnsafe (EveryKey): a ticket of a join counts two missing
\*     channels but waits on one of them. It never wakes: NoStall.
\*   - NoFailTraceUnsafe (FailTrace): a failing job commits nothing and logs
\*     nothing. Replay finds no event, and the failure of play does not
\*     repeat: VerdictAgreement.
\*   - FailFirstRowOnlyUnsafe (FailPrefix, added by decision 158): play
\*     commits the staged operations of a failing job, but replay stages only
\*     the first operation of that job as stored, as R6 did before decision
\*     158. In "fail", play runs c1, lt and bp. The job lt commits its anchor
\*     and its take with their COMMs, and it fails the lease check. The row
\*     of the anchor holds a COMM, so the record of lt ends there. Replay cuts
\*     lt, bp parks behind the unused rows of lt, and replay does not fail:
\*     VerdictAgreement.
\*   - LateFirstChargeUnsafe (FirstCharge): the first charge moves to the
\*     commit. A job that play stopped at its first charge is dormant in replay
\*     and charges nothing: VerdictAgreement.
\*   - NoRefusalTraceUnsafe (RefusalTrace): a refused transaction logs
\*     nothing, and its job stays dormant after a successful play:
\*     RecordComplete.
\*   - NoTicketReportUnsafe (TicketReport): check_replay_data does not report
\*     tickets. A log that dropped the record of a job is accepted:
\*     RecordComplete.
\*   - SearchBeforeLogUnsafe (LogBeforeSearch): legacy play charges the search
\*     work before it logs the event. When that charge runs out of phlo, the
\*     event is not in the log, and replay prices less work: VerdictAgreement.
\*   - AnyFirstEndUnsafe (AnchorEnd): a stored first event that is not an
\*     anchor also ends a record normally. A cut after a declared first event
\*     then skips the issue charge of the next operation: VerdictAgreement.
\*   - CutWithoutIssueUnsafe (CutIssue): a cut does not charge the issue of
\*     its first operation without a row. Play ran out of phlo at that issue
\*     charge, and replay stays under the limit: VerdictAgreement.
\*   - CutDropsIoUnsafe (CutIo): a cut does not use the IO row of the
\*     operation at which the record ended. Play logged a counter take and
\*     ran out of phlo at its search charge. The walk of legacy replay finds
\*     no notes for that event, and replay rejects the block:
\*     VerdictAgreement.
\*
\* Abstractions:
\*   - One space. The channels are C (config), x and y (data) and k (the
\*     counter of a counter kind). Every job locks C, as every transaction
\*     locks C(sid) (`rholang/src/rust/interpreter/spaces/agent.rs`).
\*   - The events are the IO events and the COMMs of the rigged log
\*     (`rspace++/src/rspace/replay_rspace.rs`, `rig`). A COMM carries the
\*     position of its trigger, which replay computes with the rule of
\*     `walk.comm` (`rspace++/src/rspace/search_charge.rs`). The field j of an
\*     event is a ghost: only the invariants and the control
\*     NoRowCheckUnsafe read it.
\*   - The lock keys of a job are fixed, except the phase B growth of a
\*     produce: it adds the other channels of each waiter on its channel.
\*   - Each operation charges one unit of issue, one unit of search work
\*     (legacy only, as v6 searches are free) and one unit of result.
\*     Legacy replay prices one unit for each IO event of the log after the
\*     evaluation, when the evaluation has no error
\*     (`casper/src/rust/rholang/replay_runtime.rs`, `pays_for_search` in
\*     `rholang/src/rust/interpreter/interpreter.rs`).
\*   - Before it prices, the walk of legacy replay needs the notes of each IO
\*     event of the log. Replay records the notes of an event when it uses
\*     its IO row. An event without notes fails the walk with SearchMismatch,
\*     and Casper rejects the block (`walk_work` in
\*     `rspace++/src/rspace/search_charge.rs`, `commit_io_row` in
\*     `rspace++/src/rspace/replay_rspace/space_replay.rs`).
\*   - A failed deploy costs its phlo limit, for an error and for out of phlo
\*     (`handle_error`). Casper compares the failure flag and the cost
\*     (`replay_runtime.rs`).
\*   - After replay runs out of phlo, no job moves. The verdict is then fixed.
\*   - A produce fires the first waiter that can take its datum. A take picks
\*     a token by the pick of play. Replay follows the recorded COMM.
\*   - The counter record is folded into its COMM: the COMM steps the counter.
\*   - The lease check of TH-9 runs after the whole staging (`check_leases`
\*     in `rholang/src/rust/interpreter/spaces/generic.rs`). The kind ltake
\*     stands for a staging whose fire holds a second theory lease, so its
\*     error depends on the fire. Play and replay each decide it from the
\*     fires that they staged (LeaseErr).
\*   - The refusals of the holds of a job under v6 are a choice of Init
\*     (Refusals). The model excludes only the fire of a take (PlayFire), so
\*     a refusal of one user fire goes only to a job whose user fire is a
\*     take. Each job with a refusal stages its anchor first, so each of its
\*     holds holds the COMM of the anchor.
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    \* "dup", "counter", "cap", "join", "chain", "restore", "fail", "refuse"
    \* or "oop".
    Scenario,
    \* "legacy": play pays the search work, and replay prices the log after
    \* the evaluation. "v6": searches are free, and a hold can refuse.
    Metering,
    \* The phlo limits from which Init chooses one.
    PhloLimits,
    \* Init can also choose a log from which the proposer dropped the record
    \* of one job.
    DropRecord,
    \* R0: a declared plan locates by O(J). Otherwise its job stages to find
    \* its first event.
    Declare,
    \* R0: a counter kind stages its anchor first. Otherwise its job stages to
    \* find its first event.
    CounterAnchor,
    \* R0: an anchor-only transaction commits its anchor. Otherwise it commits
    \* nothing.
    AnchorOnly,
    \* R2: a job commits only after its predecessors.
    Predecessors,
    \* R3 and R5: the staging follows the recorded rows.
    RowCheck,
    \* PARK of R.4: the park drops the entries that the prefix already meets.
    AtomicPark,
    \* PARK of R.4: an entry waits for NEED(c, p). Otherwise it waits for the
    \* next commit on its channel.
    ExactNeed,
    \* PARK of R.4: a ticket has an entry for each missing channel. Otherwise
    \* it has an entry for one missing channel.
    EveryKey,
    \* R6: a failing job commits the operations that it staged, or it logs
    \* its first event as stored when it staged nothing. Otherwise a failing
    \* job commits nothing and logs nothing.
    FailTrace,
    \* R6 as decision 158 revises it: replay of a failing job follows the
    \* rows of the operations that it staged. Otherwise replay stages only
    \* the first operation of the job as stored, as R6 did before decision
    \* 158.
    FailPrefix,
    \* Step 1 of R.4: the first charge comes before CHECK-READY. Otherwise it
    \* comes at the commit.
    FirstCharge,
    \* R7: a refused transaction logs its anchor as stored.
    RefusalTrace,
    \* E4: check_replay_data reports the tickets.
    TicketReport,
    \* Step 7 of R.4: an operation logs its event before its search charge.
    LogBeforeSearch,
    \* R3: only a leading anchor that is stored with no COMM ends a record
    \* normally.
    AnchorEnd,
    \* Step 7.1 of R.4: a cut charges the issue of its first operation
    \* without a row.
    CutIssue,
    \* Step 7.2 of R.4: a cut uses the IO row of the operation at which the
    \* record ended, when the log holds that IO row.
    CutIo

ASSUME
    /\ Scenario \in {"dup", "counter", "cap", "join", "chain", "restore", "fail", "refuse", "oop"}
    /\ Metering \in {"legacy", "v6"}
    /\ PhloLimits \subseteq Nat /\ PhloLimits /= {}
    /\ DropRecord \in BOOLEAN
    /\ Declare \in BOOLEAN
    /\ CounterAnchor \in BOOLEAN
    /\ AnchorOnly \in BOOLEAN
    /\ Predecessors \in BOOLEAN
    /\ RowCheck \in BOOLEAN
    /\ AtomicPark \in BOOLEAN
    /\ ExactNeed \in BOOLEAN
    /\ EveryKey \in BOOLEAN
    /\ FailTrace \in BOOLEAN
    /\ FailPrefix \in BOOLEAN
    /\ FirstCharge \in BOOLEAN
    /\ RefusalTrace \in BOOLEAN
    /\ TicketReport \in BOOLEAN
    /\ LogBeforeSearch \in BOOLEAN
    /\ AnchorEnd \in BOOLEAN
    /\ CutIssue \in BOOLEAN
    /\ CutIo \in BOOLEAN

VARIABLES
    \* The log that replay reads.
    log,
    \* The log is the log of play.
    honest,
    \* The phlo limit of the deploy.
    limit,
    \* The outcome of play: its final state, its failure flag and its cost.
    play,
    \* The state of the space in replay.
    rsigma,
    \* The used log positions.
    used,
    \* The job that used each position.
    by,
    \* The replay status of each job.
    rst,
    \* The lock keys of each job: its phase A keys and the channels that its
    \* stagings read.
    keys,
    \* The wait entries of each parked job.
    ent,
    \* The count of missing entries of each parked job.
    miss,
    \* The count of lock key growths of each job.
    growths,
    \* The count of stagings of each job.
    stagings,
    \* The count of wait entries of each job that fired.
    wakes,
    \* The phlo that replay charged.
    rcost,
    \* Replay ran out of phlo.
    roop,
    \* A job raised its error in replay.
    rerr,
    \* PriceLog ran: legacy replay walked the log and priced its search work,
    \* or the walk failed, or replay had nothing to price.
    priced,
    \* Each commit so far found every earlier event on the channels it read
    \* used.
    covered

vars ==
    <<log, honest, limit, play, rsigma, used, by, rst, keys, ent, miss, growths, stagings,
      wakes, rcost, roop, rerr, priced, covered>>

Min(S) == CHOOSE m \in S : \A s \in S : m <= s

\* ---------------------------------------------------------------------
\* The jobs
\* ---------------------------------------------------------------------

Chans == {"C", "x", "y", "k"}
DataChans == {"x", "y"}

Jobs ==
    CASE Scenario = "dup" -> {"o1", "o2", "o3", "rm"}
      [] Scenario = "counter" -> {"t1", "t2", "t3"}
      [] Scenario = "cap" -> {"c1", "c2", "tk"}
      [] Scenario = "join" -> {"jn", "px", "py"}
      [] Scenario = "chain" -> {"s1", "s2", "pa"}
      [] Scenario = "restore" -> {"pa", "pk", "tk"}
      [] Scenario = "fail" -> {"c1", "lt", "bp"}
      [] Scenario = "refuse" -> {"pa", "pb", "at"}
      [] Scenario = "oop" -> {"p2", "at", "t1"}

\* The kinds of job:
\*   - offer: a set offer of the element e on x. A duplicate offer is
\*     anchor-only (R0).
\*   - remove: a set remove of e on x. take: a bag take on x. join: a take on
\*     x and y. put, puty: a bag put on x or y. put2: a put on y, then a put
\*     on x. These plans declare O(J).
\*   - bput: a declared put on x. When x holds a token, its staging fails
\*     before it stages a row. The job then logs its declared put as stored
\*     and fails (R6 with nothing staged). It stands for a declared plan
\*     whose check after CHECK-READY fails before the plan stages a row.
\*   - counter: a counter take K(v) on k, after its anchor. The plan always
\*     stages the counter take as a fire.
\*   - cell: a put on x after its anchor. It fails with CellOccupied when x
\*     holds a token. The job then commits its anchor and fails (R6).
\*   - chained: a put on x after its anchor. The members of a re-issue chain
\*     share the random state, so they share the anchor identity.
\*   - peek: after its anchor, a peek of x that restores the peeked token with
\*     its identity (Rule E).
\*   - atake: a take on x after its anchor. Its hold can refuse (R7).
\*   - ltake: a take on x after its anchor. A fire of the take holds a second
\*     theory lease, so the lease check of TH-9 fails after the staging with
\*     NestedCommitGuard. The job then commits its anchor and its fire, and
\*     it fails (R6). Its hold can refuse (R7).
Kind(j) ==
    CASE j \in {"o1", "o2", "o3"} -> "offer"
      [] j = "rm" -> "remove"
      [] j \in {"t1", "t2", "t3"} -> "counter"
      [] j \in {"c1", "c2"} -> "cell"
      [] j = "tk" -> "take"
      [] j = "jn" -> "join"
      [] j \in {"px", "pa", "pb"} -> "put"
      [] j = "py" -> "puty"
      [] j = "p2" -> "put2"
      [] j \in {"s1", "s2"} -> "chained"
      [] j = "pk" -> "peek"
      [] j = "at" -> "atake"
      [] j = "lt" -> "ltake"
      [] j = "bp" -> "bput"

\* The commit of its parent creates a child job.
Parent(j) == IF j = "s2" THEN "s1" ELSE "none"

DeclaredKinds == {"offer", "remove", "take", "join", "put", "puty", "put2", "bput"}

\* A(J): the members of a re-issue chain share it.
AnchorId(j) == IF Kind(j) = "chained" THEN <<"s", "anchor">> ELSE <<j, "anchor">>

\* O(J) of a declared plan.
OwnId(j) ==
    CASE Kind(j) \in {"offer", "put", "puty", "put2", "bput"} -> <<j, "put">>
      [] Kind(j) \in {"remove", "take", "atake", "ltake"} -> <<j, "take">>
      [] Kind(j) = "join" -> <<j, "join">>
      [] OTHER -> <<j, "own">>

\* The phase A lock keys of a job.
KeysA(j) ==
    CASE Kind(j) = "counter" -> {"C", "k"}
      [] Kind(j) = "puty" -> {"C", "y"}
      [] Kind(j) \in {"join", "put2"} -> {"C", "x", "y"}
      [] OTHER -> {"C", "x"}

\* The play orders. A parent runs before its child, and the token of "pa"
\* exists before "pk" peeks.
JobCount == Cardinality(Jobs)
EveryOrder == {f \in [1..JobCount -> Jobs] : \A a, b \in 1..JobCount : a /= b => f[a] /= f[b]}
Before(f, u, v) == \A a, b \in 1..JobCount : (f[a] = u /\ f[b] = v) => a < b
Orders ==
    CASE Scenario = "chain" -> {f \in EveryOrder : Before(f, "s1", "s2")}
      [] Scenario = "restore" -> {f \in EveryOrder : Before(f, "pa", "pk")}
      [] OTHER -> EveryOrder

\* The pick of each take of play: the first or the second matching token.
Picks ==
    {pk \in [Jobs -> {1, 2}] :
        \A j \in Jobs : Kind(j) \notin {"take", "atake", "peek", "ltake"} => pk[j] = 1}

\* The refusals of the holds of a job under v6: none, its user fire ("one"),
\* or each hold that holds a COMM ("all"). In "refuse", the holds of "at" can
\* refuse. In "fail", the holds of "lt" and of the cell "c1" can refuse. The
\* model excludes only the fire of a take (PlayFire), and the user fire of a
\* cell is the fire of its put, so "c1" gets no refusal "one".
Refusals ==
    IF Metering = "v6" /\ Scenario = "refuse"
    THEN {[j \in Jobs |-> IF j = "at" THEN r ELSE "none"] : r \in {"none", "one", "all"}}
    ELSE IF Metering = "v6" /\ Scenario = "fail"
    THEN {[j \in Jobs |-> IF j = "lt" THEN r ELSE IF j = "c1" THEN rc ELSE "none"] :
            r \in {"none", "one", "all"}, rc \in {"none", "all"}}
    ELSE {[j \in Jobs |-> "none"]}

\* ---------------------------------------------------------------------
\* The space
\* ---------------------------------------------------------------------

\* The state holds the tokens of each data channel, the waiters in park
\* order and the counter value. A token has an identity and a value. A
\* waiter has an identity, its channels and its pattern.
Sigma0 == [d |-> [c \in DataChans |-> <<>>], w |-> <<>>, ctr |-> 0]

AnyPat == <<"any">>
EPat == <<"e">>
None == <<"none">>

\* An operation: its sort ("anchor", "ctr", "prod", "cons", "peek",
\* "restore" or "skip"), its event identity, the channels of its event, its
\* pattern and its value.
Op(sort, id, ch, pat, v) == [sort |-> sort, id |-> id, ch |-> ch, pat |-> pat, v |-> v]
AnchorOp(j) == Op("anchor", AnchorId(j), {"C"}, None, None)
CtrOp(j, n) == Op("ctr", <<j, "K", n>>, {"k"}, None, None)
PutOp(id, c, v) == Op("prod", id, {c}, None, v)
TakeOp(id, chs, pat) == Op("cons", id, chs, pat, None)
PeekOp(j) == Op("peek", <<j, "peek">>, {"x"}, AnyPat, None)
RestoreOp == Op("restore", None, {"x"}, None, None)
SkipOp == Op("skip", None, {}, None, None)

\* O(J) of a declared plan as an operation: the first operation that the
\* plan stages.
OwnOp(j) ==
    CASE Kind(j) = "offer" -> PutOp(OwnId(j), "x", EPat)
      [] Kind(j) = "remove" -> TakeOp(OwnId(j), {"x"}, EPat)
      [] Kind(j) = "take" -> TakeOp(OwnId(j), {"x"}, AnyPat)
      [] Kind(j) = "join" -> TakeOp(OwnId(j), {"x", "y"}, AnyPat)
      [] Kind(j) \in {"put", "bput"} -> PutOp(OwnId(j), "x", OwnId(j))
      [] Kind(j) \in {"puty", "put2"} -> PutOp(OwnId(j), "y", OwnId(j))

\* R6: the first row of a job whose staging fails with nothing staged. It is
\* O(J) of a declared plan, and the anchor otherwise (`stage_first_stored` in
\* `rholang/src/rust/interpreter/spaces/generic.rs`).
FirstRow(j) == IF Kind(j) \in DeclaredKinds /\ Declare THEN OwnOp(j) ELSE AnchorOp(j)

\* A fire: the consume, the produces and the channels of its COMM.
NoFire == [cons |-> None, prods |-> {}, cch |-> {}]

\* The fire-only sorts. The plan always stages a counter take as a fire, so
\* its staging in replay fires whatever its row says.
FireOnly == {"ctr"}

HasE(s) == \E i \in 1..Len(s.d["x"]) : s.d["x"][i].v = EPat

\* The plan of the job j in the state s: the operations that the transaction
\* stages in order, and the error flag of R6 for an error that the state
\* decides. With that error, ops are the operations that the staging staged
\* before the error, possibly none. The lease error of TH-9 depends on the
\* fires of the staging, so LeaseErr decides it.
Plan(j, s) ==
    CASE Kind(j) = "offer" ->
            [err |-> FALSE,
             ops |-> IF HasE(s) THEN (IF AnchorOnly THEN <<AnchorOp(j)>> ELSE <<>>)
                     ELSE <<OwnOp(j)>>]
      [] Kind(j) \in {"remove", "take", "join", "put", "puty"} ->
            [err |-> FALSE, ops |-> <<OwnOp(j)>>]
      [] Kind(j) = "put2" ->
            [err |-> FALSE, ops |-> <<OwnOp(j), PutOp(<<j, "put2">>, "x", <<j, "put2">>)>>]
      [] Kind(j) = "bput" ->
            IF s.d["x"] = <<>>
            THEN [err |-> FALSE, ops |-> <<OwnOp(j)>>]
            ELSE [err |-> TRUE, ops |-> <<>>]
      [] Kind(j) = "counter" ->
            [err |-> FALSE,
             ops |-> (IF CounterAnchor THEN <<AnchorOp(j)>> ELSE <<>>) \o <<CtrOp(j, s.ctr)>>]
      [] Kind(j) = "cell" ->
            IF s.d["x"] = <<>>
            THEN [err |-> FALSE, ops |-> <<AnchorOp(j), PutOp(<<j, "put">>, "x", <<j, "put">>)>>]
            ELSE [err |-> TRUE, ops |-> <<AnchorOp(j)>>]
      [] Kind(j) = "chained" ->
            [err |-> FALSE, ops |-> <<AnchorOp(j), PutOp(<<j, "put">>, "x", <<j, "put">>)>>]
      [] Kind(j) = "peek" -> [err |-> FALSE, ops |-> <<AnchorOp(j), PeekOp(j), RestoreOp>>]
      [] Kind(j) \in {"atake", "ltake"} ->
            [err |-> FALSE, ops |-> <<AnchorOp(j), TakeOp(OwnId(j), {"x"}, AnyPat)>>]

\* The restore of a peeked token takes the identity of that token (Rule E).
\* A peek that parked restores nothing.
Resolve(op, prev) ==
    IF op.sort /= "restore" THEN op
    ELSE IF prev = NoFire THEN SkipOp
    ELSE LET tok == CHOOSE t \in prev.prods : TRUE IN Op("restore", tok, {"x"}, None, tok)

Matches(pat, v) == pat = AnyPat \/ pat = v

\* A waiter can take the value v on c when its pattern matches v and its
\* other channels hold tokens.
CanFire(s, wt, c, v) ==
    /\ c \in wt.ch
    /\ Matches(wt.pat, v)
    /\ \A dc \in wt.ch \ {c} : s.d[dc] /= <<>>

FirstWaiter(s, c, v) ==
    LET is == {i \in 1..Len(s.w) : CanFire(s, s.w[i], c, v)} IN IF is = {} THEN 0 ELSE Min(is)

TheChan(op) == CHOOSE c \in op.ch : TRUE

\* The fires that the operation op can make in the state s.
Fires(op, s) ==
    CASE op.sort = "anchor" -> {[cons |-> op.id, prods |-> {<<"config">>}, cch |-> {"C"}]}
      [] op.sort = "ctr" -> {[cons |-> op.id, prods |-> {<<"counter", op.id[3]>>}, cch |-> {"k"}]}
      [] op.sort \in {"cons", "peek"} /\ op.ch = {"x"} ->
            {[cons |-> op.id, prods |-> {s.d["x"][i].id}, cch |-> {"x"}] :
                i \in {n \in 1..Len(s.d["x"]) : Matches(op.pat, s.d["x"][n].v)}}
      [] op.sort = "cons" ->
            IF s.d["x"] /= <<>> /\ s.d["y"] /= <<>>
            THEN {[cons |-> op.id, prods |-> {Head(s.d["x"]).id, Head(s.d["y"]).id},
                   cch |-> {"x", "y"}]}
            ELSE {}
      [] op.sort \in {"prod", "restore"} ->
            LET c == TheChan(op)
                i == FirstWaiter(s, c, op.v)
            IN IF i = 0 THEN {}
               ELSE {[cons |-> s.w[i].id,
                      prods |-> {op.id} \cup {Head(s.d[dc]).id : dc \in s.w[i].ch \ {c}},
                      cch |-> s.w[i].ch]}
      [] OTHER -> {}

\* sq without its first element whose identity is in ids.
DropFirst(sq, ids) ==
    LET is == {i \in 1..Len(sq) : sq[i].id \in ids} IN
    IF is = {} THEN sq
    ELSE LET hit == Min(is) IN [n \in 1..(Len(sq) - 1) |-> IF n < hit THEN sq[n] ELSE sq[n + 1]]

\* The state after the operation op with the fire f. NoFire stores a token
\* or parks a waiter. A stored anchor has no effect (R6, R7).
Apply(op, f, s) ==
    IF f = NoFire
    THEN CASE op.sort \in {"prod", "restore"} ->
                 [s EXCEPT !.d[TheChan(op)] = Append(@, [id |-> op.id, v |-> op.v])]
           [] op.sort \in {"cons", "peek"} ->
                 [s EXCEPT !.w = Append(@, [id |-> op.id, ch |-> op.ch, pat |-> op.pat])]
           [] OTHER -> s
    ELSE CASE op.sort = "ctr" -> [s EXCEPT !.ctr = @ + 1]
           [] op.sort \in {"cons", "peek"} ->
                 [s EXCEPT !.d = [c \in DataChans |->
                                    IF c \in f.cch THEN DropFirst(s.d[c], f.prods) ELSE s.d[c]]]
           [] op.sort \in {"prod", "restore"} ->
                 [s EXCEPT !.w = DropFirst(s.w, {f.cons}),
                           !.d = [c \in DataChans |->
                                    IF c \in f.cch \ {TheChan(op)} THEN DropFirst(s.d[c], f.prods)
                                    ELSE s.d[c]]]
           [] OTHER -> s

\* The data channels (and k) that the staging of j reads in the state s. A
\* produce reads the waiters of its channel and the other channels of each
\* such waiter (phase B).
WaiterChans(s, cs) == UNION {s.w[i].ch : i \in {i \in 1..Len(s.w) : s.w[i].ch \cap cs /= {}}}
ReadSet(j, s) ==
    CASE Kind(j) = "counter" -> {"k"}
      [] Kind(j) = "join" -> {"x", "y"}
      [] Kind(j) = "puty" -> {"y"} \cup WaiterChans(s, {"y"})
      [] Kind(j) = "put2" -> {"x", "y"} \cup WaiterChans(s, {"x", "y"})
      [] Kind(j) \in {"remove", "take", "atake", "ltake"} -> {"x"}
      [] OTHER -> {"x"} \cup WaiterChans(s, {"x"})

\* ---------------------------------------------------------------------
\* Play
\* ---------------------------------------------------------------------

IssueCost == 1
SearchCost == IF Metering = "legacy" THEN 1 ELSE 0
ResultCost == 1

\* A charge past the limit fails, and the deploy is out of phlo.
Charge(ps, a, L) == IF ps.cost + a > L THEN [ps EXCEPT !.oop = TRUE] ELSE [ps EXCEPT !.cost = @ + a]

IOEvent(op, j, q) == [k |-> "io", h |-> op.id, ch |-> op.ch, j |-> j, trig |-> 0, pos |-> q]
CommEvent(f, j, q, t) ==
    [k |-> "comm", h |-> <<"comm", f.cons, f.prods>>, ch |-> f.cch, j |-> j, trig |-> t, pos |-> q]

LogIO(ps, op, j) == [ps EXCEPT !.log = Append(@, IOEvent(op, j, Len(@) + 1))]
\* The COMM follows the IO event that triggered it.
LogComm(ps, f, j) == [ps EXCEPT !.log = Append(@, CommEvent(f, j, Len(@) + 1, Len(@)))]

\* Logs the event of op and charges its search work, in the order of step 7.
LogAndSearch(ps, op, j, L) ==
    IF LogBeforeSearch
    THEN Charge(LogIO(ps, op, j), SearchCost, L)
    ELSE LET t == Charge(ps, SearchCost, L) IN IF t.oop THEN t ELSE LogIO(t, op, j)

\* The fire of play: the first waiter of a produce, or the token that the
\* pick of a take chooses. A refusal "one" or "all" excludes the user fire,
\* the fire of the take (R7).
PlayFire(j, op, s, pk, rf) ==
    LET fs == Fires(op, s) IN
    IF fs = {} THEN NoFire
    ELSE IF op.sort \in {"cons", "peek"} /\ op.ch = {"x"}
    THEN IF rf[j] \in {"one", "all"} /\ op.sort = "cons" THEN NoFire
         ELSE LET is == {n \in 1..Len(s.d["x"]) : Matches(op.pat, s.d["x"][n].v)}
                  chosen == IF Cardinality(is) >= pk[j]
                            THEN CHOOSE m \in is : Cardinality({n \in is : n < m}) = pk[j] - 1
                            ELSE Min(is)
              IN [cons |-> op.id, prods |-> {s.d["x"][chosen].id}, cch |-> {"x"}]
    ELSE CHOOSE f \in fs : TRUE

\* Commits the operations ops[i..] of the job j in play (step 7 of R.4).
\* prev is the fire of the operation before. Step 1 charged the issue of the
\* first operation.
RECURSIVE PlayOps(_, _, _, _, _, _, _, _)
PlayOps(j, ops, i, ps, prev, pk, rf, L) ==
    IF i > Len(ops) \/ ps.oop THEN ps
    ELSE LET op == Resolve(ops[i], prev) IN
    IF op.sort = "skip" THEN PlayOps(j, ops, i + 1, ps, prev, pk, rf, L)
    ELSE LET p1 == IF i > 1 THEN Charge(ps, IssueCost, L) ELSE ps
             p2 == LogAndSearch(p1, op, j, L)
             f == PlayFire(j, op, p2.sigma, pk, rf)
             p3 == [p2 EXCEPT !.sigma = Apply(op, f, @)]
             p4 == IF f = NoFire THEN p3 ELSE LogComm(p3, f, j)
             p5 == Charge(p4, ResultCost, L)
         IN IF p1.oop THEN p1
            ELSE IF p2.oop THEN p2
            ELSE IF p5.oop THEN p5
            ELSE PlayOps(j, ops, i + 1, p5, f, pk, rf, L)

\* Logs the first operation op of j as stored with no COMM, with the charges
\* of that host operation (R6, R7).
PlayStored(j, op, ps, L) ==
    LET p2 == LogAndSearch(ps, op, j, L)
        p3 == [p2 EXCEPT !.sigma = Apply(op, NoFire, @)]
    IN IF p2.oop THEN p2 ELSE Charge(p3, ResultCost, L)

\* The staging of ops[i..] of j in play from the state s, before its
\* commit: each operation with the fire that play stages. prev is the fire
\* of the operation before.
RECURSIVE PlayStage(_, _, _, _, _, _, _)
PlayStage(j, ops, i, s, prev, pk, rf) ==
    IF i > Len(ops) THEN <<>>
    ELSE LET op == Resolve(ops[i], prev) IN
    IF op.sort = "skip" THEN PlayStage(j, ops, i + 1, s, prev, pk, rf)
    ELSE LET f == PlayFire(j, op, s, pk, rf)
         IN <<[op |-> op, fire |-> f]>> \o PlayStage(j, ops, i + 1, Apply(op, f, s), f, pk, rf)

\* TH-9 after the staging st of j: the lease check fails when a take of an
\* ltake fired, because that fire holds a second theory lease
\* (`check_leases`).
LeaseErr(j, st) ==
    Kind(j) = "ltake" /\ \E i \in 1..Len(st) : st[i].op.sort = "cons" /\ st[i].fire /= NoFire

\* The job j in play. Step 1 charges the issue of its first operation. The
\* staging fails by the error of its plan or by the lease check (R6). A
\* failing job that staged nothing logs its first event as stored and fails.
\* That row holds no COMM, so no hold refuses it. A refusal "all" leaves no
\* user fire: the job logs its anchor as stored, and it fails when its last
\* staging failed (R7). Otherwise the job commits the operations that it
\* staged (step 7), and a failing job then fails.
PlayJob(j, ps, pk, rf, L) ==
    IF ps.oop THEN ps
    ELSE LET p1 == Charge(ps, IssueCost, L) IN
    IF p1.oop THEN p1
    ELSE LET pl == Plan(j, p1.sigma)
             failing == pl.err \/ LeaseErr(j, PlayStage(j, pl.ops, 1, p1.sigma, NoFire, pk, rf))
             \* The job raises its error after a commit that did not run out
             \* of phlo.
             Raise(ps2) == [ps2 EXCEPT !.err = @ \/ (failing /\ ~ps2.oop)]
         IN IF failing /\ ~FailTrace THEN Raise(p1)
            ELSE IF failing /\ pl.ops = <<>> THEN Raise(PlayStored(j, FirstRow(j), p1, L))
            ELSE IF rf[j] = "all"
            THEN Raise(IF RefusalTrace THEN PlayStored(j, AnchorOp(j), p1, L) ELSE p1)
            ELSE Raise(PlayOps(j, pl.ops, 1, p1, NoFire, pk, rf, L))

RECURSIVE PlayAll(_, _, _, _, _, _)
PlayAll(ord, i, ps, pk, rf, L) ==
    IF i > Len(ord) THEN ps ELSE PlayAll(ord, i + 1, PlayJob(ord[i], ps, pk, rf, L), pk, rf, L)

PlayFrom(ord, pk, rf, L) ==
    PlayAll(ord, 1, [sigma |-> Sigma0, log |-> <<>>, cost |-> 0, oop |-> FALSE, err |-> FALSE],
            pk, rf, L)

\* The log lg without the events of the job jd.
RECURSIVE Without(_, _)
Without(lg, jd) ==
    IF lg = <<>> THEN <<>>
    ELSE (IF Head(lg).j = jd THEN <<>> ELSE <<Head(lg)>>) \o Without(Tail(lg), jd)

\* The log of a proposer that dropped the record of jd. The trigger of a
\* COMM belongs to the same job, so it keeps its new position.
Dropped(lg, jd) ==
    LET kept == Without(lg, jd)
        At(p) == CHOOSE i \in 1..Len(kept) : kept[i].pos = p
    IN [i \in 1..Len(kept) |->
            IF kept[i].k = "comm" THEN [kept[i] EXCEPT !.trig = At(kept[i].trig)] ELSE kept[i]]

Init ==
    \E ord \in Orders, pk \in Picks, rf \in Refusals, L \in PhloLimits :
        LET p == PlayFrom(ord, pk, rf, L)
            failed == p.oop \/ p.err
            recorded == {j \in Jobs : \E q \in 1..Len(p.log) : p.log[q].j = j}
        IN \E jd \in {"none"} \cup (IF DropRecord THEN recorded ELSE {}) :
            /\ honest = (jd = "none")
            /\ log = IF jd = "none" THEN p.log ELSE Dropped(p.log, jd)
            /\ limit = L
            /\ play = [final |-> p.sigma, failed |-> failed, cost |-> IF failed THEN L ELSE p.cost]
            /\ rsigma = Sigma0
            /\ used = {}
            /\ by = [q \in 1..Len(log) |-> "none"]
            /\ rst = [j \in Jobs |-> "new"]
            /\ keys = [j \in Jobs |-> KeysA(j)]
            /\ ent = [j \in Jobs |-> {}]
            /\ miss = [j \in Jobs |-> 0]
            /\ growths = [j \in Jobs |-> 0]
            /\ stagings = [j \in Jobs |-> 0]
            /\ wakes = [j \in Jobs |-> 0]
            /\ rcost = 0
            /\ roop = FALSE
            /\ rerr = FALSE
            /\ priced = FALSE
            /\ covered = TRUE

\* ---------------------------------------------------------------------
\* Replay
\* ---------------------------------------------------------------------

Positions == 1..Len(log)

\* An IF, because TLC explores each disjunct of an action as a branch.
Spawned(j) == IF Parent(j) = "none" THEN TRUE ELSE rst[Parent(j)] = "done"

\* R1: the earliest unused position whose IO event has a hash in hs, or 0.
Locate(hs) ==
    LET qs == {q \in Positions : log[q].k = "io" /\ log[q].h \in hs /\ q \notin used}
    IN IF qs = {} THEN 0 ELSE Min(qs)

\* The candidates of a job: A(J), and O(J) when its plan declares it.
Cands(j) == {AnchorId(j)} \cup (IF Kind(j) \in DeclaredKinds THEN {OwnId(j)} ELSE {})

\* The controls NoDeclareUnsafe and CounterOwnFirstUnsafe: the job stages to
\* find its first event.
StagesToLocate(j) ==
    \/ Kind(j) \in DeclaredKinds /\ ~Declare
    \/ Kind(j) = "counter" /\ ~CounterAnchor

\* R2: the channels of ks on which a position below p is not used.
Missing(ks, p) == {c \in ks : \E q \in Positions : q < p /\ c \in log[q].ch /\ q \notin used}
Need(c, p) == Cardinality({q \in Positions : q < p /\ c \in log[q].ch})
Prefix(c, u) == Cardinality({q \in u : c \in log[q].ch})

\* The wait entries of a ticket that misses the channels ms below p.
Entries(ms, p) ==
    LET all == {[c |-> c, need |-> IF ExactNeed THEN Need(c, p) ELSE Prefix(c, used) + 1] : c \in ms}
    IN IF EveryKey THEN all ELSE {CHOOSE e \in all : TRUE}

\* The next position after `after` whose event names a channel of ks, or 0.
NextProj(after, ks) ==
    LET qs == {q \in Positions : q > after /\ log[q].ch \cap ks /= {}} IN IF qs = {} THEN 0 ELSE Min(qs)

RecFire(q) == [cons |-> log[q].h[2], prods |-> log[q].h[3], cch |-> log[q].ch]

\* The row of the operation op at the position q: the IO position, and the
\* COMM position (0 for a Stored row). An IO position 0 ends the record.
Row(op, q, ks) ==
    IF q = 0 \/ log[q].k /= "io" \/ log[q].h /= op.id \/ q \in used THEN [q |-> 0, comm |-> 0]
    ELSE LET q2 == NextProj(q, ks) IN
         IF q2 /= 0 /\ log[q2].k = "comm" /\ log[q2].trig = q /\ q2 \notin used
         THEN [q |-> q, comm |-> q2] ELSE [q |-> q, comm |-> 0]

\* Stages ops[i..] of j from the state s after the row position `after`
\* (R3, R5). The first staged operation takes the located position p. The
\* result holds the staged operations with their rows, and the index of the
\* operation at which the record ended (0 when it did not end). The record
\* also ends at the COMM row of an operation whose IO event is in the log.
\* There the staging disagrees with the row: a fire-only operation has a
\* Stored row, or the state cannot make the recorded fire. Then io is that
\* IO row (`ended_io` in `rspace++/src/rspace/space_store_handle.rs`).
\* Otherwise io is 0. The error flag is FALSE here, and Commit decides the
\* error of the staging (R6).
RECURSIVE RSteps(_, _, _, _, _, _, _, _, _)
RSteps(j, ops, i, s, after, p, ks, acc, prev) ==
    IF i > Len(ops) THEN [st |-> acc, ended |-> 0, io |-> 0, err |-> FALSE]
    ELSE LET op == Resolve(ops[i], prev) IN
    IF op.sort = "skip" THEN RSteps(j, ops, i + 1, s, after, p, ks, acc, prev)
    ELSE LET row == Row(op, IF acc = <<>> THEN p ELSE NextProj(after, ks), ks)
             f == IF row.comm = 0 THEN NoFire ELSE RecFire(row.comm)
         IN IF \/ row.q = 0
               \/ f /= NoFire /\ f \notin Fires(op, s)
               \/ f = NoFire /\ op.sort \in FireOnly
            THEN [st |-> acc, ended |-> Len(acc) + 1, io |-> row.q, err |-> FALSE]
            ELSE RSteps(j, ops, i + 1, Apply(op, f, s), IF row.comm = 0 THEN row.q ELSE row.comm,
                        p, ks, Append(acc, [op |-> op, q |-> row.q, comm |-> row.comm, fire |-> f]),
                        f)

\* R6 in replay for a staging that raised its error with nothing staged: the
\* job stages its first row op as stored (`stage_first_stored` in
\* `rholang/src/rust/interpreter/spaces/generic.rs`). Its row must be Stored.
\* Otherwise the record ends at that operation, and io is its IO row when
\* the log holds its event there. The control FailFirstRowOnlyUnsafe stages
\* each failing job this way, as R6 did before decision 158.
FailStaging(op, p, ks) ==
    LET row == Row(op, p, ks) IN
    IF row.q /= 0 /\ row.comm = 0
    THEN [st |-> <<[op |-> op, q |-> row.q, comm |-> 0, fire |-> NoFire]>>, ended |-> 0, io |-> 0,
          err |-> TRUE]
    ELSE [st |-> <<>>, ended |-> 1, io |-> row.q, err |-> TRUE]

\* The control NoRowCheckUnsafe: the staging fires the first candidate and
\* reads no row.
CanonFire(op, s, fs) ==
    IF op.sort \in {"cons", "peek"} /\ op.ch = {"x"}
    THEN LET first == Min({n \in 1..Len(s.d["x"]) : Matches(op.pat, s.d["x"][n].v)})
         IN [cons |-> op.id, prods |-> {s.d["x"][first].id}, cch |-> {"x"}]
    ELSE CHOOSE f \in fs : TRUE

RECURSIVE FreeSteps(_, _, _, _, _)
FreeSteps(ops, i, s, acc, prev) ==
    IF i > Len(ops) THEN acc
    ELSE LET op == Resolve(ops[i], prev) IN
    IF op.sort = "skip" THEN FreeSteps(ops, i + 1, s, acc, prev)
    ELSE LET fs == Fires(op, s)
             f == IF fs = {} THEN NoFire ELSE CanonFire(op, s, fs)
         IN FreeSteps(ops, i + 1, Apply(op, f, s),
                      Append(acc, [op |-> op, q |-> 0, comm |-> 0, fire |-> f]), f)

\* A charge of replay: past the limit it fails, and replay is out of phlo.
RCharge(c, a) == IF c.cost + a > limit THEN [c EXCEPT !.oop = TRUE] ELSE [c EXCEPT !.cost = @ + a]

\* Commits the staged operations st[i..] of j in the order of step 7 of
\* R.4. An operation charges its issue (the first one charged at step 1),
\* uses its rows (COMMIT-ROW), applies its store or its COMM and charges its
\* result.
RECURSIVE RCommit(_, _, _, _)
RCommit(j, st, i, c) ==
    IF i > Len(st) \/ c.oop THEN c
    ELSE LET s == st[i]
             c1 == IF i > 1 \/ ~FirstCharge THEN RCharge(c, IssueCost) ELSE c
             rows == (IF s.q = 0 THEN {} ELSE {s.q}) \cup (IF s.comm = 0 THEN {} ELSE {s.comm})
             c2 == [c1 EXCEPT !.used = @ \cup rows,
                              !.by = [q \in DOMAIN @ |-> IF q \in rows THEN j ELSE @[q]],
                              !.sigma = Apply(s.op, s.fire, @)]
         IN IF c1.oop THEN c1 ELSE RCommit(j, st, i + 1, RCharge(c2, ResultCost))

\* Step 1 of R.4: the job charges the issue of its first operation.
Start(j) ==
    /\ ~roop
    /\ rst[j] = "new"
    /\ Spawned(j)
    /\ IF FirstCharge
       THEN IF rcost + IssueCost > limit
            THEN roop' = TRUE /\ UNCHANGED rcost
            ELSE rcost' = rcost + IssueCost /\ UNCHANGED roop
       ELSE UNCHANGED <<rcost, roop>>
    /\ rst' = [rst EXCEPT ![j] = "run"]
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, keys, ent, miss, growths, stagings,
                   wakes, rerr, priced, covered>>

\* The control NoCoverageUnsafe: an anchor-only staging commits nothing and
\* needs no order.
EndEmpty(j) ==
    /\ rst' = [rst EXCEPT ![j] = "done"]
    /\ stagings' = [stagings EXCEPT ![j] = @ + 1]
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, keys, ent, miss, growths, wakes,
                   rcost, roop, rerr, priced, covered>>

\* R1: the log has no candidate event of the job.
GoDormant(j) ==
    /\ rst' = [rst EXCEPT ![j] = "dormant"]
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, keys, ent, miss, growths, stagings,
                   wakes, rcost, roop, rerr, priced, covered>>

\* The controls NoDeclareUnsafe and CounterOwnFirstUnsafe: the staged first
\* event is not in the log, so the job waits for any commit.
ParkAny(j) ==
    /\ rst' = [rst EXCEPT ![j] = "parking"]
    /\ ent' = [ent EXCEPT ![j] = {[c |-> "any", need |-> 0]}]
    /\ miss' = [miss EXCEPT ![j] = 1]
    /\ stagings' = [stagings EXCEPT ![j] = @ + 1]
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, keys, growths, wakes, rcost, roop,
                   rerr, priced, covered>>

\* CHECK-READY of R.4 found the channels ms missing below p.
Parking(j, ms, p, ks, grew, staged) ==
    /\ rst' = [rst EXCEPT ![j] = "parking"]
    /\ ent' = [ent EXCEPT ![j] = Entries(ms, p)]
    /\ miss' = [miss EXCEPT ![j] = Cardinality(ms)]
    /\ keys' = [keys EXCEPT ![j] = ks]
    /\ growths' = [growths EXCEPT ![j] = @ + (IF grew THEN 1 ELSE 0)]
    /\ stagings' = [stagings EXCEPT ![j] = @ + (IF staged THEN 1 ELSE 0)]
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, wakes, rcost, roop, rerr, priced,
                   covered>>

\* Steps 5 to 7 of R.4: the job stages from the located position p with the
\* lock keys ks, and it commits. A record that ends early ends normally (R7)
\* or cuts the job (R3). A staging that raises its error before the record
\* ends commits its staged operations, and the job then fails (R6). Each
\* commit wakes the parked jobs whose entries it meets (COMMIT-ROW and
\* AFTER-COMMIT of R.4).
Commit(j, p, ks, grew) ==
    LET pl == Plan(j, rsigma)
        \* The error of a staging is the error of its plan or of the lease
        \* check (R6). The lease check reads the fires that replay staged.
        rs == IF ~RowCheck
              THEN LET st == IF pl.err /\ pl.ops = <<>>
                             THEN <<[op |-> FirstRow(j), q |-> 0, comm |-> 0, fire |-> NoFire]>>
                             ELSE FreeSteps(pl.ops, 1, rsigma, <<>>, NoFire)
                   IN [st |-> st, ended |-> 0, io |-> 0, err |-> pl.err \/ LeaseErr(j, st)]
              ELSE IF pl.err /\ pl.ops = <<>> THEN FailStaging(FirstRow(j), p, ks)
              ELSE LET r == RSteps(j, pl.ops, 1, rsigma, p, p, ks, <<>>, NoFire)
                       failing == r.ended = 0 /\ (pl.err \/ LeaseErr(j, r.st))
                   IN IF failing /\ ~FailPrefix THEN FailStaging(pl.ops[1], p, ks)
                      ELSE [r EXCEPT !.err = failing]
        c0 == [sigma |-> rsigma, used |-> used, by |-> by, cost |-> rcost, oop |-> FALSE]
        c1 == RCommit(j, rs.st, 1, c0)
        ghost == {q \in Positions : log[q].j = j}
        cg == IF RowCheck THEN c1
              ELSE [c1 EXCEPT !.used = @ \cup ghost,
                              !.by = [q \in DOMAIN @ |-> IF q \in ghost THEN j ELSE @[q]]]
        normal == /\ rs.ended = 2
                  /\ Len(rs.st) = 1
                  /\ rs.st[1].fire = NoFire
                  /\ AnchorEnd => rs.st[1].op.sort = "anchor"
        cutCharge == CutIssue /\ ~normal /\ (rs.ended > 1 \/ (rs.ended = 1 /\ ~FirstCharge))
        c2 == IF rs.ended /= 0 /\ cutCharge /\ ~cg.oop THEN RCharge(cg, IssueCost) ELSE cg
        \* After that issue charge, the cut uses the IO row of the operation at
        \* which the record ended (`commit_io_row`). The row applies no store
        \* and no fire, and it charges no result.
        cutRows == IF CutIo /\ rs.ended /= 0 /\ ~normal /\ ~c2.oop /\ rs.io /= 0 THEN {rs.io} ELSE {}
        c3 == [c2 EXCEPT !.used = @ \cup cutRows,
                         !.by = [q \in DOMAIN @ |-> IF q \in cutRows THEN j ELSE @[q]]]
        status == CASE c3.oop -> "stopped"
                    [] rs.ended = 0 -> IF rs.err THEN "failed" ELSE "done"
                    [] normal -> "done"
                    [] OTHER -> "cut"
        fresh == c3.used \ used
        Fired(n) == {e \in ent[n] :
                        \/ e.c = "any" /\ fresh /= {}
                        \/ /\ e.c /= "any"
                           /\ \E q \in fresh : e.c \in log[q].ch
                           /\ Prefix(e.c, c3.used) >= e.need}
        Woken(n) == n /= j /\ rst[n] = "parked"
    IN /\ rsigma' = c3.sigma
       /\ used' = c3.used
       /\ by' = c3.by
       /\ rcost' = c3.cost
       /\ roop' = c3.oop
       /\ rerr' = (rerr \/ status = "failed")
       /\ rst' = [n \in Jobs |->
                     IF n = j THEN status
                     ELSE IF Woken(n) /\ miss[n] = Cardinality(Fired(n)) THEN "run"
                     ELSE rst[n]]
       /\ ent' = [n \in Jobs |-> IF n = j THEN {} ELSE IF Woken(n) THEN ent[n] \ Fired(n) ELSE ent[n]]
       /\ miss' = [n \in Jobs |->
                     IF n = j THEN 0 ELSE IF Woken(n) THEN miss[n] - Cardinality(Fired(n)) ELSE miss[n]]
       /\ wakes' = [n \in Jobs |-> IF Woken(n) THEN wakes[n] + Cardinality(Fired(n)) ELSE wakes[n]]
       /\ keys' = [keys EXCEPT ![j] = ks]
       /\ growths' = [growths EXCEPT ![j] = @ + (IF grew THEN 1 ELSE 0)]
       /\ stagings' = [stagings EXCEPT ![j] = @ + 1]
       /\ covered' = (covered /\ \A q \in Positions :
                         (q < p /\ log[q].ch \cap ReadSet(j, rsigma) /= {}) => q \in used)
       /\ UNCHANGED <<log, honest, limit, play, priced>>

\* Steps 3 to 7 of R.4 for the job j: locate (R1), CHECK-READY (R2) on the
\* lock keys, the staging with its phase B growth, CHECK-READY again on the
\* grown keys, and the commit.
Try(j) ==
    /\ ~roop
    /\ rst[j] \in {"run", "retry"}
    /\ LET pl0 == Plan(j, rsigma)
           byStaging == StagesToLocate(j)
           \* A job that stages to locate finds its first staged event, or
           \* its first row of R6 when its staging fails with nothing staged.
           p == IF byStaging
                THEN (IF pl0.ops /= <<>> THEN Locate({pl0.ops[1].id})
                      ELSE IF pl0.err THEN Locate({FirstRow(j).id})
                      ELSE 0)
                ELSE Locate(Cands(j))
       IN IF ~AnchorOnly /\ pl0.ops = <<>> /\ ~pl0.err
          THEN EndEmpty(j)
          ELSE IF p = 0
          THEN (IF byStaging THEN ParkAny(j) ELSE GoDormant(j))
          ELSE LET ms == IF Predecessors THEN Missing(keys[j], p) ELSE {} IN
               IF ms /= {}
               THEN Parking(j, ms, p, keys[j], FALSE, byStaging)
               ELSE LET ks == keys[j] \cup ReadSet(j, rsigma)
                        grew == ks /= keys[j]
                        ms2 == IF Predecessors THEN Missing(ks, p) ELSE {}
                    IN IF ms2 /= {}
                       THEN Parking(j, ms2, p, ks, grew, TRUE)
                       ELSE Commit(j, p, ks, grew)

\* PARK of R.4. Under the order state lock, the park drops the entries that
\* the prefix already meets. With no entry left, the job tries again (Retry).
\* The state "retry" behaves as "run". Its own name gives Variant its rank.
Park(j) ==
    /\ ~roop
    /\ rst[j] = "parking"
    /\ IF AtomicPark
       THEN LET met == {e \in ent[j] : e.c /= "any" /\ Prefix(e.c, used) >= e.need}
                m == miss[j] - Cardinality(met)
            IN /\ rst' = [rst EXCEPT ![j] = IF m = 0 THEN "retry" ELSE "parked"]
               /\ ent' = [ent EXCEPT ![j] = @ \ met]
               /\ miss' = [miss EXCEPT ![j] = m]
       ELSE /\ rst' = [rst EXCEPT ![j] = "parked"]
            /\ UNCHANGED <<ent, miss>>
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, keys, growths, stagings, wakes,
                   rcost, roop, rerr, priced, covered>>

Settled(j) ==
    \/ rst[j] \in {"parked", "dormant", "done", "failed", "cut", "stopped"}
    \/ rst[j] = "new" /\ ~Spawned(j)

\* No job can move: the drain of `inj` finds no handle.
Quiet == roop \/ \A j \in Jobs : Settled(j)
Final == Quiet /\ priced

IOCount == Cardinality({q \in Positions : log[q].k = "io"})

\* An IO event of the log has no notes, because replay did not use its IO
\* row.
Unnoted == \E q \in Positions : log[q].k = "io" /\ q \notin used

\* Legacy replay walks the log after the evaluation, when the evaluation has
\* no error (`pays_for_search`). A walk that meets an event without notes
\* fails with SearchMismatch, and replay prices nothing. Otherwise replay
\* prices the search work of the log.
PriceLog ==
    /\ Quiet
    /\ ~priced
    /\ priced' = TRUE
    /\ IF Metering = "legacy" /\ ~roop /\ ~rerr /\ ~Unnoted
       THEN IF rcost + SearchCost * IOCount > limit
            THEN roop' = TRUE /\ UNCHANGED rcost
            ELSE rcost' = rcost + SearchCost * IOCount /\ UNCHANGED roop
       ELSE UNCHANGED <<rcost, roop>>
    /\ UNCHANGED <<log, honest, limit, play, rsigma, used, by, rst, keys, ent, miss, growths,
                   stagings, wakes, rerr, covered>>

\* The stutter step of fact 1 of Termination: a Final state is no deadlock.
Terminated == Final /\ UNCHANGED vars

Next ==
    \/ \E j \in Jobs : Start(j) \/ Try(j) \/ Park(j)
    \/ PriceLog
    \/ Terminated

Spec ==
    /\ Init
    /\ [][Next]_vars
    /\ \A j \in Jobs : WF_vars(Start(j)) /\ WF_vars(Try(j)) /\ WF_vars(Park(j))
    /\ WF_vars(PriceLog)

\* ---------------------------------------------------------------------
\* Properties
\* ---------------------------------------------------------------------

RFailed == roop \/ rerr
RCost == IF RFailed THEN limit ELSE rcost
PlayOk == ~play.failed

\* check_replay_data reports a recorded COMM that replay did not use, and,
\* with E4, every ticket.
Reported ==
    \/ \E q \in Positions : log[q].k = "comm" /\ q \notin used
    \/ TicketReport /\ \E j \in Jobs : rst[j] \in {"parked", "dormant", "cut"}

\* Replay accepts a successful deploy. The proposer claims the verdict and
\* the cost that replay computes.
Accepted == ~RFailed /\ ~Reported

TypeOK ==
    /\ honest \in BOOLEAN
    /\ limit \in PhloLimits
    /\ used \subseteq Positions
    /\ rst \in [Jobs -> {"new", "run", "retry", "parking", "parked", "dormant", "done", "failed", "cut",
                         "stopped"}]
    /\ keys \in [Jobs -> SUBSET Chans]
    /\ miss \in [Jobs -> Nat]
    /\ growths \in [Jobs -> Nat]
    /\ stagings \in [Jobs -> Nat]
    /\ wakes \in [Jobs -> Nat]
    /\ rcost \in Nat
    /\ roop \in BOOLEAN
    /\ rerr \in BOOLEAN
    /\ priced \in BOOLEAN
    /\ covered \in BOOLEAN

NoStall == (honest /\ Final /\ PlayOk) => \A j \in Jobs : rst[j] /= "parked"

NoFailClosed == (honest /\ PlayOk) => \A j \in Jobs : rst[j] /= "cut"

Agreement ==
    honest => /\ \A q \in used : by[q] = log[q].j
              /\ (Final /\ PlayOk) => rsigma = play.final

ExactRows == (honest /\ Final /\ PlayOk) => used = Positions

CoverageHolds == honest => covered

InOrderUse ==
    honest => \A q1, q2 \in Positions :
                 (q1 < q2 /\ q2 \in used /\ log[q1].ch \cap log[q2].ch /= {}) => q1 \in used

LinearWakes ==
    \A j \in Jobs :
        /\ stagings[j] <= 2 + growths[j]
        /\ wakes[j] <= Cardinality(KeysA(j)) + growths[j] * Cardinality(keys[j])

\* The walk of legacy replay failed with SearchMismatch. Casper then rejects
\* the block (`ReplayFailure::search_mismatch` in
\* `casper/src/rust/rholang/replay_runtime.rs`).
Rejected == priced /\ Metering = "legacy" /\ ~roop /\ ~rerr /\ Unnoted

\* Play never rejects its own block, so replay must not reject an honest log.
VerdictAgreement == (honest /\ Final) => (~Rejected /\ RFailed = play.failed /\ RCost = play.cost)

RecordComplete ==
    Final => /\ (honest /\ PlayOk) => \A j \in Jobs : rst[j] /= "dormant"
             /\ Accepted => \A j \in Jobs : rst[j] = "done"

Termination == <>Final

\* Fact 2 of Termination. The components of Variant, in order: the jobs that
\* can still move, the lock keys that the jobs can still add, the ranks of the
\* job states, and the price step that remains.
\*   - A commit, a dormant ticket or an empty end puts one job in Terminal.
\*   - A growth adds a lock key and changes no job count.
\*   - Start, a park without growth and Park lower a rank. A wake raises a
\*     rank, but only in the commit that puts its committer in Terminal.
\*   - PriceLog clears the last component.
\* A Try in the state "retry" that parks with no growth raises a rank and
\* violates Progress. Under the design, a retry finds every entry met, so
\* the next CHECK-READY grows the lock keys or commits.
Terminal == {"dormant", "done", "failed", "cut", "stopped"}

Rank(st) ==
    CASE st = "new" -> 5
      [] st = "run" -> 4
      [] st = "parking" -> 3
      [] st = "retry" -> 2
      [] st = "parked" -> 1
      [] OTHER -> 0

RECURSIVE SumOf(_, _)
SumOf(S, f) == IF S = {} THEN 0 ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumOf(S \ {x}, f)

Variant ==
    <<Cardinality({j \in Jobs : rst[j] \notin Terminal}),
      SumOf(Jobs, [j \in Jobs |-> Cardinality(Chans) - Cardinality(keys[j])]),
      SumOf(Jobs, [j \in Jobs |-> Rank(rst[j])]),
      IF priced THEN 0 ELSE 1>>

LexLess(a, b) == \E i \in 1..4 : a[i] < b[i] /\ \A n \in 1..(i - 1) : a[n] = b[n]

Progress == [][LexLess(Variant', Variant)]_vars
================================================================================
