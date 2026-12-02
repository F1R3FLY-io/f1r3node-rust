------------------------- MODULE NativeCellStorage --------------------------
(***************************************************************************)
(* The stored bytes of the native REV cells. This is the model-first check *)
(* of rule S1a of step 5 of the ca-canary merge of 2026-11-25 (DR-139;     *)
(* lane I, step5-design.md, "S1a. Native wallet bytes", N1-N6, risk K14).  *)
(*                                                                         *)
(* Note of the ca-canary merge of 2026-11-30 (DR-139; ruling 6 of the      *)
(* coordinator's rulings of 2026-11-30): the code has had no close draws   *)
(* since DR-139 item 20. The close checks each owner charge alone against  *)
(* the close hold of its owner and draws nothing ("The close is recorded,  *)
(* not charged": F:448, decision 119). No apply_close_draws remains in     *)
(* casper or rholang (test                                                 *)
(* a_continuation_fired_in_the_close_charges_its_installer,                *)
(* casper/tests/v6/close_charge_spec.rs). This model keeps its claims as   *)
(* an over-approximation of the code. Its close draws write no cell: they  *)
(* are the per-owner sums of the paid bytes of the charges of the close,   *)
(* which ReplayMatchesPlay compares. So the claims about the stored cells  *)
(* do not depend on them. The close draws, the close_draws rows of         *)
(* OwnerDrawProto and settle.rs apply_close_draws below describe the model *)
(* only.                                                                   *)
(*                                                                         *)
(* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3   *)
(* arbitration, F9; lanes/coordinator/round3-arbitration-report.md). The   *)
(* journal is open only around user runs (casper v6/executor.rs:297-305    *)
(* and :377-384). Thus the only metered context with the journal closed    *)
(* is the owner-only mode of the close (S1a N5, S7b). Context r0 is now    *)
(* that mode. It runs after settlement. Each of its calls is a fired body  *)
(* that charges its owner (o or o2). Its moves write the cells at the      *)
(* call (rev_stack ops.rs:149-219). The per-wallet lock (ops.rs:40-43)     *)
(* serializes the moves of one wallet, but it does not order them. Thus    *)
(* replay can apply the moves of the close in an order that is not the     *)
(* order of play (inference: the natives that the close fires run at the   *)
(* same time). Under the rule before F9, the charge of such a move         *)
(* depends on that order (failing configuration ReadStateOverlay). Under   *)
(* the rule of F9, written(move) is computed on the pre-state of the       *)
(* close plus this move alone. Before this change, r0 ran with the user    *)
(* runs, with the seals signed and residue, and part 1 of StoredBytesPaid  *)
(* held for each datum of each move of r0.                                 *)
(*                                                                         *)
(* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording *)
(* format V4, F6; lanes/I/recfmt-design.md, F6 and section 6). The user    *)
(* runs r1 and r2 each have the rows of their native operation journal and *)
(* a user log: the prefix of the deploy log that replay binds to the rows  *)
(* (casper costacc/direct_wallet_funding/execution/replay.rs:1847-1853). A *)
(* call of a user run adds its own row. The model takes a Matched row,     *)
(* which logs a Produce event and a COMM event (inference: the send to the *)
(* native matches the receive that the runtime installs). Each datum of    *)
(* the charge of an accepted call adds its own row, which completes with   *)
(* NativeStored and logs no event (ISpace::observe_native_store). A charge *)
(* that the bound refuses adds one Rejected row. The width of a row is the *)
(* number of user events that bind_trace gives to the row                  *)
(* (accounting/native_runtime/checked_operations/trace.rs:94-100,          *)
(* :283-423) and that native_user_event_count counts (casper               *)
(* costacc/offered_evidence.rs:125-140): Stored 1, Matched 2, Rejected 0   *)
(* and NativeStored 0. Before this change, the rows and the user log were  *)
(* outside the model.                                                      *)
(*                                                                         *)
(* The natives keep REV in cells. A cell is one datum on the wallet        *)
(* channel of its owner. The process wallet p also has a funder ledger:    *)
(* one record for each funder with a nonzero share. A move spends from     *)
(* its payer and deposits one cell on its receiver. When the receiver is   *)
(* p, the move credits the share of the payer. When the payer is p, the    *)
(* move draws the shares pro rata. The model runs the write functions of   *)
(* the code: spend_keeping, deposit, funders::write, credit, draw and      *)
(* pro_rata.                                                               *)
(*                                                                         *)
(* Contexts. sys is unmetered (genesis or a system deploy). r1 and r2 are  *)
(* user runs with the journal open. Their moves record journal entries,    *)
(* and settlement writes the cells of the kept runs. Settlement is         *)
(* unmetered. r0 is the owner-only mode of the close. It runs after        *)
(* settlement with the journal closed, so its moves write the cells at     *)
(* the call.                                                               *)
(*                                                                         *)
(* The rules of the design (S1a):                                          *)
(* - N1. A move charges one ProduceIntroduction for each datum in          *)
(*   written(move). written(move) is the puts of the journal-closed effect *)
(*   of the move on an overlay of the state that the call reads, less each *)
(*   put that is byte-identical to a datum that the same effect removed.   *)
(*   With the journal closed (the close), the overlay is the pre-state of  *)
(*   the close, and the effect is the effect of this move alone (F9).      *)
(*   The measure of a datum is |channel| + |datum| + 2 * 32 bytes.         *)
(* - N2. The payer is the resolved region of the call. A residue seal      *)
(*   resolves to the firing deployment, an owner seal to the owner, and a  *)
(*   signed call to its own region.                                        *)
(* - N3. The charge comes at the call, before any write, in play and in    *)
(*   replay. A refused move pays nothing. A charge that the bound refuses  *)
(*   fails the run before any write. A run that is not kept keeps its      *)
(*   charge.                                                               *)
(* - N5. Unmetered contexts and settlement pay nothing.                    *)
(* - Removals, rewrites and combines credit nothing.                       *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   StoredBytesPaid          After the close, the bytes on each channel   *)
(*                            grow by at most the bytes that the moves of  *)
(*                            the close paid for datums on that channel.   *)
(*                            After settlement, the bytes on each channel  *)
(*                            grow by at most the bytes that the kept runs *)
(*                            paid for datums on that channel.             *)
(*   NotKeptStillCharged      A run that is not kept still pays the bytes  *)
(*                            of written(move) for each of its moves.      *)
(*   NoRemovalCredit          No removal, rewrite or combine credits       *)
(*                            bytes.                                       *)
(*   ReplayMatchesPlay        Replay computes the charges of play: the     *)
(*                            charge of each call of a run, and the close  *)
(*                            draws of each owner, for each order of the   *)
(*                            moves of the close.                          *)
(*   ChargedToResolvedRegion  Each charge goes to the resolved region of   *)
(*                            its call.                                    *)
(*   UnitContextsFree         The sys context and settlement charge        *)
(*                            nothing.                                     *)
(*   ChargeIsWrittenContent   The charge of a move is written(move), so    *)
(*                            an unchanged re-put adds nothing. A refused  *)
(*                            move and a move whose charge the bound       *)
(*                            refuses charge nothing.                      *)
(*   NativeStoreRowsLogNoEvent                                             *)
(*                            No event of the user log of a run belongs to *)
(*                            a native-store row of the run (F6).          *)
(*   TraceCoverage            For each user run, the sum of the widths of  *)
(*                            its rows equals the length of its user log,  *)
(*                            so replay slices the user log exactly and    *)
(*                            bind_trace finds no Coverage error (F6).     *)
(*                                                                         *)
(* Failing configurations (constant Defect), each with its target:         *)
(*   Unmetered           Moves charge nothing. It refutes StoredBytesPaid. *)
(*   UnitPayer           A residue call charges Unit, which is valued at   *)
(*                       0 units (the round-1 premise). It refutes         *)
(*                       ChargedToResolvedRegion.                          *)
(*   CombineCredit       Settlement credits the bytes that a combine       *)
(*                       removes. It refutes NoRemovalCredit.              *)
(*   ReplayDrops         Replay omits the native stores. It refutes        *)
(*                       ReplayMatchesPlay.                                *)
(*   ChargeAtSettlement  Settlement charges the moves of the kept runs     *)
(*                       only. It refutes NotKeptStillCharged.             *)
(*   RePutCharged        A move charges every put, unchanged re-puts       *)
(*                       included. It refutes ChargeIsWrittenContent.      *)
(*   DepositOnly         A move charges only its deposit cell, so the      *)
(*                       remainder of the payer and a changed share go     *)
(*                       unpaid. It refutes StoredBytesPaid.               *)
(*   ReadStateOverlay    A move of the close charges written(move) on the  *)
(*                       state that it reads (the rule before F9). It      *)
(*                       refutes ReplayMatchesPlay.                        *)
(*   NativeStoredWidthOne                                                  *)
(*                       A native-store row has width 1 and logs no event, *)
(*                       as a Stored row with no event (a rejected         *)
(*                       alternative of F6). It refutes TraceCoverage.     *)
(*   NativeStoreLogsEvent                                                  *)
(*                       A native-store row is a Stored row that logs a    *)
(*                       Produce event (the rejected alternative "log a    *)
(*                       Produce event per datum"). It refutes             *)
(*                       NativeStoreRowsLogNoEvent.                        *)
(*                                                                         *)
(* Abstractions:                                                           *)
(* - A datum is its channel, its funder (for a ledger record) and its      *)
(*   amount. The byte length of an amount is its number of binary digits.  *)
(*   This length does not decrease as the amount grows, and the length of  *)
(*   a sum is at most the sum of the lengths, as for the GBigInt encoding  *)
(*   (inference).                                                          *)
(* - The overlay of a journaled call is the stored state, because the      *)
(*   journal writes no cells. Settlement keeps the runs in order while     *)
(*   their debits fit the balances. Then it writes, in order: the combines *)
(*   of the debited wallets, the deposits, the spends, the credits and the *)
(*   draws (settle.rs, apply and settle_funders).                          *)
(* - The close starts from the settled state, in play and in replay        *)
(*   (settlement is deterministic). It fires at most CloseMoves moves, all *)
(*   out of one wallet. Play applies them in the order of its calls.       *)
(*   Replay applies them in each order. The close draws of an owner are    *)
(*   the bytes that the owner paid in the close (one OwnerDrawProto row of *)
(*   close_draws for each owner).                                          *)
(* - A move of the close that does not fit the pre-state of the close is   *)
(*   refused in each order. The close fires no move that fits the          *)
(*   pre-state but not the state that it reads, and no budget refuses a    *)
(*   charge of the close. In these cases the order decides the outcome of  *)
(*   a move, and thus the stored state, not only its charge (outside F9).  *)
(*                                                                         *)
(* Outside the model: the moves fundGrant, drawGrant, returnGrant, refuse, *)
(* spendCompute, bond and journaled_transfers (each is a transfer with     *)
(* another authority, and refuse also sets one share to 0; fund is the     *)
(* transfer to p of the model); holds and reservations (keep = 0); the     *)
(* transient journal entries, journal marker and reservations (N6); the    *)
(* phlo charges, the surface draws and the proposer and compute credits of *)
(* settlement (block-level writes, unpaid by design); the identity of each *)
(* native store (N4: its Produce source) and the other fields of the rows  *)
(* (introduction, COMM record, digests); the order of the slots of         *)
(* bind_trace (the invariants of F6 do not depend on it); the reply of a   *)
(* native; rows for sys and for the close (only the user runs have a user  *)
(* log here); the unmetered work of the close itself.                      *)
(*                                                                         *)
(* Bound to: rholang/src/rust/interpreter/accounting/rev_stack/ops.rs      *)
(* (spend_keeping, deposit, combine), funders.rs (write, credit, draw,     *)
(* pro_rata) and native.rs (move_rev); casper/src/rust/v6/settle.rs        *)
(* (apply, settle_funders, apply_close_draws) and v6/executor.rs (the      *)
(* journal of the user runs, the close); the step-5 design, S1a N1-N6 (N1  *)
(* with the journal closed: round 3 arbitration, F9), S7b and the          *)
(* section-6 rows "NativeCellStorage"; for F6,                             *)
(* accounting/native_runtime/checked_operations/trace.rs (width,           *)
(* bind_trace), casper/src/rust/util/rholang/costacc/offered_evidence.rs   *)
(* (native_user_event_count) and the recording-format design (F6 and       *)
(* section 6).                                                             *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences, Bags

CONSTANTS
    Contexts,  \* the calling contexts in the model, a subset of AllContexts
    Amounts,   \* the amounts that a move can transfer
    MaxCalls,  \* the bound on the number of calls
    Defect     \* "None", or the name of one wrong rule (see the header)

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* failing configuration ReadStateOverlay is added. It was:
\* Defects == {"None", "Unmetered", "UnitPayer", "CombineCredit",
\*             "ReplayDrops", "ChargeAtSettlement", "RePutCharged",
\*             "DepositOnly"}
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6): the
\* failing configurations NativeStoredWidthOne and NativeStoreLogsEvent are added. It was:
\* Defects == {"None", "Unmetered", "UnitPayer", "CombineCredit",
\*             "ReplayDrops", "ChargeAtSettlement", "RePutCharged",
\*             "DepositOnly", "ReadStateOverlay"}
Defects == {"None", "Unmetered", "UnitPayer", "CombineCredit",
            "ReplayDrops", "ChargeAtSettlement", "RePutCharged",
            "DepositOnly", "ReadStateOverlay", "NativeStoredWidthOne",
            "NativeStoreLogsEvent"}

AllContexts == {"sys", "r0", "r1", "r2"}
JRuns == {"r1", "r2"}             \* user runs: the journal is open
DirectCtx == {"sys", "r0"}        \* the moves write the cells at the call
MeteredCtx == {"r0", "r1", "r2"}

ASSUME /\ Contexts \subseteq AllContexts
       /\ Amounts \subseteq (Nat \ {0}) /\ Amounts # {}
       /\ MaxCalls \in Nat
       /\ Defect \in Defects

Wallets == {"a", "b", "p"}        \* p is a process wallet with a ledger
Funders == {"a", "b"}             \* in the order of their canonical bytes
Channels == Wallets \cup {"ledger"}
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* second owner o2 is added, so that the close can fire the bodies of two owners. It was:
\* Regions == {"d0", "d1", "d2", "o", "Unit"}
Regions == {"d0", "d1", "d2", "o", "o2", "Unit"}
Owners == {"o", "o2"}
Seals == {"unit", "signed", "residue", "owner"}

(* The deployment of each context, and the seal kinds of its calls. A     *)
(* residue seal is the seal of a system body that a run fires.            *)
Deployer == [c \in AllContexts |->
               IF c = "r0" THEN "d0"
               ELSE IF c = "r1" THEN "d1"
               ELSE IF c = "r2" THEN "d2"
               ELSE "Unit"]
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): r0
\* is the owner-only mode of the close, so each of its calls is a fired body with an owner
\* seal. It was:
\* SealsOf == [c \in AllContexts |->
\*               IF c = "sys" THEN {"unit"}
\*               ELSE IF c = "r0" THEN {"signed", "residue"}
\*               ELSE IF c = "r1" THEN {"residue", "signed"}
\*               ELSE {"owner"}]
SealsOf == [c \in AllContexts |->
              IF c = "sys" THEN {"unit"}
              ELSE IF c = "r0" THEN {"owner"}
              ELSE IF c = "r1" THEN {"residue", "signed"}
              ELSE {"owner"}]

\* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* owners of the calls of each context ("-" for a call without an owner seal), and the bound
\* on the moves of the close.
OwnersOf == [c \in AllContexts |->
               IF c = "r0" THEN Owners
               ELSE IF c = "r2" THEN {"o"}
               ELSE {"-"}]
CloseMoves == 2

Moves == {m \in [from : Wallets, to : Wallets, amt : Amounts] : m.from # m.to}

(***************************************************************************)
(* Datums and their bytes. A cell is a datum on the wallet channel of its  *)
(* owner. A funder record is a datum on the ledger channel of p. The       *)
(* measure of a datum is produce_introduction_charge: the bytes of the     *)
(* channel, the bytes of the datum and 2 * 32 bytes. The byte length of    *)
(* an amount is its number of binary digits.                               *)
(***************************************************************************)
Cell(w, v) == [ch |-> w, f |-> "-", v |-> v]
Rec(f, v) == [ch |-> "ledger", f |-> f, v |-> v]

Digits(v) == IF v <= 1 THEN 1 ELSE IF v <= 3 THEN 2 ELSE IF v <= 7 THEN 3 ELSE 4
ChannelBytes == 1
DatumBytes(d) == (IF d.ch = "ledger" THEN 2 ELSE 1) + Digits(d.v)
Bytes(d) == ChannelBytes + DatumBytes(d) + 2 * 32

(* The stored state is a bag of datums. *)
OnCh(B, ch) == [d \in {x \in DOMAIN B : x.ch = ch} |-> B[d]]
RecordsOf(B, f) == [d \in {x \in DOMAIN B : x.ch = "ledger" /\ x.f = f} |-> B[d]]

RECURSIVE CountOver(_, _), TotalOver(_, _), BytesOver(_, _)
CountOver(B, S) ==
    IF S = {} THEN 0
    ELSE LET d == CHOOSE x \in S : TRUE IN B[d] + CountOver(B, S \ {d})
TotalOver(B, S) ==
    IF S = {} THEN 0
    ELSE LET d == CHOOSE x \in S : TRUE IN B[d] * d.v + TotalOver(B, S \ {d})
BytesOver(B, S) ==
    IF S = {} THEN 0
    ELSE LET d == CHOOSE x \in S : TRUE IN B[d] * Bytes(d) + BytesOver(B, S \ {d})

Count(B) == CountOver(B, DOMAIN B)
Total(B) == TotalOver(B, DOMAIN B)
BagBytes(B) == BytesOver(B, DOMAIN B)
Balance(B, w) == Total(OnCh(B, w))
Shares(B) == [f \in Funders |-> Total(RecordsOf(B, f))]

(* At the start: a holds one cell of 2, b holds two cells of 1, p holds  *)
(* one cell of 1, and a holds a share of 1 in p.                          *)
Start == SetToBag({Cell("a", 2), Cell("p", 1), Rec("a", 1)})
           (+) [d \in {Cell("b", 1)} |-> 2]

(***************************************************************************)
(* The write functions of the code. A step removes a sub-bag of the state  *)
(* and puts a bag of datums.                                               *)
(***************************************************************************)
NoStep == [rm |-> EmptyBag, put |-> EmptyBag]
Apply(B, s) == (B (-) s.rm) (+) s.put

(* RevStacks::spend_keeping with keep = 0: when the wallet holds more    *)
(* than one cell or the amount changes, rewrite removes every cell and    *)
(* puts one cell of the remainder (none for 0).                           *)
SpendStep(B, w, amt) ==
    LET cells == OnCh(B, w)
        remaining == Total(cells) - amt
    IN IF Count(cells) > 1 \/ remaining # Total(cells)
       THEN [rm |-> cells,
             put |-> IF remaining > 0 THEN SetToBag({Cell(w, remaining)})
                     ELSE EmptyBag]
       ELSE NoStep

(* RevStacks::deposit puts one new cell. *)
DepositStep(w, amt) == [rm |-> EmptyBag, put |-> SetToBag({Cell(w, amt)})]

(* funders::write removes every record of p and puts the nonzero shares. *)
LedgerBag(sh) == SetToBag({Rec(f, sh[f]) : f \in {g \in Funders : sh[g] > 0}})
WriteStep(B, sh) == [rm |-> OnCh(B, "ledger"), put |-> LedgerBag(sh)]

(* funders::pro_rata: the largest-remainder split of a draw. *)
ProRata(sh, amt) ==
    LET total == sh["a"] + sh["b"]
        x == IF amt < total THEN amt ELSE total
        pa == IF total = 0 THEN 0 ELSE (x * sh["a"]) \div total
        pb == IF total = 0 THEN 0 ELSE (x * sh["b"]) \div total
        ra == IF total = 0 THEN 0 ELSE (x * sh["a"]) % total
        rb == IF total = 0 THEN 0 ELSE (x * sh["b"]) % total
    IN IF x - pa - pb = 0 THEN [f \in Funders |-> IF f = "a" THEN pa ELSE pb]
       ELSE IF ra >= rb THEN [f \in Funders |-> IF f = "a" THEN pa + 1 ELSE pb]
       ELSE [f \in Funders |-> IF f = "a" THEN pa ELSE pb + 1]

CreditStep(B, f, amt) == WriteStep(B, [Shares(B) EXCEPT ![f] = @ + amt])
DrawStep(B, amt) ==
    LET sh == Shares(B)
        part == ProRata(sh, amt)
    IN WriteStep(B, [f \in Funders |-> sh[f] - part[f]])

(* The journal-closed effect of a move (native.rs, move_rev): transfer_ *)
(* keeping, then funders::credit when the receiver is p, then           *)
(* funders::draw when the payer is p. The effect keeps its removals, its *)
(* remainder puts, its deposit puts and its ledger puts apart.           *)
Effect(B, mv) ==
    LET s1 == SpendStep(B, mv.from, mv.amt)
        b1 == Apply(B, s1)
        s2 == DepositStep(mv.to, mv.amt)
        b2 == Apply(b1, s2)
        s3 == IF mv.to = "p" THEN CreditStep(b2, mv.from, mv.amt) ELSE NoStep
        b3 == Apply(b2, s3)
        s4 == IF mv.from = "p" THEN DrawStep(b3, mv.amt) ELSE NoStep
    IN [rm |-> s1.rm (+) s3.rm (+) s4.rm,
        rw |-> s1.put,
        dep |-> s2.put,
        led |-> s3.put (+) s4.put,
        final |-> Apply(b3, s4)]

Spendable(B, mv) == Balance(B, mv.from) >= mv.amt

(* N1: written(move) is the puts of the effect, less each put that is    *)
(* byte-identical to a datum that the same effect removed.               *)
Written(e) == (e.rw (+) e.dep (+) e.led) (-) e.rm
AllPuts(e) == e.rw (+) e.dep (+) e.led

ChargeBag(e) ==
    IF Defect = "RePutCharged" THEN AllPuts(e)
    ELSE IF Defect = "DepositOnly" THEN e.dep
    ELSE Written(e)

(* N2: the resolved region of a call. *)
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): an
\* owner seal resolves to the owner of its call. It was:
\* Resolve(c) == IF c.seal = "owner" THEN "o" ELSE Deployer[c.ctx]
Resolve(c) == IF c.seal = "owner" THEN c.own ELSE Deployer[c.ctx]
ChargedRegion(c) ==
    IF Defect = "UnitPayer" /\ c.seal = "residue" THEN "Unit" ELSE Resolve(c)

ChargesAtCall == Defect \notin {"Unmetered", "ChargeAtSettlement"}
NoCharge == [g |-> "none", b |-> EmptyBag, at |-> "none"]

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* variables closePre and replayCloseDraws are added. It was:
\* VARIABLES
\*     phase,          \* "run", "settled" or "replayed"
\*     store,          \* the stored datums
\*     preSettle,      \* the stored datums when settlement starts
\*     log,            \* the calls, in play order
\*     charges,        \* the native-store charge of each call
\*     credits,        \* the byte credits (none under the rule)
\*     status,         \* "running" or "failed", for each metered context
\*     journal,        \* the journal of each user run
\*     kept,           \* the runs that settlement keeps
\*     replayCharges   \* the charges that replay computes
\*
\* vars == <<phase, store, preSettle, log, charges, credits, status, journal,
\*           kept, replayCharges>>
VARIABLES
    phase,            \* "run", "settled" (then the close runs) or "replayed"
    store,            \* the stored datums
    preSettle,        \* the stored datums when settlement starts
    log,              \* the calls, in play order
    charges,          \* the native-store charge of each call
    credits,          \* the byte credits (none under the rule)
    status,           \* "running" or "failed", for each metered context
    journal,          \* the journal of each user run
    kept,             \* the runs that settlement keeps
    replayCharges,    \* the charges that replay computes
    closePre,         \* the stored datums when the close starts
    replayCloseDraws  \* the close draws that replay computes, for each owner

\* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6): the
\* rows of the native operation journal of each user run, and its user log.
VARIABLES
    rows,             \* the rows of each user run, in play order
    userLog           \* the user events of each user run, in play order

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6): rows
\* and userLog are added. It was:
\* vars == <<phase, store, preSettle, log, charges, credits, status, journal,
\*           kept, replayCharges, closePre, replayCloseDraws>>
vars == <<phase, store, preSettle, log, charges, credits, status, journal,
          kept, replayCharges, closePre, replayCloseDraws, rows, userLog>>

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): a
\* call records the owner of its seal. It was:
\* Entry(ctx, mv, seal, outcome, w, grown) ==
\*     [ctx |-> ctx, mv |-> mv, seal |-> seal, outcome |-> outcome,
\*      written |-> w, grown |-> grown]
Entry(ctx, mv, seal, own, outcome, w, grown) ==
    [ctx |-> ctx, mv |-> mv, seal |-> seal, own |-> own, outcome |-> outcome,
     written |-> w, grown |-> grown]

\* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* close draws are the paid bytes of each region that pays.
NoDraws == [g \in Regions \ {"Unit"} |-> 0]

Init ==
    /\ phase = "run"
    /\ store = Start
    /\ preSettle = Start
    /\ log = << >>
    /\ charges = << >>
    /\ credits = {}
    /\ status = [r \in MeteredCtx |-> "running"]
    /\ journal = [r \in JRuns |-> << >>]
    /\ kept = [r \in JRuns |-> FALSE]
    /\ replayCharges = << >>
    \* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9).
    /\ closePre = Start
    /\ replayCloseDraws = NoDraws
    \* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6).
    /\ rows = [r \in JRuns |-> << >>]
    /\ userLog = [r \in JRuns |-> << >>]

(***************************************************************************)
(* A call of the native. A refused move writes nothing and pays nothing.   *)
(* A charge that the bound refuses fails the run before any write. A       *)
(* direct context writes the effect at the call. A user run records a     *)
(* journal entry.                                                          *)
(***************************************************************************)
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9). The
\* calls of r0 are the moves of the close. They run after settlement: at most CloseMoves of
\* them, all out of one wallet. The charge of a move of the close measures the effect of this
\* move alone on the pre-state of the close (ChargeView). The write is the effect on the
\* stored state. A move of the close is refused only when it does not fit the pre-state of
\* the close, and no bound refuses a charge of the close. It was:
\* Call(ctx, mv, seal) ==
\*     /\ phase = "run"
\*     /\ Len(log) < MaxCalls
\*     /\ ctx \in Contexts
\*     /\ seal \in SealsOf[ctx]
\*     /\ ctx \in MeteredCtx => status[ctx] = "running"
\*     /\ LET c == [ctx |-> ctx, seal |-> seal]
\*            e == Effect(store, mv)
\*            charge == IF ctx \in MeteredCtx /\ ChargesAtCall
\*                      THEN [g |-> ChargedRegion(c), b |-> ChargeBag(e),
\*                            at |-> "call"]
\*                      ELSE NoCharge
\*        IN \/ /\ ~Spendable(store, mv)
\*              /\ log' = Append(log, Entry(ctx, mv, seal, "refused",
\*                                          EmptyBag, EmptyBag))
\*              /\ charges' = Append(charges, NoCharge)
\*              /\ UNCHANGED <<store, status, journal>>
\*           \/ /\ Spendable(store, mv)
\*              /\ charge.b # EmptyBag
\*              /\ log' = Append(log, Entry(ctx, mv, seal, "exhausted",
\*                                          Written(e), EmptyBag))
\*              /\ charges' = Append(charges, NoCharge)
\*              /\ status' = [status EXCEPT ![ctx] = "failed"]
\*              /\ UNCHANGED <<store, journal>>
\*           \/ /\ Spendable(store, mv)
\*              /\ store' = IF ctx \in DirectCtx THEN e.final ELSE store
\*              /\ journal' = IF ctx \in JRuns
\*                            THEN [journal EXCEPT ![ctx] = Append(@, mv)]
\*                            ELSE journal
\*              /\ log' = Append(log, Entry(ctx, mv, seal, "ok", Written(e),
\*                                          IF ctx \in DirectCtx
\*                                          THEN e.final (-) store
\*                                          ELSE EmptyBag))
\*              /\ charges' = Append(charges, charge)
\*              /\ UNCHANGED status
\*     /\ UNCHANGED <<phase, preSettle, credits, kept, replayCharges>>
CloseCalls == {k \in DOMAIN log : log[k].ctx = "r0"}
OneWallet(mv) == \A k \in CloseCalls : log[k].mv.from = mv.from

(* N1 with the journal closed (F9): the state on which the charge of a  *)
(* call measures the effect of its move.                                 *)
ChargeView(ctx) ==
    IF ctx = "r0" /\ Defect # "ReadStateOverlay" THEN closePre ELSE store

Call(ctx, mv, seal, own) ==
    /\ IF ctx = "r0" THEN phase = "settled" ELSE phase = "run"
    /\ Len(log) < MaxCalls
    /\ ctx \in Contexts
    /\ seal \in SealsOf[ctx]
    /\ own \in OwnersOf[ctx]
    /\ ctx \in MeteredCtx => status[ctx] = "running"
    /\ ctx = "r0" => Cardinality(CloseCalls) < CloseMoves /\ OneWallet(mv)
    /\ LET c == [ctx |-> ctx, seal |-> seal, own |-> own]
           e == Effect(store, mv)
           ec == Effect(ChargeView(ctx), mv)
           charge == IF ctx \in MeteredCtx /\ ChargesAtCall
                     THEN [g |-> ChargedRegion(c), b |-> ChargeBag(ec),
                           at |-> "call"]
                     ELSE NoCharge
       IN \/ /\ ~Spendable(IF ctx = "r0" THEN closePre ELSE store, mv)
             /\ log' = Append(log, Entry(ctx, mv, seal, own, "refused",
                                         EmptyBag, EmptyBag))
             /\ charges' = Append(charges, NoCharge)
             /\ UNCHANGED <<store, status, journal>>
          \/ /\ ctx # "r0"
             /\ Spendable(store, mv)
             /\ charge.b # EmptyBag
             /\ log' = Append(log, Entry(ctx, mv, seal, own, "exhausted",
                                         Written(ec), EmptyBag))
             /\ charges' = Append(charges, NoCharge)
             /\ status' = [status EXCEPT ![ctx] = "failed"]
             /\ UNCHANGED <<store, journal>>
          \/ /\ Spendable(store, mv)
             /\ store' = IF ctx \in DirectCtx THEN e.final ELSE store
             /\ journal' = IF ctx \in JRuns
                           THEN [journal EXCEPT ![ctx] = Append(@, mv)]
                           ELSE journal
             /\ log' = Append(log, Entry(ctx, mv, seal, own, "ok", Written(ec),
                                         IF ctx \in DirectCtx
                                         THEN e.final (-) store
                                         ELSE EmptyBag))
             /\ charges' = Append(charges, charge)
             /\ UNCHANGED status
    /\ UNCHANGED <<phase, preSettle, credits, kept, replayCharges, closePre,
                   replayCloseDraws>>

(***************************************************************************)
(* The rows and the user log of a user run (F6). Added by the ca-canary    *)
(* merge of 2026-11-25 (DR-139, step 5, recording format V4, F6). A row    *)
(* has the index of its call, its kind ("call" for the row of the call,    *)
(* "native" for the row of one datum of its charge) and its completion. A  *)
(* user event has the index of the row that logs it and its kind.          *)
(***************************************************************************)
Completions == {"Stored", "Matched", "Rejected", "NativeStored"}

(* The width of a row: the number of user events that bind_trace gives to *)
(* the row (trace.rs:94-100) and that native_user_event_count counts      *)
(* (offered_evidence.rs:125-140), with the arm of F6 for NativeStored.    *)
Width(row) ==
    CASE row.comp = "Stored" -> 1
      [] row.comp = "Matched" -> 2
      [] row.comp = "Rejected" -> 0
      [] row.comp = "NativeStored" ->
            IF Defect = "NativeStoredWidthOne" THEN 1 ELSE 0

RECURSIVE WidthSum(_)
WidthSum(s) == IF s = << >> THEN 0 ELSE Width(Head(s)) + WidthSum(Tail(s))

CallRow(k) == [call |-> k, kind |-> "call", comp |-> "Matched"]
StoreRow(k, comp) == [call |-> k, kind |-> "native", comp |-> comp]

(* F6: the row of a datum of the charge completes with NativeStored and   *)
(* logs no event. The failing configuration NativeStoreLogsEvent makes it *)
(* a Stored row that logs a Produce event.                                *)
StoreComp == IF Defect = "NativeStoreLogsEvent" THEN "Stored" ELSE "NativeStored"

(* The rows of call k with the log entry c and the charge ch: the row of  *)
(* the call, then one row for each datum of the charge of an accepted     *)
(* call, or one Rejected row for a charge that the bound refuses.         *)
StoreCount(c, ch) == IF c.outcome = "ok" THEN Count(ch.b) ELSE 0

RowsOfCall(k, c, ch) ==
    <<CallRow(k)>>
    \o [i \in 1..StoreCount(c, ch) |-> StoreRow(k, StoreComp)]
    \o (IF c.outcome = "exhausted" THEN <<StoreRow(k, "Rejected")>> ELSE << >>)

(* The user events of the call, when its row has the index i0. *)
EventsOfCall(i0, c, ch) ==
    <<[row |-> i0, kind |-> "Produce"], [row |-> i0, kind |-> "Comm"]>>
    \o (IF Defect = "NativeStoreLogsEvent"
        THEN [i \in 1..StoreCount(c, ch) |-> [row |-> i0 + i, kind |-> "Produce"]]
        ELSE << >>)

(* The last call of log' adds its rows and its user events to its run.   *)
(* sys and the close (r0) have no user log here.                          *)
RecordRows ==
    LET k == Len(log')
        c == log'[k]
        ch == charges'[k]
    IN IF c.ctx \in JRuns
       THEN /\ rows' = [rows EXCEPT ![c.ctx] = @ \o RowsOfCall(k, c, ch)]
            /\ userLog' = [userLog EXCEPT ![c.ctx] =
                             @ \o EventsOfCall(Len(rows[c.ctx]) + 1, c, ch)]
       ELSE UNCHANGED <<rows, userLog>>

(* A user run fails after its calls, for example by a user error. *)
FailRun(r) ==
    /\ phase = "run"
    /\ r \in JRuns \cap Contexts
    /\ status[r] = "running"
    /\ status' = [status EXCEPT ![r] = "failed"]
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9):
    \* closePre and replayCloseDraws are added. It was:
    \* /\ UNCHANGED <<phase, store, preSettle, log, charges, credits, journal,
    \*                kept, replayCharges>>
    /\ UNCHANGED <<phase, store, preSettle, log, charges, credits, journal,
                   kept, replayCharges, closePre, replayCloseDraws>>

(***************************************************************************)
(* Settlement (unmetered). It keeps the runs in order while their debits   *)
(* fit the balances. Then it writes, in order: the combines of the debited *)
(* wallets, the deposits, the spends, the credits and the draws.           *)
(***************************************************************************)
RECURSIVE DebitOf(_, _)
DebitOf(s, w) ==
    IF s = << >> THEN 0
    ELSE (IF Head(s).from = w THEN Head(s).amt ELSE 0) + DebitOf(Tail(s), w)

Fits(s, prior) == \A w \in Wallets : prior[w] + DebitOf(s, w) <= Balance(store, w)
Kept1 == status["r1"] # "failed" /\ Fits(journal["r1"], [w \in Wallets |-> 0])
Prior1 == [w \in Wallets |-> IF Kept1 THEN DebitOf(journal["r1"], w) ELSE 0]
Kept2 == status["r2"] # "failed" /\ Fits(journal["r2"], Prior1)
KeptNow == [r \in JRuns |-> IF r = "r1" THEN Kept1 ELSE Kept2]
Transfers == (IF Kept1 THEN journal["r1"] ELSE << >>)
               \o (IF Kept2 THEN journal["r2"] ELSE << >>)
Debited(T) == {w \in Wallets : DebitOf(T, w) > 0}

(* RevStacks::combine rewrites a wallet of several cells into one cell. *)
CombineStep(B, w) ==
    LET cells == OnCh(B, w)
    IN IF Count(cells) > 1
       THEN [rm |-> cells, put |-> SetToBag({Cell(w, Total(cells))})]
       ELSE NoStep

RECURSIVE CombineAll(_, _), DepositAll(_, _), SpendAll(_, _),
          CreditAll(_, _), DrawAll(_, _)
CombineAll(B, W) ==
    IF W = {} THEN B
    ELSE LET w == CHOOSE x \in W : TRUE
         IN CombineAll(Apply(B, CombineStep(B, w)), W \ {w})
DepositAll(B, T) ==
    IF T = << >> THEN B
    ELSE DepositAll(Apply(B, DepositStep(Head(T).to, Head(T).amt)), Tail(T))
SpendAll(B, T) ==
    IF T = << >> THEN B
    ELSE SpendAll(Apply(B, SpendStep(B, Head(T).from, Head(T).amt)), Tail(T))
CreditAll(B, T) ==
    IF T = << >> THEN B
    ELSE CreditAll(IF Head(T).to = "p"
                   THEN Apply(B, CreditStep(B, Head(T).from, Head(T).amt))
                   ELSE B, Tail(T))
DrawAll(B, T) ==
    IF T = << >> THEN B
    ELSE DrawAll(IF Head(T).from = "p"
                 THEN Apply(B, DrawStep(B, Head(T).amt))
                 ELSE B, Tail(T))

Settled(B, T) ==
    DrawAll(CreditAll(SpendAll(DepositAll(CombineAll(B, Debited(T)), T), T), T), T)

(* The failing configuration CombineCredit credits the bytes that each  *)
(* combine removes and does not put back.                               *)
CombineCredits(B, T) ==
    {[w |-> w, b |-> OnCh(B, w) (-) CombineStep(B, w).put] :
       w \in {x \in Debited(T) : Count(OnCh(B, x)) > 1}}

Settle ==
    /\ phase = "run"
    /\ phase' = "settled"
    /\ preSettle' = store
    /\ store' = Settled(store, Transfers)
    \* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9):
    \* the close starts from the settled state.
    /\ closePre' = store'
    /\ kept' = KeptNow
    /\ credits' = IF Defect = "CombineCredit"
                  THEN CombineCredits(store, Transfers) ELSE {}
    /\ charges' =
          IF Defect = "ChargeAtSettlement"
          THEN [k \in DOMAIN charges |->
                  IF /\ log[k].ctx \in JRuns
                     /\ KeptNow[log[k].ctx]
                     /\ log[k].outcome = "ok"
                  THEN [g |-> ChargedRegion(log[k]), b |-> log[k].written,
                        at |-> "settlement"]
                  ELSE charges[k]]
          ELSE charges
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9):
    \* replayCloseDraws is added. It was:
    \* /\ UNCHANGED <<log, status, journal, replayCharges>>
    /\ UNCHANGED <<log, status, journal, replayCharges, replayCloseDraws>>

(***************************************************************************)
(* Replay re-runs the calls of the runs from the start state, in the order *)
(* of play, and computes the charge of each call again. It runs the close  *)
(* from the settled state, in each order of the moves of the close, and    *)
(* computes the close draws again.                                         *)
(***************************************************************************)
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* calls of the close are replayed by CloseFold, so ReplayFold gives them no charge, and only
\* the calls of sys write the cells. It was:
\* RECURSIVE ReplayFold(_, _, _)
\* ReplayFold(B, k, acc) ==
\*     IF k > Len(log) THEN acc
\*     ELSE LET c == log[k]
\*              e == Effect(B, c.mv)
\*              ok == Spendable(B, c.mv) /\ c.outcome = "ok"
\*              rc == IF /\ ok
\*                       /\ c.ctx \in MeteredCtx
\*                       /\ ChargesAtCall
\*                       /\ Defect # "ReplayDrops"
\*                    THEN [g |-> ChargedRegion(c), b |-> ChargeBag(e), at |-> "call"]
\*                    ELSE NoCharge
\*          IN ReplayFold(IF ok /\ c.ctx \in DirectCtx THEN e.final ELSE B,
\*                        k + 1, Append(acc, rc))
RECURSIVE ReplayFold(_, _, _)
ReplayFold(B, k, acc) ==
    IF k > Len(log) THEN acc
    ELSE LET c == log[k]
             e == Effect(B, c.mv)
             ok == Spendable(B, c.mv) /\ c.outcome = "ok"
             rc == IF /\ ok
                      /\ c.ctx \in MeteredCtx
                      /\ c.ctx # "r0"
                      /\ ChargesAtCall
                      /\ Defect # "ReplayDrops"
                   THEN [g |-> ChargedRegion(c), b |-> ChargeBag(e), at |-> "call"]
                   ELSE NoCharge
         IN ReplayFold(IF ok /\ c.ctx = "sys" THEN e.final ELSE B,
                       k + 1, Append(acc, rc))

\* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): the
\* replay of the close. CloseOrders is the set of the orders of the calls of the close.
\* CloseFold applies the moves in one order: each move writes its effect on the state that it
\* reads, and its charge measures the effect on ReplayChargeView. The close draws add the paid
\* bytes of each charge to its region.
AddDraw(acc, ch) ==
    IF ch.g \in Regions \ {"Unit"}
    THEN [acc EXCEPT ![ch.g] = @ + BagBytes(ch.b)]
    ELSE acc

CloseOrders ==
    LET n == Cardinality(CloseCalls)
    IN {s \in [1..n -> CloseCalls] : \A i, j \in 1..n : i # j => s[i] # s[j]}

ReplayChargeView(B) == IF Defect = "ReadStateOverlay" THEN B ELSE closePre

RECURSIVE CloseFold(_, _, _, _)
CloseFold(B, s, i, acc) ==
    IF i > Len(s) THEN acc
    ELSE LET c == log[s[i]]
             e == Effect(B, c.mv)
             ec == Effect(ReplayChargeView(B), c.mv)
             ok == Spendable(B, c.mv) /\ c.outcome = "ok"
             rc == IF ok /\ ChargesAtCall /\ Defect # "ReplayDrops"
                   THEN [g |-> ChargedRegion(c), b |-> ChargeBag(ec), at |-> "call"]
                   ELSE NoCharge
         IN CloseFold(IF ok THEN e.final ELSE B, s, i + 1, AddDraw(acc, rc))

RECURSIVE DrawsOver(_, _)
DrawsOver(K, acc) ==
    IF K = {} THEN acc
    ELSE LET k == CHOOSE x \in K : TRUE
         IN DrawsOver(K \ {k}, AddDraw(acc, charges[k]))

PlayCloseDraws == DrawsOver(CloseCalls, NoDraws)

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9):
\* replay also computes the close draws, in one order of the moves of the close. It was:
\* Replay ==
\*     /\ phase = "settled"
\*     /\ phase' = "replayed"
\*     /\ replayCharges' = ReplayFold(Start, 1, << >>)
\*     /\ UNCHANGED <<store, preSettle, log, charges, credits, status, journal,
\*                    kept>>
Replay ==
    /\ phase = "settled"
    /\ phase' = "replayed"
    /\ replayCharges' = ReplayFold(Start, 1, << >>)
    /\ \E s \in CloseOrders : replayCloseDraws' = CloseFold(closePre, s, 1, NoDraws)
    /\ UNCHANGED <<store, preSettle, log, charges, credits, status, journal,
                   kept, closePre>>

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9): a
\* call also chooses the owner of its seal. It was:
\* Next ==
\*     \/ \E ctx \in Contexts, mv \in Moves, seal \in Seals : Call(ctx, mv, seal)
\*     \/ \E r \in JRuns : FailRun(r)
\*     \/ Settle
\*     \/ Replay
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6): a
\* call adds its rows and its user events (RecordRows), and the other actions keep them. It
\* was:
\* Next ==
\*     \/ \E ctx \in Contexts, mv \in Moves, seal \in Seals, own \in Owners \cup {"-"} :
\*           Call(ctx, mv, seal, own)
\*     \/ \E r \in JRuns : FailRun(r)
\*     \/ Settle
\*     \/ Replay
Next ==
    \/ \E ctx \in Contexts, mv \in Moves, seal \in Seals, own \in Owners \cup {"-"} :
          Call(ctx, mv, seal, own) /\ RecordRows
    \/ \E r \in JRuns : FailRun(r) /\ UNCHANGED <<rows, userLog>>
    \/ Settle /\ UNCHANGED <<rows, userLog>>
    \/ Replay /\ UNCHANGED <<rows, userLog>>

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Invariants                                                              *)
(***************************************************************************)
Datums == [ch : Channels, f : Funders \cup {"-"}, v : 1..8]
IsBag(B) == DOMAIN B \subseteq Datums /\ \A d \in DOMAIN B : B[d] \in Nat \ {0}

TypeOK ==
    /\ phase \in {"run", "settled", "replayed"}
    /\ IsBag(store) /\ IsBag(preSettle)
    /\ Len(charges) = Len(log)
    /\ \A k \in DOMAIN log :
          /\ log[k].ctx \in Contexts
          /\ log[k].mv \in Moves
          /\ log[k].outcome \in {"ok", "refused", "exhausted"}
          /\ IsBag(log[k].written) /\ IsBag(log[k].grown)
          /\ charges[k].g \in Regions \cup {"none"}
          /\ IsBag(charges[k].b)
          /\ charges[k].at \in {"none", "call", "settlement"}
    /\ status \in [MeteredCtx -> {"running", "failed"}]
    /\ \A r \in JRuns : journal[r] \in Seq(Moves)
    /\ kept \in [JRuns -> BOOLEAN]
    \* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9).
    /\ IsBag(closePre)
    /\ replayCloseDraws \in [Regions \ {"Unit"} -> Nat]
    /\ \A k \in DOMAIN log : log[k].own \in OwnersOf[log[k].ctx]
    \* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6).
    /\ DOMAIN rows = JRuns /\ DOMAIN userLog = JRuns
    /\ \A r \in JRuns :
          /\ \A i \in DOMAIN rows[r] :
                /\ rows[r][i].call \in DOMAIN log
                /\ log[rows[r][i].call].ctx = r
                /\ rows[r][i].kind \in {"call", "native"}
                /\ rows[r][i].comp \in Completions
          /\ \A i \in DOMAIN userLog[r] :
                /\ userLog[r][i].row \in DOMAIN rows[r]
                /\ userLog[r][i].kind \in {"Produce", "Comm"}

(* Unit pays nothing: a charge to Unit is valued at 0 units. *)
PaidBag(k) == IF charges[k].g \in Regions \ {"Unit"} THEN charges[k].b ELSE EmptyBag

KeptCalls ==
    {k \in DOMAIN log : /\ log[k].ctx \in JRuns
                        /\ kept[log[k].ctx]
                        /\ log[k].outcome = "ok"}

\* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9).
CloseOkCalls == {k \in CloseCalls : log[k].outcome = "ok"}

RECURSIVE PaidOnOver(_, _)
PaidOnOver(ch, K) ==
    IF K = {} THEN 0
    ELSE LET k == CHOOSE x \in K : TRUE
         IN BagBytes(OnCh(PaidBag(k), ch)) + PaidOnOver(ch, K \ {k})

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9). Part
\* 1 is per channel, as part 2 is: under F9, a move of the close pays the datums of its effect
\* on the pre-state of the close, which can differ from the datums that it stores (for example
\* a remainder after the other move). Part 2 compares the settled state, which the close then
\* changes. It was:
\* StoredBytesPaid ==
\*     /\ \A k \in DOMAIN log :
\*           (log[k].ctx = "r0" /\ log[k].outcome = "ok")
\*               => log[k].grown \sqsubseteq PaidBag(k)
\*     /\ phase # "run" =>
\*           \A ch \in Channels :
\*              BagBytes(OnCh(store, ch))
\*                  <= BagBytes(OnCh(preSettle, ch)) + PaidOnOver(ch, KeptCalls)
StoredBytesPaid ==
    /\ phase # "run" =>
          \A ch \in Channels :
             BagBytes(OnCh(store, ch))
                 <= BagBytes(OnCh(closePre, ch)) + PaidOnOver(ch, CloseOkCalls)
    /\ phase # "run" =>
          \A ch \in Channels :
             BagBytes(OnCh(closePre, ch))
                 <= BagBytes(OnCh(preSettle, ch)) + PaidOnOver(ch, KeptCalls)

NotKeptStillCharged ==
    phase # "run" =>
        \A k \in DOMAIN log :
            (log[k].ctx \in JRuns /\ log[k].outcome = "ok" /\ ~kept[log[k].ctx])
                => BagBytes(charges[k].b) >= BagBytes(log[k].written)

NoRemovalCredit == credits = {}

CallTimeCharges ==
    [k \in DOMAIN charges |-> IF charges[k].at = "call" THEN charges[k] ELSE NoCharge]

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, step 5, round 3 arbitration, F9):
\* replay compares the calls of the runs one by one, and the close through its draws
\* (close_draws), for the order of the close that replay used. It was:
\* ReplayMatchesPlay == phase = "replayed" => replayCharges = CallTimeCharges
RunCallTimeCharges ==
    [k \in DOMAIN charges |->
       IF log[k].ctx = "r0" THEN NoCharge ELSE CallTimeCharges[k]]

ReplayMatchesPlay ==
    phase = "replayed" =>
        /\ replayCharges = RunCallTimeCharges
        /\ replayCloseDraws = PlayCloseDraws

ChargedToResolvedRegion ==
    \A k \in DOMAIN charges :
        charges[k].at # "none" => charges[k].g = Resolve(log[k])

UnitContextsFree ==
    \A k \in DOMAIN charges :
        /\ log[k].ctx = "sys" => charges[k] = NoCharge
        /\ charges[k].at # "settlement"

ChargeIsWrittenContent ==
    \A k \in DOMAIN log :
        IF log[k].outcome = "ok" /\ log[k].ctx \in MeteredCtx
        THEN charges[k].b = log[k].written
        ELSE charges[k].b = EmptyBag

\* Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording format V4, F6): no
\* event of the user log of a run belongs to a native-store row of the run, and the sum of the
\* widths of the rows of a run equals the length of its user log. Replay takes the user log as
\* the prefix of the deploy log whose length is the sum of the widths (replay.rs:1847-1853),
\* and bind_trace fails with Coverage when the trace length differs from that sum
\* (trace.rs:288-294).
NativeStoreRowsLogNoEvent ==
    \A r \in JRuns : \A i \in DOMAIN userLog[r] :
        rows[r][userLog[r][i].row].kind # "native"

TraceCoverage == \A r \in JRuns : WidthSum(rows[r]) = Len(userLog[r])
=============================================================================
